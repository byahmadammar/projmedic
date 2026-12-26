use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::core::model::{
    CacheCategory, CacheCategorySummary, CacheFileEntry, CacheLocationSummary, CacheReport,
    PremiereProject,
};
use crate::core::path_utils::{extract_file_name, extract_stem_and_ext_lower};

const MAX_LARGEST_CACHE_FILES: usize = 20;

/// Options controlling Adobe Premiere Pro media cache discovery and scanning.
#[derive(Debug, Clone)]
pub struct CacheScanOptions {
    /// Include standard OS Adobe Premiere Pro cache paths (`%APPDATA%\Adobe\Common`,
    /// `~/Library/Application Support/Adobe/Common`, `~/.local/share/Adobe/Common`).
    pub include_default_os_paths: bool,
    /// Additional user-supplied cache directories to inspect.
    pub custom_dirs: Vec<PathBuf>,
}

impl Default for CacheScanOptions {
    fn default() -> Self {
        Self {
            include_default_os_paths: true,
            custom_dirs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct CandidateCacheDir {
    label: String,
    path: PathBuf,
    is_project_local: bool,
    hint_category: Option<CacheCategory>,
}

/// Discovers and analyzes Adobe Premiere Pro media cache, peak files, render previews,
/// and auto-save directories without deleting or modifying any file.
pub fn analyze_media_cache(
    project: Option<&PremiereProject>,
    options: &CacheScanOptions,
) -> CacheReport {
    let candidates = discover_cache_locations(project, options);
    let media_stems = extract_project_media_stems(project);

    let per_location: Vec<(CacheLocationSummary, Vec<CacheFileEntry>)> = candidates
        .into_par_iter()
        .map(|cand| scan_single_location(&cand, &media_stems))
        .collect();

    let mut scanned_locations: Vec<CacheLocationSummary> = Vec::with_capacity(per_location.len());
    let mut category_totals: BTreeMap<CacheCategory, (usize, u64)> = BTreeMap::new();
    let mut all_files: Vec<CacheFileEntry> = Vec::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut project_matched_files = 0usize;
    let mut project_matched_bytes = 0u64;

    for (loc_summary, entries) in per_location {
        total_files += loc_summary.file_count;
        total_bytes += loc_summary.total_bytes;
        scanned_locations.push(loc_summary);

        for entry in entries {
            let cat_entry = category_totals.entry(entry.category).or_insert((0, 0));
            cat_entry.0 += 1;
            cat_entry.1 += entry.size_bytes;

            if entry.matches_project_media {
                project_matched_files += 1;
                project_matched_bytes += entry.size_bytes;
            }
            all_files.push(entry);
        }
    }

    scanned_locations.sort_by(|a, b| {
        b.total_bytes
            .cmp(&a.total_bytes)
            .then_with(|| b.exists.cmp(&a.exists))
            .then_with(|| a.path.cmp(&b.path))
    });

    let mut categories: Vec<CacheCategorySummary> = category_totals
        .into_iter()
        .map(|(category, (file_count, bytes))| CacheCategorySummary {
            category,
            file_count,
            total_bytes: bytes,
        })
        .collect();
    categories.sort_by(|a, b| {
        b.total_bytes
            .cmp(&a.total_bytes)
            .then_with(|| a.category.cmp(&b.category))
    });

    all_files.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    all_files.truncate(MAX_LARGEST_CACHE_FILES);

    CacheReport {
        scanned_locations,
        categories,
        largest_files: all_files,
        total_files,
        total_bytes,
        project_matched_files,
        project_matched_bytes,
    }
}

fn discover_cache_locations(
    project: Option<&PremiereProject>,
    options: &CacheScanOptions,
) -> Vec<CandidateCacheDir> {
    let mut raw: Vec<CandidateCacheDir> = Vec::new();

    if options.include_default_os_paths {
        for base in default_adobe_common_roots() {
            raw.push(CandidateCacheDir {
                label: "Adobe Media Cache Files".to_owned(),
                path: base.join("Media Cache Files"),
                is_project_local: false,
                hint_category: Some(CacheCategory::ConformedAudio),
            });
            raw.push(CandidateCacheDir {
                label: "Adobe Media Cache Database".to_owned(),
                path: base.join("Media Cache"),
                is_project_local: false,
                hint_category: Some(CacheCategory::CacheDatabase),
            });
            raw.push(CandidateCacheDir {
                label: "Adobe Peak Files".to_owned(),
                path: base.join("Peak Files"),
                is_project_local: false,
                hint_category: Some(CacheCategory::AudioPeaks),
            });
            raw.push(CandidateCacheDir {
                label: "Adobe Analyzer Cache".to_owned(),
                path: base.join("Analyzer Cache Files"),
                is_project_local: false,
                hint_category: Some(CacheCategory::Other),
            });
            raw.push(CandidateCacheDir {
                label: "Adobe Team Projects Cache".to_owned(),
                path: base.join("Team Projects Cache"),
                is_project_local: false,
                hint_category: Some(CacheCategory::CacheDatabase),
            });
        }
    }

    if let Some(proj) = project {
        if let Some(project_dir) = proj.source_path.parent() {
            let local_folders = [
                (
                    "Project Video Previews",
                    "Adobe Premiere Pro Video Previews",
                    CacheCategory::VideoPreviews,
                ),
                (
                    "Project Audio Previews",
                    "Adobe Premiere Pro Audio Previews",
                    CacheCategory::AudioPreviews,
                ),
                (
                    "Project Auto-Save",
                    "Adobe Premiere Pro Auto-Save",
                    CacheCategory::AutoSave,
                ),
                (
                    "Motion Graphics Template Media",
                    "Motion Graphics Template Media",
                    CacheCategory::Other,
                ),
            ];
            for (label, folder_name, cat) in local_folders {
                raw.push(CandidateCacheDir {
                    label: label.to_owned(),
                    path: project_dir.join(folder_name),
                    is_project_local: true,
                    hint_category: Some(cat),
                });
            }
        }

        for scratch in &proj.scratch_paths {
            let trimmed = scratch.trim();
            if !trimmed.is_empty() {
                raw.push(CandidateCacheDir {
                    label: "Project Scratch Path".to_owned(),
                    path: PathBuf::from(trimmed),
                    is_project_local: true,
                    hint_category: None,
                });
            }
        }
    }

    for custom in &options.custom_dirs {
        raw.push(CandidateCacheDir {
            label: format!(
                "Custom Cache ({})",
                custom.file_name().map_or_else(
                    || custom.display().to_string(),
                    |n| n.to_string_lossy().into_owned()
                )
            ),
            path: custom.clone(),
            is_project_local: false,
            hint_category: None,
        });
    }

    // Deduplicate paths (canonicalizing existing directories so overlapping entries are never double-counted).
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut deduped = Vec::with_capacity(raw.len());
    for cand in raw {
        let key = std::fs::canonicalize(&cand.path).unwrap_or_else(|_| cand.path.clone());
        if seen.insert(key) {
            deduped.push(cand);
        }
    }
    deduped
}

fn default_adobe_common_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(data_dir) = dirs::data_dir() {
        roots.push(data_dir.join("Adobe").join("Common"));
    }
    if let Some(local_data) = dirs::data_local_dir() {
        let p = local_data.join("Adobe").join("Common");
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    if let Some(cache_dir) = dirs::cache_dir() {
        let p = cache_dir.join("Adobe").join("Common");
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    roots
}

fn extract_project_media_stems(project: Option<&PremiereProject>) -> Vec<String> {
    let Some(proj) = project else {
        return Vec::new();
    };
    let mut stems: HashSet<String> = HashSet::new();
    for item in &proj.media_items {
        if item.is_synthetic {
            continue;
        }
        if let Some(orig) = item.primary_original_path() {
            let fname = extract_file_name(orig);
            let (stem, _) = extract_stem_and_ext_lower(&fname);
            // Ignore very short stems (<= 2 chars) to avoid noisy substring matches.
            if stem.chars().count() >= 3 {
                stems.insert(stem);
            }
        }
    }
    stems.into_iter().collect()
}

fn scan_single_location(
    cand: &CandidateCacheDir,
    media_stems: &[String],
) -> (CacheLocationSummary, Vec<CacheFileEntry>) {
    if !cand.path.exists() || !cand.path.is_dir() {
        return (
            CacheLocationSummary {
                label: cand.label.clone(),
                path: cand.path.clone(),
                exists: false,
                file_count: 0,
                total_bytes: 0,
                is_project_local: cand.is_project_local,
            },
            Vec::new(),
        );
    }

    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut entries = Vec::new();

    for entry in WalkDir::new(&cand.path)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.into_path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let size_bytes = meta.len();
        let category = classify_cache_file(&path, cand.hint_category);
        let file_name_lower = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        let matches_project_media = !media_stems.is_empty()
            && media_stems
                .iter()
                .any(|stem| file_name_lower.contains(stem.as_str()));

        file_count += 1;
        total_bytes += size_bytes;
        entries.push(CacheFileEntry {
            path,
            size_bytes,
            category,
            matches_project_media,
        });
    }

    (
        CacheLocationSummary {
            label: cand.label.clone(),
            path: cand.path.clone(),
            exists: true,
            file_count,
            total_bytes,
            is_project_local: cand.is_project_local,
        },
        entries,
    )
}

/// Classifies a Premiere cache file into its functional [`CacheCategory`].
pub fn classify_cache_file(path: &Path, hint: Option<CacheCategory>) -> CacheCategory {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let path_lower = path.to_string_lossy().to_lowercase();

    match ext.as_deref() {
        Some("cfa") => CacheCategory::ConformedAudio,
        Some("pek") => CacheCategory::AudioPeaks,
        Some("ims" | "mcdb" | "db" | "sqlite") => CacheCategory::CacheDatabase,
        Some("prproj") => CacheCategory::AutoSave,
        Some("mpeg" | "mpg" | "mov" | "mxf" | "avi" | "mp4" | "prv") => {
            if path_lower.contains("audio preview") {
                CacheCategory::AudioPreviews
            } else {
                CacheCategory::VideoPreviews
            }
        }
        Some("wav" | "aif" | "aiff") if path_lower.contains("audio preview") => {
            CacheCategory::AudioPreviews
        }
        _ => {
            if path_lower.contains("video preview") {
                CacheCategory::VideoPreviews
            } else if path_lower.contains("audio preview") {
                CacheCategory::AudioPreviews
            } else if path_lower.contains("auto-save") {
                CacheCategory::AutoSave
            } else if path_lower.contains("peak files") {
                CacheCategory::AudioPeaks
            } else {
                hint.unwrap_or(CacheCategory::Other)
            }
        }
    }
}
