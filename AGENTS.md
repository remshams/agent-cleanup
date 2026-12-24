# agent-cleanup

A Rust CLI that deletes old build output and temporary folders of coding agents.
The [README](README.md) describes the rules. Update it and the
[agent skill](skills/agent-cleanup/SKILL.md) in the same change when they change.

## Modules

| Module | Job |
| --- | --- |
| `cli` | Arguments and default folders |
| `find` | Finds build output and temporary folders |
| `scan` | Reads age, size and repositories of one folder |
| `git` | Read-only git commands |
| `plan` | Decides what happens to each folder |
| `apply` | The only module that deletes |

## Development

- Keep the tool small. Handle realistic failures only.
- When a check fails or can't run, the folder stays.
- Looking at a folder must not change it, or it looks used the next time.
- Tests must never touch the real folders. Use `Home` in `tests/cli.rs`.
- Run `scripts/check.sh` before you commit. When you change rules or tests, run
  `scripts/check.sh --mutants` too. There is no CI.
- Turn on the formatting hook once per clone: `git config core.hooksPath .githooks`.

The checks need:

```sh
rustup component add clippy rustfmt llvm-tools-preview
cargo install --locked cargo-machete cargo-llvm-cov cargo-crap cargo-mutants
```

## Commits

Use Conventional Commits with the module in PascalCase, for example
`feat(Plan): ...`. Put changes to different modules into separate commits.
