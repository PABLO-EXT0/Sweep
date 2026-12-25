//! Exact duplicates. [`find`] narrows by size, a partial hash, then a full hash;
//! [`identical`] is the byte for byte check made right before a copy is removed.

use crate::{Error, FileEntry, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const MIN_SIZE: u64 = 4096;
const CHUNK: usize = 64 * 1024;
const EDGE: u64 = 16 * 1024;

/// Files with the same content. The first one is the suggested keeper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DupeGroup {
    pub size: u64,
    pub files: Vec<FileEntry>,
}

/// Opens a regular file, never through a link and never waiting on a pipe.
pub(crate) fn open(path: &Path) -> io::Result<(File, Metadata)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok((file, meta))
}

/// The file's metadata, if it is still the regular file the scan saw.
pub(crate) fn unchanged(f: &FileEntry) -> Option<Metadata> {
    let m = fs::symlink_metadata(&f.path).ok()?;
    (m.is_file() && m.len() == f.size && m.mtime() == f.modified).then_some(m)
}

/// Fills `buf` unless the file ends first.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// True only if `a` and `b` are two separate regular files with the same bytes.
/// One file under two names is false: there is only one copy of it.
pub fn identical(a: &Path, b: &Path) -> Result<bool> {
    for p in [a, b] {
        if !fs::symlink_metadata(p)?.is_file() {
            return Ok(false);
        }
    }
    let ((mut fa, ma), (mut fb, mb)) = (open(a)?, open(b)?);
    if (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) || ma.len() != mb.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; CHUNK], vec![0; CHUNK]);
    let mut read = 0;
    loop {
        let (n, m) = (fill(&mut fa, &mut x)?, fill(&mut fb, &mut y)?);
        if x[..n] != y[..m] {
            return Ok(false);
        }
        if n == 0 {
            break;
        }
        read += n as u64;
    }
    // Neither may have been written to while it was being read.
    let same = |f: &File, m: &Metadata| -> io::Result<bool> {
        let now = f.metadata()?;
        Ok((now.len(), now.mtime(), now.mtime_nsec()) == (m.len(), m.mtime(), m.mtime_nsec()))
    };
    Ok(read == ma.len() && same(&fa, &ma)? && same(&fb, &mb)?)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Hash of the whole file, or of its two ends. `None` if it can't be read or changed.
fn hash(f: &FileEntry, whole: bool, cancel: &AtomicBool) -> Result<Option<blake3::Hash>> {
    let run = || -> Result<blake3::Hash> {
        let (mut file, _) = open(&f.path)?;
        let mut h = blake3::Hasher::new();
        let mut buf = vec![0; CHUNK];
        if whole {
            loop {
                check(cancel)?;
                let n = fill(&mut file, &mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
        } else {
            for at in [0, f.size.saturating_sub(EDGE)] {
                file.seek(SeekFrom::Start(at))?;
                let n = fill(&mut file, &mut buf[..EDGE as usize])?;
                h.update(&buf[..n]);
            }
        }
        Ok(h.finalize())
    };
    match run() {
        Ok(h) => Ok(unchanged(f).map(|_| h)),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(_) => Ok(None),
    }
}

/// True for a file that looks like an extra copy: downloaded, "copy" or "(1)".
fn looks_extra(path: &Path) -> bool {
    let downloaded = path.parent().is_some_and(|dir| {
        dir.iter()
            .any(|c| c.eq_ignore_ascii_case("download") || c.eq_ignore_ascii_case("downloads"))
    });
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let numbered = stem
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once('('))
        .is_some_and(|(_, n)| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    downloaded
        || numbered
        || stem
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "copy")
}

/// Groups of duplicates, most reclaimable bytes first. `progress` counts files.
pub fn find(
    files: &[FileEntry],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<DupeGroup>> {
    let mut sorted: Vec<&FileEntry> = files.iter().filter(|f| f.size >= MIN_SIZE).collect();
    // Keeper order, kept by every grouping below.
    sorted.sort_by_cached_key(|f| {
        (
            looks_extra(&f.path),
            f.modified,
            f.path.as_os_str().len(),
            f.path.clone(),
        )
    });
    let mut seen = HashSet::new();
    let mut sizes: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    for f in sorted {
        check(cancel)?;
        if unchanged(f).is_some_and(|m| seen.insert((m.dev(), m.ino()))) {
            sizes.entry(f.size).or_default().push(f);
        }
    }
    sizes.retain(|_, v| v.len() > 1);
    let total = sizes.values().map(|v| v.len() as u64).sum();
    let mut done = 0;
    let mut out = Vec::new();
    for (size, same_size) in sizes {
        let mut ends: HashMap<blake3::Hash, Vec<&FileEntry>> = HashMap::new();
        for f in same_size {
            check(cancel)?;
            match hash(f, false, cancel)? {
                Some(h) => ends.entry(h).or_default().push(f),
                None => done += 1,
            }
        }
        for same_ends in ends.into_values() {
            if same_ends.len() < 2 {
                done += 1;
                progress(done, total);
                continue;
            }
            let mut whole: HashMap<blake3::Hash, Vec<FileEntry>> = HashMap::new();
            for f in same_ends {
                if let Some(h) = hash(f, true, cancel)? {
                    whole.entry(h).or_default().push(f.clone());
                }
                done += 1;
                progress(done, total);
            }
            out.extend(
                whole
                    .into_values()
                    .filter(|v| v.len() > 1)
                    .map(|files| DupeGroup { size, files }),
            );
        }
    }
    progress(total, total);
    out.sort_by(|a, b| {
        let gain = |g: &DupeGroup| g.size * (g.files.len() as u64 - 1);
        gain(b)
            .cmp(&gain(a))
            .then_with(|| a.files[0].path.cmp(&b.files[0].path))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use std::os::unix::fs::symlink;

    fn entry(path: &Path) -> FileEntry {
        let m = fs::symlink_metadata(path).unwrap();
        FileEntry {
            path: path.into(),
            size: m.len(),
            modified: m.mtime(),
            kind: Kind::Other,
        }
    }

    fn write(path: &Path, data: &[u8]) -> FileEntry {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
        entry(path)
    }

    fn run(files: &[FileEntry]) -> Vec<DupeGroup> {
        find(files, &AtomicBool::new(false), &mut |_, _| {}).unwrap()
    }

    #[test]
    fn content_decides() {
        let t = tempfile::tempdir().unwrap();
        let base = vec![7u8; 200_000];
        let mut middle = base.clone();
        middle[100_000] = 8;
        let mut last = base.clone();
        last[199_999] = 8;
        let a = write(&t.path().join("a"), &base);
        let m = write(&t.path().join("m"), &middle);
        let l = write(&t.path().join("l"), &last);
        assert!(run(&[a.clone(), m.clone(), l.clone()]).is_empty());
        assert!(!identical(&a.path, &m.path).unwrap());
        assert!(!identical(&a.path, &l.path).unwrap());
        let b = write(&t.path().join("b"), &base);
        assert!(identical(&a.path, &b.path).unwrap());
        let groups = run(&[a, m, l, b]);
        assert_eq!(
            (groups.len(), groups[0].files.len(), groups[0].size),
            (1, 2, 200_000)
        );
    }

    #[test]
    fn links_repeats_and_small_files() {
        let t = tempfile::tempdir().unwrap();
        let a = write(&t.path().join("a"), &[1; 5000]);
        let hard = t.path().join("hard");
        fs::hard_link(&a.path, &hard).unwrap();
        let soft = t.path().join("soft");
        symlink(&a.path, &soft).unwrap();
        let dir = t.path().join("dir");
        symlink(t.path(), &dir).unwrap();
        let others = [a.clone(), entry(&hard), entry(&soft), entry(&dir.join("a"))];
        assert!(run(&others).is_empty());
        for o in [&a.path, &hard, &soft, &dir.join("a")] {
            assert!(!identical(&a.path, o).unwrap());
        }
        assert!(!identical(t.path(), &a.path).unwrap());
        assert!(identical(&a.path, &t.path().join("none")).is_err());
        let small = [
            write(&t.path().join("s1"), &[1; 100]),
            write(&t.path().join("s2"), &[1; 100]),
        ];
        assert!(run(&small).is_empty());
    }

    #[test]
    fn changed_after_scan_and_cancel() {
        let t = tempfile::tempdir().unwrap();
        let a = write(&t.path().join("a"), &[1; 5000]);
        let mut b = write(&t.path().join("b"), &[1; 5000]);
        b.modified -= 1;
        assert!(run(&[a.clone(), b]).is_empty());
        let b = write(&t.path().join("b"), &[1; 5000]);
        fs::write(&b.path, [1; 5001]).unwrap();
        assert!(run(&[a.clone(), b]).is_empty());
        let stop = find(&[a.clone(), a], &AtomicBool::new(true), &mut |_, _| {});
        assert!(matches!(stop, Err(Error::Cancelled)));
    }

    #[test]
    fn keeper_and_order() {
        let t = tempfile::tempdir().unwrap();
        let p = |n: &str| t.path().join(n);
        let mut files: Vec<FileEntry> = ["Downloads/x", "d/x (1).bin", "d/x copy.bin", "d/x.bin"]
            .iter()
            .map(|n| write(&p(n), &[2; 5000]))
            .collect();
        files.push(write(&p("big1"), &[3; 50_000]));
        files.push(write(&p("big2"), &[3; 50_000]));
        let mut ticks = Vec::new();
        let groups = find(&files, &AtomicBool::new(false), &mut |d, n| {
            ticks.push((d, n))
        })
        .unwrap();
        assert_eq!(groups[0].size, 50_000);
        assert_eq!(groups[1].files[0].path, p("d/x.bin"));
        assert_eq!(ticks.last(), Some(&(6, 6)));
        assert!(!looks_extra(Path::new("/a/Copyright (2019).pdf")));
    }
}
