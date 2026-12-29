//! Opens Shoebox with a pretend scanner, so you can work on it without the real one.
//!
//! `cargo run --example pretend -- PHOTOS [ARCHIVE]`
//!
//! Every picture in PHOTOS that will open is waiting in the tray, with `name_b.jpg` as the back of `name.jpg`. The
//! prints are kept in ARCHIVE, or in a temporary folder. Your own settings aren't touched.
//!
//! With `--features driver` the window can be worked from a script. `PICK` then names the folders to
//! answer with when it asks for one, with colons between them.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::sleep;
use std::time::Duration;

use ff680w::pretend::Pretend;
use ff680w::{Result, Scanner, Transport};
use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, Task, TaskExt as _, WindowOptions};
use image::imageops::{FilterType, overlay};
use image::{DynamicImage, Rgb, RgbImage};
use shoebox::app::{Problem, Setup, Shoebox};
use shoebox::{config, theme};
use shoebox_core::archive::Archive;
use shoebox_core::{bring, session};

/// The scanner's own colour, which shows round the edge of every print.
const BACKING: Rgb<u8> = Rgb([175, 181, 182]);
const PAPER: Rgb<u8> = Rgb([232, 230, 224]);
const MARGIN: u32 = 30;
/// A 6 inch print at 600 dpi.
const LONGEST: u32 = 3600;

/// Takes about as long over a print as the real one.
struct Slow(Pretend);

impl Transport for Slow {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.0.send(data)
    }

    fn receive(&mut self, size: usize) -> Result<Vec<u8>> {
        if size > 64 {
            sleep(Duration::from_micros(120));
        }
        self.0.receive(size)
    }
}

fn load_tray(photos: &Path) -> Pretend {
    let found = bring::look(photos).unwrap_or_default();
    let open = |picture: &Path| image::open(picture).ok().map(|picture| as_scanned(&picture));
    let prints: Vec<_> =
        found.iter().filter_map(|print| Some((open(&print.picture)?, print.back.as_deref().and_then(open)))).collect();
    let Some(last) = prints.len().checked_sub(1) else {
        return Pretend::with_an_empty_tray();
    };
    prints.into_iter().enumerate().fold(Pretend::default(), |tray, (place, (front, back))| {
        let blank = || as_scanned(&RgbImage::from_pixel(front.width(), front.height(), PAPER).into());
        let back = back.unwrap_or_else(blank);
        let size = |side: &RgbImage| (side.width() as usize, side.height() as usize);
        let end = if place == last { "#lftd000" } else { "" };
        tray.side('A', size(&back), &back, "").side('B', size(&front), &front, end)
    })
}

/// The picture at print size, in the scanner's tones, with a little of its backing round it.
fn as_scanned(picture: &DynamicImage) -> RgbImage {
    let print = picture.resize(LONGEST, LONGEST, FilterType::Triangle).into_rgb8();
    let mut side = RgbImage::from_pixel(print.width() + 2 * MARGIN, print.height() + 2 * MARGIN, BACKING);
    let to_scanner: [u8; 256] = std::array::from_fn(|value| {
        let value = value as f32 / 255.0;
        let light = if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
        (light.powf(1.0 / 1.8) * 255.0).round() as u8
    });
    let print = RgbImage::from_fn(print.width(), print.height(), |x, y| {
        Rgb(print.get_pixel(x, y).0.map(|value| to_scanner[usize::from(value)]))
    });
    overlay(&mut side, &print, i64::from(MARGIN), i64::from(MARGIN));
    side
}

fn main() {
    let mut folders = std::env::args().skip(1).map(PathBuf::from);
    let Some(photos) = folders.next() else {
        eprintln!("Name a folder of pictures to scan: cargo run --example pretend -- PHOTOS [ARCHIVE]");
        std::process::exit(1);
    };
    let archive = folders.next().unwrap_or_else(|| std::env::temp_dir().join("shoebox-pretend"));
    println!("Keeping prints in {}", archive.display());

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        let folders: VecDeque<_> = std::env::split_paths(&std::env::var_os("PICK").unwrap_or_default()).collect();
        let folders = RefCell::new(folders);
        let setup = Setup {
            open: Rc::new(move || Archive::open(&archive).map_err(|error| Problem::Drive(error.to_string()))),
            start: Rc::new(move |archive, batch, upright, stop, events| {
                let photos = photos.clone();
                let open = move || Scanner::connect(Slow(load_tray(&photos)));
                session::scan(open, archive, batch, upright, stop, events);
            }),
            pick_folder: Rc::new(move |_, _| Task::ready(Ok(folders.borrow_mut().pop_front()))),
            use_folder: |_| Err("The pretend scanner keeps to its own folder.".into()),
            eject: || None,
            model: config::model(),
            second_copy: None,
            remember_second_copy: |_| Ok(()),
        };
        gpui_kit::open_window(WindowOptions { ..TitleBar::window_options() }, cx, |window, cx| {
            cx.new(|cx| Shoebox::new(setup, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
