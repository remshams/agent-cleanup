//! Finds the folders the tool may delete.

use crate::git;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Every folder below `root` that holds only build output: Cargo or SwiftPM can
/// write it, git ignores it, and no file in it is committed.
pub fn build_output(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut open = subfolders(root)?;
    while let Some(folder) = open.pop() {
        if is_build_folder(&folder) {
            if git::is_ignored(&folder)? {
                found.push(folder);
            }
        } else if !folder.ends_with(".git") && !folder.ends_with("node_modules") {
            // Agents work in here, so a folder can be gone by now.
            open.extend(subfolders(&folder).unwrap_or_default());
        }
    }
    Ok(found)
}

/// Whether `path` is named like build output and sits next to a manifest of the
/// tool that writes it. The time-tracker scripts put `.build` beside Cargo.toml.
pub fn is_build_folder(path: &Path) -> bool {
    (path.ends_with("target") || path.ends_with(".build"))
        && ["Cargo.toml", "Package.swift"]
            .iter()
            .any(|manifest| path.with_file_name(manifest).is_file())
}

/// The folders directly in `folder`, without symbolic links.
pub fn subfolders(folder: &Path) -> Result<Vec<PathBuf>> {
    let list = || {
        let mut folders = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            }
        }
        Ok::<_, std::io::Error>(folders)
    };
    list().with_context(|| format!("cannot read {}", folder.display()))
}
