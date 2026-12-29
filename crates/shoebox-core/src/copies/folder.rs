//! A copy in a folder on this computer, usually on another drive.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::{Far, OURS};
use crate::archive::fingerprint;

pub(super) struct Folder {
    root: PathBuf,
}

impl Folder {
    pub(super) fn open(archive: &Path, root: &Path, create: bool) -> io::Result<Self> {
        let (inside, outside) = (resolve(root)?, resolve(archive)?);
        if inside.starts_with(&outside) || outside.starts_with(&inside) {
            return Err(io::Error::other(
                "The copy and your archive can't be inside one another. Choose a folder on another drive.",
            ));
        }
        if !root.is_dir() {
            if !create {
                return Err(io::Error::other(format!(
                    "There is no copy at {}. Plug its drive in, or make the copy first.",
                    root.display()
                )));
            }
            // Only the last folder is made. Making the whole path when a drive is unplugged
            // would quietly put the copy on this computer's own disk.
            fs::create_dir(root).map_err(|error| {
                io::Error::other(format!(
                    "Couldn't use {}. Check that its drive is plugged in and can be written to. ({error})",
                    root.display()
                ))
            })?;
        }
        Ok(Self { root: root.into() })
    }

    /// Make the folders between the copy and a file, but never the copy's own folder.
    fn make_room(&self, path: &str) -> io::Result<PathBuf> {
        let mut folder = self.root.clone();
        let target = self.root.join(path);
        let between = Path::new(path).parent().unwrap_or(Path::new(""));
        for part in between.components() {
            folder.push(part);
            if let Err(error) = fs::create_dir(&folder)
                && error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(explain(error));
            }
        }
        Ok(target)
    }
}

/// Where a path really leads, even if its last folders don't exist yet.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut real = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                real.pop();
            }
            part => {
                real.push(part);
                if let Ok(followed) = real.canonicalize() {
                    real = followed;
                }
            }
        }
    }
    Ok(real)
}

fn explain(error: io::Error) -> io::Error {
    let advice = match error.kind() {
        io::ErrorKind::StorageFull => "The copy's drive is full. Free some space, then copy again.",
        _ => "Couldn't write to the copy. Check its drive is still plugged in.",
    };
    io::Error::new(error.kind(), format!("{advice} ({error})"))
}

impl Far for Folder {
    fn files(&mut self) -> io::Result<HashMap<String, u64>> {
        let mut files = HashMap::new();
        let mut folders: Vec<PathBuf> =
            OURS.iter().map(|folder| self.root.join(folder)).filter(|folder| folder.is_dir()).collect();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file()
                    && let Ok(path) = entry.path().strip_prefix(&self.root)
                {
                    files.insert(path.to_string_lossy().into_owned(), entry.metadata()?.len());
                }
            }
        }
        Ok(files)
    }

    fn fingerprints(&mut self, paths: &[String]) -> io::Result<HashMap<String, String>> {
        Ok(paths.iter().filter_map(|path| Some((path.clone(), fingerprint(&self.root.join(path)).ok()?))).collect())
    }

    fn read(&mut self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(self.root.join(path))
    }

    fn write(&mut self, source: &Path, path: &str) -> io::Result<()> {
        let mut source = fs::File::open(source)?;
        let mut target = fs::File::create(self.make_room(path)?).map_err(explain)?;
        io::copy(&mut source, &mut target).map_err(explain)?;
        target.sync_all().map_err(explain)
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let target = self.make_room(to)?;
        fs::rename(self.root.join(from), &target).map_err(explain)?;
        let folder = target.parent().unwrap_or(&self.root);
        fs::File::open(folder)?.sync_all()
    }

    fn discard(&mut self, path: &str) -> io::Result<()> {
        fs::remove_file(self.root.join(path))
    }
}
