//! Runs the program on temporary folders. Never touches the real ones.

use proptest::prelude::*;
use serde_json::Value;
use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

const HOUR: u64 = 60 * 60;
const OLD: u64 = 5 * 24 * HOUR;

/// A home folder with the default folders in it.
struct Home {
    dir: TempDir,
    root: PathBuf,
}

impl Home {
    fn new() -> Home {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("Work")).unwrap();
        fs::create_dir_all(root.join(".cache/agent-tmp")).unwrap();
        Home { dir, root }
    }

    fn write(&self, path: &str) -> PathBuf {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "content").unwrap();
        path
    }

    /// A git repository with a manifest, ignored build output and one commit.
    fn project(&self, path: &str) -> PathBuf {
        self.write(&format!("{path}/Cargo.toml"));
        self.write(&format!("{path}/target/debug/program"));
        let repository = self.root.join(path);
        fs::write(repository.join(".gitignore"), "target\n.build\n").unwrap();
        git(&repository, &["init", "--quiet", "--initial-branch=work"]);
        commit(&repository);
        repository
    }

    /// Runs the program with the temporary folder as home and as the only
    /// place for temporary folders.
    fn run(&self, args: &[&str]) -> (i32, Value) {
        let scratch = self.root.join(".cache/agent-tmp");
        let output = Command::new(env!("CARGO_BIN_EXE_agent-cleanup"))
            .args([args[0], "--scratch-dir"])
            .arg(scratch)
            .args(&args[1..])
            .env("HOME", self.dir.path())
            .output()
            .unwrap();
        let json = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code().unwrap(), json)
    }

    /// Status and reason of the only inactive folder.
    fn only(&self) -> (String, String) {
        let (code, plan) = self.run(&["plan"]);
        assert_eq!(code, 0);
        let folders = plan["folders"].as_array().unwrap();
        assert_eq!(folders.len(), 1, "{plan:#}");
        let text = |key: &str| folders[0][key].as_str().unwrap_or_default().to_string();
        (text("status"), text("reason"))
    }
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn commit(repository: &Path) {
    git(repository, &["add", "."]);
    git(repository, &["commit", "--quiet", "--message", "change"]);
}

/// Sets the last change of `path` and everything in it to `seconds` ago.
fn age(path: &Path, seconds: u64) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            age(&entry.unwrap().path(), seconds);
        }
    }
    if !path.is_symlink() {
        let time = SystemTime::now() - Duration::from_secs(seconds);
        File::open(path).unwrap().set_modified(time).unwrap();
    }
}

#[test]
fn deletes_old_build_output_and_keeps_the_project() {
    let home = Home::new();
    let project = home.project("Work/demo");
    fs::write(project.join("unsaved"), "work").unwrap();
    home.write("Work/demo/.build/style/tool");
    age(&project, OLD);

    let (code, outcomes) = home.run(&["apply"]);

    assert_eq!(code, 0);
    assert_eq!(outcomes.as_array().unwrap().len(), 2);
    assert_eq!(outcomes[0]["status"], "deleted");
    assert!(!project.join("target").exists());
    assert!(!project.join(".build").exists());
    assert!(project.join("unsaved").exists());
}

#[test]
fn finds_build_output_in_worktrees_that_other_cleanups_keep() {
    let home = Home::new();
    let project = home.project(".t3/worktrees/demo/unpushed");
    age(&project, OLD);
    assert_eq!(home.only().0, "candidate");
}

#[test]
fn ignores_folders_that_are_not_build_output() {
    let home = Home::new();
    let project = home.project("Work/demo");
    // Committed, although git ignores the name
    git(&project, &["add", "--force", "target"]);
    commit(&project);
    // No manifest beside it
    let notes = home.project("Work/notes");
    fs::remove_file(notes.join("Cargo.toml")).unwrap();
    // Not ignored
    let plain = home.project("Work/plain");
    fs::remove_file(plain.join(".gitignore")).unwrap();
    age(&home.root, OLD);

    let (_, plan) = home.run(&["plan"]);

    assert_eq!(plan["folders"], Value::Array(vec![]));
    assert_eq!(plan["recent"]["folders"], 0);
}

#[test]
fn does_not_search_dependencies_or_follow_links() {
    let home = Home::new();
    let elsewhere = home.project("elsewhere");
    home.project("Work/demo/node_modules/package");
    symlink(&elsewhere, home.root.join("Work/link")).unwrap();
    symlink(&elsewhere, home.root.join(".cache/agent-tmp/link")).unwrap();
    age(&home.root, OLD);

    let (_, plan) = home.run(&["plan"]);

    assert_eq!(plan["folders"], Value::Array(vec![]));
}

#[test]
fn a_new_folder_with_old_files_is_recent() {
    let home = Home::new();
    let file = home.write(".cache/agent-tmp/unpacked/file");
    age(&file, OLD);

    let (_, plan) = home.run(&["plan"]);

    assert_eq!(plan["folders"], Value::Array(vec![]));
    assert_eq!(plan["recent"]["folders"], 1);
    assert!(plan["recent"]["bytes"].as_u64().unwrap() > 0);
}

#[test]
fn keeps_temporary_folders_with_unsaved_work() {
    for (prepare, expected) in [
        (
            (|repository| fs::write(repository.join("new"), "").unwrap()) as fn(&Path),
            "uncommitted changes",
        ),
        (
            |repository| {
                fs::write(repository.join("Cargo.toml"), "changed").unwrap();
                git(repository, &["stash", "--quiet"]);
            },
            "stashed changes",
        ),
        (|_| {}, "commits that are on no remote"),
        (
            |repository| {
                git(repository, &["checkout", "--quiet", "--detach"]);
                git(repository, &["branch", "--quiet", "-D", "work"]);
            },
            "commits that are on no remote",
        ),
        (
            |repository| {
                let link = repository.with_file_name("linked");
                push(repository);
                git(
                    repository,
                    &["worktree", "add", "--quiet", link.to_str().unwrap()],
                );
            },
            "a linked worktree",
        ),
    ] {
        let home = Home::new();
        let repository = home.project(".cache/agent-tmp/task/repository");
        prepare(&repository);
        age(&home.root, OLD);

        let (status, reason) = home.only();
        assert_eq!(status, "skipped", "{expected}");
        assert!(reason.contains(expected), "{reason}");
        assert_eq!(home.run(&["apply"]).1[0]["status"], "skipped");
        assert!(repository.exists());
    }
}

/// Pushes every branch to a new repository outside of the searched folders.
fn push(repository: &Path) {
    let remote = TempDir::new().unwrap();
    git(remote.path(), &["init", "--quiet", "--bare"]);
    let url = remote.path().to_str().unwrap();
    git(repository, &["remote", "add", "origin", url]);
    git(repository, &["push", "--quiet", "--all", "origin"]);
}

#[test]
fn deletes_temporary_folders_with_pushed_or_empty_repositories() {
    let home = Home::new();
    let pushed = home.project(".cache/agent-tmp/task/repository");
    push(&pushed);
    let empty = home.root.join(".cache/agent-tmp/task/empty");
    fs::create_dir(&empty).unwrap();
    git(&empty, &["init", "--quiet"]);
    age(&home.root, OLD);

    assert_eq!(home.only(), ("candidate".into(), String::new()));
    // Looking at a repository must not make its folder look used.
    assert_eq!(home.only().0, "candidate");
    assert_eq!(home.run(&["apply"]).1[0]["status"], "deleted");
}

#[test]
fn ignores_repositories_that_a_build_downloaded() {
    let home = Home::new();
    home.write(".cache/agent-tmp/task/Package.swift");
    home.project(".cache/agent-tmp/task/.build/checkouts/dependency");
    age(&home.root, OLD);
    assert_eq!(home.only().0, "candidate");
}

#[test]
fn keeps_a_repository_it_cannot_check() {
    let home = Home::new();
    fs::create_dir_all(home.root.join(".cache/agent-tmp/task/.git")).unwrap();
    age(&home.root, OLD);
    let (status, reason) = home.only();
    assert_eq!(status, "skipped");
    assert!(reason.contains("git status failed"), "{reason}");
}

#[test]
fn keeps_folders_that_a_process_uses() {
    let home = Home::new();
    let folder = home.root.join(".cache/agent-tmp/task/inside");
    fs::create_dir_all(&folder).unwrap();
    age(&home.root, OLD);
    let mut process = Command::new("sleep")
        .arg("60")
        .current_dir(&folder)
        .spawn()
        .unwrap();

    let result = home.only();
    process.kill().unwrap();
    process.wait().unwrap();

    assert_eq!(
        result,
        ("skipped".into(), "a running process uses it".into())
    );
    assert_eq!(home.only().0, "candidate");
}

#[test]
fn keeps_folders_it_cannot_read() {
    let home = Home::new();
    let file = home.write(".cache/agent-tmp/task/closed/file");
    let folder = file.parent().unwrap();
    age(&home.root, OLD);
    // Without any rights, and with the right to list names but not to open files
    for mode in [0o000, 0o400] {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
        let result = home.only();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(result.0, "skipped");
        assert!(result.1.contains("cannot read"), "{}", result.1);
    }
}

#[test]
fn an_unreadable_folder_does_not_stop_the_search() {
    let home = Home::new();
    let closed = home.write("Work/closed/file");
    let closed = closed.parent().unwrap();
    home.project("Work/demo");
    age(&home.root, OLD);
    fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).unwrap();

    let result = home.only();
    fs::set_permissions(closed, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(result.0, "candidate");
}

#[test]
fn reports_a_failed_deletion() {
    let home = Home::new();
    let file = home.write(".cache/agent-tmp/task/file");
    let folder = file.parent().unwrap();
    age(&home.root, OLD);
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();

    let (code, outcomes) = home.run(&["apply"]);
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(code, 1);
    assert_eq!(outcomes[0]["status"], "failed");
}

#[test]
fn deletes_only_the_given_folders() {
    let home = Home::new();
    let old = home.write(".cache/agent-tmp/old/file");
    let other = home.write(".cache/agent-tmp/other/file");
    age(&home.root, OLD);
    let recent = home.write(".cache/agent-tmp/recent/file");
    let folder = |file: &Path| file.parent().unwrap().to_str().unwrap().to_string();

    let (code, outcomes) = home.run(&[
        "apply",
        &folder(&old),
        &folder(&recent),
        home.root.join("Work").to_str().unwrap(),
    ]);

    assert_eq!(code, 1);
    let status = |i: usize| outcomes[i]["status"].as_str().unwrap();
    assert_eq!(
        (status(0), status(1), status(2)),
        ("deleted", "skipped", "failed")
    );
    assert!(!old.exists() && other.exists() && recent.exists());
    assert!(home.root.join("Work").exists());
}

#[test]
fn counts_hard_links_once() {
    let home = Home::new();
    let file = home.root.join(".cache/agent-tmp/task/file");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, vec![1; 1_000_000]).unwrap();
    fs::hard_link(&file, file.with_file_name("link")).unwrap();
    File::open(&file).unwrap().sync_all().unwrap();
    age(&home.root, OLD);

    let (_, plan) = home.run(&["plan"]);

    let bytes = plan["candidates"]["bytes"].as_u64().unwrap();
    assert!((900_000..1_500_000).contains(&bytes), "{bytes}");
}

#[test]
fn stops_when_a_given_folder_does_not_exist() {
    let home = Home::new();
    assert_eq!(home.run(&["plan", "--code-dir", "/does/not/exist"]).0, 2);
}

#[test]
fn stops_when_git_cannot_run() {
    let home = Home::new();
    home.project("Work/demo");
    let output = Command::new(env!("CARGO_BIN_EXE_agent-cleanup"))
        .args(["plan", "--scratch-dir"])
        .arg(home.root.join(".cache/agent-tmp"))
        .env("HOME", &home.root)
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// One recent change anywhere in a folder keeps all of it.
    #[test]
    fn deletes_exactly_the_folders_without_a_recent_change(
        folders in prop::collection::vec(prop::collection::vec((0_usize..4, 0_u64..200), 1..5), 1..5)
    ) {
        let home = Home::new();
        let root = home.root.join(".cache/agent-tmp");
        for (i, files) in folders.iter().enumerate() {
            let paths: Vec<PathBuf> = (files.iter().enumerate())
                .map(|(j, (depth, _))| {
                    home.write(&format!(".cache/agent-tmp/{i}/{}{j}", "deep/".repeat(*depth)))
                })
                .collect();
            age(&root.join(i.to_string()), 1000 * HOUR);
            for (path, (_, hours)) in paths.iter().zip(files) {
                // Half an hour away from the cutoff, so the run time doesn't matter
                age(path, hours * HOUR + HOUR / 2);
            }
        }

        let (code, _) = home.run(&["apply", "--older-than", "100h"]);

        prop_assert_eq!(code, 0);
        for (i, files) in folders.iter().enumerate() {
            let recent = files.iter().any(|(_, hours)| *hours < 100);
            prop_assert_eq!(root.join(i.to_string()).exists(), recent);
        }
    }
}
