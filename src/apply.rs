//! Deletes the folders that qualify.

use crate::plan::{Folder, Plan, Status};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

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
        return inactive.map(delete).collect();
    }
    paths.iter().map(|path| delete_path(plan, path)).collect()
}

fn delete_path(plan: &Plan, path: &Path) -> Outcome {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.into());
    match plan.folders.iter().find(|folder| folder.path == canonical) {
        Some(folder) => delete(folder),
        None => Outcome {
            path: path.into(),
            status: OutcomeStatus::Failed,
            reason: Some("not a folder this tool looks after".into()),
            size_bytes: 0,
        },
    }
}

fn delete(folder: &Folder) -> Outcome {
    let (status, reason) = match folder.status {
        Status::Recent => (
            OutcomeStatus::Skipped,
            Some("changed after the cutoff".into()),
        ),
        Status::Skipped => (OutcomeStatus::Skipped, folder.reason.clone()),
        Status::Candidate => match fs::remove_dir_all(&folder.path) {
            Ok(()) => (OutcomeStatus::Deleted, None),
            Err(error) => (OutcomeStatus::Failed, Some(error.to_string())),
        },
    };
    Outcome {
        path: folder.path.clone(),
        status,
        reason,
        size_bytes: folder.size_bytes,
    }
}
