//! Loads pictures in the background and keeps the recent ones, so scrolling never waits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Context, RenderImage};
use image::imageops::{rotate90, rotate180, rotate270, thumbnail};
use image::{Frame, ImageReader, RgbImage, RgbaImage};

use shoebox_core::profile;

/// How much memory pictures may take, in bytes: several screens of small ones and a few dozen large.
const KEEP: usize = 400_000_000;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    turn: u8,
    size: u32,
}

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

impl Picture {
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

#[derive(Clone)]
pub enum Look {
    Loading,
    Ready(Picture),
    /// The file is missing or isn't a picture any more.
    Broken,
}

struct Kept {
    look: Look,
    /// When it was last on screen, counted in looks.
    used: u64,
}

#[derive(Default)]
pub struct Pictures {
    kept: HashMap<Key, Kept>,
    looks: u64,
}

impl Pictures {
    /// The picture if it's ready. Otherwise it starts loading, and the view redraws when it lands.
    pub fn get<V: 'static>(
        &mut self,
        path: &Path,
        turn: u8,
        size: u32,
        find: fn(&mut V) -> &mut Pictures,
        cx: &mut Context<V>,
    ) -> Look {
        self.looks += 1;
        let (key, used) = (Key { path: path.into(), turn, size }, self.looks);
        if let Some(kept) = self.kept.get_mut(&key) {
            kept.used = used;
            return kept.look.clone();
        }
        self.kept.insert(key.clone(), Kept { look: Look::Loading, used });
        let work = cx.background_executor().spawn({
            let key = key.clone();
            async move { load(&key) }
        });
        cx.spawn(async move |view, cx| {
            let picture = work.await;
            let _ = view.update(cx, |view, cx| {
                let pictures = find(view);
                if let Some(kept) = pictures.kept.get_mut(&key) {
                    kept.look = picture.map_or(Look::Broken, Look::Ready);
                    let old = pictures.make_room();
                    old.into_iter().for_each(|image| cx.drop_image(image, None));
                    cx.notify();
                }
            });
        })
        .detach();
        Look::Loading
    }

    /// Let go of the pictures that have been out of sight the longest.
    fn make_room(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = |(key, kept): (&Key, &Kept)| match &kept.look {
            Look::Ready(picture) => Some((kept.used, picture.bytes(), key.clone())),
            _ => None,
        };
        let mut ready: Vec<_> = self.kept.iter().filter_map(ready).collect();
        let mut held: usize = ready.iter().map(|(_, bytes, _)| bytes).sum();
        if held <= KEEP {
            return Vec::new();
        }
        ready.sort_by_key(|(used, ..)| *used);
        let mut old = Vec::new();
        for (_, bytes, key) in ready {
            if held <= KEEP {
                break;
            }
            held -= bytes;
            if let Some(Kept { look: Look::Ready(picture), .. }) = self.kept.remove(&key) {
                old.push(picture.image);
            }
        }
        old
    }
}

fn load(key: &Key) -> Option<Picture> {
    let full = ImageReader::open(&key.path).ok()?.decode().ok()?.into_rgb8();
    let scale = (key.size as f32 / full.width().max(full.height()) as f32).min(1.0);
    let mut small = thumbnail(&full, (full.width() as f32 * scale) as u32, (full.height() as f32 * scale) as u32);
    let is_preview = key.path.parent().is_some_and(|folder| folder.ends_with(".previews"));
    if !is_preview {
        let tones = profile::screen_tones();
        small.iter_mut().for_each(|value| *value = tones[usize::from(*value)]);
    }
    let turned: RgbImage = match key.turn % 4 {
        1 => rotate90(&small),
        2 => rotate180(&small),
        3 => rotate270(&small),
        _ => small,
    };
    let (width, height) = turned.dimensions();
    // GPUI wants blue first.
    let bgra = turned.pixels().flat_map(|pixel| [pixel[2], pixel[1], pixel[0], 255]).collect();
    let frame = Frame::new(RgbaImage::from_raw(width, height, bgra)?);
    Some(Picture { image: Arc::new(RenderImage::new(vec![frame])), width: width as f32, height: height as f32 })
}
