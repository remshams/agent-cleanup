//! Command-line arguments.

use crate::plan::Selection;
use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use jiff::{SignedDuration, Timestamp};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Delete what coding agents leave behind outside of worktrees: build output
/// that nobody built for a while, and temporary folders nobody uses anymore.
///
/// Run `plan` to preview, then `apply` with the paths to delete, or `apply`
/// without paths to delete every candidate. Both print JSON.
#[derive(Debug, Parser)]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List inactive folders and whether they can be deleted.
    Plan(SelectionArgs),
    /// Delete the given folders, or every candidate, if they still qualify.
    Apply {
        #[command(flatten)]
        selection: SelectionArgs,
        /// Folders from `plan`. Without paths, every candidate.
        paths: Vec<PathBuf>,
    },
}

#[derive(Debug, Args)]
pub struct SelectionArgs {
    /// Minimum time without a change, as days or hours: 4d, 36h.
    #[arg(long, default_value = "4d", value_parser = parse_age)]
    older_than: SignedDuration,
    /// Folder to search for build output. Repeatable. Replaces the defaults:
    /// ~/Work, ~/coding and ~/.t3/worktrees.
    #[arg(long = "code-dir")]
    code_dirs: Vec<PathBuf>,
    /// Folder whose subfolders are temporary. Repeatable. Replaces the
    /// defaults: /tmp/claude-<user id> and ~/.cache/agent-tmp.
    #[arg(long = "scratch-dir")]
    scratch_dirs: Vec<PathBuf>,
}

impl SelectionArgs {
    pub fn selection(self) -> Result<Selection> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        let user = fs::metadata(&home).context("cannot read HOME")?.uid();
        Ok(Selection {
            cutoff: Timestamp::now() - self.older_than,
            code_dirs: folders(
                self.code_dirs,
                [
                    home.join("Work"),
                    home.join("coding"),
                    home.join(".t3/worktrees"),
                ],
            )?,
            scratch_dirs: folders(
                self.scratch_dirs,
                [
                    PathBuf::from(format!("/tmp/claude-{user}")),
                    home.join(".cache/agent-tmp"),
                ],
            )?,
        })
    }
}

/// The given folders, which must exist, or the defaults that do. Canonical, so
/// they compare with the paths of processes: /tmp is a link on macOS.
fn folders<const N: usize>(given: Vec<PathBuf>, defaults: [PathBuf; N]) -> Result<Vec<PathBuf>> {
    if given.is_empty() {
        return Ok(defaults
            .iter()
            .filter_map(|folder| folder.canonicalize().ok())
            .collect());
    }
    given
        .iter()
        .map(|folder| {
            folder
                .canonicalize()
                .with_context(|| format!("cannot open {}", folder.display()))
        })
        .collect()
}

fn parse_age(value: &str) -> Result<SignedDuration, String> {
    let invalid = || format!("expected a number followed by d or h, got {value:?}");
    let (number, hours) = if let Some(days) = value.strip_suffix('d') {
        (days, 24)
    } else {
        (value.strip_suffix('h').ok_or_else(invalid)?, 1)
    };
    let number: u16 = number.parse().map_err(|_| invalid())?;
    Ok(SignedDuration::from_hours(i64::from(number) * hours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_days_and_hours() {
        assert_eq!(parse_age("4d"), Ok(SignedDuration::from_hours(96)));
        assert_eq!(parse_age("36h"), Ok(SignedDuration::from_hours(36)));
    }

    #[test]
    fn rejects_other_formats() {
        for value in ["", "4", "d", "4w", "-4d", "1.5d", "4ü"] {
            assert!(parse_age(value).is_err(), "{value:?} should be rejected");
        }
    }
}
