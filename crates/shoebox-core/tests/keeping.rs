//! Nothing anyone keeps may be lost, whatever else is going on and whenever the power goes.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use shoebox_core::archive::{Archive, Batch, File, Files, Print};
use tempfile::TempDir;

struct Shelf {
    folder: TempDir,
    archive: Archive,
}

impl Shelf {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let archive = Archive::open(folder.path().join("Family Photos")).unwrap();
        Self { folder, archive }
    }

    fn batch(&self, name: &str) -> Batch {
        self.archive.create(name).unwrap()
    }
}

fn add(batch: &Batch, number: u32, fill: u8) {
    let side = |kind| File { data: vec![fill; 200_000], kind, preview: vec![fill; 10] };
    let mut print = Print::default();
    (print.id, print.note) = (format!("FP-{number:05}"), "Nan, before the war".into());
    batch.save(print, &Files { front: side("tif"), back: Some(side("jpg")) }).unwrap();
}

fn ids(count: u32) -> Vec<String> {
    (1..=count).map(|number| format!("FP-{number:05}")).collect()
}

/// Do something while the archive is read over and over, the way a second copy or a reload does.
fn while_being_read(archive: &Archive, work: impl FnOnce()) {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                archive.batches().unwrap();
            }
        });
        work();
        done.store(true, Ordering::Relaxed);
    });
}

#[test]
fn notes_survive_the_archive_being_read_while_prints_are_saved() {
    let shelf = Shelf::new();
    let batch = shelf.batch("Box 1");
    while_being_read(&shelf.archive, || (1..=40).for_each(|number| add(&batch, number, 1)));
    batch.reread().unwrap();
    let prints = batch.log().prints.clone();
    assert_eq!(prints.len(), 40);
    assert!(prints.iter().all(|print| !print.note.is_empty() && print.back.is_some()));
}

#[test]
fn notes_survive_the_archive_being_read_while_prints_move() {
    let shelf = Shelf::new();
    let (one, two) = (shelf.batch("Box 1"), shelf.batch("Box 2"));
    (1..=20).for_each(|number| add(&one, number, 1));
    while_being_read(&shelf.archive, || {
        for round in 0..20 {
            let (from, to) = if round % 2 == 0 { (&one, &two) } else { (&two, &one) };
            from.give(&ids(20), to).unwrap();
        }
    });
    let batches = shelf.archive.batches().unwrap();
    let prints: Vec<Print> = batches.iter().flat_map(|batch| batch.log().prints.clone()).collect();
    assert_eq!(prints.len(), 20);
    assert!(prints.iter().all(|print| !print.note.is_empty()));
}

#[test]
fn a_folder_from_another_archive_never_replaces_a_scan_with_the_same_number() {
    let (mine, theirs) = (Shelf::new(), Shelf::new());
    let (here, there) = (mine.batch("Mine"), theirs.batch("Auntie Jean"));
    add(&here, 1, 1);
    add(&there, 1, 2);
    let arrived = here.folder().with_file_name("Auntie Jean");
    fs::rename(there.folder(), &arrived).unwrap();

    let (batches, problems) = mine.archive.look().unwrap();

    assert_eq!(batches.len(), 2);
    assert!(problems[0].contains("FP-00001") && problems[0].contains("Bring in photos"), "{problems:?}");
    assert_eq!(fs::read(here.folder().join("FP-00001-front.tif")).unwrap()[0], 1);
    assert_eq!(fs::read(arrived.join("FP-00001-front.tif")).unwrap()[0], 2);
}

#[test]
fn a_new_batch_never_lands_in_a_renamed_one() {
    let shelf = Shelf::new();
    let first = shelf.batch("Box 1");
    first.rename("Wedding").unwrap();
    let second = shelf.batch("Box 1");
    assert_ne!(first.folder(), second.folder());
    assert_eq!(second.log().name, "Box 1");
    assert_eq!(shelf.batch("Box 1").folder(), second.folder());
}

#[test]
fn deleting_a_batch_leaves_files_that_are_not_ours() {
    let shelf = Shelf::new();
    let batch = shelf.batch("Box 1");
    let own = batch.folder().join("wedding.jpg");
    fs::write(&own, b"mine").unwrap();
    assert!(shelf.archive.delete(&batch).unwrap_err().to_string().contains("wedding.jpg"));
    assert!(own.exists() && batch.folder().join("batch.json").exists());
    fs::remove_file(own).unwrap();
    shelf.archive.delete(&batch).unwrap();
    assert!(!batch.folder().exists());
}

#[test]
fn deleting_for_good_can_be_finished_after_a_power_cut() {
    let shelf = Shelf::new();
    let batch = shelf.batch("Box 1");
    (1..=2).for_each(|number| add(&batch, number, 1));
    batch.remove(&ids(2)).unwrap();
    fs::remove_dir_all(batch.folder().join(".removed")).unwrap();
    batch.empty_removed().unwrap();
    assert!(batch.log().removed.is_empty());
    assert_eq!(shelf.archive.next_number().unwrap(), 3);
}

#[test]
fn one_unreadable_batch_does_not_hide_the_rest_or_free_its_numbers() {
    let shelf = Shelf::new();
    let (good, bad) = (shelf.batch("Good"), shelf.batch("Bad"));
    add(&good, 1, 1);
    add(&bad, 2, 1);
    for log in ["batch.json", "batch.before.json"] {
        fs::write(bad.folder().join(log), b"").unwrap();
    }
    let (batches, problems) = shelf.archive.look().unwrap();
    assert_eq!((batches.len(), problems.len()), (1, 1));
    assert_eq!(shelf.archive.next_number().unwrap(), 3);
}

#[test]
fn a_log_cannot_point_outside_its_folder() {
    let shelf = Shelf::new();
    let batch = shelf.batch("Box 1");
    add(&batch, 1, 1);
    let precious = shelf.folder.path().join("precious.tif");
    fs::write(&precious, b"mine").unwrap();
    for log in ["batch.json", "batch.before.json"] {
        let path = batch.folder().join(log);
        let text = fs::read_to_string(&path).unwrap_or_default();
        fs::write(path, text.replace("FP-00001-front.tif", "../../../precious.tif")).unwrap();
    }
    let _ = shelf.archive.batches();
    let _ = batch.remove(&ids(1));
    assert!(precious.exists());
}

#[test]
fn only_one_window_can_have_the_archive_open() {
    let shelf = Shelf::new();
    let held = shelf.archive.hold().unwrap();
    assert!(shelf.archive.hold().is_err());
    drop(held);
    assert!(shelf.archive.hold().is_ok());
}
