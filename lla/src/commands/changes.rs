//! Share Git status and comparisons across roots for a single invocation or watch frame.
use crate::error::{LlaError, Result};
use crate::formatter::git::{GitFormatter, RepoStatus};
use crate::theme::report;
use colored::ColoredString;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct Change {
    pub xy: String,
    pub old: Option<String>,
    pub comparison: Option<String>,
}
impl Change {
    pub fn label(&self) -> &str {
        self.comparison.as_deref().unwrap_or(&self.xy)
    }
}

/// Porcelain codes belong in the machine formats. Explain both sides of a
/// staged change in normal listings, including later edits in the worktree.
pub(crate) fn status_label(code: &str, width: usize) -> ColoredString {
    fn kind(c: char) -> &'static str {
        match c {
            'A' => "Added",
            'D' => "Deleted",
            'R' => "Renamed",
            'C' => "Copied",
            'T' => "Type changed",
            'M' => "Modified",
            '?' => "Untracked",
            '!' => "Ignored",
            _ => "Changed",
        }
    }
    if matches!(code, "AA" | "DD" | "AU" | "UA" | "DU" | "UD" | "UU" | "U") {
        let name = format!("Conflict ({code})");
        return report::danger(format!("{name:<width$}"));
    }
    let mut chars = code.chars();
    let index = chars.next().unwrap_or('.');
    let worktree = chars.next().unwrap_or('.');
    let name = match (index, worktree) {
        // --since returns a single status, optionally with rename similarity.
        ('R' | 'C', '0'..='9') => format!("{} ({}%)", kind(index), report::plain(&code[1..])),
        _ if code.len() == 1 || matches!(code, "??" | "!!") => kind(index).into(),
        ('.', w) => kind(w).into(),
        (i, '.') => format!("{} (staged)", kind(i)),
        (i, w) => format!("{} (staged) + {}", kind(i), kind(w).to_lowercase()),
    };
    let name = format!("{name:<width$}");
    if code.contains('D') {
        report::danger(name)
    } else if code.starts_with(['A', 'C']) {
        report::success(name)
    } else if code.starts_with(['R', '?']) {
        report::highlight(name)
    } else {
        report::warning(name)
    }
}
#[derive(Default)]
pub struct Changes {
    pub files: BTreeMap<PathBuf, Change>,
    status: Option<Arc<RepoStatus>>,
    scope: PathBuf,
    prefix: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["--no-optional-locks", "--literal-pathspecs"])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(LlaError::Other(format!(
            "Git: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(out.stdout)
}
pub(super) fn reference(dir: &Path, name: &str) -> Result<String> {
    let out = git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
    )?;
    Ok(String::from_utf8_lossy(&out).trim().into())
}
fn compared(dir: &Path, base: &str) -> Result<BTreeMap<String, (String, Option<String>)>> {
    let oid = reference(dir, base)?;
    let data = git(
        dir,
        &[
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            "--no-ext-diff",
            &oid,
            "--",
        ],
    )?;
    let mut fields = data
        .split(|c| *c == 0)
        .filter(|s| !s.is_empty())
        .map(|x| String::from_utf8_lossy(x).into_owned());
    let mut changes = BTreeMap::new();
    while let Some(status) = fields.next() {
        let first = fields
            .next()
            .ok_or_else(|| LlaError::Other("Incomplete Git record".into()))?;
        let (name, old) = if status.starts_with(['R', 'C']) {
            (
                fields
                    .next()
                    .ok_or_else(|| LlaError::Other("Incomplete Git rename".into()))?,
                Some(first),
            )
        } else {
            (first, None)
        };
        changes.insert(name, (status, old));
    }
    Ok(changes)
}

pub fn since_paths(dir: &Path, base: &str) -> Result<BTreeSet<String>> {
    let root = GitFormatter::repo_root(dir)
        .ok_or_else(|| LlaError::Other("Not a Git repository".into()))?;
    let scope = dir.strip_prefix(&root).unwrap_or(dir);
    Ok(compared(&root, base)?
        .keys()
        .filter_map(|name| Path::new(name).strip_prefix(scope).ok().map(slash))
        .collect())
}

fn slash(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

type Comparison = BTreeMap<String, (String, Option<String>)>;

struct Repository {
    status: Arc<RepoStatus>,
    comparison: Comparison,
}
#[derive(Default)]
pub(super) struct RepositoryCache(BTreeMap<PathBuf, Repository>);

impl RepositoryCache {
    // The optional comparison ref is fixed for the lifetime of one invocation.
    pub(super) fn load(&mut self, scope: &Path, since: Option<&str>) -> Result<Changes> {
        let dir = if scope.is_dir() {
            scope
        } else {
            scope
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
        };
        let full = dir.canonicalize()?;
        let cached = if self.0.is_empty() {
            None
        } else {
            // Stop at a nested repository or linked worktree before an outer cache hit.
            full.ancestors()
                .find(|p| p.join(".git").symlink_metadata().is_ok())
                .filter(|p| self.0.contains_key(*p))
        };
        let root = cached
            .map(Path::to_owned)
            .or_else(|| GitFormatter::repo_root(dir))
            .ok_or_else(|| {
                LlaError::Other(format!("Cannot read Git repository for {}", dir.display()))
            })?;
        let prefix = full
            .strip_prefix(&root)
            .map_err(|_| LlaError::Other("Path outside repository".into()))?
            .to_owned();
        let repo = match self.0.entry(root) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let status = Arc::new(GitFormatter::read_changes(entry.key())?);
                let comparison = since
                    .map(|r| compared(entry.key(), r))
                    .transpose()?
                    .unwrap_or_default();
                entry.insert(Repository { status, comparison })
            }
        };
        let status = repo.status.clone();
        let diffs = &repo.comparison;
        let mut files = BTreeMap::new();
        let resolve = |name: &str| {
            let rel = Path::new(name).strip_prefix(&prefix).ok()?;
            let candidate = dir.join(rel);
            (scope == dir || candidate == scope || rel == scope).then_some(if scope == dir {
                candidate
            } else {
                scope.to_owned()
            })
        };
        for (name, xy) in status.iter() {
            if since.is_some() && xy != "??" && !diffs.contains_key(name) {
                continue;
            }
            if let Some(path) = resolve(name) {
                let (comparison, old) = match diffs.get(name).cloned() {
                    Some((s, old)) => (Some(s), old),
                    None => (None, status.origins.get(name).cloned()),
                };
                files.insert(
                    path,
                    Change {
                        xy: xy.into(),
                        old,
                        comparison,
                    },
                );
            }
        }
        for (name, (code, old)) in diffs {
            if let Some(path) = resolve(name) {
                files.entry(path).or_insert(Change {
                    xy: "..".into(),
                    old: old.clone(),
                    comparison: Some(code.clone()),
                });
            }
        }
        Ok(Changes {
            files,
            status: Some(status),
            scope: dir.to_owned(),
            prefix,
        })
    }
}
impl Changes {
    pub fn status(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.scope).unwrap_or(path);
        self.status
            .as_ref()
            .map(|s| s.code(&slash(&self.prefix.join(rel))))
    }
}

pub fn preview(root: &Path, path: &Path, since: Option<&str>) -> (String, Option<u32>) {
    use std::io::Read;
    use std::process::Stdio;
    let rel = path.strip_prefix(root).unwrap_or(path);
    let mut result = String::new();
    let mut line = None;
    let stages = if since.is_some() {
        &["Compared with reference"][..]
    } else {
        &["Staged", "Working tree"][..]
    };
    for stage in stages {
        let mut cmd = Command::new("git");
        cmd.current_dir(root).args([
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
        ]);
        if *stage == "Staged" {
            cmd.arg("--cached");
        }
        if let Some(base) = since {
            let Ok(oid) = reference(root, base) else {
                return ("Unknown Git reference".into(), None);
            };
            cmd.arg(oid);
        }
        if let Ok(mut child) = cmd
            .arg("--")
            .arg(rel)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            let mut bytes = Vec::new();
            if let Some(out) = child.stdout.take() {
                let _ = out.take(65536).read_to_end(&mut bytes);
            }
            let _ = child.wait();
            if !bytes.is_empty() {
                let patch = String::from_utf8_lossy(&bytes);
                let mut current = None;
                for row in patch.lines() {
                    if row.starts_with("@@ ") {
                        current = row
                            .split_once(" +")
                            .and_then(|(_, n)| n.split([',', ' ']).next()?.parse::<u32>().ok());
                    } else if let Some(number) = current {
                        if row.starts_with(['+', '-']) {
                            line = Some(number.max(1));
                            break;
                        }
                        current = Some(number + 1);
                    }
                }
                result.push_str(&format!("{stage}\n{patch}\n"));
            }
        }
    }
    if result.is_empty() {
        let mut data = Vec::new();
        if path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            if let Ok(f) = std::fs::File::open(path) {
                let _ = f.take(32768).read_to_end(&mut data);
            }
        }
        result = if data.contains(&0) {
            "Untracked binary file".into()
        } else if !path.exists() {
            "Deleted file".into()
        } else {
            format!("New file\n{}", String::from_utf8_lossy(&data))
        };
    }
    (
        result
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect(),
        line,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_explain_staging_conflicts_and_git_reference_scores() {
        for (code, label) in [
            ("M.", "Modified (staged)"),
            (".M", "Modified"),
            ("AM", "Added (staged) + modified"),
            ("??", "Untracked"),
            ("UU", "Conflict (UU)"),
            ("R100", "Renamed (100%)"),
        ] {
            assert_eq!(&*status_label(code, 0), label);
        }
    }
}
