//! What someone scanning would notice, from the scanner to the files on the drive.

use std::fs::{self, File};
use std::sync::Arc;

use ff680w::Scanner;
use ff680w::pretend::Pretend;
use shoebox_core::archive::{Archive, Batch};
use shoebox_core::session::{self, Event, Outcome};
use tempfile::TempDir;
use tiff::decoder::{Decoder, DecodingResult};

const SIZE: (usize, usize) = (908, 608);

/// Something with plenty of tones in it.
fn photo(seed: usize) -> Vec<u8> {
    let (width, height) = SIZE;
    (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                [((x / 3 + seed * 40) % 200) as u8, ((y / 2 + x / 9) % 180) as u8, ((x + y) / 7 % 160) as u8]
            })
        })
        .collect()
}

fn back(written: bool) -> Vec<u8> {
    let mut page = vec![235; SIZE.0 * SIZE.1 * 3];
    if written {
        page[200 * SIZE.0 * 3..206 * SIZE.0 * 3].fill(60);
    }
    page
}

fn feed(prints: &[(Vec<u8>, Vec<u8>)]) -> Pretend {
    prints.iter().enumerate().fold(Pretend::default(), |feed, (place, (back, front))| {
        let end = if place + 1 == prints.len() { "#lftd000" } else { "" };
        feed.side('A', SIZE, back, "").side('B', SIZE, front, end)
    })
}

struct Box {
    _folder: TempDir,
    archive: Archive,
    batch: Arc<Batch>,
}

impl Box {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let archive = Archive::open(folder.path().join("Family Photos")).unwrap();
        let batch = Arc::new(archive.create("Box 1").unwrap());
        Self { _folder: folder, archive, batch }
    }

    fn scan(&self, pretend: Pretend) -> (Vec<String>, Outcome) {
        let (events, incoming) = async_channel::unbounded();
        session::scan(
            move || Scanner::connect(pretend),
            self.archive.clone(),
            self.batch.clone(),
            None,
            Default::default(),
            events,
        );
        let mut saved = Vec::new();
        while let Ok(event) = incoming.recv_blocking() {
            match event {
                Event::Fed(_) => {}
                // It must already be on the drive when we hear about it.
                Event::Saved(print) => {
                    assert!(
                        self.batch.folder().join(&print.front.file).exists()
                            && self.batch.log().prints.iter().any(|other| other.id == print.id)
                    );
                    saved.push(print.id);
                }
                Event::Finished(outcome) => {
                    saved.sort();
                    return (saved, outcome);
                }
            }
        }
        unreachable!("the scan always finishes");
    }

    fn front(&self, id: &str) -> Vec<u8> {
        let file = File::open(self.batch.folder().join(format!("{id}-front.tif"))).unwrap();
        let Ok(DecodingResult::U8(pixels)) = Decoder::new(file).unwrap().read_image() else { panic!("not 8-bit") };
        pixels
    }

    fn ids(&self) -> Vec<String> {
        self.batch.log().prints.iter().map(|print| print.id.clone()).collect()
    }
}

#[test]
fn fronts_are_saved_with_nothing_lost_and_every_file_matches_its_fingerprint() {
    let prints: Vec<_> = (0..5).map(|seed| (back(false), photo(seed))).collect();
    let shelf = Box::new();
    let (saved, outcome) = shelf.scan(feed(&prints));
    assert_eq!(saved, ["FP-00001", "FP-00002", "FP-00003", "FP-00004", "FP-00005"]);
    assert_eq!((outcome.saved, outcome.problem), (5, None));
    for (id, (_, front)) in saved.iter().zip(&prints) {
        assert!(shelf.front(id) == *front, "{id} changed");
    }
    assert_eq!(shelf.batch.problems(), [""; 0]);
}

#[test]
fn a_print_loaded_face_down_ends_up_the_right_way_round() {
    let shelf = Box::new();
    shelf.scan(feed(&[(photo(1), back(true))]));
    assert!(shelf.front("FP-00001") == photo(1));
    assert!(shelf.batch.log().prints[0].warnings[0].contains("face down"));
}

#[test]
fn a_jam_keeps_what_went_through_and_says_what_to_do() {
    let shelf = Box::new();
    let pretend = Pretend::default()
        .side('A', SIZE, &back(false), "")
        .side('B', SIZE, &photo(1), "")
        .side('A', SIZE, &back(false), "")
        .trouble("#errADF PJ  ");
    let (saved, outcome) = shelf.scan(pretend);
    assert_eq!(saved, ["FP-00001"]);
    let problem = outcome.problem.unwrap();
    assert!(
        problem.contains("take the sheet out gently")
            && problem.contains("saved is FP-00001. Put everything after it back")
    );
}

#[test]
fn when_the_scanner_locks_up_it_says_which_print_to_carry_on_from() {
    let shelf = Box::new();
    let pretend = Pretend::default()
        .side('A', SIZE, &back(false), "")
        .side('B', SIZE, &photo(1), "")
        .side('A', SIZE, &back(false), "")
        .side('B', SIZE, &photo(2), "")
        .side('A', SIZE, &back(false), "")
        .then_locks_up();
    let (saved, outcome) = shelf.scan(pretend);
    assert_eq!(saved.len(), 2);
    let problem = outcome.problem.unwrap();
    assert!(problem.contains("Switch it off and on") && problem.contains("saved is FP-00002"), "{problem}");
}

#[test]
fn an_empty_tray_says_so() {
    let (saved, outcome) = Box::new().scan(Pretend::with_an_empty_tray());
    assert_eq!((saved.len(), outcome.problem.as_deref()), (0, Some("The tray is empty.")));
}

#[test]
fn dust_is_found_even_when_its_line_leans_and_says_where_to_wipe() {
    let dusty = |seed| {
        let mut photo: Vec<u8> = photo(seed).iter().map(|value| value / 3).collect();
        for y in 0..SIZE.1 {
            let at = (y * SIZE.0 + 640 + y / 90) * 3;
            photo[at..at + 3].iter_mut().for_each(|value| *value += 20);
        }
        photo
    };
    let shelf = Box::new();
    let (_, outcome) = shelf.scan(feed(&[(back(false), dusty(1)), (back(false), dusty(2)), (back(false), dusty(3))]));
    assert_eq!(outcome.dusty, 3);
    assert_eq!(outcome.wipe, ["the front glass, about 8 mm from its middle"]);
    let (_, outcome) = shelf.scan(feed(&[(back(false), photo(1)), (back(true), photo(2))]));
    assert_eq!(outcome.dusty, 0);
}

#[test]
fn removed_prints_come_back_whole_until_they_are_deleted_for_good() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2)), (back(false), photo(3))]));
    let two = ["FP-00002".to_owned()];
    shelf.batch.remove(&two).unwrap();
    assert_eq!(shelf.ids(), ["FP-00001", "FP-00003"]);
    assert_eq!(shelf.batch.problems(), [""; 0]);
    shelf.batch.restore(&two).unwrap();
    assert_eq!(shelf.ids(), ["FP-00001", "FP-00002", "FP-00003"]);
    assert_eq!(shelf.batch.problems(), [""; 0]);
    shelf.batch.remove(&two).unwrap();
    shelf.batch.empty_removed().unwrap();
    assert!(!shelf.batch.folder().join(".removed/FP-00002-front.tif").exists());
    assert_eq!(shelf.ids(), ["FP-00001", "FP-00003"]);
}

#[test]
fn a_number_is_never_used_twice() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2))]));
    shelf.batch.remove(&shelf.ids()).unwrap();
    assert_eq!(shelf.archive.next_number().unwrap(), 3);
    assert!(shelf.archive.delete(&shelf.batch).is_err(), "it still holds removed prints");
    shelf.batch.empty_removed().unwrap();
    assert_eq!(shelf.archive.next_number().unwrap(), 3);
    shelf.archive.delete(&shelf.batch).unwrap();
    assert_eq!(shelf.archive.next_number().unwrap(), 3);
}

#[test]
fn damage_and_missing_files_are_noticed_and_notes_do_not_touch_the_scans() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2))]));
    shelf.batch.edit(&["FP-00001".into()], |print| print.note = "Nan at Whitstable, about 1985".into()).unwrap();
    let again = &shelf.archive.batches().unwrap()[0];
    assert_eq!(again.log().prints[0].note, "Nan at Whitstable, about 1985");
    assert_eq!(again.problems(), [""; 0]);
    let front = shelf.batch.folder().join("FP-00001-front.tif");
    let mut data = fs::read(&front).unwrap();
    data[5000] ^= 1;
    fs::write(front, data).unwrap();
    fs::remove_file(shelf.batch.folder().join("FP-00002-back.jpg")).unwrap();
    assert_eq!(again.problems(), ["FP-00001-front.tif has changed or is damaged", "FP-00002-back.jpg is missing"]);
}

#[test]
fn prints_move_between_batches_whole_and_a_cut_off_move_is_finished() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2)), (back(false), photo(3))]));
    let other = shelf.archive.create("Holiday").unwrap();
    shelf.batch.give(&["FP-00002".into()], &other).unwrap();
    assert_eq!(shelf.ids(), ["FP-00001", "FP-00003"]);
    assert_eq!(other.log().prints[0].id, "FP-00002");
    assert_eq!((shelf.batch.problems(), other.problems()), (Vec::new(), Vec::new()));
    // The power goes when both logs know the print, but only one of its files has moved.
    let print = shelf.batch.log().prints[0].clone();
    let mut log: serde_json::Value =
        serde_json::from_slice(&fs::read(other.folder().join("batch.json")).unwrap()).unwrap();
    log["prints"].as_array_mut().unwrap().insert(0, serde_json::to_value(&print).unwrap());
    fs::write(other.folder().join("batch.json"), log.to_string()).unwrap();
    fs::rename(shelf.batch.folder().join(&print.front.file), other.folder().join(&print.front.file)).unwrap();
    let batches = shelf.archive.batches().unwrap();
    let homes = batches.iter().filter(|batch| batch.log().prints.iter().any(|other| other.id == print.id)).count();
    assert_eq!(homes, 1);
    assert!(batches.iter().all(|batch| batch.problems().is_empty()));
}

#[test]
fn renaming_a_batch_while_it_is_being_scanned_loses_nothing() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1))]));
    // A second look at the same batch, as a window has while a scan holds the first.
    let window = shelf.archive.batches().unwrap().remove(0);
    shelf.scan(feed(&[(back(false), photo(2)), (back(false), photo(3))]));
    window.rename("Mum's blue box").unwrap();
    shelf.scan(feed(&[(back(false), photo(4))]));
    window.edit(&["FP-00001".into()], |print| print.turn = 1).unwrap();
    let after = shelf.archive.batches().unwrap().remove(0);
    let log = after.log();
    let ids: Vec<_> = log.prints.iter().map(|print| print.id.as_str()).collect();
    assert_eq!(ids, ["FP-00001", "FP-00002", "FP-00003", "FP-00004"]);
    assert_eq!((log.name.as_str(), log.prints[0].turn), ("Mum's blue box", 1));
}

#[test]
fn scans_missing_from_the_list_are_put_back() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2)), (back(false), photo(3))]));
    let list = shelf.batch.folder().join("batch.json");
    let mut log: serde_json::Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    log["prints"].as_array_mut().unwrap().remove(1);
    fs::write(list, log.to_string()).unwrap();
    let after = shelf.archive.batches().unwrap().remove(0);
    let ids: Vec<_> = after.log().prints.iter().map(|print| print.id.clone()).collect();
    assert_eq!(ids, ["FP-00001", "FP-00002", "FP-00003"]);
    assert_eq!(after.problems(), [""; 0]);
    assert!(after.log().prints[1].back.is_some());
}

#[test]
fn a_power_cut_while_a_log_is_being_replaced_loses_nothing_but_the_last_change() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2))]));
    shelf.batch.rename("Blue album").unwrap();
    fs::write(shelf.batch.folder().join("batch.json"), b"{ \"name\": \"Bl").unwrap();
    let again = shelf.archive.batches().unwrap();
    assert_eq!(again[0].log().prints.len(), 2);
    again[0].rename("Blue album").unwrap();
    assert_eq!(shelf.archive.batches().unwrap()[0].log().name, "Blue album");
}

#[test]
fn a_power_cut_while_prints_are_being_removed_is_tidied_up() {
    let shelf = Box::new();
    shelf.scan(feed(&[(back(false), photo(1)), (back(false), photo(2))]));
    let removed = shelf.batch.folder().join(".removed");
    fs::create_dir_all(&removed).unwrap();
    fs::rename(shelf.batch.folder().join("FP-00001-front.tif"), removed.join("FP-00001-front.tif")).unwrap();
    let again = shelf.archive.batches().unwrap().remove(0);
    assert_eq!(again.log().prints.len(), 1);
    assert_eq!(again.log().removed.len(), 1);
    again.restore(&["FP-00001".to_owned()]).unwrap();
    assert_eq!(again.log().prints.len(), 2);
    assert_eq!(again.problems(), [""; 0]);
}

#[test]
fn a_back_left_behind_by_a_power_cut_does_not_get_in_the_way() {
    let shelf = Box::new();
    fs::write(shelf.batch.folder().join("FP-00001-back.jpg"), b"a back whose front never made it").unwrap();
    let (saved, outcome) = shelf.scan(feed(&[(back(false), photo(1))]));
    assert_eq!((saved, outcome.problem), (vec!["FP-00002".to_owned()], None));
}
