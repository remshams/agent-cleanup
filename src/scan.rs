//! Reads what a folder contains. Never changes it or runs anything in it.

use anyhow::{Context, Result};
use jiff::Timestamp;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Scan {
    /// The newest change of the folder or anything in it.
    pub last_change: Timestamp,
    /// Space on the disk. Counts a file with several hard links once, but
    /// cannot see blocks that copies share on btrfs and APFS.
    pub size_bytes: u64,
    /// A git repository in the folder, if there is one.
    pub repository: Option<PathBuf>,
    /// Device and inode of every file.
    seen: HashSet<(u64, u64)>,
}

impl Scan {
    pub fn of(folder: &Path) -> Result<Scan> {
        let mut scan = Scan::default();
        scan.add(folder)
            .with_context(|| format!("cannot read {}", folder.display()))?;
        Ok(scan)
    }

    fn add(&mut self, path: &Path) -> Result<()> {
        let metadata = match fs::symlink_metadata(path) {
            // Deleted while the tool runs
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        self.last_change = self.last_change.max(last_change(&metadata)?);
        if self.seen.insert((metadata.dev(), metadata.ino())) {
            self.size_bytes += metadata.blocks() * 512;
        }
        if self.repository.is_none() && is_repository(path) && !is_swiftpm_download(path) {
            self.repository = Some(path.into());
        }
        if metadata.is_dir() {
            self.add_content(path)?;
        }
        Ok(())
    }

    fn add_content(&mut self, folder: &Path) -> Result<()> {
        for entry in fs::read_dir(folder)? {
            self.add(&entry?.path())?;
        }
        Ok(())
    }
}

/// Copies and unpacked files keep their old modification time. The status
/// change time, which programs can't set, shows when they arrived.
fn last_change(metadata: &Metadata) -> Result<Timestamp> {
    let modified = metadata.modified()?.try_into()?;
    Ok(Timestamp::from_second(metadata.ctime())?.max(modified))
}

/// Whether `path` is the `.git` of a clone, worktree or submodule, or a bare
/// repository.
fn is_repository(path: &Path) -> bool {
    path.ends_with(".git")
        || (path.join("HEAD").is_file()
            && path.join("objects").is_dir()
            && path.join("refs").is_dir())
}

/// Whether the repository `path` is a dependency that SwiftPM downloaded to
/// `<build folder>/checkouts/<name>/.git` or `<build folder>/repositories/<name>`.
fn is_swiftpm_download(path: &Path) -> bool {
    let is_download = |folder: &Path| {
        (folder.ends_with("checkouts") || folder.ends_with("repositories"))
            && (folder.with_file_name("workspace-state.json").is_file()
                || folder.iter().any(|name| name == ".build"))
    };
    path.ancestors().skip(1).take(2).any(is_download)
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
