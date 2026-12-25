//! Linux: the home folder, and handing files to the other apps. Each app notes
//! where it was started from in `vortexmc-apps/<name>` in the data folder.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use sweep_core::leftovers::Platform;
use sweep_core::session::Config;
use tauri::{AppHandle, Manager};

const FOLDER: &str = "vortexmc-apps";

#[derive(Clone, Copy, Serialize)]
pub struct Sent {
    pub sent: u32,
    /// VidSize has not been run on this computer, or is gone.
    pub missing: bool,
}

pub fn config(app: &AppHandle) -> Result<Config, String> {
    let paths = app.path();
    let home = paths.home_dir().map_err(|e| e.to_string())?;
    let data = paths.app_data_dir().map_err(|e| e.to_string())?;
    let mut config = Config::new(home, data.join("bin"), data, Platform::Linux);
    config.downloads = paths.download_dir().into_iter().collect();
    config.user_dirs = [
        paths.document_dir(),
        paths.picture_dir(),
        paths.video_dir(),
        paths.audio_dir(),
        paths.desktop_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(config)
}

pub fn access(_app: &AppHandle) -> Result<bool, String> {
    Ok(true)
}

pub fn request_access(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}

/// The installed Flatpak apps: the only ones whose data is called a leftover.
pub fn installed(app: &AppHandle) -> Vec<String> {
    let mut dirs = vec![PathBuf::from("/var/lib/flatpak/app")];
    if let Ok(home) = app.path().home_dir() {
        dirs.push(home.join(".local/share/flatpak/app"));
    }
    dirs.iter()
        .filter_map(|d| fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect()
}

pub fn rescan(_app: &AppHandle, _paths: &[PathBuf]) {}

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Writes where Sweep is, for the others. A failure only means they will not
/// find it.
pub fn announce(app: &AppHandle) {
    // An AppImage's own program is in a folder that goes away with it.
    let here = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    if let (Ok(data), Some(here)) = (app.path().data_dir(), here) {
        note(&data, &here);
    }
}

fn note(data: &Path, here: &Path) {
    let Some(here) = here.to_str() else { return };
    let folder = data.join(FOLDER);
    if fs::create_dir_all(&folder).is_ok() {
        let _ = fs::write(folder.join("sweep"), format!("{here}\n"));
    }
}

/// Where VidSize is, if it has said so and is still there.
fn vidsize(data: &Path) -> Option<PathBuf> {
    let line = fs::read_to_string(data.join(FOLDER).join("vidsize")).ok()?;
    let path = PathBuf::from(line.lines().next()?.trim_end_matches('\r'));
    (path.is_absolute() && path.is_file()).then_some(path)
}

pub fn send_videos(app: &AppHandle, paths: &[PathBuf]) -> Result<Sent, String> {
    let data = app.path().data_dir().map_err(|e| e.to_string())?;
    let Some(program) = vidsize(&data) else {
        return Ok(Sent {
            sent: 0,
            missing: true,
        });
    };
    let videos: Vec<&PathBuf> = paths.iter().filter(|p| p.is_absolute()).collect();
    start(&program, &videos).map_err(|e| format!("VidSize could not be opened ({e})."))?;
    Ok(Sent {
        sent: videos.len() as u32,
        missing: false,
    })
}

/// Starts another app without this one's AppImage surroundings, which would
/// make it load Sweep's libraries. No shell is involved.
fn start(program: &Path, files: &[&PathBuf]) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(files)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(mount) = std::env::var("APPDIR").ok().filter(|d| !d.is_empty()) {
        for key in ["APPIMAGE", "APPDIR", "OWD", "ARGV0", "LD_LIBRARY_PATH"] {
            command.env_remove(key);
        }
        for (key, value) in std::env::vars_os() {
            let Some(value) = value.to_str().filter(|v| v.contains(&mount)) else {
                continue;
            };
            let kept: Vec<&str> = value.split(':').filter(|v| !v.contains(&mount)).collect();
            if kept.is_empty() {
                command.env_remove(&key);
            } else {
                command.env::<&OsStr, _>(&key, kept.join(":"));
            }
        }
    }
    let mut child = command.spawn()?;
    // Collect it when it ends, without waiting here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_itself_and_finds_vidsize_only_while_it_is_there() {
        let t = tempfile::tempdir().unwrap();
        note(t.path(), Path::new("/opt/Sweep.AppImage"));
        let noted = fs::read_to_string(t.path().join("vortexmc-apps/sweep")).unwrap();
        assert_eq!(noted, "/opt/Sweep.AppImage\n");
        assert_eq!(vidsize(t.path()), None);
        let program = t.path().join("VidSize.AppImage");
        fs::write(
            t.path().join("vortexmc-apps/vidsize"),
            format!("{}\n", program.display()),
        )
        .unwrap();
        assert_eq!(vidsize(t.path()), None);
        fs::write(&program, b"x").unwrap();
        assert_eq!(vidsize(t.path()), Some(program));
    }
}
