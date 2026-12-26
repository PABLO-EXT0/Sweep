//! Android: shared storage, through the `device` plugin.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use sweep_core::leftovers::Platform;
use sweep_core::session::{AppSize, Config};
use tauri::{AppHandle, Manager};
use tauri_plugin_device::DeviceExt;

pub use tauri_plugin_device::Sent;

const STORAGE: &str = "/storage/emulated/0";

pub fn config(app: &AppHandle) -> Result<Config, String> {
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let root = PathBuf::from(STORAGE);
    // In shared storage, so that binning is a rename on the same drive.
    let mut config = Config::new(
        root.clone(),
        root.join(".sweep-bin"),
        data,
        Platform::Android,
    );
    config.downloads = ["Download", "Downloads"].map(|d| root.join(d)).into();
    config.user_dirs = [
        "DCIM",
        "Pictures",
        "Movies",
        "Music",
        "Documents",
        "Recordings",
        "Android/media",
    ]
    .map(|d| root.join(d))
    .into();
    Ok(config)
}

pub fn access(app: &AppHandle) -> Result<bool, String> {
    app.device().has_access()
}

pub fn request_access(app: &AppHandle) -> Result<(), String> {
    app.device().request_access()
}

/// Empty if Android does not say, and then nothing is called a removed app's.
pub fn installed(app: &AppHandle) -> Vec<String> {
    app.device().installed_apps().unwrap_or_default()
}

/// `None` without "usage access", or if Android does not say.
pub fn app_sizes(app: &AppHandle) -> Option<Vec<AppSize>> {
    let apps = app.device().app_sizes().ok()??;
    Some(
        apps.into_iter()
            .map(|a| AppSize {
                name: a.name,
                package: a.package,
                bytes: a.bytes,
            })
            .collect(),
    )
}

pub fn request_usage_access(app: &AppHandle) -> Result<(), String> {
    app.device().request_usage_access()
}

pub fn send_videos(app: &AppHandle, paths: &[PathBuf]) -> Result<Sent, String> {
    app.device().send_videos(paths)
}

/// A media library that lags behind is no reason to report a failure.
pub fn rescan(app: &AppHandle, paths: &[PathBuf]) {
    let _ = app.device().rescan(paths);
}

/// A small JPEG of a frame of the video, or nothing if Android cannot read it.
pub fn video_frame(app: &AppHandle, path: &Path) -> Option<Vec<u8>> {
    let data = app.device().video_frame(path).ok()??;
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// Starts the low-space check that runs while Sweep is closed.
pub fn watch_space(app: &AppHandle) {
    let _ = app.device().watch_space();
}
