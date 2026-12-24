//! The git commands the tool runs. All of them only read.

use anyhow::{Result, bail};
use std::path::Path;
use std::process::{Command, Output};

fn output(folder: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new("git")
        // Without this, `git status` writes the index, and the folder looks used.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        // A repository in a temporary folder can come from anywhere, and this
        // setting names a program that git runs.
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(folder)
        .args(args)
        .output()?)
}

fn read(folder: &Path, args: &[&str]) -> Result<String> {
    let output = output(folder, args)?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Whether git ignores the folder `path` and no file in it is committed. False
/// outside of a repository. Fails when git can't run.
pub fn is_ignored(path: &Path) -> Result<bool> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(false);
    };
    let ignored = output(parent, &["check-ignore", "--quiet", "--", name])?;
    Ok(ignored.status.success() && read(parent, &["ls-files", "--", name])?.is_empty())
}

/// Why deleting the repository in `folder` would lose work.
pub fn unsaved_work(folder: &Path) -> Result<Option<&'static str>> {
    let status = [
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ];
    if !read(folder, &status)?.is_empty() {
        return Ok(Some("uncommitted changes"));
    }
    if !read(folder, &["stash", "list"])?.is_empty() {
        return Ok(Some("stashed changes"));
    }
    let mut unpushed = vec!["rev-list", "--max-count=1", "--branches"];
    // HEAD names no commit in a new repository.
    if read(folder, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok() {
        unpushed.push("HEAD");
    }
    unpushed.extend(["--not", "--remotes"]);
    Ok((!read(folder, &unpushed)?.is_empty()).then_some("commits that are on no remote"))
}
