//! Works out which way up a photo goes, with a small model that runs on this computer.
//!
//! The model is tinylens/image-orientation-small (Apache-2.0). Without its file, photos simply
//! stay as they were fed.

use std::path::Path;
use std::sync::Mutex;

use image::RgbImage;
use image::imageops::{FilterType, resize};
use ort::session::Session;
use ort::value::Tensor;

const SIZE: u32 = 224;
const SURE: f32 = 0.6;

pub struct Upright {
    session: Mutex<Session>,
}

impl Upright {
    pub fn load(model: &Path) -> Option<Self> {
        let session = Session::builder(&ort::init().build().ok()?)
            .ok()?
            .with_intra_threads(4)
            .ok()?
            .commit_from_file(model)
            .ok()?;
        Some(Self { session: Mutex::new(session) })
    }

    /// The same for a picture on disk.
    pub fn turn_file(&self, picture: &Path) -> u8 {
        image::open(picture).map_or(0, |picture| self.turn(&picture.into_rgb8()))
    }

    /// Quarter turns clockwise that make the photo upright, or 0 when it isn't sure.
    pub fn turn(&self, photo: &RgbImage) -> u8 {
        self.ask(photo).unwrap_or(0)
    }

    fn ask(&self, photo: &RgbImage) -> Option<u8> {
        let scale = SIZE as f32 / photo.width().max(photo.height()) as f32;
        let fit = |length: u32| ((length as f32 * scale).round() as u32).clamp(1, SIZE);
        let small = resize(photo, fit(photo.width()), fit(photo.height()), FilterType::CatmullRom);
        let (left, top) = ((SIZE - small.width()) / 2, (SIZE - small.height()) / 2);
        let area = (SIZE * SIZE) as usize;
        let mut input = vec![128.0 / 255.0; area * 3];
        for (x, y, pixel) in small.enumerate_pixels() {
            let at = ((y + top) * SIZE + x + left) as usize;
            for (channel, &value) in pixel.0.iter().enumerate() {
                input[channel * area + at] = f32::from(value) / 255.0;
            }
        }
        let input = Tensor::from_array(([1usize, 3, SIZE as usize, SIZE as usize], input)).ok()?;
        let mut session = self.session.lock().ok()?;
        let output = session.run(ort::inputs!["pixel_values" => input]).ok()?;
        let (_, chances) = output[0].try_extract_tensor::<f32>().ok()?;
        let (turned, &chance) = chances.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        // The model says how far the photo has been turned clockwise. Undo that.
        (chance >= SURE).then_some(((4 - turned) % 4) as u8)
    }
}
