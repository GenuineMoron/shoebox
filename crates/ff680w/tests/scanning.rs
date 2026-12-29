//! Scans with a pretend scanner.

use ff680w::pretend::{Pretend, picture};
use ff680w::{Error, Facing, Scanner, Settings, Stop};

#[test]
fn both_sides_of_every_sheet_arrive_exactly_as_sent() {
    let pretend = Pretend::default()
        .side('A', (52, 35), &picture(52, 35, 1), "")
        .side('B', (48, 32), &picture(48, 32, 2), "")
        .side('A', (17, 16), &picture(17, 16, 3), "")
        .side('B', (50, 33), &picture(50, 33, 4), "#lftd000");
    let mut scanner = Scanner::connect(pretend).unwrap();
    let sides: Vec<_> =
        scanner.scan(&Settings::default(), &Stop::default()).unwrap().map(|side| side.unwrap()).collect();
    let order: Vec<_> = sides.iter().map(|side| (side.sheet, side.facing)).collect();
    assert_eq!(order, [(0, Facing::Down), (0, Facing::Up), (1, Facing::Down), (1, Facing::Up)]);
    for (side, (size, seed)) in sides.iter().zip([((52, 35), 1), ((48, 32), 2), ((17, 16), 3), ((50, 33), 4)]) {
        let whole = size.1 - size.1 % 16;
        assert_eq!((side.width, side.height), (size.0, whole));
        assert!(side.rgb == picture(size.0, size.1, seed)[..size.0 * whole * 3]);
    }
}

#[test]
fn a_jam_keeps_the_sides_that_went_through() {
    let pretend = Pretend::default()
        .side('A', (20, 20), &picture(20, 20, 1), "")
        .side('B', (20, 20), &picture(20, 20, 2), "")
        .trouble("#errADF PJ  ");
    let mut scanner = Scanner::connect(pretend).unwrap();
    let results: Vec<_> = scanner.scan(&Settings::default(), &Stop::default()).unwrap().collect();
    assert_eq!(results.len(), 3);
    assert!(results[0].is_ok() && results[1].is_ok());
    assert_eq!(results[2].as_ref().err(), Some(&Error::Jam));
}

#[test]
fn an_empty_tray_is_reported_before_anything_moves() {
    let mut scanner = Scanner::connect(Pretend::with_an_empty_tray()).unwrap();
    assert_eq!(scanner.scan(&Settings::default(), &Stop::default()).err(), Some(Error::TrayEmpty));
}

#[test]
fn stopping_keeps_the_sides_that_went_through() {
    let pretend = Pretend::default()
        .side('A', (20, 20), &picture(20, 20, 1), "")
        .side('B', (20, 20), &picture(20, 20, 2), "")
        .side('A', (20, 20), &picture(20, 20, 3), "");
    let mut scanner = Scanner::connect(pretend).unwrap();
    let stop = Stop::default();
    let mut sides = scanner.scan(&Settings::default(), &stop).unwrap();
    assert!(sides.next().unwrap().is_ok() && sides.next().unwrap().is_ok());
    stop.stop();
    assert_eq!(sides.next().unwrap().err(), Some(Error::Stopped));
    assert!(sides.next().is_none());
}

#[test]
fn a_scanner_that_locks_up_is_left_alone_and_its_sides_are_kept() {
    let pretend = Pretend::default().side('A', (20, 20), &picture(20, 20, 1), "").then_locks_up();
    let mut scanner = Scanner::connect(pretend).unwrap();
    let results: Vec<_> = scanner.scan(&Settings::default(), &Stop::default()).unwrap().collect();
    assert!(results[0].is_ok());
    assert_eq!(results[1].as_ref().err(), Some(&Error::NotResponding));
}

#[test]
fn a_broken_side_stops_the_feed_before_hanging_up() {
    let pretend = Pretend::default().broken_side('A', (20, 20)).side('B', (20, 20), &picture(20, 20, 2), "");
    let mut scanner = Scanner::connect(pretend).unwrap();
    let results: Vec<_> = scanner.scan(&Settings::default(), &Stop::default()).unwrap().collect();
    assert_eq!(results[0].as_ref().err(), Some(&Error::Garbled));
}

#[test]
fn it_waits_for_a_scanner_that_has_just_been_switched_on() {
    let pretend = Pretend::default().starting_up(2).side('A', (20, 20), &picture(20, 20, 1), "#lftd000");
    let mut scanner = Scanner::connect(pretend).unwrap();
    let results: Vec<_> = scanner.scan(&Settings::default(), &Stop::default()).unwrap().collect();
    assert!(results.len() == 1 && results[0].is_ok());
}

#[test]
fn a_conversation_that_was_cut_off_does_not_keep_the_scanner_busy() {
    let pretend = Pretend::default().left_open().side('A', (20, 20), &picture(20, 20, 1), "#lftd000");
    let mut scanner = Scanner::connect(pretend).unwrap();
    assert_eq!(scanner.scan(&Settings::default(), &Stop::default()).unwrap().count(), 1);
}
