//! Local inspection commands. Neither operation invokes the plugin lifecycle.
mod diagnostics;
mod overview;

pub use diagnostics::doctor;
pub use overview::project;

use std::path::{Path, PathBuf};

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

// Resolve tools without executing version probes. In particular, shims can
// download a toolchain or execute project-local configuration on invocation.
fn available(program: &str) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    let check = |p: PathBuf| {
        if executable(&p) {
            return Some(p);
        }
        #[cfg(windows)]
        for extension in ["exe", "cmd", "bat", "com"] {
            let candidate = p.with_extension(extension);
            if executable(&candidate) {
                return Some(candidate);
            }
        }
        None
    };
    if Path::new(program).components().count() > 1 {
        return check(program.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| check(dir.join(program)))
}

// Keep user-controlled names and manifest values on one terminal line.
fn display(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}
