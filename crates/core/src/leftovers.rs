//! Things that can probably be cleaned. A wrong guess here can cost someone
//! their data, so only known places are looked at, nothing is guessed from
//! names in `~/.config` or `~/.local/share`, and links are never followed.

use crate::Kind;
use serde::{Deserialize, Serialize};
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const PARTIAL_AGE: i64 = 7 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Linux,
    Android,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverEnv {
    /// The home folder; on Android the top of shared storage.
    pub home: PathBuf,
    /// Android package names, or desktop app ids and binary names. Left empty,
    /// nothing is called a leftover of a removed app.
    pub installed: Vec<String>,
    pub platform: Platform,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Leftover {
    pub path: PathBuf,
    pub size: u64,
    /// The path's own modification time, in seconds since 1970.
    pub modified: i64,
    pub reason: String,
    /// False when the user should look before agreeing.
    pub sure: bool,
}

/// Relative to home: (path, reason, sure).
const LINUX: &[(&str, &str, bool)] = &[
    (
        ".cache/thumbnails",
        "Picture previews. They are made again when needed.",
        true,
    ),
    (
        ".cache/fontconfig",
        "Font cache. It is rebuilt by itself.",
        true,
    ),
    (
        ".cache/mesa_shader_cache",
        "Graphics cache. It is rebuilt by itself.",
        true,
    ),
    (
        ".cache/mozilla",
        "Browser cache. Pages are downloaded again.",
        true,
    ),
    (
        ".cache/google-chrome",
        "Browser cache. Pages are downloaded again.",
        true,
    ),
    (
        ".cache/chromium",
        "Browser cache. Pages are downloaded again.",
        true,
    ),
    (
        ".cache/BraveSoftware",
        "Browser cache. Pages are downloaded again.",
        true,
    ),
    (
        ".cache/pip",
        "Python package cache. Downloaded again when needed.",
        true,
    ),
    (
        ".cache/yarn",
        "JavaScript package cache. Downloaded again when needed.",
        true,
    ),
    (
        ".npm/_cacache",
        "JavaScript package cache. Downloaded again when needed.",
        true,
    ),
    (
        ".cache/go-build",
        "Go build cache. It is rebuilt by itself.",
        true,
    ),
    (
        ".cargo/registry/cache",
        "Rust package downloads. Fetched again when needed.",
        true,
    ),
    (
        ".cargo/registry/src",
        "Unpacked Rust packages. Made again when needed.",
        true,
    ),
    (
        ".gradle/caches",
        "Gradle build cache. The next build is slower.",
        false,
    ),
    (
        ".cache/yay",
        "Package build files. Check for your own changes.",
        false,
    ),
    (
        ".cache/paru",
        "Package build files. Check for your own changes.",
        false,
    ),
];

const ANDROID_THUMBNAILS: &[&str] = &[
    ".thumbnails",
    "DCIM/.thumbnails",
    "Pictures/.thumbnails",
    "Movies/.thumbnails",
    "Music/.thumbnails",
];

/// Likely leftovers, biggest first. Empty if cancelled.
pub fn find(env: &LeftoverEnv, cancel: &AtomicBool) -> Vec<Leftover> {
    let Ok(home) = env.home.canonicalize() else {
        return Vec::new();
    };
    let Ok(meta) = fs::metadata(&home) else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut f = Finder {
        home,
        dev: meta.dev(),
        cancel,
        out: Vec::new(),
    };
    let installed = |name: &str| env.installed.iter().any(|i| i.eq_ignore_ascii_case(name));
    match env.platform {
        Platform::Linux => {
            for &(rel, reason, sure) in LINUX {
                f.folder(rel, reason, sure);
            }
            if !env.installed.is_empty() {
                for (name, rel) in f.children(".var/app") {
                    // Flatpak's own folders are asked too, in case the list is short.
                    let here = [
                        Path::new("/var/lib/flatpak/app"),
                        &f.home.join(".local/share/flatpak/app"),
                    ]
                    .iter()
                    .any(|d| d.join(&name).exists());
                    if is_app_id(&name, 3) && !installed(&name) && !here {
                        f.folder(&rel, "Data of a Flatpak app that is not installed.", false);
                    }
                }
            }
        }
        Platform::Android => {
            for rel in ANDROID_THUMBNAILS {
                f.folder(
                    rel,
                    "Picture previews. They are made again when needed.",
                    true,
                );
            }
            if !env.installed.is_empty() {
                for top in ["Android/media", "Android/obb"] {
                    for (name, rel) in f.children(top) {
                        if is_app_id(&name, 2) && !installed(&name) {
                            // Chat apps keep what people sent and received here.
                            let reason = if top == "Android/media" && f.holds_media(&rel) {
                                "App not installed. It holds photos, videos or files you may want."
                            } else {
                                "Files of an app that is not installed."
                            };
                            f.folder(&rel, reason, false);
                        }
                    }
                }
            }
        }
    }
    for dir in ["Downloads", "Download"] {
        f.partials(dir, now - PARTIAL_AGE, 3);
    }
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    f.out
        .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    f.out
}

/// Looks like `org.example.App`, with at least `parts` parts.
fn is_app_id(name: &str, parts: usize) -> bool {
    let ok = |p: &str| {
        p.starts_with(|c: char| c.is_ascii_alphabetic())
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    name.split('.').count() >= parts && name.split('.').all(ok)
}

struct Finder<'a> {
    home: PathBuf,
    dev: u64,
    cancel: &'a AtomicBool,
    out: Vec<Leftover>,
}

impl Finder<'_> {
    /// `home/rel`, if every step is a real folder on the same drive.
    fn real_dir(&self, rel: &str) -> Option<(PathBuf, Metadata)> {
        let mut path = self.home.clone();
        let mut meta = None;
        for part in Path::new(rel) {
            path.push(part);
            let m = fs::symlink_metadata(&path).ok()?;
            if !m.is_dir() || m.dev() != self.dev {
                return None;
            }
            meta = Some(m);
        }
        Some((path, meta?))
    }

    /// (name, path relative to home) of what is inside `rel`.
    fn children(&self, rel: &str) -> Vec<(String, String)> {
        let Some((path, _)) = self.real_dir(rel) else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(path) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .map(|n| (n.clone(), format!("{rel}/{n}")))
            .collect()
    }

    /// Whether there are photos, videos, sound or documents anywhere inside.
    fn holds_media(&self, rel: &str) -> bool {
        let mut todo: Vec<PathBuf> = self.real_dir(rel).map(|d| d.0).into_iter().collect();
        while let Some(dir) = todo.pop() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() => todo.push(e.path()),
                    Ok(t) if t.is_file() => {
                        let kind = Kind::of(&e.path());
                        if matches!(
                            kind,
                            Kind::Photo | Kind::Video | Kind::Audio | Kind::Document
                        ) {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        }
        false
    }

    fn folder(&mut self, rel: &str, reason: &str, sure: bool) {
        let Some((path, meta)) = self.real_dir(rel) else {
            return;
        };
        let size = self.size(&path);
        if size > 0 {
            self.push(path, size, &meta, reason, sure);
        }
    }

    fn push(&mut self, path: PathBuf, size: u64, meta: &Metadata, reason: &str, sure: bool) {
        self.out.push(Leftover {
            path,
            size,
            modified: meta.mtime(),
            reason: reason.into(),
            sure,
        });
    }

    fn size(&self, dir: &Path) -> u64 {
        let mut total = 0;
        let mut todo = vec![dir.to_path_buf()];
        while let Some(dir) = todo.pop() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for e in entries.flatten() {
                match e.metadata() {
                    Ok(m) if m.is_dir() && m.dev() == self.dev => todo.push(e.path()),
                    Ok(m) if m.is_file() => total += m.len(),
                    _ => {}
                }
            }
        }
        total
    }

    fn partials(&mut self, rel: &str, before: i64, depth: u32) {
        for (name, rel) in self.children(rel) {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let path = self.home.join(&rel);
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() && depth > 0 && !name.starts_with('.') {
                self.partials(&rel, before, depth - 1);
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let partial = lower.ends_with(".part") || lower.ends_with(".crdownload");
            if partial && meta.is_file() && meta.dev() == self.dev && meta.mtime() < before {
                self.push(
                    path,
                    meta.len(),
                    &meta,
                    "Unfinished download, untouched for over a week.",
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::unix::fs::symlink;
    use std::time::{Duration, SystemTime};

    fn put(home: &Path, rel: &str, days_old: u64) {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"data").unwrap();
        let when = SystemTime::now() - Duration::from_secs(days_old * 86_400);
        File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    fn found(home: &Path, platform: Platform, installed: &[&str]) -> Vec<String> {
        let env = LeftoverEnv {
            home: home.into(),
            installed: installed.iter().map(|s| s.to_string()).collect(),
            platform,
        };
        let root = home.canonicalize().unwrap();
        let mut v: Vec<String> = find(&env, &AtomicBool::new(false))
            .iter()
            .map(|l| {
                assert_eq!(l.modified, fs::symlink_metadata(&l.path).unwrap().mtime());
                l.path.strip_prefix(&root).unwrap().display().to_string()
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn linux() {
        let t = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let h = t.path();
        for f in [
            ".cache/pip/a",
            ".cache/unknown/a",
            ".config/old/a",
            ".local/share/old/a",
            ".var/app/org.example.Gone/a",
            ".var/app/org.example.Here/a",
        ] {
            put(h, f, 0);
        }
        put(h, "Downloads/old.part", 8);
        put(h, "Downloads/new.crdownload", 1);
        put(h, "Downloads/keep.zip", 90);
        put(other.path(), "x", 0);
        symlink(other.path(), h.join(".cache/thumbnails")).unwrap();
        assert_eq!(
            found(h, Platform::Linux, &["org.example.Here"]),
            [
                ".cache/pip",
                ".var/app/org.example.Gone",
                "Downloads/old.part"
            ]
        );
        assert_eq!(
            found(h, Platform::Linux, &[]),
            [".cache/pip", "Downloads/old.part"]
        );
    }

    #[test]
    fn a_removed_apps_media_is_pointed_out() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        put(h, "Android/media/com.chat/Media/Images/a.jpg", 0);
        put(h, "Android/media/com.tool/cache.bin", 0);
        let env = LeftoverEnv {
            home: h.into(),
            installed: vec!["com.here".into()],
            platform: Platform::Android,
        };
        for l in find(&env, &AtomicBool::new(false)) {
            let said = l.reason.contains("you may want");
            assert_eq!(said, l.path.ends_with("com.chat"), "{l:?}");
        }
    }

    #[test]
    fn android() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        for f in [
            "DCIM/.thumbnails/a",
            "DCIM/p.jpg",
            "Android/media/com.gone/a",
            "Android/media/com.here/a",
            "Android/obb/com.gone/a",
            "Android/media/Photos/a",
        ] {
            put(h, f, 0);
        }
        put(h, "Download/x.crdownload", 10);
        assert_eq!(
            found(h, Platform::Android, &["com.here"]),
            [
                "Android/media/com.gone",
                "Android/obb/com.gone",
                "DCIM/.thumbnails",
                "Download/x.crdownload"
            ]
        );
        assert_eq!(
            found(h, Platform::Android, &[]),
            ["DCIM/.thumbnails", "Download/x.crdownload"]
        );
    }
}
