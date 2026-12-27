//! Shared, compiled once per root. Navigation and actions have different eligibility.
use super::args::Args;
use crate::{
    config::Config,
    error::{LlaError, Result},
    filter::*,
    lister::ExcludedPaths,
};
use lla_plugin_interface::proto::EntryMetadata;
use std::path::{Path, PathBuf};

/// Operators inside quoted terms and brace globs belong to the pattern.
fn split_terms<'a>(input: &'a str, separator: &str) -> Result<Vec<&'a str>> {
    let (mut quoted, mut escaped, mut depth, mut start) = (false, false, 0usize, 0);
    let mut out = Vec::new();
    for (i, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && i >= start && input[i..].starts_with(separator) => {
                out.push(&input[start..i]);
                start = i + separator.len();
            }
            _ => {}
        }
    }
    if quoted && !input.starts_with("regex:") {
        return Err(LlaError::Filter("Unclosed quoted pattern".into()));
    }
    out.push(&input[start..]);
    Ok(out)
}

fn expression(input: &str, sensitive: bool) -> Result<Box<dyn FileFilter>> {
    let text = input.trim();
    if text.is_empty() {
        return Err(LlaError::Filter("Empty filter".into()));
    }
    {
        for (op, kind) in [
            (" OR ", FilterOperation::Or),
            (" XOR ", FilterOperation::Xor),
            (" AND ", FilterOperation::And),
        ] {
            let parts = split_terms(text, op)?;
            if parts.len() > 1 {
                let mut group = CompositeFilter::new(kind);
                if kind == FilterOperation::Xor && parts.len() != 2 {
                    return Err(LlaError::Filter("XOR expects two filters".into()));
                }
                for part in parts {
                    group.add_filter(expression(part, sensitive)?)
                }
                return Ok(Box::new(group));
            }
        }
        if let Some(rest) = text.strip_prefix("NOT ") {
            let mut group = CompositeFilter::new(FilterOperation::Not);
            group.add_filter(expression(rest, sensitive)?);
            return Ok(Box::new(group));
        }
        if let Some(rest) = text.strip_prefix("regex:") {
            return Ok(Box::new(RegexFilter::new(if sensitive {
                rest.into()
            } else {
                format!("(?i){rest}")
            })?));
        }
        let comma = split_terms(text, ",")?;
        if comma.len() > 1 && !text.starts_with('+') {
            let mut group = CompositeFilter::new(FilterOperation::Or);
            for term in comma {
                group.add_filter(expression(term, sensitive)?)
            }
            return Ok(Box::new(group));
        }
    }
    let text = if sensitive {
        text.to_owned()
    } else {
        text.to_lowercase()
    };
    let filter: Box<dyn FileFilter> = if let Some(g) = text.strip_prefix("glob:") {
        Box::new(GlobFilter::new(g.to_owned())?)
    } else if let Some(ext) = text.strip_prefix('.') {
        Box::new(ExtensionFilter::new(ext.to_owned()))
    } else {
        Box::new(PatternFilter::new(text))
    };
    Ok(if sensitive {
        filter
    } else {
        Box::new(CaseInsensitiveFilter::new(filter))
    })
}
pub struct Selection {
    root: PathBuf,
    excluded: ExcludedPaths,
    filters: Vec<Box<dyn FileFilter>>,
    max_depth: Option<usize>,
    no_hidden: bool,
    only_hidden: bool,
    files: bool,
    dirs: bool,
    links: bool,
    target: bool,
    dereference: bool,
    include_dirs: bool,
    size: Option<NumericRange>,
    modified: Option<TimeRange>,
    created: Option<TimeRange>,
}
impl Selection {
    pub fn new(a: &Args, c: &Config) -> Result<Self> {
        let root = PathBuf::from(&a.directory);
        Ok(Self {
            excluded: ExcludedPaths::new(c, &root),
            root,
            filters: a
                .filter
                .iter()
                .chain(&a.refine_filters)
                .map(|s| expression(s, a.case_sensitive))
                .collect::<Result<_>>()?,
            max_depth: a.explicit_depth,
            no_hidden: a.no_dotfiles,
            only_hidden: a.dotfiles_only,
            files: !a.dirs_only && !a.symlinks_only && !a.no_files,
            dirs: !a.files_only && !a.symlinks_only && !a.no_dirs,
            links: !a.no_symlinks && !a.files_only && !a.dirs_only,
            target: a.show_symlinks && !a.no_symlinks && (a.files_only || a.dirs_only),
            dereference: a.dereference_symlinks,
            include_dirs: a.include_dirs,
            size: a.size_filter.clone(),
            modified: a.modified_filter.clone(),
            created: a.created_filter.clone(),
        })
    }
    pub fn navigate(&self, p: &Path) -> bool {
        let rel = p.strip_prefix(&self.root).unwrap_or(p);
        !self.excluded.contains(p)
            && !self.max_depth.is_some_and(|n| rel.components().count() > n)
            && !(self.no_hidden
                && rel
                    .components()
                    .any(|c| c.as_os_str().as_encoded_bytes().starts_with(b".")))
    }
    pub fn named(&self, p: &Path) -> bool {
        if !self.navigate(p) {
            return false;
        }
        let hidden = p
            .file_name()
            .is_some_and(|s| s.as_encoded_bytes().starts_with(b"."));
        if (self.only_hidden && !hidden) || (self.no_hidden && hidden) {
            return false;
        }
        if self.filters.is_empty() {
            return true;
        }
        let rel = p
            .strip_prefix(&self.root)
            .ok()
            .filter(|x| !x.as_os_str().is_empty())
            .unwrap_or(p)
            .to_owned();
        self.filters.iter().all(|f| {
            f.filter_files(std::slice::from_ref(&rel))
                .is_ok_and(|v| !v.is_empty())
        })
    }
    pub fn metadata(&self, m: &EntryMetadata, target: Option<&std::fs::Metadata>) -> bool {
        let ty = if m.is_symlink {
            self.links
                || self.target
                    && target.is_some_and(|t| t.is_file() && self.files || t.is_dir() && self.dirs)
        } else {
            m.is_dir && self.dirs || m.is_file && self.files
        };
        ty && self.size.as_ref().is_none_or(|r| r.matches(m.size))
            && self
                .modified
                .as_ref()
                .is_none_or(|r| m.modified != 0 && r.matches_epoch_secs(m.modified))
            && self
                .created
                .as_ref()
                .is_none_or(|r| m.created != 0 && r.matches_epoch_secs(m.created))
    }
    pub fn accepts(&self, p: &Path, folder: bool) -> bool {
        if !self.named(p) {
            return false;
        }
        if self.size.is_none()
            && self.modified.is_none()
            && self.created.is_none()
            && self.files
            && self.dirs
            && self.links
        {
            return true;
        }
        let Ok(m) = p.symlink_metadata() else {
            return false;
        };
        self.matches_metadata(p, &m, folder)
    }
    pub(super) fn matches_metadata(&self, p: &Path, m: &std::fs::Metadata, folder: bool) -> bool {
        let target = if m.is_symlink() {
            p.metadata().ok()
        } else {
            None
        };
        let mut md = super::file_utils::convert_metadata(if self.dereference {
            target.as_ref().unwrap_or(m)
        } else {
            m
        });
        md.is_symlink = m.is_symlink();
        if folder && self.include_dirs && self.size.is_some() && !md.is_symlink {
            md.size = super::file_utils::calculate_dir_size(p).unwrap_or(0)
        }
        self.metadata(&md, target.as_ref())
    }
    pub fn deleted(&self, p: &Path) -> bool {
        self.files
            && self.size.is_none()
            && self.modified.is_none()
            && self.created.is_none()
            && self.named(p)
    }
}
