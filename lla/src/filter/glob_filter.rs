use super::FileFilter;
use crate::error::Result;
use globset::{Glob, GlobMatcher};
use std::path::PathBuf;

pub struct GlobFilter {
    pattern: GlobMatcher,
}

impl GlobFilter {
    pub fn new(pattern: String) -> Result<Self> {
        Ok(Self {
            pattern: Glob::new(&pattern)
                .map_err(|e| crate::error::LlaError::Filter(e.to_string()))?
                .compile_matcher(),
        })
    }
}

impl FileFilter for GlobFilter {
    fn filter_files(&self, files: &[PathBuf]) -> Result<Vec<PathBuf>> {
        Ok(files
            .iter()
            .filter(|file| {
                file.file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| self.pattern.is_match(name) || self.pattern.is_match(file))
                    .unwrap_or(false)
            })
            .cloned()
            .collect())
    }
}
