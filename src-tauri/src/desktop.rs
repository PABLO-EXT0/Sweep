//! Linux: the home folder, and handing files to the other apps. Each app notes
//! where it was started from in `vortexmc-apps/<name>` in the data folder.

use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use sweep_core::leftovers::Platform;
use sweep_core::session::{AppSize, Config};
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

/// Linux app sizes are not measured apart from the files.
pub fn app_sizes(_app: &AppHandle) -> Option<Vec<AppSize>> {
    None
}

pub fn request_usage_access(_app: &AppHandle) -> Result<(), String> {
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

/// A small JPEG of a frame of the video, or nothing if there is no ffmpeg or
/// it cannot read the file.
pub fn video_frame(_app: &AppHandle, path: &Path) -> Option<Vec<u8>> {
    // A second in, to get past a black first frame; shorter videos have none there.
    frame_at(path, "1").or_else(|| frame_at(path, "0"))
}

/// Nothing runs while Sweep is closed on a computer: no low-space notification.
pub fn watch_space(_app: &AppHandle) {}

fn frame_at(path: &Path, seconds: &str) -> Option<Vec<u8>> {
    // `file:` and the whitelist keep a crafted name or playlist off the network.
    let mut input = std::ffi::OsString::from("file:");
    input.push(path);
    let mut command = Command::new("ffmpeg");
    command
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file"])
        .args(["-ss", seconds, "-i"])
        .arg(input)
        .args(["-map", "0:V:0", "-frames:v", "1", "-vf"])
        .arg("scale=256:256:force_original_aspect_ratio=decrease")
        .args(["-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    outside(&mut command);
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut jpeg = Vec::new();
        out.read_to_end(&mut jpeg).map(|_| jpeg)
    });
    let started = Instant::now();
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let jpeg = reader.join().ok()?.ok()?;
    (done && !jpeg.is_empty()).then_some(jpeg)
}

/// Starts another app. No shell is involved.
fn start(program: &Path, files: &[&PathBuf]) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(files)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    outside(&mut command);
    let mut child = command.spawn()?;
    // Collect it when it ends, without waiting here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Takes this AppImage's surroundings off another program, which would
/// otherwise load Sweep's libraries.
fn outside(command: &mut Command) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_video_only_if_it_can() {
        let t = tempfile::tempdir().unwrap();
        let video = t.path().join("a clip.mp4");
        fs::write(&video, b"not a video").unwrap();
        assert_eq!(frame_at(&video, "0"), None);
        // Without ffmpeg there is nothing more to see.
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=640x360:duration=0.4:rate=10")
            .args(["-c:v", "mpeg4"])
            .arg(&video)
            .status();
        if made.is_ok_and(|s| s.success()) {
            // Shorter than a second: the first frame stands in.
            let jpeg = frame_at(&video, "1").or_else(|| frame_at(&video, "0"));
            assert!(jpeg.unwrap().starts_with(&[0xff, 0xd8]));
        }
    }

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
