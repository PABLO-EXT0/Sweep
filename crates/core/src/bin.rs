//! The 30-day bin, the only way anything leaves its place.
//!
//! Each store sits on the same drive as the files it takes, so binning and
//! restoring are renames: a file is always in exactly one of the two places,
//! never half copied. Layout: `<store>/<id>/item.json` and `<store>/<id>/data/<name>`.

use crate::{Error, FileEntry, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const KEEP_DAYS: i64 = 30;
const DAY: i64 = 86_400;
/// Spare space given back when the drive is too full to write a bin record.
const RESERVE: &str = "reserve";
const RESERVE_BYTES: usize = 256 * 1024;
/// Marks an entry that is being deleted for good.
const DOOMED: &str = ".deleting-";
/// Longest file name, in bytes.
const NAME_MAX: usize = 255;

/// Folder names directly under a root that are never taken as a whole.
const STANDARD: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Download",
    "Music",
    "Pictures",
    "Videos",
    "DCIM",
    "Movies",
    "Android",
    ".config",
    ".local",
    ".cache",
    ".var",
    ".ssh",
    ".gnupg",
];
/// Folders under a root in which nothing at all is taken.
const UNTOUCHABLE: &[&str] = &[".ssh", ".gnupg", ".local/share/keyrings"];

/// What the caller saw when the user picked the item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    pub path: PathBuf,
    /// For a folder, the total size is not checked, only that it is still a folder.
    pub size: u64,
    pub modified: i64,
}

impl From<&FileEntry> for Target {
    fn from(f: &FileEntry) -> Self {
        Target {
            path: f.path.clone(),
            size: f.size,
            modified: f.modified,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub original: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    /// Seconds since 1970.
    pub binned: i64,
    pub expires: i64,
}

/// A store takes files from under its `root` and keeps them in `dir`.
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
    pub dir: PathBuf,
}

pub struct Bin {
    stores: Vec<Store>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Bin {
    /// Creates the stores. Roots and store folders are resolved once, here.
    pub fn open(stores: Vec<Store>) -> Result<Bin> {
        let mut out = Vec::new();
        for s in stores {
            fs::create_dir_all(&s.dir)?;
            let dir = s.dir.canonicalize()?;
            // Keeps phone galleries from showing binned photos and videos.
            let _ = File::create(dir.join(".nomedia"));
            let reserve = dir.join(RESERVE);
            if !reserve.exists() && fs::write(&reserve, vec![1u8; RESERVE_BYTES]).is_err() {
                let _ = fs::remove_file(&reserve);
            }
            out.push(Store {
                root: s.root.canonicalize()?,
                dir,
            });
        }
        Ok(Bin { stores: out })
    }

    pub fn dirs(&self) -> Vec<PathBuf> {
        self.stores.iter().map(|s| s.dir.clone()).collect()
    }

    /// Checks that `path` may be taken and returns its resolved form and store.
    /// A link is taken as the link itself, never what it points at.
    fn check(&self, path: &Path) -> Result<(PathBuf, Metadata, &Store)> {
        if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
            return Err(Error::Protected);
        }
        let name = path.file_name().ok_or(Error::Protected)?;
        let parent = path.parent().ok_or(Error::Protected)?;
        let full = parent.canonicalize().map_err(gone)?.join(name);
        let meta = fs::symlink_metadata(&full).map_err(gone)?;
        if meta.file_type().is_symlink() {
            return Err(Error::Protected);
        }
        // Never the bin itself, anything inside it, or a folder that holds it.
        // Letter case is ignored, as phone storage does not tell names apart by it.
        let low = fold(&full);
        if self
            .stores
            .iter()
            .any(|s| low.starts_with(fold(&s.dir)) || fold(&s.dir).starts_with(&low))
        {
            return Err(Error::Protected);
        }
        let store = self
            .stores
            .iter()
            .filter(|s| full.starts_with(&s.root) && full != s.root)
            .max_by_key(|s| s.root.as_os_str().len())
            .ok_or(Error::Protected)?;
        for s in &self.stores {
            if s.root.starts_with(&full) {
                return Err(Error::Protected);
            }
            if let Ok(rel) = full.strip_prefix(&s.root) {
                let rel = fold(rel);
                if untouchable(&rel) {
                    return Err(Error::Protected);
                }
                // Nor a folder that holds an untouchable one.
                if meta.is_dir()
                    && (STANDARD.iter().any(|d| rel == fold(Path::new(d)))
                        || UNTOUCHABLE
                            .iter()
                            .any(|u| fold(Path::new(u)).starts_with(&rel)))
                {
                    return Err(Error::Protected);
                }
            }
        }
        if fs::metadata(&store.dir)?.dev() != meta.dev() {
            return Err(Error::OtherDrive);
        }
        // A drive mounted inside a folder would be wiped when the bin is emptied.
        if meta.is_dir() && holds_mount(&full) {
            return Err(Error::OtherDrive);
        }
        Ok((full, meta, store))
    }

    /// Moves one file or folder into the bin, if it is still what was picked.
    pub fn add(&self, target: &Target) -> Result<Item> {
        self.add_at(target, now())
    }

    fn add_at(&self, target: &Target, at: i64) -> Result<Item> {
        let (full, meta, store) = self.check(&target.path)?;
        if meta.is_file() {
            if meta.len() != target.size || meta.mtime() != target.modified {
                return Err(Error::Changed);
            }
        } else if !meta.is_dir() {
            return Err(Error::Protected);
        } else if meta.mtime() != target.modified {
            return Err(Error::Changed);
        }

        let (id, entry) = new_entry(&store.dir, at)?;
        let item = Item {
            id,
            original: full.clone(),
            size: if meta.is_dir() {
                tree_size(&full)
            } else {
                meta.len()
            },
            is_dir: meta.is_dir(),
            binned: at,
            expires: at + KEEP_DAYS * DAY,
        };
        // The record goes first: a crash leaves an empty entry, not a lost file.
        let moved = write_record(store, &entry, &item).and_then(|_| {
            let data = entry.join("data");
            fs::create_dir(&data)?;
            // `data` is new and empty, so there is nothing to write over.
            fs::rename(&full, data.join(full.file_name().ok_or(Error::Protected)?)).map_err(|e| {
                if e.raw_os_error() == Some(libc::EXDEV) {
                    Error::OtherDrive
                } else {
                    e.into()
                }
            })
        });
        if let Err(e) = moved {
            // Only ever removes what is empty or what this call wrote.
            let _ = fs::remove_dir(entry.join("data"));
            let _ = fs::remove_file(entry.join("item.json"));
            let _ = fs::remove_dir(&entry);
            return Err(e);
        }
        Ok(item)
    }

    /// Removes extra copies. `keep` must still exist and each removed file must
    /// still be byte for byte the same as it, checked right before the move.
    pub fn add_duplicates(
        &self,
        keep: &Target,
        remove: &[Target],
    ) -> Result<Vec<(PathBuf, Result<Item>)>> {
        let keep_meta = fs::symlink_metadata(&keep.path).map_err(|_| Error::NoKeeper)?;
        if !keep_meta.is_file()
            || keep_meta.len() != keep.size
            || keep_meta.mtime() != keep.modified
        {
            return Err(Error::NoKeeper);
        }
        // A copy that is already in the bin will be deleted, so it keeps nothing.
        let real = fold(&keep.path.canonicalize().map_err(|_| Error::NoKeeper)?);
        if self.stores.iter().any(|s| real.starts_with(fold(&s.dir))) {
            return Err(Error::NoKeeper);
        }
        Ok(remove
            .iter()
            .map(|t| {
                let result = match fs::symlink_metadata(&t.path) {
                    Err(e) => Err(gone(e)),
                    // The same file under another spelling or a second name.
                    Ok(m) if m.dev() == keep_meta.dev() && m.ino() == keep_meta.ino() => {
                        Err(Error::NoKeeper)
                    }
                    Ok(m) if !m.is_file() => Err(Error::Changed),
                    Ok(_) => match crate::dupes::identical(&keep.path, &t.path) {
                        Ok(true) => self.add(t),
                        Ok(false) => Err(Error::NoKeeper),
                        Err(e) => Err(e),
                    },
                };
                (t.path.clone(), result)
            })
            .collect())
    }

    /// Everything in the bin, newest first.
    pub fn list(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .stores
            .iter()
            .flat_map(read_store)
            .map(|(_, i)| i)
            .collect();
        items.sort_by(|a, b| b.binned.cmp(&a.binned).then(b.id.cmp(&a.id)));
        items
    }

    fn find(&self, id: &str) -> Result<(PathBuf, Item, &Store)> {
        for s in &self.stores {
            if let Some((entry, item)) = read_store(s).into_iter().find(|(_, i)| i.id == id) {
                return Ok((entry, item, s));
            }
        }
        Err(Error::Gone)
    }

    /// Puts an item back and returns where it went. Never writes over anything:
    /// if the old name is taken, the item gets "(restored)" added to it.
    pub fn restore(&self, id: &str) -> Result<PathBuf> {
        let (entry, item, store) = self.find(id)?;
        // A record that was tampered with, or a folder since swapped for a link,
        // must not place files elsewhere.
        let name = item.original.file_name().ok_or(Error::Protected)?;
        let parent = item.original.parent().ok_or(Error::Protected)?;
        if !parent.starts_with(&store.root)
            || item
                .original
                .components()
                .any(|c| c == Component::ParentDir)
        {
            return Err(Error::Protected);
        }
        // Checked before making folders, so none get made through a link.
        let seen = parent
            .ancestors()
            .find(|p| fs::symlink_metadata(p).is_ok())
            .ok_or(Error::Protected)?;
        let rest = parent.strip_prefix(seen).map_err(|_| Error::Protected)?;
        self.may_place(&seen.canonicalize()?.join(rest), store)?;
        fs::create_dir_all(parent)?;
        let parent = parent.canonicalize()?;
        self.may_place(&parent, store)?;
        let held = entry.join("data").join(name);
        for n in 0..1000 {
            let to = if n == 0 {
                parent.join(name)
            } else {
                parent.join(restored_name(&item, n))
            };
            match rename_new(&held, &to) {
                Ok(()) => {
                    remove_entry(&entry);
                    return Ok(to);
                }
                Err(Error::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists).into())
    }

    fn may_place(&self, dir: &Path, store: &Store) -> Result<()> {
        let low = fold(dir);
        let ok = match dir.strip_prefix(&store.root) {
            Ok(rel) => {
                !untouchable(&fold(rel))
                    && !self.stores.iter().any(|s| low.starts_with(fold(&s.dir)))
            }
            Err(_) => false,
        };
        if ok {
            Ok(())
        } else {
            Err(Error::Protected)
        }
    }

    /// Deletes these items for good. Returns the bytes freed.
    pub fn empty(&self, ids: &[String]) -> Result<u64> {
        let mut freed = 0;
        for (n, id) in ids.iter().enumerate() {
            if ids[..n].contains(id) {
                continue;
            }
            let (entry, item, store) = self.find(id)?;
            // Claimed by a rename first, so that a restore running at the same
            // time either gets the whole item or nothing.
            let doomed = store.dir.join(format!("{DOOMED}{id}"));
            fs::rename(&entry, &doomed).map_err(gone)?;
            // remove_dir_all does not follow links. The record goes last, so
            // that an item that could not be deleted stays listed.
            if let Err(e) = fs::remove_dir_all(doomed.join("data")) {
                let _ = fs::rename(&doomed, &entry);
                return Err(e.into());
            }
            fs::remove_dir_all(&doomed)?;
            freed += item.size;
        }
        Ok(freed)
    }

    /// Deletes items binned at least [`KEEP_DAYS`] ago. Returns the bytes freed.
    pub fn purge_expired(&self, at: i64) -> Result<u64> {
        // Finishes deletes that were cut off.
        for s in &self.stores {
            for e in fs::read_dir(&s.dir).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().starts_with(DOOMED)
                    && e.file_type().is_ok_and(|t| t.is_dir())
                {
                    let _ = fs::remove_dir_all(e.path());
                }
            }
        }
        // A damaged `expires` alone never cuts the 30 days short.
        let due: Vec<String> = self
            .list()
            .into_iter()
            .filter(|i| at >= i.expires && at.saturating_sub(i.binned) >= KEEP_DAYS * DAY)
            .map(|i| i.id)
            .collect();
        self.empty(&due)
    }
}

fn gone(e: io::Error) -> Error {
    if e.kind() == io::ErrorKind::NotFound {
        Error::Gone
    } else {
        e.into()
    }
}

fn new_entry(dir: &Path, at: i64) -> Result<(String, PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = format!(
            "{at}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let entry = dir.join(&id);
        match fs::create_dir(&entry) {
            Ok(()) => return Ok((id, entry)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e)
                if e.kind() == io::ErrorKind::StorageFull
                    && fs::remove_file(dir.join(RESERVE)).is_ok() =>
            {
                continue
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn write_record(store: &Store, entry: &Path, item: &Item) -> Result<()> {
    let bytes = serde_json::to_vec(item).map_err(io::Error::from)?;
    let write = || -> io::Result<()> {
        let tmp = entry.join("item.tmp");
        let done = File::create(&tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|_| f.sync_all()))
            .and_then(|_| fs::rename(&tmp, entry.join("item.json")));
        if done.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        done
    };
    match write() {
        Err(e)
            if e.kind() == io::ErrorKind::StorageFull
                && fs::remove_file(store.dir.join(RESERVE)).is_ok() =>
        {
            write().map_err(Error::from)
        }
        r => r.map_err(Error::from),
    }?;
    // The record must be on the drive before the file moves. Some phone storage
    // refuses to sync folders, which is no reason to stop.
    for d in [entry, &store.dir] {
        let _ = File::open(d).and_then(|f| f.sync_all());
    }
    Ok(())
}

/// Entries that have both a record and the thing it describes.
fn read_store(store: &Store) -> Vec<(PathBuf, Item)> {
    let Ok(dir) = fs::read_dir(&store.dir) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            // A link standing in for an entry or its data could lead anywhere.
            if !e.file_type().ok()?.is_dir() {
                return None;
            }
            let entry = e.path();
            if !fs::symlink_metadata(entry.join("data")).ok()?.is_dir() {
                return None;
            }
            let item: Item =
                serde_json::from_slice(&fs::read(entry.join("item.json")).ok()?).ok()?;
            if e.file_name() != OsString::from(&item.id) {
                return None;
            }
            fs::symlink_metadata(entry.join("data").join(item.original.file_name()?)).ok()?;
            Some((entry, item))
        })
        .collect()
}

/// Clears an entry whose content has left. `remove_dir` refuses a full folder.
fn remove_entry(entry: &Path) {
    let _ = fs::remove_dir(entry.join("data"));
    let _ = fs::remove_file(entry.join("item.json"));
    let _ = fs::remove_dir(entry);
}

fn restored_name(item: &Item, n: u32) -> OsString {
    let path = &item.original;
    let tag = if n == 1 {
        " (restored)".to_string()
    } else {
        format!(" (restored {n})")
    };
    let whole = path.file_name().unwrap_or_default().to_string_lossy();
    let (mut stem, mut ext) = (whole.to_string(), String::new());
    if let (false, Some(s), Some(e)) = (item.is_dir, path.file_stem(), path.extension()) {
        // An "extension" too long to keep is treated as part of the name.
        if e.len() < 32 {
            stem = s.to_string_lossy().into_owned();
            ext = format!(".{}", e.to_string_lossy());
        }
    }
    // Shortened so that a long name can still come back.
    while stem.len() + tag.len() + ext.len() > NAME_MAX {
        stem.pop();
    }
    format!("{stem}{tag}{ext}").into()
}

fn fold(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

fn untouchable(rel: &Path) -> bool {
    UNTOUCHABLE.iter().any(|u| rel.starts_with(u))
}

/// Whether anything is mounted at or under `dir`, bind mounts included.
fn holds_mount(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStringExt;
    let Ok(table) = fs::read("/proc/self/mountinfo") else {
        return false;
    };
    table
        .split(|&b| b == b'\n')
        .filter_map(|line| line.split(|&b| b == b' ').nth(4))
        .any(|field| {
            // Spaces and the like are written as \ooo.
            let mut path = Vec::new();
            let mut i = 0;
            while i < field.len() {
                let code = (field[i] == b'\\')
                    .then(|| field.get(i + 1..i + 4))
                    .flatten()
                    .and_then(|d| u8::from_str_radix(std::str::from_utf8(d).ok()?, 8).ok());
                path.push(code.unwrap_or(field[i]));
                i += if code.is_some() { 4 } else { 1 };
            }
            PathBuf::from(OsString::from_vec(path)).starts_with(dir)
        })
}

/// A rename that fails with `AlreadyExists` instead of replacing.
fn rename_new(from: &Path, to: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c =
        |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| Error::Protected);
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: both pointers are valid C strings for the length of the call.
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            1u32, /* RENAME_NOREPLACE */
        )
    };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // Android's shared storage does not know the flag.
        Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::EPERM) => {
            Ok(rename_claimed(from, to)?)
        }
        Some(libc::EXDEV) => Err(Error::OtherDrive),
        _ => Err(e.into()),
    }
}

/// The same without the flag: the name is taken first by making something
/// empty there, which fails if it is in use, and the rename goes over that.
fn rename_claimed(from: &Path, to: &Path) -> io::Result<()> {
    let is_dir = fs::symlink_metadata(from)?.is_dir();
    if is_dir {
        fs::create_dir(to)?;
    } else {
        File::create_new(to)?;
    }
    fs::rename(from, to).inspect_err(|_| {
        // Only what is still empty goes.
        if is_dir {
            let _ = fs::remove_dir(to);
        } else if fs::symlink_metadata(to).is_ok_and(|m| m.len() == 0) {
            let _ = fs::remove_file(to);
        }
    })
}

fn tree_size(path: &Path) -> u64 {
    let Ok(dir) = fs::read_dir(path) else {
        return 0;
    };
    dir.flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => tree_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
#[path = "bin_tests.rs"]
mod tests;
