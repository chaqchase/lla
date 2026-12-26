//! Local project markers shared by the CLI and project_context. Detection never
//! launches a toolchain (even a version probe can trigger a shim download).
use std::path::{Path, PathBuf};

pub const MARKERS: &[(&str, &[&str])] = &[
    ("rust", &["Cargo.toml"]),
    ("node", &["package.json", "pnpm-workspace.yaml"]),
    (
        "python",
        &["pyproject.toml", "requirements.txt", "setup.py", "Pipfile"],
    ),
    ("go", &["go.mod", "go.work"]),
];

/// Limit upward discovery to the owning repository. A manifest in the user's
/// home directory or the filesystem root must not expand an unrelated scan.
pub fn candidates(start: &Path) -> impl Iterator<Item = &Path> {
    let home = dirs::home_dir();
    let mut done = false;
    start.ancestors().take_while(move |candidate| {
        if done
            || (*candidate != start
                && (candidate.parent().is_none() || Some(*candidate) == home.as_deref()))
        {
            return false;
        }
        done = candidate.join(".git").symlink_metadata().is_ok();
        true
    })
}

pub fn nearest(path: &Path) -> Option<PathBuf> {
    let start = if path.is_dir() { path } else { path.parent()? };
    candidates(start)
        .find(|candidate| {
            MARKERS.iter().any(|(_, markers)| {
                markers
                    .iter()
                    .any(|marker| candidate.join(marker).is_file())
            })
        })
        .map(Path::to_owned)
}

pub fn ecosystems(path: &Path) -> Vec<&'static str> {
    MARKERS
        .iter()
        .filter_map(|(name, markers)| {
            markers
                .iter()
                .any(|marker| path.join(marker).is_file())
                .then_some(*name)
        })
        .collect()
}

pub fn lockfiles(root: &Path, ecosystem: &str) -> Vec<&'static str> {
    let names: &[&str] = match ecosystem {
        "rust" => &["Cargo.lock"],
        "node" => &[
            "package-lock.json",
            "npm-shrinkwrap.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lockb",
            "bun.lock",
        ],
        "python" => &[
            "uv.lock",
            "poetry.lock",
            "Pipfile.lock",
            "pdm.lock",
            "pylock.toml",
        ],
        "go" => &["go.sum", "go.work.sum"],
        _ => &[],
    };
    let mut found = names
        .iter()
        .copied()
        .filter(|name| root.join(name).is_file())
        .collect::<Vec<_>>();
    if ecosystem == "python" && found.is_empty() && root.join("requirements.txt").is_file() {
        found.push("requirements.txt");
    }
    found
}
