//! The git commands the tool runs. They only read.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Output};

/// Whether git ignores the folder `path` and no file in it is committed. False
/// when git can't tell, for example outside of a repository. Fails when git
/// can't run.
pub fn is_ignored(path: &Path) -> Result<bool> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(false);
    };
    let ignored = git(parent, &["check-ignore", "--quiet", "--", name])?;
    let committed = git(parent, &["ls-files", "--", name])?;
    Ok(ignored.status.success() && committed.status.success() && committed.stdout.is_empty())
}

fn git(folder: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        // A repository can come from anywhere, and its config can name programs.
        // Git would run one to fetch a missing file and one to look for changes,
        // also from the config of a bare repository inside a clone.
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "safe.bareRepository=explicit", "-C"])
        .arg(folder)
        .args(args)
        .output()
        .context("cannot run git")
}
