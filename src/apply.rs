//! Deletes the folders that qualify.

use crate::plan::{Folder, Plan, Status, assess, readable, used_paths};
use jiff::Timestamp;
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MISSING: &str = "does not exist";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OutcomeStatus {
    Deleted,
    Skipped,
    Failed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    #[serde(serialize_with = "readable")]
    pub path: PathBuf,
    pub status: OutcomeStatus,
    pub reason: Option<String>,
    pub size_bytes: u64,
}

impl Outcome {
    pub fn is_failure(&self) -> bool {
        self.status == OutcomeStatus::Failed
    }
}

/// Deletes `paths`, or without paths every candidate.
pub fn apply(plan: &Plan, paths: &[PathBuf]) -> Vec<Outcome> {
    if paths.is_empty() {
        let inactive = plan.folders.iter().filter(|f| f.status != Status::Recent);
        return inactive.map(|f| delete(f, plan.cutoff)).collect();
    }
    paths.iter().map(|path| delete_path(plan, path)).collect()
}

fn delete_path(plan: &Plan, path: &Path) -> Outcome {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.into());
    if let Some(folder) = plan.folders.iter().find(|folder| folder.path == canonical) {
        return delete(folder, plan.cutoff);
    }
    let (status, reason) = if path.symlink_metadata().is_ok() {
        (OutcomeStatus::Failed, "not a folder this tool looks after")
    } else {
        (OutcomeStatus::Skipped, MISSING)
    };
    Outcome {
        path: path.into(),
        status,
        reason: Some(reason.into()),
        size_bytes: 0,
    }
}

/// Checks the folder again right before deleting it, because agents keep working
/// while the tool reads and deletes other folders.
fn delete(planned: &Folder, cutoff: Timestamp) -> Outcome {
    let outcome = |status, reason, size_bytes| Outcome {
        path: planned.path.clone(),
        status,
        reason,
        size_bytes,
    };
    let used = match used_paths() {
        Ok(used) => used,
        Err(error) => return outcome(OutcomeStatus::Failed, Some(format!("{error:#}")), 0),
    };
    let folder = assess(planned.path.clone(), planned.kind, cutoff, &used);
    let (status, reason) = match folder.status {
        Status::Recent => (
            OutcomeStatus::Skipped,
            Some("changed after the cutoff".into()),
        ),
        Status::Skipped => (OutcomeStatus::Skipped, folder.reason),
        Status::Candidate => match fs::remove_dir_all(&folder.path) {
            Ok(()) => (OutcomeStatus::Deleted, None),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                (OutcomeStatus::Skipped, Some(MISSING.into()))
            }
            Err(error) => (OutcomeStatus::Failed, Some(error.to_string())),
        },
    };
    outcome(status, reason, folder.size_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Kind;
    use jiff::SignedDuration;

    /// A folder that was a candidate when the plan was made
    fn planned(path: PathBuf) -> Folder {
        Folder {
            path,
            kind: Kind::Scratch,
            status: Status::Candidate,
            reason: None,
            last_change: None,
            size_bytes: 0,
        }
    }

    #[test]
    fn keeps_a_folder_that_changed_since_the_plan() {
        let folder = tempfile::TempDir::new().unwrap();
        let cutoff = Timestamp::now() - SignedDuration::from_hours(1);
        let outcome = delete(&planned(folder.path().into()), cutoff);
        assert_eq!(outcome.status, OutcomeStatus::Skipped);
        assert!(folder.path().exists());
    }

    #[test]
    fn a_folder_that_is_gone_is_no_failure() {
        let outcome = delete(&planned("/does/not/exist".into()), Timestamp::now());
        assert_eq!(outcome.status, OutcomeStatus::Skipped);
        assert_eq!(outcome.reason.as_deref(), Some(MISSING));
    }
}
