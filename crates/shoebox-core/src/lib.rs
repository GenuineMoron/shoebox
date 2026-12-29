//! Everything Shoebox does apart from its window.
//!
//! - [`session`] feeds a stack and saves each print as it comes through.
//! - [`archive`] keeps the files: numbered, logged, checked and never overwritten.
//! - [`finish`] makes copies to share, and [`when`] reads the dates people write.
//! - [`copies`] keeps a second copy somewhere else, and [`bring`] takes in other people's photos.

pub mod archive;
pub mod bring;
mod checks;
pub mod copies;
mod develop;
pub mod finish;
mod picture;
pub mod profile;
pub mod session;
pub mod upright;
pub mod when;
