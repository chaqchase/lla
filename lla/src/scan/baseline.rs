//! A baseline captures all folder totals. The regular JSON report is intentionally
//! top-N and cannot be used to infer that an unlisted folder disappeared.
use super::{
    format, history,
    model::{Report, Scan},
    rules::Category,
    walk::Node,
    ScanOptions,
};
use crate::error::{LlaError, Result};
use crate::theme::report as ui;
use colored::ColoredString;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const VERSION: u8 = 1;
const POLICY: &str = if cfg!(any(unix, windows)) {
    "allocated-bytes-v1/no-links/same-device"
} else {
    "file-bytes-v1/no-links"
};

#[derive(Debug, Serialize, Deserialize)]
struct Folder {
    bytes: u64,
    // Inclusive folder totals; project totals exclude nested projects.
    project_bytes: Option<u64>,
    incomplete: bool,
    unreadable: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Baseline {
    #[serde(default)]
    lla_usage: u8,
    captured: i64,
    policy: String,
    volumes: BTreeMap<PathBuf, String>,
    scanned_bytes: u64,
    categories: BTreeMap<String, u64>,
    folders: BTreeMap<PathBuf, Folder>,
}

#[derive(Debug, Serialize)]
struct Change {
    path: PathBuf,
    state: &'static str,
    before: Option<u64>,
    after: Option<u64>,
    delta: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub(super) struct Comparison {
    from: i64,
    to: i64,
    delta: Option<i64>,
    categories: Vec<Change>,
    projects: Vec<Change>,
    folders: Vec<Change>,
}

#[derive(Default, Serialize)]
pub(super) struct Results {
    #[serde(skip_serializing_if = "Option::is_none")]
    saved: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison: Option<Comparison>,
}

fn volume_id(path: &Path) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("dev-{}", fs::metadata(path)?.dev()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
        let input: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut volume = vec![0u16; 32768];
        let mut serial = 0;
        // Both APIs receive NUL-terminated UTF-16 and an explicitly sized output buffer.
        unsafe {
            if GetVolumePathNameW(input.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) == 0
                || GetVolumeInformationW(
                    volume.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    &mut serial,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(format!("volume-{serial}"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        Ok(path.display().to_string())
    }
}

impl Baseline {
    fn capture(scan: &Scan, report: &Report) -> Result<Self> {
        let mut folders = BTreeMap::new();
        let mut volumes = BTreeMap::new();
        for (root, node) in &scan.roots {
            if !node.dir {
                return Err(LlaError::Other(
                    "Usage comparisons require directory roots.".into(),
                ));
            }
            volumes.insert(root.clone(), volume_id(root)?);
            inventory(root, node, false, &mut folders);
        }
        let categories = report
            .groups
            .iter()
            .filter(|g| g.category != Category::System)
            .map(|g| (g.category.key().to_owned(), g.size))
            .collect();
        Ok(Self {
            lla_usage: VERSION,
            captured: report.now,
            policy: POLICY.to_owned(),
            volumes,
            scanned_bytes: scan.scanned_bytes(),
            categories,
            folders,
        })
    }

    pub(super) fn load(source: &str) -> Result<Self> {
        let path = if valid_id(source) {
            history::root()?
                .join("baselines")
                .join(format!("{source}.json"))
        } else {
            PathBuf::from(source)
        };
        Self::from_file(&path)
    }

    fn from_file(path: &Path) -> Result<Self> {
        let data:Self=history::read(path).map_err(|err| {
            let hint="Use a file from lla scan --save. Legacy --json reports contain only the top items.";
            LlaError::Other(format!("{err}. {hint}"))
        })?;
        if data.lla_usage != VERSION
            || data.volumes.is_empty()
            || data
                .volumes
                .keys()
                .any(|p| !p.is_absolute() || !data.folders.contains_key(p))
            || data.folders.iter().any(|(p, folder)| {
                folder.project_bytes.is_some_and(|size| size > folder.bytes)
                    || p.components()
                        .any(|part| part == std::path::Component::ParentDir)
                    || !data.volumes.keys().any(|root| p.starts_with(root))
                    || (!data.volumes.contains_key(p)
                        && p.parent()
                            .is_none_or(|parent| !data.folders.contains_key(parent)))
            })
        {
            return Err(LlaError::Other(
                "Invalid or unsupported usage baseline".into(),
            ));
        }
        Ok(data)
    }

    fn incomplete(&self) -> bool {
        self.volumes.keys().any(|p| self.folders[p].unreadable > 0)
    }

    fn known(&self, path: &Path) -> bool {
        // An unreadable parent hides all of its previously visible children.
        // A readable sibling remains comparable.
        self.folders.get(path).is_none_or(|f| f.unreadable == 0)
            && !path
                .ancestors()
                .any(|p| self.folders.get(p).is_some_and(|f| f.incomplete))
    }

    fn compare(&self, previous: &Self) -> Result<Comparison> {
        if self.volumes != previous.volumes || self.policy != previous.policy {
            return Err(LlaError::Other("Usage baseline has different roots, volumes or collection policy. Scan the same roots or save a new baseline.".into()));
        }
        let complete = !self.incomplete() && !previous.incomplete();
        let mut comparison = Comparison {
            from: previous.captured,
            to: self.captured,
            delta: delta(previous.scanned_bytes, self.scanned_bytes, complete),
            categories: vec![],
            projects: vec![],
            folders: vec![],
        };
        for (category, bytes) in &self.categories {
            change(
                &mut comparison.categories,
                Path::new(category),
                previous.categories.get(category).copied(),
                Some(*bytes),
                complete,
                None,
            );
        }
        let keys: BTreeSet<_> = self.folders.keys().chain(previous.folders.keys()).collect();
        for path in keys {
            let known = self.known(path) && previous.known(path);
            let old = previous.folders.get(path);
            let new = self.folders.get(path);
            let project = path.ancestors().find(|p| {
                [self, previous]
                    .iter()
                    .any(|b| b.folders.get(*p).is_some_and(|f| f.project_bytes.is_some()))
            });
            change(
                &mut comparison.folders,
                path,
                old.map(|f| f.bytes),
                new.map(|f| f.bytes),
                known,
                project,
            );
            let a = old.and_then(|f| f.project_bytes);
            let b = new.and_then(|f| f.project_bytes);
            if a.is_some() || b.is_some() {
                change(&mut comparison.projects, path, a, b, known, None);
            }
        }
        for list in [
            &mut comparison.projects,
            &mut comparison.folders,
            &mut comparison.categories,
        ] {
            list.sort_by_key(|c| std::cmp::Reverse(c.delta.map(i64::unsigned_abs)));
        }
        Ok(comparison)
    }
}

fn inventory(
    path: &Path,
    node: &Node,
    inside_build: bool,
    out: &mut BTreeMap<PathBuf, Folder>,
) -> u64 {
    let build = inside_build || node.tag != 0;
    let nested: u64 = node
        .children
        .iter()
        .filter(|child| child.dir)
        .map(|child| inventory(&path.join(&*child.name), child, build, out))
        .sum();
    // A dependency's package.json inside node_modules is not a new project.
    let project = node.project && !build;
    out.insert(
        path.to_path_buf(),
        Folder {
            bytes: node.size,
            project_bytes: project.then_some(node.size.saturating_sub(nested)),
            incomplete: node.incomplete,
            unreadable: node.unreadable,
        },
    );
    if project {
        node.size
    } else {
        nested
    }
}

fn delta(before: u64, after: u64, known: bool) -> Option<i64> {
    known
        .then(|| i64::try_from(i128::from(after) - i128::from(before)).ok())
        .flatten()
}

fn change(
    list: &mut Vec<Change>,
    path: &Path,
    before: Option<u64>,
    after: Option<u64>,
    known: bool,
    project: Option<&Path>,
) {
    if known && before == after {
        return;
    }
    let delta = delta(before.unwrap_or_default(), after.unwrap_or_default(), known);
    let state = match (before, after, delta) {
        (_, _, None) => "unknown",
        (None, _, _) => "new",
        (_, None, _) => "removed",
        (_, _, Some(n)) if n > 0 => "grown",
        _ => "shrunk",
    };
    list.push(Change {
        path: path.to_owned(),
        before,
        after,
        delta,
        state,
        project: project.map(Path::to_owned),
    });
}

fn valid_id(value: &str) -> bool {
    value.strip_prefix("usage-").is_some_and(|digits| {
        let parts: Vec<_> = digits.split('-').collect();
        parts.len() == 3
            && parts[0].len() == 20
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn managed(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let dir = root.join("baselines");
    let mut files = vec![];
    if !dir.try_exists()? {
        return Ok(files);
    }
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(LlaError::Other("Invalid baseline directory".into()));
    }
    for file in fs::read_dir(dir)? {
        let file = file?;
        if !file.file_type()?.is_file() {
            continue;
        }
        let path = file.path();
        if let Some(id) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|n| valid_id(n))
        {
            files.push((id.to_owned(), path));
        }
    }
    files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    Ok(files)
}

fn trim(root: &Path, keep: usize) -> Result<usize> {
    let mut removed = 0;
    for (_, path) in managed(root)?.into_iter().skip(keep) {
        // Never delete arbitrary files in the state directory.
        Baseline::from_file(&path)?;
        fs::remove_file(path)?;
        removed += 1;
    }
    Ok(removed)
}

pub(super) fn manage(root: &Path, clear: bool, as_json: bool) -> Result<()> {
    if clear {
        let removed = trim(root, 0)?;
        if as_json {
            println!("{}", serde_json::json!({"cleared":removed}));
        } else {
            println!(
                "{}",
                ui::success(format!("Cleared {removed} managed usage baselines."))
            );
        }
    } else {
        let mut result = Vec::new();
        let files = managed(root)?;
        if !as_json {
            println!("{}", ui::heading("Usage baselines"));
            if files.is_empty() {
                println!(
                    "  {}",
                    ui::muted("No managed baselines. Use lla scan --remember to save one.")
                );
            }
        }
        for (id, path) in files {
            let data = Baseline::from_file(&path)?;
            let roots: Vec<_> = data.volumes.keys().collect();
            if as_json {
                result.push(serde_json::json!({"id":id,"captured":data.captured,"roots":roots,"bytes":data.scanned_bytes,"incomplete":data.incomplete()}));
            } else {
                let mut header = vec![
                    ui::highlight(id),
                    ui::text(ui::timestamp(data.captured)),
                    ui::label(format::size(data.scanned_bytes)),
                ];
                if data.incomplete() {
                    header.push(ui::warning("Incomplete"));
                }
                println!("{}", ui::row(2, &header));
                for root in roots {
                    println!("    {}", ui::path(format::visible(root)));
                }
            }
        }
        if as_json {
            println!("{}", serde_json::Value::Array(result));
        }
    }
    Ok(())
}

pub(super) fn process(
    scan: &Scan,
    report: &Report,
    options: &ScanOptions,
    previous: Option<&Baseline>,
) -> Result<Results> {
    if previous.is_none() && !options.remember && options.save.is_none() {
        return Ok(Results::default());
    }
    let current = Baseline::capture(scan, report)?;
    let comparison = previous.map(|old| current.compare(old)).transpose()?;
    if let Some(path) = &options.save {
        history::write(path, &current, false)?;
    }
    let mut baseline_id = None;
    if options.remember {
        let root = history::root()?;
        let dir = root.join("baselines");
        fs::create_dir_all(&dir)?;
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(LlaError::Other("Invalid baseline directory".into()));
        }
        let id = format!("usage-{}", history::id());
        history::write(&dir.join(format!("{id}.json")), &current, false)?;
        trim(&root, options.retain.unwrap_or(10))?;
        baseline_id = Some(id);
    }
    Ok(Results {
        saved: options.save.clone(),
        baseline_id,
        comparison,
    })
}

fn signed(delta: Option<i64>, width: usize) -> ColoredString {
    match delta {
        None => ui::warning(format!("{:>width$}", "unknown")),
        Some(0) => ui::muted(format!("{:>width$}", "0 B")),
        Some(n) => {
            let sign = if n < 0 { "−" } else { "+" };
            let value = format!("{sign}{}", format::size(n.unsigned_abs()));
            let amount = format!("{value:>width$}");
            if n < 0 {
                ui::success(amount)
            } else {
                ui::warning(amount)
            }
        }
    }
}

fn change_row(item: &Change, path: ColoredString, indent: usize) -> String {
    ui::row(
        indent,
        &[
            signed(item.delta, 10),
            ui::label(format!("{:<7}", item.state)),
            path,
        ],
    )
}

impl Results {
    pub fn print(&self, top: usize) {
        if let Some(path) = &self.saved {
            println!(
                "{}",
                ui::row(
                    0,
                    &[
                        ui::success("Saved usage baseline to"),
                        ui::path(format::visible(path))
                    ]
                )
            );
        }
        if let Some(id) = &self.baseline_id {
            println!(
                "{}",
                ui::row(0, &[ui::success("Saved usage baseline"), ui::highlight(id)])
            );
        }
        if let Some(diff) = &self.comparison {
            println!(
                "\n{}",
                ui::row(
                    0,
                    &[
                        ui::heading("Usage change since"),
                        ui::text(ui::timestamp(diff.from)),
                        signed(diff.delta, 0)
                    ]
                )
            );
            if diff.delta.is_none() {
                println!(
                    "  {}",
                    ui::warning(
                        "Incomplete coverage. Unknown changes are excluded from growth estimates."
                    )
                );
            }
            for (title, items) in [
                ("Categories", &diff.categories),
                ("Projects", &diff.projects),
                ("Folders (inclusive)", &diff.folders),
            ] {
                if items.is_empty() {
                    continue;
                }
                println!("\n{}", ui::heading(title));
                for item in items.iter().take(top) {
                    let name = if title == "Categories" {
                        let key = format::visible(&item.path);
                        ui::text(
                            Category::ALL
                                .iter()
                                .find(|c| c.key() == key)
                                .map_or(key.as_str(), |c| c.label()),
                        )
                    } else {
                        ui::path(format::visible(&item.path))
                    };
                    println!("{}", change_row(item, name, 2));
                    if title == "Projects" {
                        for nested in diff
                            .folders
                            .iter()
                            .filter(|f| {
                                f.project.as_ref() == Some(&item.path) && f.path != item.path
                            })
                            .take(3)
                        {
                            let rel = nested.path.strip_prefix(&item.path).unwrap_or(&nested.path);
                            println!("{}", change_row(nested, ui::path(format::visible(rel)), 6));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{model, rules::Rules, walk};

    #[test]
    fn usage_deltas_remain_distinct_in_plain_text() {
        assert_eq!(signed(None, 0).trim(), "unknown");
        assert_eq!(signed(Some(0), 0).trim(), "0 B");
        assert_eq!(signed(Some(65_536), 0).trim(), "+65.5 kB");
        assert_eq!(signed(Some(-65_536), 0).trim(), "−65.5 kB");
    }

    fn capture(root: &Path) -> Baseline {
        let node = walk::scan(root, &walk::Progress::default());
        let scan = Scan {
            roots: vec![(root.to_owned(), node)],
            volume: None,
            elapsed: std::time::Duration::ZERO,
            custom: true,
        };
        let report = model::build(&scan, &Rules::new(None, vec![]), 123);
        Baseline::capture(&scan, &report).unwrap()
    }
    #[test]
    fn outside_top_ten_small_files_and_unknown_coverage() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for n in 0..12 {
            let path = root.join(format!("app{n}"));
            fs::create_dir_all(path.join("target")).unwrap();
            fs::write(path.join("Cargo.toml"), "[package]").unwrap();
            fs::write(path.join("target/a"), vec![2; 4096 * (12 - n)]).unwrap();
        }
        let old = capture(&root);
        let app = root.join("app11");
        let target = app.join("target");
        fs::write(target.join("b"), vec![3; 131072]).unwrap();
        #[cfg(unix)]
        fs::hard_link(target.join("b"), target.join("also-b")).unwrap();
        fs::remove_dir_all(root.join("app8")).unwrap();
        let mut current = capture(&root);
        let diff = current.compare(&old).unwrap();
        let growth = diff.projects.iter().find(|p| p.path == app).unwrap();
        assert_eq!(growth.state, "grown");
        assert!(growth.delta.unwrap() >= 131072 && growth.delta.unwrap() < 262144);
        assert!(diff.projects.iter().any(|p| p.state == "removed"));
        assert_eq!(
            diff.folders
                .iter()
                .find(|f| f.path == target)
                .unwrap()
                .project
                .as_deref(),
            Some(app.as_path())
        );
        current.folders.remove(&target);
        current.folders.get_mut(&app).unwrap().incomplete = true;
        current.folders.get_mut(&root).unwrap().unreadable = 1;
        let diff = current.compare(&old).unwrap();
        assert!(diff.delta.is_none());
        assert_eq!(
            diff.folders
                .iter()
                .find(|f| f.path == target)
                .unwrap()
                .state,
            "unknown"
        );
        current.policy = "different".into();
        assert!(current.compare(&old).is_err());
    }

    #[test]
    fn managed_retention_preserves_exports_and_recovery_records() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let data = capture(root);
        let dir = root.join("baselines");
        fs::create_dir(&dir).unwrap();
        let export = root.join("export.json");
        history::write(&export, &data, false).unwrap();
        assert!(history::write(&export, &data, false).is_err());
        Baseline::load(export.to_str().unwrap()).unwrap();
        let legacy = root.join("legacy.json");
        fs::write(&legacy, r#"{"categories":[]}"#).unwrap();
        assert!(Baseline::load(legacy.to_str().unwrap())
            .unwrap_err()
            .to_string()
            .contains("Legacy"));
        fs::write(root.join("payload"), "draft").unwrap();
        for _ in 0..3 {
            let file = dir.join(format!("usage-{}.json", history::id()));
            history::write(&file, &data, false).unwrap();
        }
        assert_eq!(trim(root, 1).unwrap(), 2);
        assert_eq!(trim(root, 0).unwrap(), 1);
        assert_eq!(fs::read_to_string(root.join("payload")).unwrap(), "draft");
        assert!(export.exists() && legacy.exists());
    }
}
