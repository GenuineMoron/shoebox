//! Driver for the Epson FastFoto FF-680W, a photo scanner that feeds stacks of prints and scans
//! both sides in one pass.
//!
//! It asks for what the sensor saw: uncompressed colour with the scanner's own tones. The usual
//! Linux drivers apply a contrast curve made for documents, which turns the darkest and brightest
//! parts of a photo into solid black and white.
//!
//! ```no_run
//! let mut scanner = ff680w::Scanner::open()?;
//! for side in scanner.scan(&ff680w::Settings::default(), &ff680w::Stop::default())? {
//!     let side = side?;
//!     println!("{:?}: {} x {}", side.facing, side.width, side.height);
//! }
//! # Ok::<(), ff680w::Error>(())
//! ```

mod error;
#[doc(hidden)]
#[cfg(feature = "pretend")]
pub mod pretend;
mod protocol;
mod scan;
mod tiles;
mod transport;

pub use error::{Error, Result};
pub use scan::{Facing, Resolution, Scan, Scanner, Settings, Side, Stop};
pub use transport::{Transport, Usb};
