//! Everything that touches files runs off the main thread.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use serde::Serialize;
use sweep_core::session::{BinEntry, Binned, Event, Finding, Restored, Session, View};
use sweep_core::Error;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::platform::{self, Sent};

/// The session, opened once Sweep may look at the files.
#[derive(Default)]
pub struct Holder(Mutex<Option<Arc<Session>>>);

pub fn session(app: &AppHandle) -> Result<Arc<Session>, String> {
    let holder = app.state::<Holder>();
    let mut held = holder.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = held.as_ref() {
        return Ok(Arc::clone(s));
    }
    if !platform::access(app)? {
        return Err("Sweep needs All files access first.".into());
    }
    let opened = Session::open(platform::config(app)?)
        .map_err(|e| format!("Sweep could not get ready ({e})."))?;
    let opened = Arc::new(opened);
    *held = Some(Arc::clone(&opened));
    Ok(opened)
}

/// Runs `work` with the session on a thread that may block.
async fn with<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&AppHandle, &Session) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(move || work(&app, &*session(&app)?)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct Permission {
    granted: bool,
}

#[tauri::command]
pub async fn permission_check(app: AppHandle) -> Result<Permission, String> {
    blocking(move || {
        Ok(Permission {
            granted: platform::access(&app)?,
        })
    })
    .await
}

#[tauri::command]
pub async fn permission_request(app: AppHandle) -> Result<(), String> {
    blocking(move || platform::request_access(&app)).await
}

#[derive(Clone, Serialize)]
struct Progress {
    stage: sweep_core::session::Stage,
    files: u64,
    bytes: u64,
    done: u64,
    total: u64,
}

#[derive(Clone, Serialize)]
struct Failed {
    message: String,
}

#[derive(Clone, Serialize)]
struct LowSpace {
    free: u64,
}

/// Returns at once; the rest arrives as events. Does nothing during a scan.
#[tauri::command]
pub async fn scan_start(app: AppHandle) -> Result<(), String> {
    with(app, |app, _| {
        let app = app.clone();
        let session = session(&app)?;
        std::thread::spawn(move || scan(&app, &session));
        Ok(())
    })
    .await
}

fn scan(app: &AppHandle, session: &Session) {
    let installed = platform::installed(app);
    session.set_apps(platform::app_sizes(app));
    let result = catch_unwind(AssertUnwindSafe(|| {
        session.scan(installed, &mut |event| {
            let _ = match event {
                Event::Progress {
                    stage,
                    files,
                    bytes,
                    done,
                    total,
                } => app.emit(
                    "scan-progress",
                    Progress {
                        stage,
                        files,
                        bytes,
                        done,
                        total,
                    },
                ),
                Event::Results(view) => app.emit("scan-results", view),
            };
        })
    }));
    let failed = |message: String| app.emit("scan-failed", Failed { message });
    let _ = match result {
        // Another scan is running and will report.
        Ok(Ok(false)) => Ok(()),
        Ok(Ok(true)) => {
            let view = session.view();
            if view.disk.low {
                let free = view.disk.free;
                let _ = app.emit("low-space", LowSpace { free });
            }
            let done = app.emit("scan-done", view);
            // Only now, so that asking to notify comes after a first result.
            platform::watch_space(app);
            done
        }
        Ok(Err(Error::Cancelled)) => app.emit("scan-cancelled", session.view()),
        Ok(Err(e)) => failed(format!("The scan failed ({e}).")),
        Err(_) => failed("The scan failed.".into()),
    };
}

#[tauri::command]
pub fn scan_cancel(holder: State<'_, Holder>) {
    // Not `session()`, which could wait for the bin to be purged.
    if let Ok(held) = holder.0.try_lock() {
        if let Some(s) = held.as_ref() {
            s.cancel();
        }
    }
}

#[tauri::command]
pub async fn state(app: AppHandle) -> Result<View, String> {
    with(app, |_, s| Ok(s.view())).await
}

/// Opens Android's usage access page; `apps_refresh` reads the answer.
#[tauri::command]
pub async fn apps_request(app: AppHandle) -> Result<(), String> {
    blocking(move || platform::request_usage_access(&app)).await
}

/// Measures the apps again, without another scan.
#[tauri::command]
pub async fn apps_refresh(app: AppHandle) -> Result<View, String> {
    with(app, |app, s| {
        s.set_apps(platform::app_sizes(app));
        Ok(s.view())
    })
    .await
}

#[tauri::command]
pub async fn bin_findings(app: AppHandle, ids: Vec<String>) -> Result<Binned, String> {
    with(app, move |app, s| {
        let done = s.bin(&ids);
        platform::rescan(app, &done.paths);
        Ok(done)
    })
    .await
}

#[tauri::command]
pub async fn choose_keepers(
    app: AppHandle,
    id: String,
    keep: Vec<usize>,
) -> Result<Finding, String> {
    with(app, move |_, s| s.choose_keepers(&id, &keep)).await
}

#[tauri::command]
pub async fn bin_list(app: AppHandle) -> Result<Vec<BinEntry>, String> {
    with(app, |_, s| Ok(s.bin_list())).await
}

#[tauri::command]
pub async fn bin_restore(app: AppHandle, ids: Vec<String>) -> Result<Restored, String> {
    with(app, move |app, s| {
        let done = s.restore(&ids);
        platform::rescan(app, &done.paths);
        Ok(done)
    })
    .await
}

#[derive(Serialize)]
pub struct Freed {
    freed: u64,
}

/// For good. The interface asks the user first.
#[tauri::command]
pub async fn bin_empty(app: AppHandle, ids: Vec<String>) -> Result<Freed, String> {
    with(app, move |_, s| {
        let freed = s
            .empty(&ids)
            .map_err(|e| format!("Not everything was deleted ({e})."))?;
        Ok(Freed { freed })
    })
    .await
}

#[tauri::command]
pub async fn send_to_vidsize(app: AppHandle, ids: Vec<String>) -> Result<Sent, String> {
    with(app, move |app, s| {
        let videos = s.videos(&ids);
        if videos.is_empty() {
            return Err("There are no videos there to send.".into());
        }
        platform::send_videos(app, &videos)
    })
    .await
}

/// A `data:` address of a small JPEG, or nothing if it cannot be drawn.
#[tauri::command]
pub async fn thumbnail(
    app: AppHandle,
    id: String,
    list: Option<String>,
    index: Option<usize>,
) -> Result<Option<String>, String> {
    with(app, move |app, s| {
        let (list, index) = (list.as_deref(), index.unwrap_or(0));
        let jpeg = s
            .thumbnail(&id, list, index)
            .or_else(|| platform::video_frame(app, &s.video(&id, list, index)?));
        Ok(jpeg.map(|j| {
            let data = base64::engine::general_purpose::STANDARD.encode(j);
            format!("data:image/jpeg;base64,{data}")
        }))
    })
    .await
}
