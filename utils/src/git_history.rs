//! Git listing providers share one streamed history query per worktree and
//! batch. File names are NUL-terminated, including tabs and embedded newlines.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Activity,
    Risk,
}

#[derive(Default, Debug)]
pub struct History {
    pub commits: u64,
    pub churn: u64,
    pub dirty: bool,
    pub latest: String,
    pub timestamp: u64,
    pub author: String,
}

type Index = HashMap<PathBuf, Vec<PathBuf>>;
type Results = HashMap<PathBuf, History>;

pub fn load<'a>(paths: impl IntoIterator<Item = &'a Path>, mode: Mode) -> Results {
    let mut repos: HashMap<PathBuf, Index> = HashMap::new();
    let mut roots = HashMap::new();
    for original in paths {
        let Ok(path) = original.canonicalize() else {
            continue;
        };
        let start = if path.is_dir() {
            path.as_path()
        } else if let Some(dir) = path.parent() {
            dir
        } else {
            continue;
        };
        let Some(root) = roots
            .entry(start.to_owned())
            .or_insert_with(|| {
                // Linked worktrees use a .git file, ordinary checkouts a directory.
                start
                    .ancestors()
                    .find(|p| p.join(".git").exists())
                    .map(Path::to_owned)
            })
            .as_ref()
        else {
            continue;
        };
        if let Ok(relative) = path.strip_prefix(root) {
            repos
                .entry(root.clone())
                .or_default()
                .entry(relative.to_owned())
                .or_default()
                .push(original.to_owned());
        }
    }
    let mut result = Results::new();
    for (root, index) in repos {
        // Activity follows renames, including other directories. Filtering
        // Git's diff to the current name would discard the original filename.
        if mode == Mode::Activity {
            read_history(&root, index, mode, &mut result);
        } else {
            // Bound path arguments on Windows and Unix even with deep paths.
            let mut batch = Index::new();
            let mut bytes = 0;
            for (path, originals) in index {
                if !batch.is_empty() && bytes + path.as_os_str().len() + 3 > 24_000 {
                    read_history(&root, std::mem::take(&mut batch), mode, &mut result);
                    bytes = 0;
                }
                bytes += path.as_os_str().len() + 3;
                batch.insert(path, originals);
            }
            read_history(&root, batch, mode, &mut result);
        }
    }
    result
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["--no-optional-locks", "--literal-pathspecs"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

fn read_history(root: &Path, mut index: Index, mode: Mode, result: &mut Results) {
    let mut log = git(root);
    log.args([
        "log",
        "--format=%x00%H%x1f%ct%x1f%an",
        "-z",
        "--no-ext-diff",
    ]);
    if mode == Mode::Activity {
        log.args(["--name-status", "--find-renames"]);
    } else {
        log.args(["--numstat", "--no-renames", "--"])
            .args(index.keys());
    }
    let Ok(mut child) = log.spawn() else { return };
    let mut rows = Results::new();
    let parsed = parse_history(
        BufReader::new(child.stdout.take().unwrap()),
        &mut index,
        mode,
        &mut rows,
    );
    if !child.wait().is_ok_and(|s| s.success()) || parsed.is_err() {
        return;
    }
    if mode == Mode::Risk {
        let mut status = git(root);
        status
            .args(["status", "--porcelain=v1", "-z", "--no-renames", "--"])
            .args(index.keys());
        if let Ok(out) = status.output() {
            if out.status.success() {
                for record in out.stdout.split(|b| *b == 0) {
                    let Some(path) = record.get(3..).and_then(|p| std::str::from_utf8(p).ok())
                    else {
                        continue;
                    };
                    if let Some(originals) = index.get(Path::new(path)) {
                        for original in originals {
                            rows.entry(original.clone()).or_default().dirty = true;
                        }
                    }
                }
            }
        }
    }
    result.extend(rows);
}

fn parse_history(
    stream: impl BufRead,
    index: &mut Index,
    mode: Mode,
    result: &mut Results,
) -> std::io::Result<()> {
    let mut fields = stream.split(0);
    let mut header = String::new();
    let mut seen = HashSet::new();
    while let Some(field) = fields.next() {
        let field = field?;
        if field.is_empty() {
            header = String::from_utf8_lossy(&fields.next().transpose()?.unwrap_or_default())
                .into_owned();
            seen.clear();
            continue;
        }
        let text = String::from_utf8_lossy(&field);
        let text = text.trim_start_matches('\n');
        let mut previous = None;
        let (churn, name) = match mode {
            Mode::Risk => {
                let mut parts = text.splitn(3, '\t');
                let mut number = || {
                    parts
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or_default()
                };
                let churn = number().saturating_add(number());
                let Some(path) = parts.next() else { continue };
                (churn, PathBuf::from(path))
            }
            Mode::Activity => {
                let mut filename = || -> std::io::Result<PathBuf> {
                    let bytes = fields.next().transpose()?.unwrap_or_default();
                    Ok(PathBuf::from(String::from_utf8_lossy(&bytes).as_ref()))
                };
                if text.starts_with('R') {
                    previous = Some(filename()?);
                }
                (0, filename()?)
            }
        };
        let mut parts = header.splitn(3, '\x1f');
        let (Some(commit), Some(time), Some(author)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        for ancestor in name.ancestors() {
            if let Some(originals) = index.get(ancestor) {
                for original in originals {
                    let stats = result.entry(original.clone()).or_default();
                    stats.churn = stats.churn.saturating_add(churn);
                    if seen.insert(original.clone()) {
                        stats.commits += 1;
                        if stats.commits == 1 {
                            stats.latest = commit.into();
                            stats.timestamp = time.parse().unwrap_or(0);
                            stats.author = author.into();
                        }
                    }
                }
            }
        }
        if let Some(old) = previous {
            if let Some(requested) = index.remove(&name) {
                index.entry(old).or_default().extend(requested);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_renames_and_counts_directory_commits_once() {
        let input=b"\0abcd\x1f170\x1fAda\0\nR100\0old name\0src/a\nb\0M\0src/b\0\0efgh\x1f42\x1fLin\0\nA\0old name\0";
        let mut index = Index::from([
            ("src".into(), vec!["src".into()]),
            ("src/a\nb".into(), vec!["new".into()]),
        ]);
        let mut rows = Results::new();
        parse_history(&input[..], &mut index, Mode::Activity, &mut rows).unwrap();
        assert_eq!(rows[Path::new("src")].commits, 1);
        let new = &rows[Path::new("new")];
        assert_eq!(new.commits, 2);
        assert_eq!(new.latest, "abcd");
        assert_eq!(new.author, "Ada");
        assert_eq!(new.timestamp, 170);
    }

    #[test]
    fn churn_is_per_path_with_binary_and_tabbed_names() {
        let input=b"\0abcd\x1f170\x1fAda\0\n3\t2\ta\tb\0-\t-\tbinary\0\0efgh\x1f42\x1fLin\0\n10\t5\ta\tb\0";
        let mut index = Index::from([
            ("a\tb".into(), vec!["./a\tb".into()]),
            ("binary".into(), vec!["binary".into()]),
        ]);
        let mut rows = Results::new();
        parse_history(&input[..], &mut index, Mode::Risk, &mut rows).unwrap();
        assert_eq!(rows[Path::new("./a\tb")].commits, 2);
        assert_eq!(rows[Path::new("./a\tb")].churn, 20);
        assert_eq!(rows[Path::new("binary")].churn, 0);
    }
}
