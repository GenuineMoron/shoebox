use std::collections::VecDeque;

use crate::{Error, Result, Transport};

/// A pretend FF-680W that speaks the real one's language, for tests.
#[derive(Default)]
pub struct Pretend {
    /// The header tokens and data of each reply to a request for image data.
    pub images: VecDeque<(Vec<u8>, Vec<u8>)>,
    empty_tray: bool,
    locks_up: bool,
    locked: bool,
    feeding: bool,
    starting_up: usize,
    left_open: bool,
    awaiting: usize,
    outbox: Vec<u8>,
}

pub fn picture(width: usize, height: usize, seed: usize) -> Vec<u8> {
    (0..width * height * 3).map(|i| ((i * 31 + seed) % 251) as u8).collect()
}

fn tiled(rgb: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut sent = Vec::new();
    for top in (0..height).step_by(16) {
        for left in (0..width).step_by(16) {
            for x in left..(left + 16).min(width) {
                for y in top..top + 16 {
                    sent.extend_from_slice(
                        rgb.get((y * width + x) * 3..(y * width + x) * 3 + 3).unwrap_or(&[178, 184, 185]),
                    );
                }
            }
        }
    }
    // Like the real one, it stops when it has sent enough, not when it has finished.
    sent.truncate(width * height * 3);
    sent
}

impl Pretend {
    pub fn with_an_empty_tray() -> Self {
        Self { empty_tray: true, ..Self::default() }
    }

    /// Add one side of a sheet. `end` goes with its last reply, such as `#lftd000`.
    pub fn side(mut self, letter: char, (width, height): (usize, usize), rgb: &[u8], end: &str) -> Self {
        self.images.push_back((Vec::new(), Vec::new()));
        for block in tiled(rgb, width, height).chunks(5000) {
            self.images.push_back((format!("#typIMG{letter}").into_bytes(), block.to_vec()));
        }
        self.images.push_back((format!("#peni{width:07}i{height:07}{end}#typIMG{letter}").into_bytes(), Vec::new()));
        self
    }

    /// Stop the feed, such as with `#errADF PJ  ` for a jam.
    pub fn trouble(mut self, token: &str) -> Self {
        self.images.push_back((token.into(), Vec::new()));
        self
    }

    /// Add a side that is missing some of its data.
    pub fn broken_side(mut self, letter: char, (width, height): (usize, usize)) -> Self {
        self.images.push_back((format!("#typIMG{letter}").into_bytes(), vec![0; 5000]));
        self.images.push_back((format!("#peni{width:07}i{height:07}#typIMG{letter}").into_bytes(), Vec::new()));
        self
    }

    /// Say "busy" this many times when told to start.
    pub fn starting_up(mut self, times: usize) -> Self {
        self.starting_up = times;
        self
    }

    /// Someone's last conversation with it was cut off.
    pub fn left_open(mut self) -> Self {
        self.left_open = true;
        self
    }

    /// After this it says nothing more, whatever it is asked.
    pub fn then_locks_up(mut self) -> Self {
        self.locks_up = true;
        self
    }

    fn reply(&mut self, name: &[u8], header: &[u8], data: &[u8]) {
        let mut reply = [name, format!("x{:07x}", data.len()).as_bytes(), header, &b"#---".repeat(16)].concat();
        reply.truncate(64);
        reply.extend_from_slice(data);
        self.outbox = reply;
    }
}

impl Transport for Pretend {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        assert!(!self.locked, "still talking to a scanner that has locked up");
        if data == b"\x1cX" {
            match self.left_open {
                true => self.reply(b"UNKN", b"", b""),
                false => self.outbox = vec![6],
            }
        } else if self.awaiting > 0 {
            assert_eq!(data.len(), std::mem::take(&mut self.awaiting));
            self.reply(b"PARA", b"#parOK  ", b"");
        } else {
            self.awaiting = usize::from_str_radix(str::from_utf8(&data[5..]).unwrap(), 16).unwrap();
            match &data[..4] {
                b"STAT" if self.empty_tray => self.reply(b"STAT", b"", b"#ERRADF PE  #---"),
                b"TRDT" if self.starting_up > 0 => {
                    self.starting_up -= 1;
                    self.reply(b"TRDT", b"#nrdBUSY", b"");
                }
                b"IMG " if self.locks_up && self.images.is_empty() => self.locked = true,
                b"IMG " => {
                    let (header, data) = self.images.pop_front().expect("asked for more after the end");
                    self.feeding = !header.windows(4).any(|token| token == b"#lft" || token == b"#err");
                    self.reply(b"IMG ", &header, &data);
                }
                b"FIN " if self.feeding => panic!("hung up while the scanner was feeding"),
                name if self.awaiting == 0 => {
                    self.feeding &= name != b"CAN ";
                    self.left_open &= name != b"FIN ";
                    self.reply(name, b"", b"");
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn receive(&mut self, size: usize) -> Result<Vec<u8>> {
        if self.locked {
            return Err(Error::NotResponding);
        }
        // Like a real USB read, one short answer comes whole.
        let size = if self.outbox.len() == 64 { 64 } else { size };
        Ok(self.outbox.drain(..size).collect())
    }
}
