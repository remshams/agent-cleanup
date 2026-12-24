//! Decides which folders may be deleted.

use crate::scan::Scan;
use crate::{find, git};
use anyhow::{Context, Result};
use jiff::Timestamp;
use serde::Serialize;
use std::path::{Path, PathBuf};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub struct Selection {
    /// Folders changed after this are recent.
    pub cutoff: Timestamp,
    pub code_dirs: Vec<PathBuf>,
    pub scratch_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Output of Cargo or SwiftPM. The next build writes it again.
    Build,
    /// A temporary folder of an agent.
    Scratch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Inactive and safe to delete.
    Candidate,
    /// Inactive, but in use, or deleting it could lose work.
    Skipped,
    /// Changed after the cutoff.
    Recent,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: PathBuf,
    pub kind: Kind,
    pub status: Status,
    /// Why the folder is skipped.
    pub reason: Option<String>,
    pub last_change: Option<Timestamp>,
    pub size_bytes: u64,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Total {
    pub folders: usize,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub cutoff: Timestamp,
    pub candidates: Total,
    pub skipped: Total,
    pub recent: Total,
    /// Largest first. Printed without the recent ones.
    pub folders: Vec<Folder>,
}

impl Plan {
    pub fn build(selection: &Selection) -> Result<Plan> {
        let mut found = Vec::new();
        for dir in &selection.code_dirs {
            found.extend(
                find::build_output(dir)?
                    .into_iter()
                    .map(|p| (p, Kind::Build)),
            );
        }
        for dir in &selection.scratch_dirs {
            found.extend(
                find::subfolders(dir)?
                    .into_iter()
                    .map(|p| (p, Kind::Scratch)),
            );
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|a, b| a.0 == b.0);
        let used = used_paths()?;
        let mut folders: Vec<Folder> = found
            .into_iter()
            .map(|(path, kind)| assess(path, kind, selection.cutoff, &used))
            .collect();
        folders.sort_by_key(|folder| std::cmp::Reverse(folder.size_bytes));
        let total = |status| {
            let matching = folders.iter().filter(|folder| folder.status == status);
            Total {
                folders: matching.clone().count(),
                bytes: matching.map(|folder| folder.size_bytes).sum(),
            }
        };
        Ok(Plan {
            cutoff: selection.cutoff,
            candidates: total(Status::Candidate),
            skipped: total(Status::Skipped),
            recent: total(Status::Recent),
            folders,
        })
    }

    pub fn without_recent(mut self) -> Plan {
        self.folders.retain(|f| f.status != Status::Recent);
        self
    }
}

fn assess(path: PathBuf, kind: Kind, cutoff: Timestamp, used: &[PathBuf]) -> Folder {
    let scan = Scan::of(&path);
    let (status, reason) = match &scan {
        Ok(scan) if scan.last_change > cutoff => (Status::Recent, None),
        Ok(scan) => match reason_to_keep(&path, kind, scan, used) {
            Ok(None) => (Status::Candidate, None),
            Ok(reason) => (Status::Skipped, reason),
            Err(error) => (Status::Skipped, Some(format!("{error:#}"))),
        },
        Err(error) => (Status::Skipped, Some(format!("{error:#}"))),
    };
    let scan = scan.ok();
    Folder {
        path,
        kind,
        status,
        reason,
        last_change: scan.as_ref().map(|scan| scan.last_change),
        size_bytes: scan.map_or(0, |scan| scan.size_bytes),
    }
}

fn reason_to_keep(
    path: &Path,
    kind: Kind,
    scan: &Scan,
    used: &[PathBuf],
) -> Result<Option<String>> {
    if used.iter().any(|used| used.starts_with(path)) {
        return Ok(Some("a running process uses it".into()));
    }
    if kind == Kind::Build {
        return Ok(None);
    }
    for git in &scan.git {
        let repository = git.parent().unwrap_or(path);
        let reason = if git.is_dir() {
            git::unsaved_work(repository)?
        } else {
            Some("a linked worktree, which t3-worktree-cleanup handles")
        };
        if let Some(reason) = reason {
            return Ok(Some(format!("{}: {reason}", repository.display())));
        }
    }
    Ok(None)
}

/// The program and the working folder of every process of this user.
fn used_paths() -> Result<Vec<PathBuf>> {
    let mut system = System::new().context("cannot list processes")?;
    let details = ProcessRefreshKind::nothing()
        .with_exe(UpdateKind::Always)
        .with_cwd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, details);
    Ok(system
        .processes()
        .values()
        .flat_map(|process| [process.exe(), process.cwd()])
        .flatten()
        .map(PathBuf::from)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_exactly_at_the_cutoff_is_old() {
        let folder = tempfile::TempDir::new().unwrap();
        let cutoff = Scan::of(folder.path()).unwrap().last_change;
        let folder = assess(folder.path().into(), Kind::Scratch, cutoff, &[]);
        assert_eq!(folder.status, Status::Candidate);
    }
}
