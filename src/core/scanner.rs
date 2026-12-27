use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::core::hash::compute_partial_hash;
use crate::core::model::IndexedFile;
use crate::core::path_utils::{extract_stem_and_ext_lower, normalize_media_stem};

/// High-speed indexed view of candidate media files found under search directories.
#[derive(Debug, Default, Clone)]
pub struct MediaIndex {
    pub files: Vec<IndexedFile>,
    pub by_name_lower: HashMap<String, Vec<usize>>,
    pub by_stem_lower: HashMap<String, Vec<usize>>,
    pub by_normalized_stem: HashMap<String, Vec<usize>>,
    pub by_size: HashMap<u64, Vec<usize>>,
    pub by_partial_hash: HashMap<String, Vec<usize>>,
}

impl MediaIndex {
    /// Recursively indexes files across all provided search directories.
    ///
    /// Overlapping directories and duplicate paths are deduplicated cleanly,
    /// and unreadable entries are skipped without aborting the scan.
    pub fn scan_directories(dirs: &[PathBuf]) -> Self {
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();
        let mut raw_entries: Vec<(PathBuf, u64)> = Vec::new();

        for dir in dirs {
            if !dir.exists() {
                continue;
            }
            let canon_root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let size_bytes = meta.len();
                let path = entry.into_path();
                // Since `follow_links(false)` never traverses directory symlinks beneath `dir`,
                // canonicalizing `dir` once and joining the relative path deduplicates overlapping
                // roots without issuing a `canonicalize` syscall per file.
                let dedup_key = path
                    .strip_prefix(dir)
                    .map_or_else(|_| path.clone(), |rel| canon_root.join(rel));
                if !seen_paths.insert(dedup_key) {
                    continue;
                }
                raw_entries.push((path, size_bytes));
            }
        }

        let files: Vec<IndexedFile> = raw_entries
            .into_par_iter()
            .filter_map(|(path, size_bytes)| build_indexed_file(path, size_bytes))
            .collect();

        let mut index = Self {
            files,
            ..Self::default()
        };
        index.rebuild_lookup_maps();
        index
    }

    /// Computes partial BLAKE3 hashes in parallel for indexed files matching any of `target_sizes`.
    pub fn ensure_partial_hashes_for_sizes(&mut self, target_sizes: &HashSet<u64>) {
        if target_sizes.is_empty() {
            return;
        }
        let target_indices: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.partial_hash.is_none() && target_sizes.contains(&f.size_bytes))
            .map(|(i, _)| i)
            .collect();

        self.compute_hashes_for_indices(&target_indices);
    }

    /// Computes partial BLAKE3 hashes in parallel for all indexed files that lack one.
    pub fn ensure_all_partial_hashes(&mut self) {
        let target_indices: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.partial_hash.is_none())
            .map(|(i, _)| i)
            .collect();

        self.compute_hashes_for_indices(&target_indices);
    }

    /// Computes partial BLAKE3 hashes in parallel for a specific subset of candidate indices.
    pub fn compute_hashes_for_indices(&mut self, indices: &[usize]) {
        if indices.is_empty() {
            return;
        }
        let paths: Vec<(usize, PathBuf)> = indices
            .iter()
            .filter_map(|&idx| {
                self.files
                    .get(idx)
                    .filter(|f| f.partial_hash.is_none())
                    .map(|f| (idx, f.path.clone()))
            })
            .collect();

        let results: Vec<(usize, Option<String>)> = paths
            .into_par_iter()
            .map(|(idx, path)| {
                let hash = compute_partial_hash(&path).ok().map(|(_, h)| h);
                (idx, hash)
            })
            .collect();

        for (idx, hash_opt) in results {
            if let Some(hash) = hash_opt {
                self.by_partial_hash
                    .entry(hash.clone())
                    .or_default()
                    .push(idx);
                if let Some(file) = self.files.get_mut(idx) {
                    file.partial_hash = Some(hash);
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn rebuild_lookup_maps(&mut self) {
        self.by_name_lower.clear();
        self.by_stem_lower.clear();
        self.by_normalized_stem.clear();
        self.by_size.clear();
        self.by_partial_hash.clear();

        for (idx, f) in self.files.iter().enumerate() {
            self.by_name_lower
                .entry(f.file_name_lower.clone())
                .or_default()
                .push(idx);
            self.by_stem_lower
                .entry(f.stem_lower.clone())
                .or_default()
                .push(idx);
            let norm_stem = normalize_media_stem(&f.stem_lower);
            self.by_normalized_stem
                .entry(norm_stem)
                .or_default()
                .push(idx);
            self.by_size.entry(f.size_bytes).or_default().push(idx);
            if let Some(ref hash) = f.partial_hash {
                self.by_partial_hash
                    .entry(hash.clone())
                    .or_default()
                    .push(idx);
            }
        }
    }
}

fn build_indexed_file(path: PathBuf, size_bytes: u64) -> Option<IndexedFile> {
    let file_name = path.file_name()?.to_string_lossy().into_owned();
    let file_name_lower = file_name.to_lowercase();
    let (stem_lower, extension_lower) = extract_stem_and_ext_lower(&file_name);
    Some(IndexedFile {
        path,
        file_name,
        file_name_lower,
        stem_lower,
        extension_lower,
        size_bytes,
        partial_hash: None,
    })
}

/// Checks if a path looks like a common Adobe Premiere cache/temp artifact that should not
/// be preferred as a primary source relink candidate unless hash/filename matches directly.
pub fn is_likely_cache_artifact(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("cfa" | "pek" | "ims" | "mcdb" | "tmp"))
}
