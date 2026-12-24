//! Reads what a folder contains.

use crate::find::is_build_folder;
use anyhow::{Context, Result};
use jiff::Timestamp;
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Scan {
    /// The newest change of the folder or anything in it. Folders count too:
    /// unpacked files keep old dates, the folder they land in doesn't.
    pub last_change: Timestamp,
    /// Space on the disk. Counts a file with several hard links once, but
    /// cannot see blocks that copies share on btrfs and APFS.
    pub size_bytes: u64,
    /// Every `.git`, except in build output, where SwiftPM keeps its downloads.
    pub git: Vec<PathBuf>,
    /// Device and inode of every file.
    seen: HashSet<(u64, u64)>,
}

impl Scan {
    pub fn of(folder: &Path) -> Result<Scan> {
        let mut scan = Scan::default();
        scan.add(folder, false)
            .with_context(|| format!("cannot read {}", folder.display()))?;
        Ok(scan)
    }

    fn add(&mut self, path: &Path, in_build: bool) -> Result<()> {
        let metadata = match fs::symlink_metadata(path) {
            // Deleted while the tool runs
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        self.last_change = self.last_change.max(metadata.modified()?.try_into()?);
        if self.seen.insert((metadata.dev(), metadata.ino())) {
            self.size_bytes += metadata.blocks() * 512;
        }
        if !in_build && path.ends_with(".git") {
            self.git.push(path.into());
        }
        if metadata.is_dir() {
            self.add_content(path, in_build || is_build_folder(path))?;
        }
        Ok(())
    }

    fn add_content(&mut self, folder: &Path, in_build: bool) -> Result<()> {
        for entry in fs::read_dir(folder)? {
            self.add(&entry?.path(), in_build)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_gone_is_no_error() {
        assert_eq!(
            Scan::of(Path::new("/does/not/exist")).unwrap().size_bytes,
            0
        );
    }
}
