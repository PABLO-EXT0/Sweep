use super::*;
use std::fs::File;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

fn put(root: &Path, rel: &str, content: &[u8], days_old: u64) -> PathBuf {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    let when = SystemTime::now() - Duration::from_secs(days_old * DAY as u64);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(when)
        .unwrap();
    path
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i % 251) as u8))
        .collect()
}

fn photo(tweak: u8) -> image::RgbImage {
    image::RgbImage::from_fn(640, 480, |x, y| {
        let v = if (x / 40 + y / 40) % 2 == 0 { 40 } else { 200 };
        image::Rgb([v, (x / 4) as u8, tweak])
    })
}

fn setup() -> (TempDir, PathBuf, Session) {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap().join("home");
    fs::create_dir_all(root.join("Pictures")).unwrap();
    put(&root, "Videos/film.mp4", &bytes(1, 5000), 10);
    put(&root, "Downloads/film (1).mp4", &bytes(1, 5000), 200);
    put(&root, "Downloads/old.zip", &bytes(2, 6000), 200);
    put(&root, "Downloads/new.zip", &bytes(3, 7000), 1);
    put(&root, "code/a.bin", &bytes(4, 5000), 1);
    put(&root, "code/b.bin", &bytes(4, 5000), 1);
    put(&root, ".cache/thumbnails/x.png", &bytes(5, 100), 1);
    photo(10).save(root.join("Pictures/one.png")).unwrap();
    photo(11).save(root.join("Pictures/two.png")).unwrap();
    let mut config = Config::new(
        root.clone(),
        t.path().join("data/bin"),
        t.path().join("data"),
        Platform::Linux,
    );
    config.downloads = vec![root.join("Downloads")];
    config.user_dirs = vec![root.join("Videos"), root.join("Pictures")];
    (config.big_bytes, config.twin_bytes, config.old_bytes) = (1000, 1000, 1000);
    let session = Session::open(config).unwrap();
    (t, root, session)
}

fn scanned() -> (TempDir, PathBuf, Session) {
    let (t, root, s) = setup();
    assert!(s.scan(Vec::new(), &mut |_| {}).unwrap());
    (t, root, s)
}

fn all(s: &Session, group: Group) -> Vec<Finding> {
    s.view()
        .findings
        .into_iter()
        .filter(|f| f.group == group)
        .collect()
}

fn one(s: &Session, group: Group) -> Finding {
    let mut found = all(s, group);
    assert_eq!(found.len(), 1, "{group:?}: {found:?}");
    found.remove(0)
}

#[test]
fn finds_the_five_groups() {
    let (_t, root, s) = scanned();
    let view = s.view();
    assert!(view.scanned_at.is_some() && !view.scanning);
    let big = one(&s, Group::Big);
    assert_eq!(
        (big.name.as_str(), big.area, big.estimate),
        ("film.mp4", Area::Videos, Some(2500))
    );
    let twin = one(&s, Group::Twin);
    assert_eq!(
        (
            twin.name.as_str(),
            twin.note.as_str(),
            twin.kept[0].name.as_str()
        ),
        ("film (1).mp4", "Also in Videos", "film.mp4")
    );
    assert_eq!(one(&s, Group::Old).name, "old.zip");
    assert_eq!(one(&s, Group::Left).name, "thumbnails");
    let set = one(&s, Group::Blur);
    assert_eq!(
        (set.set.len(), set.keep.as_slice(), set.kept.len()),
        (2, &[0][..], 1)
    );
    // Copies outside the user's own folders are nobody's business.
    assert!(!view.findings.iter().any(|f| f.path.contains("/code/")));
    let downloads = view
        .areas
        .iter()
        .find(|a| a.area == Area::Downloads)
        .unwrap();
    assert_eq!(downloads.bytes, 18_000);
    assert!(view.disk.capacity > 0 && view.disk.used + view.disk.free == view.disk.capacity);
    assert!(matches!(view.week, Week::NotYet));
    // The same ids come out of another scan.
    s.scan(Vec::new(), &mut |_| {}).unwrap();
    assert_eq!(one(&s, Group::Twin).id, twin.id);
    assert!(root.join("Downloads/film (1).mp4").exists());
}

#[test]
fn bins_restores_and_empties() {
    let (_t, root, s) = scanned();
    let old = one(&s, Group::Old);
    let used = s
        .view()
        .areas
        .iter()
        .find(|a| a.area == Area::Downloads)
        .unwrap()
        .bytes;
    let done = s.bin(&[old.id.clone(), old.id.clone()]);
    assert_eq!((done.added.len(), done.failed.len()), (1, 0));
    assert!(!root.join("Downloads/old.zip").exists());
    assert_eq!((done.added[0].days_left, s.view().bin_bytes), (30, 6000));
    assert_eq!(
        s.view()
            .areas
            .iter()
            .find(|a| a.area == Area::Downloads)
            .unwrap()
            .bytes,
        used - 6000
    );
    // Not twice.
    assert_eq!(s.bin(std::slice::from_ref(&old.id)).failed.len(), 1);

    let back = s.restore(&[done.added[0].id.clone()]);
    assert_eq!(back.restored.len(), 1);
    assert!(root.join("Downloads/old.zip").exists());
    assert_eq!(one(&s, Group::Old).id, old.id);

    let done = s.bin(&[old.id]);
    assert_eq!(s.empty(&[done.added[0].id.clone()]).unwrap(), 6000);
    assert!(s.bin_list().is_empty());
    assert!(s.empty(&["../x".into()]).is_err());
}

#[test]
fn a_copy_goes_only_while_the_kept_one_is_there() {
    let (_t, root, s) = scanned();
    let twin = one(&s, Group::Twin);
    fs::remove_file(root.join("Videos/film.mp4")).unwrap();
    let done = s.bin(&[twin.id]);
    assert_eq!((done.added.len(), done.failed.len()), (0, 1));
    assert!(root.join("Downloads/film (1).mp4").exists());
}

#[test]
fn never_every_copy_in_one_go() {
    let (_t, root, s) = scanned();
    let ids = [one(&s, Group::Big).id, one(&s, Group::Twin).id];
    let done = s.bin(&ids);
    assert_eq!((done.added.len(), done.failed.len()), (1, 1));
    assert!(root.join("Videos/film.mp4").exists());
}

#[test]
fn a_set_always_keeps_one() {
    let (_t, root, s) = scanned();
    let set = one(&s, Group::Blur);
    assert!(s.choose_keepers(&set.id, &[]).is_err());
    assert!(s.choose_keepers(&set.id, &[2]).is_err());
    let chosen = s.choose_keepers(&set.id, &[1]).unwrap();
    assert_eq!(chosen.kept[0], set.set[1]);
    assert!(s.thumbnail(&set.id, Some("set"), 0).is_some());
    assert!(s.thumbnail(&set.id, Some("set"), 9).is_none());
    let done = s.bin(&[set.id]);
    assert_eq!(done.added.len(), 1);
    assert!(Path::new(&set.set[1].path).exists() && !Path::new(&set.set[0].path).exists());
    assert!(root.join("Pictures").read_dir().unwrap().count() == 1);
}

#[test]
fn a_set_stays_if_the_kept_photo_went() {
    let (_t, _root, s) = scanned();
    let set = one(&s, Group::Blur);
    fs::remove_file(&set.set[0].path).unwrap();
    assert_eq!(s.bin(&[set.id]).added.len(), 0);
    assert!(Path::new(&set.set[1].path).exists());
}

#[test]
fn hands_over_only_videos_and_reports_partial_results() {
    let (_t, _root, s) = setup();
    let (mut results, mut stages) = (0, HashSet::new());
    s.scan(Vec::new(), &mut |e| match e {
        Event::Results(v) => {
            assert!(v.scanning && v.scanned_at.is_none());
            results += 1;
        }
        Event::Progress { stage, .. } => {
            stages.insert(stage as u8);
        }
    })
    .unwrap();
    assert!(results >= 4 && !stages.is_empty());
    let ids: Vec<String> = s.view().findings.into_iter().map(|f| f.id).collect();
    assert_eq!(s.videos(&ids).len(), 2);
    assert!(s.videos(&["nope".into()]).is_empty());
}

#[test]
fn cancel_stops_the_scan() {
    let (_t, _root, s) = setup();
    let r = s.scan(Vec::new(), &mut |_| s.cancel());
    assert!(matches!(r, Err(Error::Cancelled)));
    assert!(s.view().scanned_at.is_none() && !s.view().scanning);
}

#[test]
fn compares_with_a_week_ago() {
    let (t, _root, s) = setup();
    let then = bin::now() - 7 * DAY;
    fs::create_dir_all(t.path().join("data")).unwrap();
    fs::write(
        t.path().join("data/history.json"),
        format!(r#"[{{"taken":{then},"areas":{{"Downloads":8000}}}}]"#),
    )
    .unwrap();
    s.scan(Vec::new(), &mut |_| {}).unwrap();
    let Week::Since {
        since,
        areas,
        largest_new,
    } = s.view().week
    else {
        panic!("no week")
    };
    assert_eq!(since, then);
    assert_eq!(
        areas
            .iter()
            .find(|a| a.area == Area::Downloads)
            .unwrap()
            .bytes,
        10_000
    );
    assert!(largest_new.is_some());
}

#[test]
fn low_space() {
    assert!(low(100_000_000_000, 9_000_000_000));
    assert!(!low(1_000_000_000_000, 11_000_000_000));
    assert!(!low(0, 0));
}

#[test]
fn a_rescan_keeps_the_chosen_photo() {
    let (_t, _root, s) = scanned();
    let set = one(&s, Group::Blur);
    s.choose_keepers(&set.id, &[1]).unwrap();
    // Every list sent while it runs, too.
    s.scan(Vec::new(), &mut |e| {
        let Event::Results(v) = e else { return };
        for f in v.findings.iter().filter(|f| !f.set.is_empty()) {
            assert_eq!(f.keep, [1]);
        }
    })
    .unwrap();
    assert_eq!(one(&s, Group::Blur).keep, [1]);
    assert_eq!(s.bin(&[set.id]).added.len(), 1);
    assert!(Path::new(&set.set[1].path).exists());
}

#[test]
fn app_sizes_count_under_apps_not_as_the_system() {
    let (_t, _root, s) = scanned();
    let apps_area = |v: &View| {
        v.areas
            .iter()
            .find(|a| a.area == Area::Apps)
            .map_or(0, |a| a.bytes)
    };
    let before = s.view();
    assert!(before.apps.is_empty() && !before.apps_hidden);
    let app = |name: &str, bytes| AppSize {
        name: name.into(),
        package: format!("made.up.{name}"),
        bytes,
    };
    s.set_apps(Some(vec![
        app("small", 10),
        app("none", 0),
        app("big", 4000),
    ]));
    let view = s.view();
    let names: Vec<&str> = view.apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["big", "small"]);
    assert_eq!(apps_area(&view), apps_area(&before) + 4010);
}

/// The same drive and data, as after closing Sweep and opening it again.
fn reopen(s: Session) -> Session {
    let config = s.config.clone();
    drop(s);
    Session::open(config).unwrap()
}

#[test]
fn the_next_start_shows_the_last_scan_at_once() {
    let (_t, root, s) = scanned();
    let before = s.view();
    let s = reopen(s);
    let after = s.view();
    assert_eq!(after.scanned_at, before.scanned_at);
    assert_eq!(after.findings, before.findings);
    assert_eq!(after.unscanned, before.unscanned);

    // What went or changed since is not offered, and cannot be binned.
    let old = one(&s, Group::Old);
    let s = reopen(s);
    put(&root, "Downloads/old.zip", b"edited", 0);
    let failed = s.bin(std::slice::from_ref(&old.id));
    assert!(failed.added.is_empty());
    assert_eq!(failed.failed.len(), 1);
    assert!(root.join("Downloads/old.zip").exists());
    let s = reopen(s);
    assert!(all(&s, Group::Old).is_empty());
}

#[test]
fn leftovers_wait_for_the_check() {
    let (_t, _root, s) = scanned();
    let left = one(&s, Group::Left);
    let s = reopen(s);
    let refused = s.bin(std::slice::from_ref(&left.id));
    assert!(refused.added.is_empty() && refused.failed.len() == 1);
    s.scan(Vec::new(), &mut |_| {}).unwrap();
    assert_eq!(s.bin(&[left.id]).added.len(), 1);
}

#[test]
fn a_scan_behind_results_changes_them_only_at_the_end() {
    let (_t, root, s) = scanned();
    let before = s.view();
    put(&root, "Downloads/more.zip", &bytes(9, 9000), 300);
    let mut lists = 0;
    let twin = one(&s, Group::Twin);
    let mut binned = false;
    s.scan(Vec::new(), &mut |e| match e {
        Event::Results(_) => lists += 1,
        // Binned after the files were listed, before the new list is in.
        Event::Progress {
            stage: Stage::Leftovers,
            ..
        } => {
            assert_eq!(s.view().findings, before.findings);
            assert_eq!(s.bin(std::slice::from_ref(&twin.id)).added.len(), 1);
            binned = true;
        }
        _ => {}
    })
    .unwrap();
    assert!(binned && lists == 0);
    assert!(all(&s, Group::Twin).is_empty());
    assert_eq!(all(&s, Group::Old).len(), 2);
    let downloads = |v: &View| {
        v.areas
            .iter()
            .find(|a| a.area == Area::Downloads)
            .unwrap()
            .bytes
    };
    assert_eq!(downloads(&s.view()), downloads(&before) + 9000 - 5000);
    assert_eq!(all(&reopen(s), Group::Old).len(), 2);
}

#[test]
fn a_stopped_scan_leaves_the_results() {
    let (_t, _root, s) = scanned();
    let before = s.view();
    let stopped = s.scan(Vec::new(), &mut |_| s.cancel());
    assert!(matches!(stopped, Err(Error::Cancelled)));
    assert_eq!(s.view().findings, before.findings);
    assert_eq!(s.view().scanned_at, before.scanned_at);
}
