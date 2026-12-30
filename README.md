# agent-cleanup

Deletes what coding agents leave on the disk outside of worktrees:

- **Build output**: a git-ignored `target` or `.build` folder beside a
  `Cargo.toml` or `Package.swift`, in `~/Work`, `~/coding` and `~/.t3/worktrees`.
  The project itself stays, so this also frees space in worktrees that
  [t3-worktree-cleanup](https://github.com/remshams/t3-worktree-cleanup) keeps
  because of unpushed commits.
- **Temporary folders**: the folders in `/tmp/claude-<user id>` and
  `~/.cache/agent-tmp`.

A folder qualifies when nothing in it changed for 4 days. A new copy of old files
counts as a change.

## Usage

```sh
cargo install --locked --path .

agent-cleanup plan  [--older-than 4d] [--code-dir <dir>]... [--scratch-dir <dir>]...
agent-cleanup apply [same options] [<path>...]
```

`plan` prints JSON with the folders and the totals. `apply` checks everything
again, deletes the given folders or every candidate, and prints one result per
folder. It exits 1 if a deletion failed and 2 if the tool could not run.

`skipped` folders are old, but stay, and there is no option to force them:

- A running process has its program or its working folder in them.
- They contain a git repository, worktree or submodule, except for dependencies
  that SwiftPM downloaded. The tool doesn't check whether its work is saved,
  because git can run programs that the config of an unpacked repository names.
- They could not be read.

`sizeBytes` is the space the files take. The disk can gain less, because btrfs
and APFS share blocks between copies.

## What it leaves alone

- Worktrees: `t3-worktree-cleanup`.
- Old tool versions: `mise prune`.
- Other folders in `~/.cache`. Nothing shows which of them are leftovers, so
  agents should put temporary files in `~/.cache/agent-tmp`.

The [agent skill](skills/agent-cleanup/SKILL.md) runs all three tools in order.

## License

[MIT](LICENSE)
