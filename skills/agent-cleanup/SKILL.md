---
name: agent-cleanup
description: Free disk space on a development machine by deleting inactive T3 worktrees, old build output, temporary agent folders and unused tool versions. Use when the user asks to free disk space, clean up a machine or find out what agents left behind.
---

# Agent cleanup

Three tools each clean up one part. Run them on the machine that needs space, or
over SSH, in this order. Worktrees come first, because their build output goes
with them.

| Part | Preview | Delete |
| --- | --- | --- |
| Worktrees | `t3-worktree-cleanup plan` | `t3-worktree-cleanup apply` |
| Build output and temporary folders | `agent-cleanup plan` | `agent-cleanup apply` |
| Old tool versions | `mise prune --dry-run` | `mise prune --yes` |

1. Note the free space with `df -h ~`, then run the three previews.
2. Show the user the number of folders and the size for each part, and the
   skipped folders with their reasons. Say that `t3-worktree-cleanup` also deletes
   uncommitted changes in T3 worktrees and the local branches. Check the
   candidates with `git status` and name the ones that have changes.
3. Ask which parts to delete. If the user already told you to delete without
   asking, continue.
4. Run the delete commands with the same options as the previews. Pass paths to
   `apply` when the user picked only some.
5. Report the free space before and after, and every `skipped` and `failed`
   result. The disk can gain less than the listed sizes, because copies share
   blocks on btrfs and APFS.

Both cleanup tools use 4 days without activity. `--older-than 2d` frees more.

Don't delete skipped folders yourself or look for other folders to delete,
unless the user asks for it.
