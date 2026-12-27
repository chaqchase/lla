# Change Risk Plugin

Adds a compact risk score to Git view using file size, structural complexity, Git
churn, commit count, and current worktree state.

```bash
lla --git --enable-plugin change_risk
lla --enable-plugin change_risk --where 'change_risk_score >= 70' --sort change_risk_score -r
lla plugin run change_risk inspect -- ./src/main.rs
```

Git churn and worktree state are read in batches. Outside a repository, the
score uses file size, source structure and naming signals alone. Use the score
to prioritize files for review.
