//! Questions answered from a scan. Nothing here touches the user's files; the
//! only thing written is the history of folder sizes, to a path the caller gives.

use crate::scan::ScanResult;
use crate::{FileEntry, Kind, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DAY: i64 = 86_400;
const TOP_FILES: usize = 50;
/// How far below a root folder sizes are remembered.
const DEPTH: usize = 2;
const HISTORY_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindTotal {
    pub kind: Kind,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FolderSize {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub bytes: u64,
    pub files: u64,
    pub kinds: Vec<KindTotal>,
    pub folders: Vec<FolderSize>,
    pub biggest: Vec<FileEntry>,
}

fn by_size<'a>(files: impl Iterator<Item = &'a FileEntry>) -> Vec<FileEntry> {
    let mut out: Vec<FileEntry> = files.cloned().collect();
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    out
}

/// What is under `root`, biggest first. Sizes are file lengths.
pub fn overview(scan: &ScanResult, root: &Path) -> Overview {
    let under = || scan.files.iter().filter(|f| f.path.starts_with(root));
    let mut kinds: Vec<KindTotal> = Vec::new();
    for f in under() {
        match kinds.iter_mut().find(|k| k.kind == f.kind) {
            Some(k) => {
                k.bytes += f.size;
                k.files += 1;
            }
            None => kinds.push(KindTotal {
                kind: f.kind,
                bytes: f.size,
                files: 1,
            }),
        }
    }
    kinds.sort_by_key(|k| std::cmp::Reverse(k.bytes));
    let mut biggest = by_size(under());
    biggest.truncate(TOP_FILES);
    Overview {
        bytes: kinds.iter().map(|k| k.bytes).sum(),
        files: kinds.iter().map(|k| k.files).sum(),
        kinds,
        folders: folder(scan, root),
        biggest,
    }
}

/// The folders directly inside `dir`, each with everything below it, biggest
/// first. Files lying directly in `dir` belong to none of them.
pub fn folder(scan: &ScanResult, dir: &Path) -> Vec<FolderSize> {
    let mut sizes: HashMap<&std::ffi::OsStr, (u64, u64)> = HashMap::new();
    for f in &scan.files {
        let Ok(rest) = f.path.strip_prefix(dir) else {
            continue;
        };
        let mut parts = rest.iter();
        if let (Some(first), Some(_)) = (parts.next(), parts.next()) {
            let e = sizes.entry(first).or_default();
            e.0 += f.size;
            e.1 += 1;
        }
    }
    let mut out: Vec<FolderSize> = sizes
        .into_iter()
        .map(|(n, (bytes, files))| FolderSize {
            path: dir.join(n),
            bytes,
            files,
        })
        .collect();
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    out
}

pub fn big_videos(scan: &ScanResult, min_bytes: u64) -> Vec<FileEntry> {
    by_size(
        scan.files
            .iter()
            .filter(|f| f.kind == Kind::Video && f.size >= min_bytes),
    )
}

/// Files in the download folders not changed for `older_than_days`, biggest first.
pub fn old_downloads(
    scan: &ScanResult,
    download_dirs: &[PathBuf],
    older_than_days: u32,
    now: i64,
) -> Vec<FileEntry> {
    let limit = now - i64::from(older_than_days) * DAY;
    by_size(
        scan.files
            .iter()
            .filter(|f| f.modified < limit && download_dirs.iter().any(|d| f.path.starts_with(d))),
    )
}

/// A ROUGH GUESS of the size after re-encoding: half for videos, 60% for
/// JPEG and PNG, unchanged for everything else. The content is not looked at,
/// so the real result can be far off, or not smaller at all.
pub fn estimate_shrunk(file: &FileEntry) -> u64 {
    let ext = file
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match file.kind {
        Kind::Video => file.size / 2,
        Kind::Photo if matches!(ext.as_str(), "jpg" | "jpeg" | "png") => file.size / 5 * 3,
        _ => file.size,
    }
}

/// Folder sizes at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Seconds since 1970.
    pub taken: i64,
    pub roots: Vec<PathBuf>,
    pub folders: BTreeMap<PathBuf, u64>,
}

impl Snapshot {
    pub fn of(scan: &ScanResult, roots: &[PathBuf], now: i64) -> Snapshot {
        let mut roots: Vec<PathBuf> = roots
            .iter()
            .map(|r| r.canonicalize().unwrap_or_else(|_| r.clone()))
            .collect();
        roots.sort();
        roots.dedup();
        let mut folders = BTreeMap::new();
        for f in &scan.files {
            let Some(root) = roots
                .iter()
                .filter(|r| f.path.starts_with(r))
                .max_by_key(|r| r.as_os_str().len())
            else {
                continue;
            };
            for dir in f.path.ancestors().skip(1).take_while(|d| *d != root) {
                let depth = dir.strip_prefix(root).map_or(0, |d| d.components().count());
                // A name that is not UTF-8 cannot be written to JSON.
                if (1..=DEPTH).contains(&depth) && dir.to_str().is_some() {
                    *folders.entry(dir.to_path_buf()).or_insert(0) += f.size;
                }
            }
        }
        Snapshot {
            taken: now,
            roots,
            folders,
        }
    }
}

/// The saved snapshots, oldest first. No file yet means no history.
pub fn load(path: &Path) -> Result<Vec<Snapshot>> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).map_err(io::Error::from)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// Adds a snapshot to the history, keeping the latest of each day for 30 days.
/// A history that cannot be understood is started over.
pub fn save(path: &Path, snapshot: &Snapshot) -> Result<()> {
    let mut all = load(path).unwrap_or_default();
    let day = snapshot.taken.div_euclid(DAY);
    all.retain(|s| {
        let d = s.taken.div_euclid(DAY);
        d != day && d < day && day - d <= HISTORY_DAYS
    });
    all.push(snapshot.clone());
    all.sort_by_key(|s| s.taken);
    let bytes = serde_json::to_vec(&all).map_err(io::Error::from)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Growth {
    pub path: PathBuf,
    pub grew_bytes: u64,
    /// When the sizes it is compared with were taken.
    pub since: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WeekGrowth {
    /// No snapshot of the same roots from one to eight days ago.
    NotEnoughHistory,
    /// Biggest first; empty means nothing grew. A folder and the folders inside
    /// it are each listed, so the amounts must not be added up.
    Since { since: i64, folders: Vec<Growth> },
}

pub fn growth(history: &[Snapshot], current: &Snapshot) -> WeekGrowth {
    let base = history
        .iter()
        .filter(|s| {
            s.roots == current.roots && (DAY..=8 * DAY).contains(&(current.taken - s.taken))
        })
        .min_by_key(|s| s.taken);
    let Some(base) = base else {
        return WeekGrowth::NotEnoughHistory;
    };
    let since = base.taken;
    let mut folders: Vec<Growth> = current
        .folders
        .iter()
        .filter_map(|(path, &size)| {
            let grew_bytes = size.saturating_sub(base.folders.get(path).copied().unwrap_or(0));
            (grew_bytes > 0).then(|| Growth {
                path: path.clone(),
                grew_bytes,
                since,
            })
        })
        .collect();
    folders.sort_by(|a, b| {
        b.grew_bytes
            .cmp(&a.grew_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    WeekGrowth::Since { since, folders }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64, modified: i64) -> FileEntry {
        FileEntry {
            path: path.into(),
            size,
            modified,
            kind: Kind::of(Path::new(path)),
        }
    }

    fn sample() -> ScanResult {
        let files = vec![
            file("/r/a/x/1.mp4", 100, 0),
            file("/r/a/2.jpg", 10, 50 * DAY),
            file("/r/Downloads/old.zip", 30, 0),
            file("/r/loose.txt", 1, 0),
        ];
        ScanResult {
            files,
            total_bytes: 141,
            unreadable: 0,
        }
    }

    #[test]
    fn overview_and_lists() {
        let s = sample();
        let o = overview(&s, Path::new("/r"));
        assert_eq!((o.bytes, o.files, o.kinds[0].kind), (141, 4, Kind::Video));
        assert_eq!(
            o.folders[0],
            FolderSize {
                path: "/r/a".into(),
                bytes: 110,
                files: 2
            }
        );
        assert_eq!(folder(&s, Path::new("/r/a"))[0].path, Path::new("/r/a/x"));
        assert_eq!(big_videos(&s, 100).len(), 1);
        assert!(big_videos(&s, 101).is_empty());
        let old = old_downloads(&s, &["/r/Downloads".into()], 30, 60 * DAY);
        assert_eq!(old.len(), 1);
        assert_eq!(estimate_shrunk(&s.files[0]), 50);
    }

    #[test]
    fn history_and_growth() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("history.json");
        let roots = vec![PathBuf::from("/r")];
        let mut s = sample();
        let first = Snapshot::of(&s, &roots, 100 * DAY);
        assert_eq!(first.folders[Path::new("/r/a")], 110);
        assert_eq!(
            growth(&load(&path).unwrap(), &first),
            WeekGrowth::NotEnoughHistory
        );
        save(&path, &first).unwrap();
        save(
            &path,
            &Snapshot {
                taken: first.taken + 5,
                ..first.clone()
            },
        )
        .unwrap();
        assert_eq!(load(&path).unwrap().len(), 1);
        s.files.push(file("/r/a/x/new.bin", 7, 0));
        let now = Snapshot::of(&s, &roots, 103 * DAY);
        let WeekGrowth::Since { folders, .. } = growth(&load(&path).unwrap(), &now) else {
            panic!()
        };
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].grew_bytes, 7);
        let late = Snapshot {
            taken: 140 * DAY,
            ..now
        };
        assert_eq!(
            growth(&load(&path).unwrap(), &late),
            WeekGrowth::NotEnoughHistory
        );
        save(&path, &late).unwrap();
        assert_eq!(load(&path).unwrap().len(), 1);
    }
}
