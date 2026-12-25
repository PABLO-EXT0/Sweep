use super::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
    base: PathBuf,
    root: PathBuf,
    store: PathBuf,
    bin: Bin,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("root");
    let store = root.join(".sweep-bin");
    fs::create_dir_all(&root).unwrap();
    let bin = Bin::open(vec![Store {
        root: root.clone(),
        dir: store.clone(),
    }])
    .unwrap();
    Fx {
        _tmp: tmp,
        base,
        root,
        store,
        bin,
    }
}

fn put(path: &Path, body: &str) -> Target {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    target(path)
}

fn target(path: &Path) -> Target {
    let m = fs::symlink_metadata(path).unwrap();
    Target {
        path: path.into(),
        size: m.len(),
        modified: m.mtime(),
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn entries(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_type().unwrap().is_dir())
        .count()
}

fn held(f: &Fx, item: &Item) -> PathBuf {
    f.store
        .join(&item.id)
        .join("data")
        .join(item.original.file_name().unwrap())
}

fn tamper(f: &Fx, item: &Item, change: impl FnOnce(&mut Item)) {
    let mut i = item.clone();
    change(&mut i);
    fs::write(
        f.store.join(&item.id).join("item.json"),
        serde_json::to_vec(&i).unwrap(),
    )
    .unwrap();
}

#[test]
fn odd_names_round_trip() {
    let f = fx();
    let long = "é".repeat(127);
    let names = [
        "a b.txt",
        "ünï 漢字 🎉.jpg",
        "-rf",
        "*?[x]",
        "new\nline",
        ".hidden",
        "a.tar.gz",
        "back\\slash",
        "...",
        long.as_str(),
    ];
    for n in names {
        let p = f.root.join(n);
        let item = f.bin.add(&put(&p, n)).unwrap();
        assert!(!exists(&p));
        assert_eq!(f.bin.restore(&item.id).unwrap(), p);
        assert_eq!(read(&p), n);
    }
    assert!(f.bin.list().is_empty());
    assert_eq!(entries(&f.store), 0);
}

#[test]
fn folder_round_trip() {
    let f = fx();
    let d = f.root.join("Downloads/ça va");
    put(&d.join("x/y/z.txt"), "deep");
    symlink("/etc", d.join("link")).unwrap();
    let item = f.bin.add(&target(&d)).unwrap();
    assert!(item.is_dir);
    assert_eq!(f.bin.restore(&item.id).unwrap(), d);
    assert_eq!(read(&d.join("x/y/z.txt")), "deep");
    assert_eq!(fs::read_link(d.join("link")).unwrap(), Path::new("/etc"));
}

#[test]
fn non_utf8_name_is_refused_and_stays() {
    let f = fx();
    let p = f.root.join(OsStr::from_bytes(b"bad\xff"));
    let t = put(&p, "keep");
    assert!(f.bin.add(&t).is_err());
    assert_eq!(read(&p), "keep");
    assert_eq!(entries(&f.store), 0);
}

#[test]
fn restore_never_overwrites() {
    let f = fx();
    let p = f.root.join("a.txt");
    let item = f.bin.add(&put(&p, "old")).unwrap();
    put(&p, "new");
    put(&f.root.join("a (restored).txt"), "other");
    symlink("/nowhere", f.root.join("a (restored 2).txt")).unwrap();
    let to = f.bin.restore(&item.id).unwrap();
    assert_eq!(to, f.root.join("a (restored 3).txt"));
    assert_eq!(read(&to), "old");
    assert_eq!(read(&p), "new");
    assert_eq!(read(&f.root.join("a (restored).txt")), "other");
}

#[test]
fn restore_folder_beside_empty_folder() {
    let f = fx();
    let d = f.root.join("d.v1");
    put(&d.join("a"), "1");
    let item = f.bin.add(&target(&d)).unwrap();
    fs::create_dir(&d).unwrap();
    assert_eq!(
        f.bin.restore(&item.id).unwrap(),
        f.root.join("d.v1 (restored)")
    );
    assert!(exists(&d));
}

#[test]
fn long_names_can_come_back_beside_a_new_file() {
    let f = fx();
    for name in [
        format!("{}.jpg", "x".repeat(251)),
        "漢".repeat(85),
        format!("a.{}", "e".repeat(253)),
    ] {
        let p = f.root.join(&name);
        let item = f.bin.add(&put(&p, "old")).unwrap();
        put(&p, "new");
        let to = f.bin.restore(&item.id).unwrap();
        assert_eq!(read(&to), "old");
        assert_eq!(read(&p), "new");
    }
}

#[test]
fn changed_or_missing_is_refused() {
    let f = fx();
    let p = f.root.join("a");
    let t = put(&p, "abc");
    for bad in [
        Target {
            size: 4,
            ..t.clone()
        },
        Target {
            modified: t.modified - 1,
            ..t.clone()
        },
    ] {
        assert!(matches!(f.bin.add(&bad), Err(Error::Changed)));
    }
    assert!(matches!(
        f.bin.add(&Target {
            path: f.root.join("no"),
            ..t.clone()
        }),
        Err(Error::Gone)
    ));
    assert!(matches!(
        f.bin.add(&Target {
            path: f.root.join("no/no"),
            ..t.clone()
        }),
        Err(Error::Gone)
    ));
    let d = f.root.join("d");
    fs::create_dir(&d).unwrap();
    let dt = target(&d);
    assert!(matches!(
        f.bin.add(&Target { modified: 1, ..dt }),
        Err(Error::Changed)
    ));
    assert_eq!(read(&p), "abc");
    assert_eq!(entries(&f.store), 0);
}

#[test]
fn links_are_refused() {
    let f = fx();
    let outside = f.base.join("outside");
    put(&outside.join("secret"), "s");
    fs::create_dir(f.root.join("sub")).unwrap();
    for (to, name) in [
        (outside.join("secret"), "tofile"),
        (outside.clone(), "todir"),
        (f.root.join("gone"), "dangling"),
    ] {
        let l = f.root.join(name);
        symlink(to, &l).unwrap();
        assert!(
            matches!(f.bin.add(&target(&l)), Err(Error::Protected)),
            "{name}"
        );
        let mut slash = target(&l);
        slash.path = format!("{}/", l.display()).into();
        assert!(f.bin.add(&slash).is_err());
        assert!(exists(&l));
    }
    let mut t = target(&outside.join("secret"));
    t.path = f.root.join("todir/secret");
    assert!(matches!(f.bin.add(&t), Err(Error::Protected)));
    assert_eq!(read(&outside.join("secret")), "s");
}

#[test]
fn protected_places() {
    let f = fx();
    for d in [
        "Downloads",
        "DCIM",
        "dcim2/..x",
        ".ssh",
        ".local/share/keyrings",
        ".sweep-bin/x",
    ] {
        fs::create_dir_all(f.root.join(d)).unwrap();
    }
    put(&f.root.join(".ssh/id"), "k");
    put(&f.root.join(".gnupg/k"), "k");
    let refused = |p: PathBuf| {
        let t = if exists(&p) {
            target(&p)
        } else {
            Target {
                path: p.clone(),
                size: 0,
                modified: 0,
            }
        };
        assert!(matches!(f.bin.add(&t), Err(Error::Protected)), "{p:?}");
    };
    for p in [
        "Downloads",
        "DCIM",
        ".ssh",
        ".ssh/id",
        ".gnupg/k",
        ".local",
        ".local/share",
        ".local/share/keyrings",
        ".sweep-bin",
        ".sweep-bin/x",
        ".sweep-bin/reserve",
    ] {
        refused(f.root.join(p));
    }
    refused(f.root.clone());
    refused(f.base.clone());
    refused("/".into());
    refused("relative".into());
    refused("".into());
    refused(f.root.join("dcim2/../DCIM"));
    refused(f.root.join("dcim2/.."));
    refused(f.base.join("elsewhere/.."));
    let out = f.base.join("o");
    put(&out, "o");
    refused(out);
}

#[test]
fn other_letter_case_is_protected_too() {
    let f = fx();
    for d in ["downloads", "Dcim", ".SSH", ".SWEEP-BIN"] {
        let p = f.root.join(d);
        fs::create_dir(&p).unwrap();
        assert!(
            matches!(f.bin.add(&target(&p)), Err(Error::Protected)),
            "{d}"
        );
    }
}

#[test]
fn nested_stores() {
    let f = fx();
    let inner = f.root.join("card/music");
    fs::create_dir_all(&inner).unwrap();
    let bin = Bin::open(vec![
        Store {
            root: f.root.clone(),
            dir: f.store.clone(),
        },
        Store {
            root: inner.clone(),
            dir: inner.join(".bin"),
        },
    ])
    .unwrap();
    for p in [f.root.join("card"), inner.clone(), inner.join(".bin")] {
        assert!(
            matches!(bin.add(&target(&p)), Err(Error::Protected)),
            "{p:?}"
        );
    }
    let p = inner.join("s.mp3");
    let item = bin.add(&put(&p, "la")).unwrap();
    assert!(inner.join(".bin").join(&item.id).exists());
    assert_eq!(bin.restore(&item.id).unwrap(), p);
}

#[test]
fn tampered_original_cannot_leave_the_root() {
    let f = fx();
    let p = f.root.join("a");
    let item = f.bin.add(&put(&p, "x")).unwrap();
    for bad in [
        f.base.join("a"),
        f.root.join("../a"),
        f.root.clone(),
        "a".into(),
        f.store.join("a"),
        f.root.join(".ssh/a"),
    ] {
        let name = bad.file_name().map(|n| n.to_owned());
        tamper(&f, &item, |i| i.original = bad.clone());
        // Give the content the name the record now claims.
        let data = f.store.join(&item.id).join("data");
        let now = fs::read_dir(&data).unwrap().next().unwrap().unwrap().path();
        if let Some(n) = name {
            fs::rename(now, data.join(n)).unwrap();
        }
        assert!(f.bin.restore(&item.id).is_err(), "{bad:?}");
        assert_eq!(entries(&f.store), 1);
    }
    assert!(!exists(&f.base.join("a")));
    assert!(!exists(&f.root.join(".ssh")));
}

#[test]
fn restore_will_not_go_through_a_link_that_leads_out() {
    let f = fx();
    let p = f.root.join("d/e/a");
    let item = f.bin.add(&put(&p, "x")).unwrap();
    let out = f.base.join("out");
    fs::create_dir(&out).unwrap();
    fs::remove_dir_all(f.root.join("d")).unwrap();
    symlink(&out, f.root.join("d")).unwrap();
    assert!(matches!(f.bin.restore(&item.id), Err(Error::Protected)));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    fs::remove_file(f.root.join("d")).unwrap();
    assert_eq!(f.bin.restore(&item.id).unwrap(), p);
}

#[test]
fn tampered_ids_and_linked_entries_are_ignored() {
    let f = fx();
    let item = f.bin.add(&put(&f.root.join("a"), "x")).unwrap();
    let victim = put(&f.base.join("victim/data/a"), "v").path;
    for id in ["..", "../..", "/", "x/y", ""] {
        tamper(&f, &item, |i| i.id = id.into());
        assert!(f.bin.list().is_empty());
        assert!(f.bin.empty(&[id.into()]).is_err());
        assert!(f.bin.restore(id).is_err());
    }
    // A link posing as an entry.
    let mut fake = item.clone();
    fake.id = "fake".into();
    fake.expires = 0;
    fake.binned = 0;
    fs::write(
        f.base.join("victim/item.json"),
        serde_json::to_vec(&fake).unwrap(),
    )
    .unwrap();
    symlink(f.base.join("victim"), f.store.join("fake")).unwrap();
    // A real entry whose data folder is a link.
    fake.id = "fake2".into();
    put(
        &f.store.join("fake2/item.json"),
        &serde_json::to_string(&fake).unwrap(),
    );
    symlink(f.base.join("victim/data"), f.store.join("fake2/data")).unwrap();
    assert!(f.bin.list().is_empty());
    f.bin.purge_expired(i64::MAX).unwrap();
    assert!(f.bin.restore("fake").is_err());
    assert!(f.bin.restore("fake2").is_err());
    assert_eq!(read(&victim), "v");
}

#[test]
fn half_made_entries_are_left_alone() {
    let f = fx();
    put(&f.store.join("1/item.tmp"), "{");
    put(&f.store.join("2/item.json"), "{");
    put(&f.store.join("3/data/precious"), "p");
    let item = f.bin.add(&put(&f.root.join("a"), "x")).unwrap();
    fs::remove_file(held(&f, &item)).unwrap();
    assert!(f.bin.list().is_empty());
    assert!(matches!(f.bin.restore(&item.id), Err(Error::Gone)));
    f.bin.purge_expired(i64::MAX).unwrap();
    assert_eq!(read(&f.store.join("3/data/precious")), "p");
    assert_eq!(entries(&f.store), 4);
}

#[test]
fn empty_and_purge_touch_only_their_items() {
    let f = fx();
    let out = put(&f.base.join("out/keep"), "k").path;
    let d = f.root.join("d");
    fs::create_dir(&d).unwrap();
    symlink(f.base.join("out"), d.join("dirlink")).unwrap();
    symlink(&out, d.join("filelink")).unwrap();
    let a = f.bin.add_at(&target(&d), 1000).unwrap();
    let b = f.bin.add_at(&put(&f.root.join("b"), "bb"), 2000).unwrap();
    let c = f.bin.add_at(&put(&f.root.join("c"), "ccc"), 3000).unwrap();
    assert_eq!(f.bin.purge_expired(1000 + KEEP_DAYS * DAY - 1).unwrap(), 0);
    f.bin.purge_expired(1000 + KEEP_DAYS * DAY).unwrap();
    assert_eq!(f.bin.list(), vec![c.clone(), b.clone()]);
    assert!(!exists(&f.store.join(&a.id)));
    assert_eq!(f.bin.empty(&[b.id.clone(), b.id.clone()]).unwrap(), 2);
    assert!(matches!(
        f.bin.empty(std::slice::from_ref(&b.id)),
        Err(Error::Gone)
    ));
    assert_eq!(f.bin.list(), vec![c]);
    assert_eq!(read(&out), "k");
}

#[test]
fn damaged_expiry_does_not_purge_early() {
    let f = fx();
    let item = f.bin.add(&put(&f.root.join("a"), "x")).unwrap();
    tamper(&f, &item, |i| i.expires = 0);
    assert_eq!(f.bin.purge_expired(now()).unwrap(), 0);
    assert_eq!(f.bin.list().len(), 1);
}

#[test]
fn cut_off_delete_is_finished_by_purge() {
    let f = fx();
    let item = f.bin.add(&put(&f.root.join("a"), "x")).unwrap();
    let doomed = f.store.join(format!("{DOOMED}{}", item.id));
    fs::rename(f.store.join(&item.id), &doomed).unwrap();
    assert!(f.bin.list().is_empty());
    f.bin.purge_expired(now()).unwrap();
    assert!(!exists(&doomed));
}

#[test]
fn two_instances() {
    let f = fx();
    let other = Bin::open(vec![Store {
        root: f.root.clone(),
        dir: f.store.clone(),
    }])
    .unwrap();
    let a = f.bin.add(&put(&f.root.join("a"), "a")).unwrap();
    let b = other.add(&put(&f.root.join("b"), "b")).unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(f.bin.list().len(), 2);
    other.restore(&a.id).unwrap();
    assert!(matches!(f.bin.restore(&a.id), Err(Error::Gone)));
    assert!(matches!(f.bin.empty(&[a.id]), Err(Error::Gone)));
    assert_eq!(read(&f.root.join("a")), "a");
}

#[test]
fn restore_racing_empty_never_loses_half() {
    for _ in 0..30 {
        let f = fx();
        let d = f.root.join("d");
        for i in 0..100 {
            put(&d.join(i.to_string()), "x");
        }
        let item = f.bin.add(&target(&d)).unwrap();
        let other = Bin::open(vec![Store {
            root: f.root.clone(),
            dir: f.store.clone(),
        }])
        .unwrap();
        let restored = std::thread::scope(|s| {
            let r = s.spawn(|| other.restore(&item.id).is_ok());
            let _ = f.bin.empty(std::slice::from_ref(&item.id));
            r.join().unwrap()
        });
        if restored {
            assert_eq!(fs::read_dir(&d).unwrap().count(), 100);
        }
    }
}

#[test]
fn failures_leave_the_file_where_it_was() {
    let f = fx();
    let p = f.root.join("a");
    let t = put(&p, "x");
    // The store vanishes, so no entry can be made.
    fs::remove_dir_all(&f.store).unwrap();
    assert!(f.bin.add(&t).is_err());
    assert_eq!(read(&p), "x");
    // Restore into a folder that is now a file.
    fs::create_dir(&f.store).unwrap();
    let q = f.root.join("q/b");
    let item = f.bin.add(&put(&q, "y")).unwrap();
    fs::remove_dir(f.root.join("q")).unwrap();
    put(&f.root.join("q"), "file");
    assert!(f.bin.restore(&item.id).is_err());
    assert_eq!(read(&held(&f, &item)), "y");
}

// The path taken on storage without renameat2 flags.
#[test]
fn fallback_rename_never_overwrites() {
    let f = fx();
    let (a, b) = (f.root.join("a"), f.root.join("b"));
    put(&a, "a");
    put(&b, "b");
    assert_eq!(
        rename_claimed(&a, &b).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!((read(&a), read(&b)), ("a".into(), "b".into()));
    rename_claimed(&a, &f.root.join("c")).unwrap();
    assert_eq!(read(&f.root.join("c")), "a");
    let (d, e) = (f.root.join("d"), f.root.join("e"));
    put(&d.join("x"), "x");
    fs::create_dir(&e).unwrap();
    assert!(rename_claimed(&d, &e).is_err());
    assert!(exists(&d.join("x")));
    // A failed rename takes its placeholder away again.
    assert!(rename_claimed(&d, &d.join("inside")).is_err());
    assert!(!exists(&d.join("inside")));
    assert!(rename_claimed(&a, &f.root.join("z")).is_err());
    assert!(!exists(&f.root.join("z")));
    rename_claimed(&d, &f.root.join("g")).unwrap();
    assert_eq!(read(&f.root.join("g/x")), "x");
}

#[test]
fn duplicates() {
    let f = fx();
    let keep = put(&f.root.join("keep"), "same");
    let copy = put(&f.root.join("copy"), "same");
    let differs = put(&f.root.join("differs"), "diff");
    fs::hard_link(&keep.path, f.root.join("hard")).unwrap();
    let hard = target(&f.root.join("hard"));
    let dir = f.root.join("dir");
    put(&dir.join("k"), "same");
    symlink(&keep.path, f.root.join("sym")).unwrap();
    symlink(&f.root, f.root.join("alias")).unwrap();
    let mut spelled = keep.clone();
    spelled.path = f.root.join("alias/keep");
    let remove = [
        keep.clone(),
        spelled,
        hard,
        target(&dir),
        target(&f.root.join("sym")),
        differs.clone(),
        copy.clone(),
        copy.clone(),
    ];
    let out = f.bin.add_duplicates(&keep, &remove).unwrap();
    let ok: Vec<bool> = out.iter().map(|(_, r)| r.is_ok()).collect();
    assert_eq!(ok, [false, false, false, false, false, false, true, false]);
    assert_eq!(read(&keep.path), "same");
    assert_eq!(read(&differs.path), "diff");
    assert!(exists(&dir) && !exists(&copy.path));
}

#[test]
fn duplicates_need_a_keeper_that_stays() {
    let f = fx();
    let a = put(&f.root.join("a"), "same");
    let b = put(&f.root.join("b"), "same");
    // Changed, missing, a link, or a copy that is itself in the bin.
    let stale = Target {
        size: 9,
        ..a.clone()
    };
    let missing = Target {
        path: f.root.join("no"),
        ..a.clone()
    };
    symlink(&a.path, f.root.join("s")).unwrap();
    let item = f.bin.add(&put(&f.root.join("c"), "same")).unwrap();
    let binned = target(&held(&f, &item));
    for keep in [stale, missing, target(&f.root.join("s")), binned] {
        assert!(matches!(
            f.bin.add_duplicates(&keep, std::slice::from_ref(&b)),
            Err(Error::NoKeeper)
        ));
    }
    // A keeper inside a folder being removed: the folder is not taken.
    let inside = put(&f.root.join("dir/k"), "same");
    let out = f
        .bin
        .add_duplicates(&inside, &[target(&f.root.join("dir"))])
        .unwrap();
    assert!(out[0].1.is_err());
    assert_eq!(read(&b.path), "same");
}

// Needs root to mount a small drive: cargo test -p sweep-core bin -- --ignored
#[test]
#[ignore]
fn mounted_and_full_drives() {
    use std::process::Command;
    struct Mounted(PathBuf);
    impl Drop for Mounted {
        fn drop(&mut self) {
            let _ = Command::new("umount").arg(&self.0).status();
        }
    }
    let mount = |at: &Path| {
        fs::create_dir_all(at).unwrap();
        assert!(Command::new("mount")
            .args(["-t", "tmpfs", "-o", "size=1m", "tmpfs"])
            .arg(at)
            .status()
            .unwrap()
            .success());
        Mounted(at.into())
    };
    // A drive inside a folder, and a file on another drive.
    let f = fx();
    let _m = mount(&f.root.join("d/my drive"));
    let t = put(&f.root.join("d/my drive/a"), "x");
    assert!(matches!(
        f.bin.add(&target(&f.root.join("d"))),
        Err(Error::OtherDrive)
    ));
    assert!(matches!(f.bin.add(&t), Err(Error::OtherDrive)));

    // A completely full drive: the reserve makes room for the record.
    let f = fx();
    let drive = f.base.join("full");
    let _m2 = mount(&drive);
    let bin = Bin::open(vec![Store {
        root: drive.clone(),
        dir: drive.join(".bin"),
    }])
    .unwrap();
    let a = put(&drive.join("a"), "aaaa");
    let b = put(&drive.join("b"), "bbbb");
    let fill = || {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(drive.join("fill"))
            .unwrap();
        while file.write_all(&[0; 1024]).is_ok() {}
    };
    fill();
    let item = bin.add(&a).unwrap();
    fill();
    // The reserve is spent: this may fail, but must not lose the file.
    if bin.add(&b).is_err() {
        assert_eq!(read(&b.path), "bbbb");
        assert_eq!(bin.list().len(), 1);
    }
    bin.restore(&item.id).unwrap();
    assert_eq!(read(&a.path), "aaaa");
}
