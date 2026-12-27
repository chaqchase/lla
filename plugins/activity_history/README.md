# Activity History Plugin

Enriches timeline entries with their latest Git commit, author, age, and total commit
count.

```bash
lla --timeline --enable-plugin activity_history
lla --enable-plugin activity_history --where 'activity_last_commit >= 2025-01-01' --sort activity_last_commit -r
lla plugin run activity_history inspect -- ./src/main.rs
```

The plugin streams Git history in batches for each worktree, follows detected
file renames and counts each affected directory once per commit. Untracked
paths have no activity fields.
