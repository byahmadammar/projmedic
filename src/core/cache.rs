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
    /// Allow scanning scratch paths embedded in `.prproj` XML that resolve outside the
    /// project directory. Disabled by default so untrusted `.prproj` files cannot trigger
    /// unprompted recursive filesystem enumeration.
    pub include_external_scratch_paths: bool,
    /// Include filenames from unrelated projects in `largest_files` when scanning global
    /// OS Adobe cache folders alongside a project. Disabled by default for data minimization.
    pub include_unrelated_cache_files: bool,
}

impl Default for CacheScanOptions {
    fn default() -> Self {
        Self {
            include_default_os_paths: true,
            custom_dirs: Vec::new(),
            include_external_scratch_paths: false,
            include_unrelated_cache_files: false,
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

#[derive(Debug)]
struct LocationScanResult {
    summary: CacheLocationSummary,
    category_totals: BTreeMap<CacheCategory, (usize, u64)>,
    project_matched_files: usize,
    project_matched_bytes: u64,
    largest_files: Vec<CacheFileEntry>,
}

/// Discovers and analyzes Adobe Premiere Pro media cache, peak files, render previews,
/// and auto-save directories without deleting or modifying any file.
pub fn analyze_media_cache(
    project: Option<&PremiereProject>,
    options: &CacheScanOptions,
) -> CacheReport {
    let candidates = discover_cache_locations(project, options);
    let media_stems = extract_project_media_stems(project);

    let keep_unrelated_in_largest = project.is_none() || options.include_unrelated_cache_files;
    let per_location: Vec<LocationScanResult> = candidates
        .into_par_iter()
        .map(|cand| scan_single_location(&cand, &media_stems, keep_unrelated_in_largest))
        .collect();

    let mut scanned_locations: Vec<CacheLocationSummary> = Vec::with_capacity(per_location.len());
    let mut category_totals: BTreeMap<CacheCategory, (usize, u64)> = BTreeMap::new();
    let mut largest_files: Vec<CacheFileEntry> =
        Vec::with_capacity(per_location.len().saturating_mul(MAX_LARGEST_CACHE_FILES));
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut project_matched_files = 0usize;
    let mut project_matched_bytes = 0u64;

    for loc in per_location {
        let is_project_local = loc.summary.is_project_local;
        total_files += loc.summary.file_count;
        total_bytes += loc.summary.total_bytes;
        project_matched_files += loc.project_matched_files;
        project_matched_bytes += loc.project_matched_bytes;
        scanned_locations.push(loc.summary);

        for (cat, (cnt, bytes)) in loc.category_totals {
            let cat_entry = category_totals.entry(cat).or_insert((0, 0));
            cat_entry.0 += cnt;
            cat_entry.1 += bytes;
        }
        for entry in loc.largest_files {
            let keep_in_largest = project.is_none()
                || options.include_unrelated_cache_files
                || is_project_local
                || entry.matches_project_media;
            if keep_in_largest {
                largest_files.push(entry);
            }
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

    largest_files.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    largest_files.truncate(MAX_LARGEST_CACHE_FILES);

    CacheReport {
        scanned_locations,
        categories,
        largest_files,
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
        let canon_project_dir = proj
            .source_path
            .parent()
            .and_then(|p| std::fs::canonicalize(p).ok());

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
            if trimmed.is_empty() {
                continue;
            }
            let scratch_path = PathBuf::from(trimmed);
            let allowed = if options.include_external_scratch_paths {
                true
            } else if let (Some(base), Ok(canon_scratch)) =
                (&canon_project_dir, std::fs::canonicalize(&scratch_path))
            {
                canon_scratch.starts_with(base)
            } else {
                false
            };
            if allowed {
                raw.push(CandidateCacheDir {
                    label: "Project Scratch Path".to_owned(),
                    path: scratch_path,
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
    keep_unrelated_in_largest: bool,
) -> LocationScanResult {
    if !cand.path.exists() || !cand.path.is_dir() {
        return LocationScanResult {
            summary: CacheLocationSummary {
                label: cand.label.clone(),
                path: cand.path.clone(),
                exists: false,
                file_count: 0,
                total_bytes: 0,
                is_project_local: cand.is_project_local,
            },
            category_totals: BTreeMap::new(),
            project_matched_files: 0,
            project_matched_bytes: 0,
            largest_files: Vec::new(),
        };
    }

    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut category_totals: BTreeMap<CacheCategory, (usize, u64)> = BTreeMap::new();
    let mut project_matched_files = 0usize;
    let mut project_matched_bytes = 0u64;
    let mut top_files: Vec<CacheFileEntry> = Vec::with_capacity(MAX_LARGEST_CACHE_FILES + 1);

    for entry in WalkDir::new(&cand.path)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size_bytes = meta.len();
        let path = entry.path();
        let category = classify_cache_file(path, cand.hint_category);

        let matches_project_media = !media_stems.is_empty() && {
            let file_name_lower = entry.file_name().to_string_lossy().to_lowercase();
            media_stems
                .iter()
                .any(|stem| file_name_lower.contains(stem.as_str()))
        };

        file_count += 1;
        total_bytes += size_bytes;
        let cat_entry = category_totals.entry(category).or_insert((0, 0));
        cat_entry.0 += 1;
        cat_entry.1 += size_bytes;

        if matches_project_media {
            project_matched_files += 1;
            project_matched_bytes += size_bytes;
        }

        // Maintain only the top `MAX_LARGEST_CACHE_FILES` entries in sorted descending order
        // so memory stays O(1) even across hundreds of thousands of cache files.
        // Privacy filter is applied here so unrelated global-cache filenames cannot crowd
        // matching project files out of the bounded top-20 heap.
        let keep_in_largest =
            keep_unrelated_in_largest || cand.is_project_local || matches_project_media;
        let qualifies = keep_in_largest
            && (top_files.len() < MAX_LARGEST_CACHE_FILES
                || top_files.last().is_some_and(|min_entry| {
                    size_bytes > min_entry.size_bytes
                        || (size_bytes == min_entry.size_bytes && path < min_entry.path.as_path())
                }));
        if qualifies {
            let item = CacheFileEntry {
                path: entry.into_path(),
                size_bytes,
                category,
                matches_project_media,
            };
            let pos = top_files.partition_point(|existing| {
                existing.size_bytes > item.size_bytes
                    || (existing.size_bytes == item.size_bytes && existing.path < item.path)
            });
            top_files.insert(pos, item);
            if top_files.len() > MAX_LARGEST_CACHE_FILES {
                top_files.pop();
            }
        }
    }

    LocationScanResult {
        summary: CacheLocationSummary {
            label: cand.label.clone(),
            path: cand.path.clone(),
            exists: true,
            file_count,
            total_bytes,
            is_project_local: cand.is_project_local,
        },
        category_totals,
        project_matched_files,
        project_matched_bytes,
        largest_files: top_files,
    }
}

/// Classifies a Premiere cache file into its functional [`CacheCategory`].
pub fn classify_cache_file(path: &Path, hint: Option<CacheCategory>) -> CacheCategory {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if ext.eq_ignore_ascii_case("cfa") {
            return CacheCategory::ConformedAudio;
        }
        if ext.eq_ignore_ascii_case("pek") {
            return CacheCategory::AudioPeaks;
        }
        if ext.eq_ignore_ascii_case("ims")
            || ext.eq_ignore_ascii_case("mcdb")
            || ext.eq_ignore_ascii_case("db")
            || ext.eq_ignore_ascii_case("sqlite")
        {
            return CacheCategory::CacheDatabase;
        }
        if ext.eq_ignore_ascii_case("prproj") {
            return CacheCategory::AutoSave;
        }
        let path_lower = path.to_string_lossy().to_lowercase();
        if ext.eq_ignore_ascii_case("mpeg")
            || ext.eq_ignore_ascii_case("mpg")
            || ext.eq_ignore_ascii_case("mov")
            || ext.eq_ignore_ascii_case("mxf")
            || ext.eq_ignore_ascii_case("avi")
            || ext.eq_ignore_ascii_case("mp4")
            || ext.eq_ignore_ascii_case("prv")
        {
            return if path_lower.contains("audio preview") {
                CacheCategory::AudioPreviews
            } else {
                CacheCategory::VideoPreviews
            };
        }
        if (ext.eq_ignore_ascii_case("wav")
            || ext.eq_ignore_ascii_case("aif")
            || ext.eq_ignore_ascii_case("aiff"))
            && path_lower.contains("audio preview")
        {
            return CacheCategory::AudioPreviews;
        }
        return classify_by_path_hint(&path_lower, hint);
    }

    let path_lower = path.to_string_lossy().to_lowercase();
    classify_by_path_hint(&path_lower, hint)
}

fn classify_by_path_hint(path_lower: &str, hint: Option<CacheCategory>) -> CacheCategory {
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
