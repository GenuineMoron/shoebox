//! What someone keeping a second copy would notice.

use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use ff680w::Stop;
use shoebox_core::archive::{Archive, Batch, File, Files, Print};
use shoebox_core::copies::{Copied, Place, check, copy};
use tempfile::TempDir;

struct Shelf {
    folder: TempDir,
    archive: Archive,
    batch: Batch,
}

impl Shelf {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let archive = Archive::open(folder.path().join("Family Photos")).unwrap();
        let batch = archive.create("Nan's blue album").unwrap();
        let shelf = Self { folder, archive, batch };
        for number in 1..=3 {
            shelf.add(number);
        }
        shelf
    }

    fn add(&self, number: u8) {
        let side = |kind, fill| File { data: vec![fill; 4000], kind, preview: vec![fill; 100] };
        let files = Files { front: side("tif", number), back: Some(side("jpg", number + 100)) };
        let mut print = Print::default();
        print.id = format!("FP-{number:05}");
        self.batch.save(print, &files).unwrap();
    }

    fn drive(&self) -> PathBuf {
        self.folder.path().join("Copy")
    }

    fn place(&self) -> Place {
        Place::Folder(self.drive())
    }

    fn copy(&self) -> io::Result<Copied> {
        copy(&self.archive, &self.place(), &Stop::default(), &mut |_, _| {})
    }

    fn check(&self) -> Vec<String> {
        check(&self.archive, &self.place()).unwrap()
    }

    fn here(&self, file: &str) -> PathBuf {
        self.batch.folder().join(file)
    }

    fn there(&self, file: &str) -> PathBuf {
        self.drive().join("1 Masters/Nan's blue album").join(file)
    }

    fn deleted(&self, file: &str) -> PathBuf {
        self.drive().join("Deleted/Nan's blue album").join(file)
    }
}

fn damage(path: &Path) {
    let mut data = fs::read(path).unwrap();
    data[10] ^= 1;
    fs::write(path, data).unwrap();
}

#[test]
fn the_copy_holds_everything_and_can_be_opened_like_the_archive() {
    let shelf = Shelf::new();
    let mut progress = Vec::new();
    let done = copy(&shelf.archive, &shelf.place(), &Stop::default(), &mut |done, total| {
        progress.push((done, total));
    })
    .unwrap();
    assert_eq!((done.files, done.bytes, done.everything), (6, 24000, 6));
    assert_eq!(progress.last(), Some(&(6, 6)));
    assert_eq!(shelf.check(), [""; 0]);
    let restored = Archive::open(shelf.drive()).unwrap();
    let batch = &restored.batches().unwrap()[0];
    assert_eq!(batch.log().prints.len(), 3);
    assert_eq!(batch.problems(), [""; 0]);
    assert_eq!(restored.next_number().unwrap(), 4);

    let again = shelf.copy().unwrap();
    assert_eq!((again.files, again.everything), (0, 6));
    shelf.batch.edit(&["FP-00001".into()], |print| print.note = "Whitstable".into()).unwrap();
    assert!(shelf.check()[0].contains("out of date"));
    shelf.add(4);
    assert_eq!(shelf.copy().unwrap().files, 2);
    assert_eq!(shelf.check(), [""; 0]);
}

#[test]
fn damage_in_the_archive_never_reaches_the_copy_and_is_reported() {
    let shelf = Shelf::new();
    let good = fs::read(shelf.here("FP-00001-front.tif")).unwrap();
    damage(&shelf.here("FP-00001-front.tif"));
    let refused = shelf.copy().err().unwrap().to_string();
    assert!(refused.contains("FP-00001-front.tif is damaged in your archive"));
    assert!(!shelf.there("FP-00001-front.tif").exists());
    assert!(shelf.there("FP-00003-back.jpg").exists(), "the rest went");

    fs::write(shelf.here("FP-00001-front.tif"), &good).unwrap();
    shelf.copy().unwrap();
    damage(&shelf.here("FP-00001-front.tif"));
    shelf.copy().unwrap();
    assert_eq!(fs::read(shelf.there("FP-00001-front.tif")).unwrap(), good);
    let problems = shelf.check();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("The copy has a good one"));
}

#[test]
fn damage_in_the_copy_is_found_and_put_right() {
    let shelf = Shelf::new();
    shelf.copy().unwrap();
    damage(&shelf.there("FP-00002-front.tif"));
    let problems = shelf.check();
    assert!(problems[0].contains("damaged in the copy"), "{problems:?}");
    assert_eq!(shelf.copy().unwrap().files, 1);
    assert_eq!(shelf.check(), [""; 0]);
}

#[test]
fn removed_and_restored_prints_move_in_the_copy_too() {
    let shelf = Shelf::new();
    shelf.copy().unwrap();
    let two = ["FP-00002".to_owned()];
    shelf.batch.remove(&two).unwrap();
    assert_eq!(shelf.copy().unwrap().files, 0);
    assert!(shelf.there(".removed/FP-00002-front.tif").exists());
    assert!(!shelf.there("FP-00002-front.tif").exists());
    assert_eq!(shelf.check(), [""; 0]);
    shelf.batch.restore(&two).unwrap();
    assert_eq!(shelf.copy().unwrap().files, 0);
    assert!(shelf.there("FP-00002-front.tif").exists());
    assert_eq!(shelf.check(), [""; 0]);
}

#[test]
fn what_is_deleted_for_good_can_still_be_found_in_the_copy() {
    let shelf = Shelf::new();
    shelf.batch.edit(&["FP-00002".into()], |print| print.note = "Grandad".into()).unwrap();
    shelf.copy().unwrap();
    shelf.batch.remove(&["FP-00002".to_owned()]).unwrap();
    shelf.batch.empty_removed().unwrap();
    shelf.copy().unwrap();
    assert!(shelf.deleted("FP-00002-front.tif").exists());
    assert!(shelf.deleted("FP-00002-back.jpg").exists());
    let log = fs::read_to_string(shelf.deleted("batch.json")).unwrap();
    assert!(log.contains("Grandad"), "its notes are kept with it");
    assert!(!shelf.there(".removed/FP-00002-front.tif").exists());
    assert_eq!(shelf.check(), [""; 0]);

    let all = ["FP-00001".to_owned(), "FP-00003".to_owned()];
    shelf.batch.remove(&all).unwrap();
    shelf.batch.empty_removed().unwrap();
    shelf.archive.delete(&shelf.batch).unwrap();
    shelf.copy().unwrap();
    assert!(shelf.deleted("FP-00003-front.tif").exists());
    assert!(shelf.deleted("batch (2).json").exists());
    assert_eq!(Archive::open(shelf.drive()).unwrap().batches().unwrap().len(), 0);
}

#[test]
fn a_copy_that_was_stopped_finishes_next_time() {
    let shelf = Shelf::new();
    shelf.copy().unwrap();
    // As it might be left: one file half written, one missing, and no log yet.
    fs::remove_file(shelf.there("batch.json")).unwrap();
    fs::remove_file(shelf.there("FP-00003-front.tif")).unwrap();
    fs::write(shelf.there("FP-00003-front.tif.part"), "half").unwrap();
    let done = shelf.copy().unwrap();
    assert_eq!((done.files, done.everything), (1, 6));
    assert!(!shelf.there("FP-00003-front.tif.part").exists());
    assert_eq!(shelf.check(), [""; 0]);
}

#[test]
fn a_copy_inside_the_archive_or_around_it_is_refused() {
    let shelf = Shelf::new();
    for folder in [shelf.archive.root().join("Backup"), shelf.archive.root().to_owned(), shelf.folder.path().to_owned()]
    {
        let refused = copy(&shelf.archive, &Place::Folder(folder), &Stop::default(), &mut |_, _| {});
        assert!(refused.err().unwrap().to_string().contains("inside"));
    }
    assert!(!shelf.archive.root().join("Backup").exists());
}

#[test]
fn a_missing_drive_is_reported_and_nothing_is_made() {
    let shelf = Shelf::new();
    let drive = shelf.folder.path().join("unplugged");
    let place = Place::Folder(drive.join("Photos"));
    let refused = copy(&shelf.archive, &place, &Stop::default(), &mut |_, _| {}).err().unwrap();
    assert!(refused.to_string().contains("drive is plugged in"));
    assert!(check(&shelf.archive, &place).is_err());
    assert!(!drive.exists());
}

#[test]
fn places_are_read_as_people_type_them() {
    assert_eq!(Place::read("/mnt/usb/Photos"), Some(Place::Folder("/mnt/usb/Photos".into())));
    assert_eq!(
        Place::read("server:folder/Photos"),
        Some(Place::Server { host: "server".into(), folder: "folder/Photos".into() })
    );
    for nonsense in ["", "Photos", "server:", "-oProxy:x", "my server:x"] {
        assert_eq!(Place::read(nonsense), None, "{nonsense:?}");
    }
}

/// Stands in for `ssh`: runs the command in a folder that plays the server's home.
const PRETEND_SSH: &str = r#"#!/bin/sh
while :; do
    case "$1" in
        -o | -l) shift 2 ;;
        -*) shift ;;
        *) break ;;
    esac
done
[ "$1" = gone ] && exit 255
shift
cd "$PRETEND_SERVER" && exec sh -c "$*"
"#;

/// Only does anything when run by the test below, with the pretend `ssh` first on its `PATH`.
#[test]
fn server_copy_in_a_child_process() {
    if env::var_os("PRETEND_SERVER").is_none() {
        return;
    }
    let shelf = Shelf::new();
    let server = PathBuf::from(env::var_os("PRETEND_SERVER").unwrap());
    let place = Place::read("home:Nan's \"old\" photos").unwrap();
    let copy_now = || copy(&shelf.archive, &place, &Stop::default(), &mut |_, _| {});
    assert_eq!(copy_now().unwrap().files, 6);
    assert_eq!(check(&shelf.archive, &place).unwrap(), [""; 0]);
    let there = server.join("Nan's \"old\" photos/1 Masters/Nan's blue album");
    assert_eq!(
        fs::read(there.join("FP-00001-front.tif")).unwrap(),
        fs::read(shelf.here("FP-00001-front.tif")).unwrap()
    );
    assert_eq!(copy_now().unwrap().files, 0);

    damage(&there.join("FP-00001-front.tif"));
    assert!(check(&shelf.archive, &place).unwrap()[0].contains("damaged in the copy"));
    shelf.batch.remove(&["FP-00002".to_owned()]).unwrap();
    shelf.batch.empty_removed().unwrap();
    assert_eq!(copy_now().unwrap().files, 1);
    assert_eq!(check(&shelf.archive, &place).unwrap(), [""; 0]);
    let deleted = server.join("Nan's \"old\" photos/Deleted/Nan's blue album");
    assert!(deleted.join("FP-00002-front.tif").exists());

    let far = Place::read("gone:Photos").unwrap();
    let refused = copy(&shelf.archive, &far, &Stop::default(), &mut |_, _| {}).err().unwrap();
    assert!(refused.to_string().contains("Couldn't reach gone"));
    let nowhere = Place::read("home:no drive/Photos").unwrap();
    let refused = copy(&shelf.archive, &nowhere, &Stop::default(), &mut |_, _| {}).err().unwrap();
    assert!(refused.to_string().contains("isn't there on home"));
    assert!(!server.join("no drive").exists());
}

#[test]
fn a_copy_on_a_server_works_the_same_way() {
    let folder = tempfile::tempdir().unwrap();
    let (programs, server) = (folder.path().join("bin"), folder.path().join("server"));
    fs::create_dir_all(&programs).unwrap();
    fs::create_dir_all(&server).unwrap();
    let ssh = programs.join("ssh");
    fs::write(&ssh, PRETEND_SSH).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", programs.display(), env::var("PATH").unwrap());
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "server_copy_in_a_child_process", "--nocapture"])
        .env("PATH", path)
        .env("PRETEND_SERVER", &server)
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_copy_can_be_stopped_and_carries_on_next_time() {
    let shelf = Shelf::new();
    let stop = Stop::default();
    let stopped = copy(&shelf.archive, &shelf.place(), &stop, &mut |_, _| stop.stop());
    assert!(stopped.unwrap_err().to_string().contains("carries on"));
    let rest = shelf.copy().unwrap();
    assert_eq!(rest.files + 1, rest.everything);
}
