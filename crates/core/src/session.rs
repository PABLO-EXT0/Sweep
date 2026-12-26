//! What the app holds between a scan and the user's choices. Everything the
//! interface asks for goes through here.
//!
//! Actions take only finding ids and bin ids, never paths, so the interface can
//! only touch what a scan found or what is already in the bin.

use crate::bin::{self, Bin, Item, Store, Target};
use crate::leftovers::{self, Leftover, LeftoverEnv, Platform};
use crate::scan::{self, ScanOptions};
use crate::{analyze, dupes, photos, Error, FileEntry, Kind, Result};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const DAY: i64 = 86_400;
const HISTORY_DAYS: i64 = 14;
const THUMB_SIDE: u32 = 256;
/// The last complete scan, kept in `data_dir` so the next start shows it at once.
const SAVED: &str = "last-scan.json";
/// Raise when [`Snapshot`] changes shape. Another version is scanned afresh.
const SAVED_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Area {
    Videos,
    Photos,
    Downloads,
    Apps,
    Documents,
    Audio,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Big,
    Twin,
    Old,
    Left,
    Blur,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// What is scanned: the home folder, or the top of Android's shared storage.
    pub root: PathBuf,
    /// The bin. Must be on the same drive as `root`.
    pub bin_dir: PathBuf,
    /// Where the history of area sizes is kept.
    pub data_dir: PathBuf,
    pub platform: Platform,
    pub downloads: Vec<PathBuf>,
    /// The folders for the user's own files (the download folders count too).
    /// Copies and similar photos are only looked for in these.
    pub user_dirs: Vec<PathBuf>,
    pub big_bytes: u64,
    pub twin_bytes: u64,
    pub old_bytes: u64,
    pub old_days: u32,
}

impl Config {
    pub fn new(root: PathBuf, bin_dir: PathBuf, data_dir: PathBuf, platform: Platform) -> Config {
        Config {
            root,
            bin_dir,
            data_dir,
            platform,
            downloads: Vec::new(),
            user_dirs: Vec::new(),
            big_bytes: 100_000_000,
            twin_bytes: 100_000,
            old_bytes: 1_000_000,
            old_days: 90,
        }
    }
}

/// A file shown next to a finding, so that nothing is judged blind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    /// Whether [`Session::thumbnail`] can draw it.
    pub thumb: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub group: Group,
    pub name: String,
    pub area: Area,
    /// What binning it takes.
    pub bytes: u64,
    pub note: String,
    pub path: String,
    pub thumb: bool,
    /// Big videos only: a rough guess of the size after shrinking.
    pub estimate: Option<u64>,
    /// False when the user should look before agreeing.
    pub sure: bool,
    /// The copy or photos that stay.
    pub kept: Vec<Shown>,
    /// A set of similar photos, all of them.
    pub set: Vec<Shown>,
    /// Which of `set` stay.
    pub keep: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Disk {
    pub capacity: u64,
    pub used: u64,
    pub free: u64,
    pub low: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaSize {
    pub area: Area,
    pub bytes: u64,
}

/// What one installed app takes up: the app, its private data and its cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSize {
    pub name: String,
    pub package: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewItem {
    pub name: String,
    pub area: Area,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum Week {
    /// There is no scan from about a week ago yet.
    NotYet,
    Since {
        since: i64,
        areas: Vec<AreaSize>,
        largest_new: Option<NewItem>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub scanning: bool,
    /// When the last complete scan ended. `None`: the numbers below are partial.
    pub scanned_at: Option<i64>,
    pub disk: Disk,
    pub areas: Vec<AreaSize>,
    /// Installed apps, biggest first. Their sizes are part of the `Apps` area.
    pub apps: Vec<AppSize>,
    /// Android has not said how big the apps are, so they are in `unscanned`.
    pub apps_hidden: bool,
    /// Used space that is in no area and not in the bin: the system and the like.
    pub unscanned: u64,
    pub bin_bytes: u64,
    pub findings: Vec<Finding>,
    pub week: Week,
    pub unreadable: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub area: Area,
    pub bytes: u64,
    pub binned: i64,
    pub expires: i64,
    pub days_left: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    pub id: String,
    pub message: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Binned {
    pub added: Vec<BinEntry>,
    pub failed: Vec<Failure>,
    /// The old places of what was moved, for the platform (media rescan).
    #[serde(skip)]
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Default, Serialize)]
pub struct Restored {
    pub restored: Vec<String>,
    pub failed: Vec<Failure>,
    #[serde(skip)]
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Files,
    Leftovers,
    Copies,
    Photos,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// `files` and `bytes` count the walk; `done` and `total` the later stages.
    Progress {
        stage: Stage,
        files: u64,
        bytes: u64,
        done: u64,
        total: u64,
    },
    /// Everything found so far.
    Results(Box<View>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    finding: Finding,
    /// The files or the one folder. For a set, all of it.
    targets: Vec<Target>,
    /// Which of `targets` stay.
    keep: Vec<usize>,
    /// For a copy, the one that stays.
    keeper: Option<Target>,
}

impl Record {
    fn removable(&self) -> impl Iterator<Item = &Target> {
        self.targets
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.keep.contains(i))
            .map(|(_, t)| t)
    }

    /// Every file the finding leans on is still as the scan saw it.
    fn valid(&self) -> bool {
        self.targets.iter().chain(&self.keeper).all(unchanged)
    }

    fn touches(&self, gone: &Path) -> bool {
        self.targets
            .iter()
            .chain(&self.keeper)
            .any(|t| t.path.starts_with(gone))
    }
}

/// What left the list when something was binned, to bring back on undo.
struct Acted {
    records: Vec<Record>,
    waiting: HashSet<String>,
}

#[derive(Default)]
struct State {
    records: Vec<Record>,
    acted: Vec<Acted>,
    /// Photos the user chose to keep, so that a newer list does not forget.
    chosen: HashSet<PathBuf>,
    areas: BTreeMap<Area, u64>,
    scanned_at: Option<i64>,
    week: Option<Week>,
    unreadable: u64,
    /// The results were read from disk and no scan has checked them yet.
    saved: bool,
    /// `unscanned` as it was when the saved results were made, so that what
    /// changed since is not shown as the system's until the scan has sorted it.
    unscanned: Option<u64>,
    /// Set while a scan runs behind complete results, once it has listed the
    /// files.
    since: Option<Since>,
}

/// What the user did that a scan running behind the list may have missed.
#[derive(Default)]
struct Since {
    areas: Vec<(Area, i64)>,
    restored: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    root: PathBuf,
    scanned_at: i64,
    areas: BTreeMap<Area, u64>,
    unscanned: u64,
    unreadable: u64,
    week: Option<Week>,
    apps: Option<Vec<AppSize>>,
    records: Vec<Record>,
    chosen: HashSet<PathBuf>,
}

#[derive(Default)]
struct Found {
    left: Vec<Leftover>,
    twins: Vec<dupes::DupeGroup>,
    similar: Vec<photos::SimilarGroup>,
    blurry: Vec<FileEntry>,
    old: Vec<FileEntry>,
    big: Vec<FileEntry>,
}

pub struct Session {
    config: Config,
    bin: Bin,
    state: Mutex<State>,
    scanning: AtomicBool,
    cancel: AtomicBool,
    /// Kept apart from the scan, which cannot see apps' private files.
    apps: Mutex<Option<Vec<AppSize>>>,
}

impl Session {
    /// Opens the bin and deletes what has been in it for 30 days.
    pub fn open(mut config: Config) -> Result<Session> {
        let real = |p: &PathBuf| p.canonicalize().unwrap_or_else(|_| p.clone());
        config.root = config.root.canonicalize()?;
        config.downloads = config
            .downloads
            .iter()
            .map(real)
            .filter(|d| *d != config.root)
            .collect();
        config.user_dirs = config
            .user_dirs
            .iter()
            .map(real)
            .filter(|d| *d != config.root)
            .collect();
        let bin = Bin::open(vec![Store {
            root: config.root.clone(),
            dir: config.bin_dir.clone(),
        }])?;
        // Something that cannot be deleted now stays listed and is tried again.
        let _ = bin.purge_expired(bin::now());
        let session = Session {
            config,
            bin,
            state: Mutex::default(),
            scanning: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            apps: Mutex::default(),
        };
        session.load();
        Ok(session)
    }

    /// Brings back the last complete scan. Files that are gone or changed
    /// since are left off the list.
    fn load(&self) {
        let Some(saved) = fs::read(self.config.data_dir.join(SAVED))
            .ok()
            .and_then(|b| serde_json::from_slice::<Snapshot>(&b).ok())
            .filter(|s| s.version == SAVED_VERSION && s.root == self.config.root)
        else {
            return;
        };
        self.set_apps(saved.apps);
        let mut state = self.lock();
        *state = State {
            records: saved.records.into_iter().filter(Record::valid).collect(),
            chosen: saved.chosen,
            areas: saved.areas,
            scanned_at: Some(saved.scanned_at),
            week: saved.week,
            unreadable: saved.unreadable,
            unscanned: Some(saved.unscanned),
            saved: true,
            ..State::default()
        };
    }

    /// Writes complete results to disk. A failure only means the next start
    /// scans before it shows anything.
    fn save(&self, state: &State) {
        let Some(scanned_at) = state.scanned_at else {
            return;
        };
        let snapshot = Snapshot {
            version: SAVED_VERSION,
            root: self.config.root.clone(),
            scanned_at,
            areas: state.areas.clone(),
            unscanned: self.view_of(state).unscanned,
            unreadable: state.unreadable,
            week: state.week.clone(),
            apps: self.apps(),
            records: state.records.clone(),
            chosen: state.chosen.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&snapshot) {
            let _ = write_new(&self.config.data_dir.join(SAVED), &bytes);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The installed apps' sizes, or `None` if the system does not tell.
    pub fn set_apps(&self, mut apps: Option<Vec<AppSize>>) {
        if let Some(apps) = &mut apps {
            apps.retain(|a| a.bytes > 0);
            apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        }
        // Apps newly shown or hidden move in or out of the unsorted space.
        let mut state = self.lock();
        let mut held = self.apps.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() != apps.is_some() && !state.saved {
            state.unscanned = None;
        }
        *held = apps;
    }

    fn apps(&self) -> Option<Vec<AppSize>> {
        self.apps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn view(&self) -> View {
        let state = self.lock();
        self.view_of(&state)
    }

    fn view_of(&self, state: &State) -> View {
        let disk = disk(&self.config.root);
        let bin_bytes = self.bin.list().iter().map(|i| i.size).sum();
        let apps = self.apps();
        let apps_hidden = apps.is_none() && self.config.platform == Platform::Android;
        let apps = apps.unwrap_or_default();
        let mut sizes = state.areas.clone();
        let installed: u64 = apps.iter().map(|a| a.bytes).sum();
        if installed > 0 {
            *sizes.entry(Area::Apps).or_insert(0) += installed;
        }
        let areas: Vec<AreaSize> = sizes
            .into_iter()
            .map(|(area, bytes)| AreaSize { area, bytes })
            .collect();
        let listed: u64 = areas.iter().map(|a| a.bytes).sum();
        View {
            scanning: self.scanning.load(Ordering::Relaxed),
            scanned_at: state.scanned_at,
            disk,
            unscanned: match (state.scanned_at, state.unscanned) {
                (None, _) => 0,
                (Some(_), Some(saved)) => saved,
                (Some(_), None) => disk.used.saturating_sub(listed + bin_bytes),
            },
            areas,
            apps,
            apps_hidden,
            bin_bytes,
            findings: state.records.iter().map(|r| r.finding.clone()).collect(),
            week: state.week.clone().unwrap_or(Week::NotYet),
            unreadable: state.unreadable,
        }
    }

    /// Scans and finds. Blocks, so give it a thread. `installed` is the list of
    /// installed apps; empty means nothing is called a removed app's leftover.
    /// Returns `false` at once if a scan is already running.
    pub fn scan(&self, installed: Vec<String>, emit: &mut dyn FnMut(Event)) -> Result<bool> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return Ok(false);
        }
        // Cleared however the scan ends, a panic included.
        struct Running<'a>(&'a AtomicBool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _running = Running(&self.scanning);
        self.cancel.store(false, Ordering::Relaxed);
        self.run(installed, emit).map(|()| true)
    }

    fn run(&self, installed: Vec<String>, emit: &mut dyn FnMut(Event)) -> Result<()> {
        let cfg = &self.config;
        let cancel = &self.cancel;
        // Behind complete results the scan is quiet: the list and the numbers
        // stay as they are until it has finished, then change in one go.
        let quiet = self.lock().scanned_at.is_some();
        // Cleared however the scan ends.
        struct Quiet<'a>(&'a Session);
        impl Drop for Quiet<'_> {
            fn drop(&mut self) {
                self.0.lock().since = None;
            }
        }
        let _quiet = Quiet(self);
        // Partial numbers are not shown as current.
        if !quiet {
            let mut state = self.lock();
            let acted = std::mem::take(&mut state.acted);
            let chosen = std::mem::take(&mut state.chosen);
            *state = State {
                acted,
                chosen,
                ..State::default()
            };
        }
        let mut last = Instant::now();
        let mut tick = move |emit: &mut dyn FnMut(Event), e: Event| {
            let end =
                matches!(e, Event::Progress { done, total, .. } if total > 0 && done == total);
            if end || last.elapsed() >= Duration::from_millis(150) {
                last = Instant::now();
                emit(e);
            }
        };

        let mut skip = self.bin.dirs();
        // Android keeps these closed, and the apps' sizes already cover them.
        if cfg.platform == Platform::Android && self.apps().is_some() {
            skip.extend(["Android/data", "Android/obb"].map(|d| cfg.root.join(d)));
        }
        let opts = ScanOptions {
            roots: vec![cfg.root.clone()],
            skip,
        };
        let scan = scan::scan(&opts, cancel, &mut |p| {
            let e = Event::Progress {
                stage: Stage::Files,
                files: p.files,
                bytes: p.bytes,
                done: 0,
                total: 0,
            };
            tick(emit, e);
        })?;
        let now = bin::now();

        let repos: HashSet<&Path> = scan
            .files
            .iter()
            .filter_map(|f| {
                f.path
                    .ancestors()
                    .find(|a| a.file_name().is_some_and(|n| n == ".git"))?
                    .parent()
            })
            // A home folder kept in git would otherwise hide everything.
            .filter(|r| *r != cfg.root)
            .collect();
        let plain = |p: &Path| self.plain(p) && !p.ancestors().any(|a| repos.contains(a));
        let own = |p: &Path| {
            cfg.user_dirs
                .iter()
                .chain(&cfg.downloads)
                .any(|d| p.starts_with(d))
                && plain(p)
        };
        let own_files: Vec<FileEntry> = scan
            .files
            .iter()
            .filter(|f| own(&f.path))
            .cloned()
            .collect();

        let mut areas = BTreeMap::new();
        for f in &scan.files {
            *areas.entry(self.area(&f.path)).or_insert(0) += f.size;
        }
        let largest_new = scan
            .files
            .iter()
            .filter(|f| f.modified > now - 7 * DAY && plain(&f.path))
            .max_by_key(|f| f.size)
            .map(|f| NewItem {
                name: name(&f.path),
                area: self.area(&f.path),
                bytes: f.size,
            });

        let mut found = Found {
            big: analyze::big_videos(&scan, cfg.big_bytes)
                .into_iter()
                .filter(|f| plain(&f.path))
                .collect(),
            old: analyze::old_downloads(&scan, &cfg.downloads, cfg.old_days, now)
                .into_iter()
                .filter(|f| f.size >= cfg.old_bytes && plain(&f.path))
                .collect(),
            ..Found::default()
        };
        {
            let mut state = self.lock();
            if quiet {
                state.since = Some(Since::default());
            } else {
                state.areas = areas.clone();
                state.unreadable = scan.unreadable;
            }
        }
        let publish = |found: &Found, emit: &mut dyn FnMut(Event)| {
            if !quiet {
                self.publish(found, now, emit);
            }
        };
        publish(&found, emit);

        emit(Event::Progress {
            stage: Stage::Leftovers,
            files: 0,
            bytes: 0,
            done: 0,
            total: 0,
        });
        let env = LeftoverEnv {
            home: cfg.root.clone(),
            installed,
            platform: cfg.platform,
        };
        found.left = leftovers::find(&env, cancel);
        check(cancel)?;
        publish(&found, emit);

        let copies: Vec<FileEntry> = own_files
            .iter()
            .filter(|f| f.size >= cfg.twin_bytes)
            .cloned()
            .collect();
        found.twins = dupes::find(&copies, cancel, &mut |done, total| {
            tick(
                emit,
                Event::Progress {
                    stage: Stage::Copies,
                    files: 0,
                    bytes: 0,
                    done,
                    total,
                },
            );
        })?;
        publish(&found, emit);

        // Two passes over the photos, counted as one.
        found.similar = photos::similar(&own_files, cancel, &mut |done, total| {
            tick(
                emit,
                Event::Progress {
                    stage: Stage::Photos,
                    files: 0,
                    bytes: 0,
                    done,
                    total: total * 2,
                },
            );
        })?;
        publish(&found, emit);
        found.blurry = photos::blurry(&own_files, cancel, &mut |done, total| {
            tick(
                emit,
                Event::Progress {
                    stage: Stage::Photos,
                    files: 0,
                    bytes: 0,
                    done: total + done,
                    total: total * 2,
                },
            );
        })?;
        publish(&found, emit);

        if quiet {
            // Made before taking the lock, as it looks at the files.
            let records = self.assemble(&found, now);
            let mut state = self.lock();
            let since = state.since.take().unwrap_or_default();
            // What was binned or put back after the files were listed.
            for (area, change) in since.areas {
                let bytes = areas.entry(area).or_insert(0);
                *bytes = bytes.saturating_add_signed(change);
            }
            self.adopt(&mut state, records);
            for record in since.restored {
                if record.valid()
                    && !state
                        .records
                        .iter()
                        .any(|r| r.finding.id == record.finding.id)
                {
                    state.records.push(record);
                }
            }
            state
                .records
                .sort_by_key(|r| std::cmp::Reverse(r.finding.bytes));
            state.areas = areas;
            state.unreadable = scan.unreadable;
        }

        // What was binned while the scan ran is already out of `areas`.
        let week = self.remember(&self.lock().areas.clone(), largest_new, now);
        let mut state = self.lock();
        state.week = Some(week);
        state.scanned_at = Some(bin::now());
        state.saved = false;
        state.unscanned = None;
        self.save(&state);
        Ok(())
    }

    /// No hidden or tool folders, and not another app's private files.
    fn plain(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.config.root) else {
            return false;
        };
        let hidden = rel
            .iter()
            .any(|c| c.as_bytes().starts_with(b".") || c == "node_modules");
        !hidden && !(rel.starts_with("Android/data") || rel.starts_with("Android/obb"))
    }

    fn area(&self, path: &Path) -> Area {
        if self.config.downloads.iter().any(|d| path.starts_with(d)) {
            return Area::Downloads;
        }
        let rel = path.strip_prefix(&self.config.root).unwrap_or(path);
        if rel.iter().any(|c| c.as_bytes().starts_with(b"."))
            || rel.starts_with("Android/data")
            || rel.starts_with("Android/obb")
        {
            return Area::Apps;
        }
        match Kind::of(path) {
            Kind::Video => Area::Videos,
            Kind::Photo => Area::Photos,
            Kind::Audio => Area::Audio,
            Kind::Document => Area::Documents,
            Kind::Installer => Area::Apps,
            Kind::Archive | Kind::Other => Area::Other,
        }
    }

    fn publish(&self, found: &Found, now: i64, emit: &mut dyn FnMut(Event)) {
        let records = self.assemble(found, now);
        let view = {
            let mut state = self.lock();
            self.adopt(&mut state, records);
            self.view_of(&state)
        };
        emit(Event::Results(Box::new(view)));
    }

    /// Takes a new list, keeping the photos the user chose. Checked under the
    /// lock, so nothing binned meanwhile comes back.
    fn adopt(&self, state: &mut State, records: Vec<Record>) {
        state.records = records.into_iter().filter(Record::valid).collect();
        let State {
            records, chosen, ..
        } = state;
        for r in records.iter_mut().filter(|r| !r.finding.set.is_empty()) {
            let keep: Vec<usize> = (0..r.targets.len())
                .filter(|&i| chosen.contains(&r.targets[i].path))
                .collect();
            if !keep.is_empty() {
                r.keep = keep;
                refresh(r);
            }
        }
    }

    /// Turns what was found into one list in which a file is up for removal
    /// only once.
    fn assemble(&self, found: &Found, now: i64) -> Vec<Record> {
        let mut out: Vec<Record> = Vec::new();
        let mut claimed: HashSet<PathBuf> = HashSet::new();
        let mut folders: Vec<&Path> = Vec::new();
        for l in &found.left {
            let target = Target {
                path: l.path.clone(),
                size: l.size,
                modified: l.modified,
            };
            if l.path.is_dir() {
                folders.push(&l.path);
            } else {
                claimed.insert(l.path.clone());
            }
            let mut r = self.record(Group::Left, target, l.reason.clone());
            r.finding.area = Area::Apps;
            r.finding.sure = l.sure;
            out.push(r);
        }
        let free = |claimed: &HashSet<PathBuf>, p: &Path| {
            !claimed.contains(p) && !folders.iter().any(|d| p.starts_with(d))
        };
        // Copies and photos that stay.
        let mut staying: HashSet<PathBuf> = HashSet::new();
        for g in &found.twins {
            let Some((keep, extra)) = g.files.split_first() else {
                continue;
            };
            staying.insert(keep.path.clone());
            for f in extra {
                if !free(&claimed, &f.path) || !claimed.insert(f.path.clone()) {
                    continue;
                }
                let place = keep.path.parent().map(name).unwrap_or_default();
                let mut r = self.record(Group::Twin, f.into(), format!("Also in {place}"));
                r.finding.kept = vec![shown(keep)];
                r.keeper = Some(keep.into());
                out.push(r);
            }
        }
        for g in &found.similar {
            let files: Vec<&FileEntry> =
                g.files.iter().filter(|f| free(&claimed, &f.path)).collect();
            if files.len() < 2 {
                continue;
            }
            claimed.extend(files.iter().map(|f| f.path.clone()));
            staying.insert(files[0].path.clone());
            let note = format!("{} almost the same, 1 stays", files.len());
            let mut r = self.record(Group::Blur, files[0].into(), note);
            r.targets = files.iter().map(|&f| f.into()).collect();
            r.keep = vec![0];
            r.finding.set = files.iter().map(|f| shown(f)).collect();
            r.finding.sure = false;
            refresh(&mut r);
            out.push(r);
        }
        for f in &found.blurry {
            if free(&claimed, &f.path)
                && !staying.contains(&f.path)
                && claimed.insert(f.path.clone())
            {
                let mut r = self.record(Group::Blur, f.into(), "Out of focus".into());
                r.finding.sure = false;
                out.push(r);
            }
        }
        for f in &found.old {
            if free(&claimed, &f.path)
                && !staying.contains(&f.path)
                && claimed.insert(f.path.clone())
            {
                out.push(self.record(Group::Old, f.into(), age(now - f.modified)));
            }
        }
        for f in &found.big {
            // A kept copy still shows here: it may well be worth shrinking.
            if free(&claimed, &f.path) && claimed.insert(f.path.clone()) {
                let mut r = self.record(Group::Big, f.into(), age(now - f.modified));
                r.finding.estimate = Some(analyze::estimate_shrunk(f));
                out.push(r);
            }
        }
        out.sort_by(|a, b| {
            b.finding
                .bytes
                .cmp(&a.finding.bytes)
                .then_with(|| a.finding.path.cmp(&b.finding.path))
        });
        out
    }

    fn record(&self, group: Group, target: Target, note: String) -> Record {
        let mut h = blake3::Hasher::new();
        h.update(&[group as u8]);
        h.update(target.path.as_os_str().as_bytes());
        let finding = Finding {
            id: h.finalize().to_hex()[..16].to_string(),
            group,
            name: name(&target.path),
            area: self.area(&target.path),
            bytes: target.size,
            note,
            path: target.path.to_string_lossy().into_owned(),
            thumb: pictured(&target.path),
            estimate: None,
            sure: true,
            kept: Vec::new(),
            set: Vec::new(),
            keep: Vec::new(),
        };
        Record {
            finding,
            targets: vec![target],
            keep: Vec::new(),
            keeper: None,
        }
    }

    /// Changes which photos of a set stay. At least one always does.
    pub fn choose_keepers(&self, id: &str, keep: &[usize]) -> std::result::Result<Finding, String> {
        let mut state = self.lock();
        let r = state
            .records
            .iter_mut()
            .find(|r| r.finding.id == id)
            .ok_or("That is no longer on the list.")?;
        let mut keep = keep.to_vec();
        keep.sort_unstable();
        keep.dedup();
        if r.finding.set.is_empty() || keep.is_empty() || keep.iter().any(|&i| i >= r.targets.len())
        {
            return Err("Keep at least one photo of the set.".into());
        }
        r.keep = keep;
        refresh(r);
        let (finding, targets) = (r.finding.clone(), r.targets.clone());
        for (i, t) in targets.into_iter().enumerate() {
            if finding.keep.contains(&i) {
                state.chosen.insert(t.path);
            } else {
                state.chosen.remove(&t.path);
            }
        }
        self.save(&state);
        Ok(finding)
    }

    /// Moves the findings' files to the bin.
    pub fn bin(&self, ids: &[String]) -> Binned {
        let mut out = Binned::default();
        let mut state = self.lock();
        // What the chosen copies and sets lean on is not removed in the same go.
        let staying: Vec<PathBuf> = state
            .records
            .iter()
            .filter(|r| ids.contains(&r.finding.id))
            .flat_map(|r| r.keep.iter().map(|&i| &r.targets[i]).chain(&r.keeper))
            .map(|t| t.path.clone())
            .collect();
        for (n, id) in ids.iter().enumerate() {
            if ids[..n].contains(id) {
                continue;
            }
            let fail = |message: String| Failure {
                id: id.clone(),
                message,
            };
            let Some(at) = state.records.iter().position(|r| &r.finding.id == id) else {
                out.failed
                    .push(fail("That is no longer on the list.".into()));
                continue;
            };
            let record = state.records[at].clone();
            // A folder's own date does not show what changed deeper inside, and
            // an app removed last time may be back.
            if state.saved && record.finding.group == Group::Left {
                out.failed.push(fail(
                    "Sweep has to check this again first. Wait for the check to finish.".into(),
                ));
                continue;
            }
            if record
                .removable()
                .any(|t| staying.iter().any(|s| s.starts_with(&t.path)))
            {
                out.failed.push(fail(
                    "This is the copy that stays, so it was left alone.".into(),
                ));
                continue;
            }
            let results: Vec<Result<Item>> = match &record.keeper {
                Some(keep) => {
                    let remove: Vec<Target> = record.removable().cloned().collect();
                    match self.bin.add_duplicates(keep, &remove) {
                        Ok(done) => done.into_iter().map(|(_, r)| r).collect(),
                        Err(e) => vec![Err(e)],
                    }
                }
                None if !record.keep.is_empty()
                    && !record.keep.iter().any(|&i| unchanged(&record.targets[i])) =>
                {
                    vec![Err(Error::NoKeeper)]
                }
                None => record.removable().map(|t| self.bin.add(t)).collect(),
            };
            let mut moved = Vec::new();
            let mut error = None;
            for r in results {
                match r {
                    Ok(item) => moved.push(item),
                    Err(e) => error = Some(e.to_string()),
                }
            }
            if let Some(message) = error {
                out.failed.push(fail(message));
            }
            if moved.is_empty() {
                continue;
            }
            let mut records = vec![state.records.remove(at)];
            let mut waiting = HashSet::new();
            for item in moved {
                let (gone, kept): (Vec<Record>, Vec<Record>) = std::mem::take(&mut state.records)
                    .into_iter()
                    .partition(|r| r.touches(&item.original));
                state.records = kept;
                records.extend(gone);
                let area = self.item_area(&item);
                if let Some(bytes) = state.areas.get_mut(&area) {
                    *bytes = bytes.saturating_sub(item.size);
                }
                if let Some(since) = &mut state.since {
                    since.areas.push((area, -(item.size as i64)));
                }
                waiting.insert(item.id.clone());
                out.paths.push(item.original.clone());
                out.added.push(self.entry(&item, bin::now()));
            }
            state.acted.push(Acted { records, waiting });
        }
        if !out.added.is_empty() {
            self.save(&state);
        }
        out
    }

    fn item_area(&self, item: &Item) -> Area {
        if item.is_dir {
            Area::Apps
        } else {
            self.area(&item.original)
        }
    }

    fn entry(&self, item: &Item, now: i64) -> BinEntry {
        BinEntry {
            id: item.id.clone(),
            name: name(&item.original),
            path: item.original.to_string_lossy().into_owned(),
            area: self.item_area(item),
            bytes: item.size,
            binned: item.binned,
            expires: item.expires,
            days_left: ((item.expires - now + DAY - 1) / DAY).max(0),
        }
    }

    /// Newest first.
    pub fn bin_list(&self) -> Vec<BinEntry> {
        let now = bin::now();
        self.bin.list().iter().map(|i| self.entry(i, now)).collect()
    }

    pub fn restore(&self, ids: &[String]) -> Restored {
        let mut out = Restored::default();
        let mut state = self.lock();
        let items = self.bin.list();
        for id in ids {
            let item = items.iter().find(|i| &i.id == id);
            match self.bin.restore(id) {
                Err(e) => out.failed.push(Failure {
                    id: id.clone(),
                    message: e.to_string(),
                }),
                Ok(path) => {
                    out.restored.push(id.clone());
                    if let Some(item) = item {
                        let area = self.item_area(item);
                        *state.areas.entry(area).or_insert(0) += item.size;
                        if let Some(since) = &mut state.since {
                            since.areas.push((area, item.size as i64));
                        }
                    }
                    let at = state.acted.iter().position(|a| a.waiting.contains(id));
                    if let Some(at) = at {
                        if item.is_some_and(|i| i.original == path) {
                            state.acted[at].waiting.remove(id);
                        } else {
                            // It came back under another name, so the old entry is no use.
                            state.acted.remove(at);
                        }
                    }
                    out.paths.push(path);
                }
            }
        }
        let (back, waiting): (Vec<Acted>, Vec<Acted>) = std::mem::take(&mut state.acted)
            .into_iter()
            .partition(|a| a.waiting.is_empty());
        state.acted = waiting;
        for record in back.into_iter().flat_map(|a| a.records) {
            if record.valid()
                && !state
                    .records
                    .iter()
                    .any(|r| r.finding.id == record.finding.id)
            {
                if let Some(since) = &mut state.since {
                    since.restored.push(record.clone());
                }
                state.records.push(record);
            }
        }
        state
            .records
            .sort_by_key(|r| std::cmp::Reverse(r.finding.bytes));
        if !out.restored.is_empty() {
            self.save(&state);
        }
        out
    }

    /// Deletes these bin entries for good. Returns the bytes freed.
    pub fn empty(&self, ids: &[String]) -> Result<u64> {
        let mut state = self.lock();
        let freed = self.bin.empty(ids);
        let left: HashSet<String> = self.bin.list().into_iter().map(|i| i.id).collect();
        state
            .acted
            .retain(|a| a.waiting.iter().all(|id| left.contains(id)));
        freed
    }

    /// The videos behind these findings, to hand to VidSize.
    pub fn videos(&self, ids: &[String]) -> Vec<PathBuf> {
        self.lock()
            .records
            .iter()
            .filter(|r| ids.contains(&r.finding.id) && r.valid())
            .flat_map(|r| r.removable())
            .filter(|t| Kind::of(&t.path) == Kind::Video)
            .map(|t| t.path.clone())
            .collect()
    }

    /// A small JPEG of a finding's file, or of `index` in its `kept` or `set`.
    /// Photos only; see [`Session::video`].
    pub fn thumbnail(&self, id: &str, list: Option<&str>, index: usize) -> Option<Vec<u8>> {
        thumbnail(&self.pictured(id, list, index)?)
    }

    /// The same file, if it is a video, for the app to take a frame from.
    pub fn video(&self, id: &str, list: Option<&str>, index: usize) -> Option<PathBuf> {
        let path = self.pictured(id, list, index)?;
        let file = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        (file && Kind::of(&path) == Kind::Video).then_some(path)
    }

    fn pictured(&self, id: &str, list: Option<&str>, index: usize) -> Option<PathBuf> {
        Some({
            let state = self.lock();
            let r = state.records.iter().find(|r| r.finding.id == id)?;
            match list {
                None => r.targets.first()?.path.clone(),
                Some("kept") => r
                    .keeper
                    .iter()
                    .chain(r.keep.iter().map(|&i| &r.targets[i]))
                    .nth(index)?
                    .path
                    .clone(),
                Some("set") if !r.finding.set.is_empty() => r.targets.get(index)?.path.clone(),
                Some(_) => return None,
            }
        })
    }

    /// Saves today's sizes and compares them with about a week ago.
    fn remember(
        &self,
        areas: &BTreeMap<Area, u64>,
        largest_new: Option<NewItem>,
        now: i64,
    ) -> Week {
        #[derive(Serialize, Deserialize)]
        struct Day {
            taken: i64,
            areas: BTreeMap<Area, u64>,
        }
        let path = self.config.data_dir.join("history.json");
        let mut days: Vec<Day> = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        days.retain(|d| {
            d.taken <= now && now - d.taken <= HISTORY_DAYS * DAY && d.taken / DAY != now / DAY
        });
        let week = match days
            .iter()
            .filter(|d| now - d.taken >= 6 * DAY)
            .max_by_key(|d| d.taken)
        {
            None => Week::NotYet,
            Some(base) => {
                let mut grew: Vec<AreaSize> = areas
                    .iter()
                    .map(|(&area, &b)| AreaSize {
                        area,
                        bytes: b.saturating_sub(base.areas.get(&area).copied().unwrap_or(0)),
                    })
                    .filter(|a| a.bytes > 0)
                    .collect();
                grew.sort_by_key(|a| std::cmp::Reverse(a.bytes));
                Week::Since {
                    since: base.taken,
                    areas: grew,
                    largest_new,
                }
            }
        };
        days.push(Day {
            taken: now,
            areas: areas.clone(),
        });
        // Losing the history only means "This week" starts over.
        if let Ok(bytes) = serde_json::to_vec(&days) {
            let _ = write_new(&path, &bytes);
        }
        week
    }
}

/// Replaces a file in one go, making its folder if needed.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn unchanged(t: &Target) -> bool {
    fs::symlink_metadata(&t.path).is_ok_and(|m| {
        m.mtime() == t.modified && (m.is_dir() || (m.is_file() && m.len() == t.size))
    })
}

/// Brings a set's numbers in line with what stays.
fn refresh(r: &mut Record) {
    r.finding.bytes = r.removable().map(|t| t.size).sum();
    r.finding.keep = r.keep.clone();
    r.finding.kept = r.keep.iter().map(|&i| r.finding.set[i].clone()).collect();
    r.finding.note = format!(
        "{} almost the same, {} stay{}",
        r.targets.len(),
        r.keep.len(),
        if r.keep.len() == 1 { "s" } else { "" }
    );
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn shown(f: &FileEntry) -> Shown {
    Shown {
        name: name(&f.path),
        path: f.path.to_string_lossy().into_owned(),
        bytes: f.size,
        thumb: pictured(&f.path),
    }
}

fn age(seconds: i64) -> String {
    let days = (seconds / DAY).max(0);
    let (n, unit) = match days {
        0 => return "New today".into(),
        1..=59 => (days, "day"),
        60..=729 => (days / 30, "month"),
        _ => (days / 365, "year"),
    };
    format!("{n} {unit}{} old", if n == 1 { "" } else { "s" })
}

/// Whether there is likely a thumbnail: a photo Sweep reads, or a video.
fn pictured(path: &Path) -> bool {
    drawable(path) || Kind::of(path) == Kind::Video
}

fn drawable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    ["jpg", "jpeg", "png", "webp"]
        .iter()
        .any(|x| ext.eq_ignore_ascii_case(x))
}

fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    if !drawable(path) {
        return None;
    }
    let (file, _) = dupes::open(path).ok()?;
    let mut reader = ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut small = DynamicImage::from_decoder(decoder)
        .ok()?
        .thumbnail(THUMB_SIDE, THUMB_SIDE);
    if let Some(o) = orientation {
        small.apply_orientation(o);
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(small.to_rgb8())
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .ok()?;
    Some(out.into_inner())
}

/// The drive `path` is on. All zero if it cannot be read.
pub fn disk(path: &Path) -> Disk {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return Disk::default();
    };
    // SAFETY: `statvfs` is plain data, so zeroes are a valid value.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a valid place to write to.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Disk::default();
    }
    // The field types differ between systems.
    #[allow(clippy::unnecessary_cast)]
    let (block, blocks, avail) = (s.f_frsize as u64, s.f_blocks as u64, s.f_bavail as u64);
    let capacity = blocks * block;
    let free = (avail * block).min(capacity);
    Disk {
        capacity,
        used: capacity - free,
        free,
        low: low(capacity, free),
    }
}

/// Under a tenth of the drive, or under 10 GB on a large one.
fn low(capacity: u64, free: u64) -> bool {
    free < (capacity / 10).min(10_000_000_000)
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
