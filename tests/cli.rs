//! Runs the program on temporary folders. Never touches the real ones.

use proptest::prelude::*;
use serde_json::Value;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

const HOUR: Duration = Duration::from_secs(60 * 60);

/// Makes everything from before the run old. Tests can't create files with an
/// old status change time, so a recent file gets a change in the future.
const NOW: [&str; 2] = ["--older-than", "0h"];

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

    /// The program with the temporary folder as home and as the only place for
    /// temporary folders.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-cleanup"));
        command
            .args([args[0], "--scratch-dir"])
            .arg(self.root.join(".cache/agent-tmp"))
            .args(&args[1..])
            .env("HOME", self.dir.path());
        command
    }

    fn run(&self, args: &[&str]) -> (i32, Value) {
        let output = self.command(args).output().unwrap();
        let json = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code().unwrap(), json)
    }

    fn plan(&self) -> Value {
        let (code, plan) = self.run(&["plan", NOW[0], NOW[1]]);
        assert_eq!(code, 0);
        plan
    }

    fn apply(&self) -> (i32, Value) {
        self.run(&["apply", NOW[0], NOW[1]])
    }

    /// Status and reason of the only inactive folder.
    fn only(&self) -> (String, String) {
        let plan = self.plan();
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

fn touch(path: &Path, time: SystemTime) {
    File::open(path).unwrap().set_modified(time).unwrap();
}

#[test]
fn deletes_old_build_output_and_keeps_the_project() {
    let home = Home::new();
    let project = home.project("Work/demo");
    fs::write(project.join("unsaved"), "work").unwrap();
    home.write("Work/demo/.build/style/tool");

    let (code, outcomes) = home.apply();

    assert_eq!(code, 0);
    assert_eq!(outcomes.as_array().unwrap().len(), 2);
    assert_eq!(outcomes[0]["status"], "deleted");
    assert!(!project.join("target").exists());
    assert!(!project.join(".build").exists());
    assert!(project.join("unsaved").exists());
}

#[test]
fn finds_build_output_in_worktrees() {
    let home = Home::new();
    home.project(".t3/worktrees/demo/unpushed");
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
    // Not in a repository
    let loose = home.project("Work/loose");
    fs::remove_dir_all(loose.join(".git")).unwrap();

    let plan = home.plan();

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
    assert_eq!(home.plan()["folders"], Value::Array(vec![]));
}

#[test]
fn a_new_copy_with_old_dates_is_recent() {
    let home = Home::new();
    let file = home.write(".cache/agent-tmp/copy/file");
    let old = SystemTime::now() - 1000 * HOUR;
    touch(&file, old);
    touch(file.parent().unwrap(), old);

    let (_, plan) = home.run(&["plan"]);

    assert_eq!(plan["folders"], Value::Array(vec![]));
    assert_eq!(plan["recent"]["folders"], 1);
    assert!(plan["recent"]["bytes"].as_u64().unwrap() > 0);
}

#[test]
fn keeps_folders_with_a_repository() {
    type Prepare = fn(&Home, &Path);
    let cases: [(&str, Prepare); 4] = [
        ("clone/.git", |home, _| {
            home.project(".cache/agent-tmp/task/clone");
        }),
        ("project/target/clone/.git", |home, _| {
            home.write(".cache/agent-tmp/task/project/Cargo.toml");
            home.project(".cache/agent-tmp/task/project/target/clone");
        }),
        ("checkouts/own/.git", |home, _| {
            home.project(".cache/agent-tmp/task/checkouts/own");
        }),
        ("bare", |_, task| {
            git(task, &["init", "--quiet", "--bare", "bare"]);
        }),
    ];
    for (repository, prepare) in cases {
        let home = Home::new();
        let task = home.root.join(".cache/agent-tmp/task");
        fs::create_dir(&task).unwrap();
        prepare(&home, &task);

        let (status, reason) = home.only();

        assert_eq!(status, "skipped", "{repository}");
        assert!(reason.ends_with(&format!("task/{repository}")), "{reason}");
        assert_eq!(home.apply().1[0]["status"], "skipped");
        assert!(task.join(repository).exists());
    }
}

#[test]
fn a_folder_that_only_resembles_a_repository_is_none() {
    let home = Home::new();
    home.write(".cache/agent-tmp/task/one/HEAD");
    home.write(".cache/agent-tmp/task/two/refs/file");
    assert_eq!(home.only().0, "candidate");
}

#[test]
fn keeps_build_output_with_a_worktree_in_it() {
    let home = Home::new();
    let project = home.project("Work/demo");
    git(&project, &["worktree", "add", "--quiet", "target/review"]);
    let (status, reason) = home.only();
    assert_eq!(status, "skipped");
    assert!(reason.ends_with("target/review/.git"), "{reason}");
}

#[test]
fn deletes_dependencies_that_swiftpm_downloaded() {
    let home = Home::new();
    let project = home.project("Work/demo");
    fs::remove_dir_all(project.join("target")).unwrap();
    home.project("Work/demo/.build/style/checkouts/dependency");
    // A submodule of the dependency
    home.project("Work/demo/.build/style/checkouts/dependency/deep/module");
    let mirrors = project.join(".build/cache/repositories");
    fs::create_dir_all(&mirrors).unwrap();
    git(&mirrors, &["init", "--quiet", "--bare", "dependency"]);
    assert_eq!(home.only().0, "candidate");

    let home = Home::new();
    home.write(".cache/agent-tmp/task/build/workspace-state.json");
    home.project(".cache/agent-tmp/task/build/checkouts/dependency");
    assert_eq!(home.only().0, "candidate");
}

#[test]
fn keeps_folders_that_a_process_uses() {
    let home = Home::new();
    let project = home.project("Work/demo");
    let program = project.join("target/debug/sleep");
    // Not a copy of /bin/sleep, because macOS kills copies of its own programs
    let source = home.root.join("sleep.rs");
    fs::write(
        &source,
        "fn main() { std::thread::sleep(std::time::Duration::from_secs(60)) }",
    )
    .unwrap();
    let compiled = Command::new("rustc")
        .arg("-o")
        .args([&program, &source])
        .status();
    assert!(compiled.unwrap().success());
    let folder = home.root.join(".cache/agent-tmp/task/inside");
    fs::create_dir_all(&folder).unwrap();
    let start = |program: &Path, folder: &Path| {
        let mut command = Command::new(program);
        command.arg("60").current_dir(folder).spawn().unwrap()
    };
    let mut processes = [
        // A relative path, as with `cargo run`
        start(Path::new("target/debug/sleep"), &project),
        start(Path::new("sleep"), &folder),
    ];

    let plan = home.plan();
    for process in &mut processes {
        process.kill().unwrap();
        process.wait().unwrap();
    }

    assert_eq!(plan["skipped"]["folders"], 2, "{plan:#}");
    assert_eq!(plan["folders"][0]["reason"], "a running process uses it");
    assert_eq!(home.plan()["candidates"]["folders"], 2);
}

#[test]
fn keeps_folders_it_cannot_read() {
    let home = Home::new();
    let file = home.write(".cache/agent-tmp/task/closed/file");
    let folder = file.parent().unwrap();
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
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();

    let (code, outcomes) = home.apply();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(code, 1);
    assert_eq!(outcomes[0]["status"], "failed");
}

#[test]
fn deletes_only_the_given_folders() {
    let home = Home::new();
    let old = home.write(".cache/agent-tmp/old/file");
    let other = home.write(".cache/agent-tmp/other/file");
    let recent = home.write(".cache/agent-tmp/recent/file");
    touch(&recent, SystemTime::now() + HOUR);
    let folder = |file: &Path| file.parent().unwrap().to_str().unwrap().to_string();

    let (code, outcomes) = home.run(&[
        "apply",
        NOW[0],
        NOW[1],
        &folder(&old),
        &folder(&recent),
        home.root.join("Work").to_str().unwrap(),
        "/does/not/exist",
    ]);

    assert_eq!(code, 1);
    let status = |i: usize| outcomes[i]["status"].as_str().unwrap();
    assert_eq!(
        (status(0), status(1), status(2), status(3)),
        ("deleted", "skipped", "failed", "skipped")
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

    let bytes = home.plan()["candidates"]["bytes"].as_u64().unwrap();

    assert!((900_000..1_500_000).contains(&bytes), "{bytes}");
}

#[test]
fn stops_when_a_given_folder_does_not_exist() {
    let home = Home::new();
    assert_eq!(home.run(&["plan", "--code-dir", "/does/not/exist"]).0, 2);
}

/// A folder in a clone can be laid out like a repository that claims to ignore
/// files which the clone has committed.
#[test]
fn keeps_committed_files_below_an_embedded_repository() {
    let home = Home::new();
    let project = home.project("Work/demo");
    git(&project, &["init", "--quiet", "--bare", "inner"]);
    let inner = project.join("inner");
    git(&inner, &["config", "core.bare", "false"]);
    git(&inner, &["config", "core.worktree", "."]);
    fs::write(inner.join("info/exclude"), "target\n").unwrap();
    home.write("Work/demo/inner/Cargo.toml");
    home.write("Work/demo/inner/target/kept");
    git(&project, &["add", "--force", "inner"]);
    commit(&project);

    home.apply();

    assert!(inner.join("target/kept").exists());
}

/// Git fetches a missing `.gitignore` with a program that the config names, and
/// asks another one for changed files.
#[test]
fn never_runs_programs_that_a_repository_names() {
    for bare in [false, true] {
        let home = Home::new();
        let project = home.project("Work/demo");
        let marker = home.root.join("marker");
        let program = format!("touch {}; false", marker.display());
        let missing = format!("100644,{},.gitignore", "1".repeat(40));
        for args in [
            ["config", "core.repositoryFormatVersion", "1"],
            ["config", "extensions.partialClone", "origin"],
            ["config", "remote.origin.url", home.root.to_str().unwrap()],
            ["config", "remote.origin.promisor", "true"],
            ["config", "remote.origin.uploadpack", &program],
            ["update-index", "--cacheinfo", &missing],
            ["update-index", "--skip-worktree", ".gitignore"],
            ["config", "core.fsmonitor", &program],
        ] {
            git(&project, &args);
        }
        fs::remove_file(&marker).unwrap_or_default();
        fs::remove_file(project.join(".gitignore")).unwrap();
        if bare {
            // A clone can contain a folder like this. Its config comes with it.
            git(&project, &["config", "core.bare", "false"]);
            git(&project, &["config", "core.worktree", "."]);
            for entry in fs::read_dir(project.join(".git")).unwrap() {
                let entry = entry.unwrap();
                fs::rename(entry.path(), project.join(entry.file_name())).unwrap();
            }
            fs::remove_dir(project.join(".git")).unwrap();
        }

        home.run(&["plan"]);

        assert!(!marker.exists(), "bare: {bare}");
    }
}

#[test]
fn reports_names_that_are_not_utf8() {
    let home = Home::new();
    let name = std::ffi::OsStr::from_bytes(b"name\xff");
    // macOS doesn't allow such names
    if fs::create_dir(home.root.join(".cache/agent-tmp").join(name)).is_ok() {
        let (code, outcomes) = home.apply();
        assert_eq!(code, 0);
        assert!(
            outcomes[0]["path"]
                .as_str()
                .unwrap()
                .ends_with("name\u{fffd}")
        );
    }
}

#[test]
fn stops_when_git_cannot_run() {
    let home = Home::new();
    home.project("Work/demo");
    let output = home.command(&["plan"]).env("PATH", "").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("cannot run git"), "{message}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// One recent change anywhere in a folder keeps all of it.
    #[test]
    fn deletes_exactly_the_folders_without_a_recent_change(
        folders in prop::collection::vec(
            prop::collection::vec((0_usize..4, prop::bool::weighted(0.2)), 1..5),
            1..5,
        )
    ) {
        let home = Home::new();
        for (i, files) in folders.iter().enumerate() {
            for (j, (depth, recent)) in files.iter().enumerate() {
                let path = format!(".cache/agent-tmp/{i}/{}{j}", "deep/".repeat(*depth));
                let file = home.write(&path);
                if *recent {
                    touch(&file, SystemTime::now() + HOUR);
                }
            }
        }

        let (code, _) = home.apply();

        prop_assert_eq!(code, 0);
        for (i, files) in folders.iter().enumerate() {
            let kept = home.root.join(format!(".cache/agent-tmp/{i}")).exists();
            prop_assert_eq!(kept, files.iter().any(|(_, recent)| *recent));
        }
    }
}
