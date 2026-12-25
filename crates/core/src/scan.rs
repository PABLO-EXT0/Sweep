//! Read-only walk of the chosen folders.

use crate::{Error, FileEntry, Kind, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanOptions {
    pub roots: Vec<PathBuf>,
    /// Folders left out entirely (the bin folders).
    pub skip: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanResult {
    pub files: Vec<FileEntry>,
    /// Space the files take on the drive (allocated blocks), so it can differ
    /// from the sum of the `size`s, which are lengths.
    pub total_bytes: u64,
    /// Folders and files that could not be read.
    pub unreadable: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Progress {
    pub files: u64,
    pub bytes: u64,
}

/// Lists the regular files under the roots. Links are never followed, each root
/// stays on its own drive and a file with several names is listed once.
pub fn scan(
    opts: &ScanOptions,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<ScanResult> {
    let skip: Vec<PathBuf> = opts
        .skip
        .iter()
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
        .collect();
    let mut walk = Walk {
        out: ScanResult::default(),
        seen: HashSet::new(),
    };
    for root in &opts.roots {
        // Resolved once, so that overlapping spellings meet.
        let Ok((root, meta)) = root
            .canonicalize()
            .and_then(|r| fs::symlink_metadata(&r).map(|m| (r, m)))
        else {
            walk.out.unreadable += 1;
            continue;
        };
        let dev = meta.dev();
        let mut todo = vec![(root, meta)];
        while let Some((path, meta)) = todo.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if meta.dev() != dev || skip.iter().any(|s| path.starts_with(s)) {
                continue;
            }
            if meta.is_file() {
                if walk.add(path, &meta) && walk.out.files.len().is_multiple_of(500) {
                    progress(walk.progress());
                }
                continue;
            }
            if !meta.is_dir() || !walk.seen.insert((meta.dev(), meta.ino())) {
                continue;
            }
            let entries = match fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(e) => {
                    walk.miss(&e);
                    continue;
                }
            };
            for entry in entries {
                // `DirEntry::metadata` does not follow links.
                match entry.and_then(|e| e.metadata().map(|m| (e.path(), m))) {
                    Ok(found) => todo.push(found),
                    Err(e) => walk.miss(&e),
                }
            }
        }
    }
    progress(walk.progress());
    Ok(walk.out)
}

struct Walk {
    out: ScanResult,
    /// Folders walked and files with several names already listed.
    seen: HashSet<(u64, u64)>,
}

impl Walk {
    fn add(&mut self, path: PathBuf, meta: &Metadata) -> bool {
        // With one name a file can only repeat if it is a root itself.
        if !self.seen.insert((meta.dev(), meta.ino())) {
            return false;
        }
        self.out.total_bytes += meta.blocks() * 512;
        let kind = Kind::of(&path);
        self.out.files.push(FileEntry {
            path,
            size: meta.len(),
            modified: meta.mtime(),
            kind,
        });
        true
    }

    fn miss(&mut self, e: &io::Error) {
        // Something that vanished during the walk is not "unreadable".
        if e.kind() != io::ErrorKind::NotFound {
            self.out.unreadable += 1;
        }
    }

    fn progress(&self) -> Progress {
        Progress {
            files: self.out.files.len() as u64,
            bytes: self.out.total_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn run(roots: Vec<PathBuf>, skip: Vec<PathBuf>) -> ScanResult {
        scan(
            &ScanOptions { roots, skip },
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap()
    }

    #[test]
    fn links_overlaps_skips_and_locked_folders() {
        let t = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let r = t.path().canonicalize().unwrap();
        fs::write(other.path().join("outside"), b"x").unwrap();
        for d in ["sub", "bin", "locked"] {
            fs::create_dir(r.join(d)).unwrap();
        }
        fs::write(r.join("sub/a.mp4"), b"12345").unwrap();
        fs::hard_link(r.join("sub/a.mp4"), r.join("again.mp4")).unwrap();
        fs::write(r.join("bin/gone"), b"x").unwrap();
        fs::write(r.join("locked/x"), b"x").unwrap();
        symlink(other.path(), r.join("link")).unwrap();
        symlink(other.path().join("outside"), r.join("filelink")).unwrap();
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o0)).unwrap();
        let readable_anyway = fs::read_dir(r.join("locked")).is_ok(); // running as root
        let out = run(
            vec![r.join("sub"), r.clone(), r.join("sub/a.mp4")],
            vec![r.join("bin")],
        );
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        let videos: Vec<_> = out.files.iter().filter(|f| f.kind == Kind::Video).collect();
        assert_eq!((videos.len(), videos[0].size), (1, 5));
        assert_eq!(out.files.len(), if readable_anyway { 2 } else { 1 });
        assert_eq!(out.unreadable, u64::from(!readable_anyway));
    }

    #[test]
    fn cancel_and_missing_root() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(run(vec![t.path().join("no")], vec![]).unreadable, 1);
        let opts = ScanOptions {
            roots: vec![t.path().into()],
            skip: vec![],
        };
        let r = scan(&opts, &AtomicBool::new(true), &mut |_| {});
        assert!(matches!(r, Err(Error::Cancelled)));
    }
}
