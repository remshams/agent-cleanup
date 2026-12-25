//! Decides which folders may be deleted.

use crate::find;
use crate::scan::Scan;
use anyhow::{Context, Result};
use jiff::Timestamp;
use serde::{Serialize, Serializer};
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
    #[serde(serialize_with = "readable")]
    pub path: PathBuf,
    pub kind: Kind,
    pub status: Status,
    /// Why the folder is skipped.
    pub reason: Option<String>,
    pub last_change: Option<Timestamp>,
    pub size_bytes: u64,
}

#[derive(Debug, Serialize)]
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

/// Prints a path even when its name is not UTF-8.
pub fn readable<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&path.display())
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

/// Checks one folder. `used` are the paths that processes use.
pub fn assess(path: PathBuf, kind: Kind, cutoff: Timestamp, used: &[PathBuf]) -> Folder {
    let scan = Scan::of(&path);
    let (status, reason) = match &scan {
        Err(error) => (Status::Skipped, Some(format!("{error:#}"))),
        Ok(scan) if scan.last_change > cutoff => (Status::Recent, None),
        Ok(scan) => match reason_to_keep(&path, scan, used) {
            None => (Status::Candidate, None),
            reason => (Status::Skipped, reason),
        },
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

fn reason_to_keep(path: &Path, scan: &Scan, used: &[PathBuf]) -> Option<String> {
    if used.iter().any(|used| used.starts_with(path)) {
        return Some("a running process uses it".into());
    }
    let repository = scan.repository.as_ref()?;
    Some(format!(
        "contains a git repository: {}",
        repository.display()
    ))
}

/// The program and the working folder of every process of this user.
pub fn used_paths() -> Result<Vec<PathBuf>> {
    let mut system = System::new().context("cannot list processes")?;
    let details = ProcessRefreshKind::nothing()
        .with_exe(UpdateKind::Always)
        .with_cwd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, details);
    let mut used = Vec::new();
    for process in system.processes().values() {
        used.extend(process.exe().map(PathBuf::from));
        used.extend(process.cwd().map(PathBuf::from));
        #[cfg(target_os = "macos")]
        used.extend(real_program(process.pid().as_u32()));
    }
    Ok(used)
}

/// The absolute path of a program. On macOS `Process::exe` returns the path it was
/// started with, which can be relative, as with `cargo run`, or contain links.
#[cfg(target_os = "macos")]
fn real_program(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as the size passed with it.
    let length = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            path.as_mut_ptr().cast(),
            path.len() as u32,
        )
    };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(std::ffi::OsString::from_vec(path).into())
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
