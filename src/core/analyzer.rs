use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use rayon::prelude::*;

use crate::core::cache::{CacheScanOptions, analyze_media_cache};
use crate::core::error::Result;
use crate::core::hash::{compute_full_hash, compute_partial_hash, load_fingerprint};
use crate::core::model::{
    AnalysisReport, AnalyzedMediaItem, DuplicateEntry, DuplicateGroup, DuplicateKind,
    FingerprintEntry, MatchConfidence, MediaItem, MediaStatus, PremiereProject, ProjectFingerprint,
    ProjectSummary, UnusedMediaItem,
};
use crate::core::path_utils::{extract_file_name, normalize_path_key, resolve_existing_media_path};
use crate::core::relink::{prepare_index_hashes_for_offline, suggest_relinks};
use crate::core::scanner::MediaIndex;

/// Configuration options for inspecting a Premiere Pro project.
#[derive(Debug, Clone)]
pub struct AnalyzeOptions {
    /// Directories to recursively scan for smart relink candidates.
    pub search_dirs: Vec<PathBuf>,
    /// Extra media cache directories to inspect.
    pub cache_dirs: Vec<PathBuf>,
    /// Whether to include a media cache size report.
    pub include_cache: bool,
    /// Whether to automatically probe standard OS Adobe Common cache folders.
    pub include_default_cache_paths: bool,
    /// Optional sidecar `.projmedic.json` fingerprint file supplying size + partial hash hints.
    pub fingerprint_path: Option<PathBuf>,
    /// Maximum ranked relink suggestions retained per missing media item.
    pub max_suggestions: usize,
    /// Compute fast partial BLAKE3 hashes for online media to enable content-duplicate detection.
    pub compute_online_hashes: bool,
    /// Allow scanning `.prproj` XML scratch paths resolving outside the project directory.
    pub include_external_scratch_paths: bool,
    /// Include unrelated project filenames from global OS cache folders in `CacheReport.largest_files`.
    pub include_unrelated_cache_files: bool,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            search_dirs: Vec::new(),
            cache_dirs: Vec::new(),
            include_cache: true,
            include_default_cache_paths: true,
            fingerprint_path: None,
            max_suggestions: 5,
            compute_online_hashes: true,
            include_external_scratch_paths: false,
            include_unrelated_cache_files: false,
        }
    }
}

/// Runs a complete offline diagnostic analysis on a parsed [`PremiereProject`].
pub fn analyze_project(
    project: &PremiereProject,
    options: &AnalyzeOptions,
) -> Result<AnalysisReport> {
    let mut working_items = project.media_items.clone();

    // Enrich missing size/hash metadata from an optional sidecar fingerprint manifest.
    if let Some(ref fp_path) = options.fingerprint_path {
        let fp = load_fingerprint(fp_path)?;
        apply_fingerprint_hints(&mut working_items, &fp);
    }

    let project_dir = project
        .source_path
        .parent()
        .unwrap_or_else(|| Path::new("."));

    // 1. Resolve online vs offline vs synthetic status in parallel.
    let resolved: Vec<(usize, MediaStatus)> = working_items
        .par_iter()
        .enumerate()
        .map(|(idx, item)| {
            if item.is_synthetic {
                return (idx, MediaStatus::Synthetic);
            }
            if let Some(existing) = resolve_existing_media_path(
                project_dir,
                item.actual_media_file_path.as_deref(),
                item.file_path.as_deref(),
                item.relative_path.as_deref(),
            ) {
                let (size_bytes, partial_hash) = if options.compute_online_hashes {
                    match compute_partial_hash(&existing) {
                        Ok((sz, h)) => (sz, Some(h)),
                        Err(_) => (std::fs::metadata(&existing).map_or(0, |m| m.len()), None),
                    }
                } else {
                    (std::fs::metadata(&existing).map_or(0, |m| m.len()), None)
                };
                (
                    idx,
                    MediaStatus::Online {
                        resolved_path: existing,
                        size_bytes,
                        partial_hash,
                    },
                )
            } else {
                (idx, MediaStatus::Offline)
            }
        })
        .collect();

    let mut status_by_idx: Vec<MediaStatus> = vec![MediaStatus::Offline; working_items.len()];
    for (idx, st) in resolved {
        status_by_idx[idx] = st;
    }

    // 2. Scan search directories and run smart relinking for offline media.
    let mut index = MediaIndex::scan_directories(&options.search_dirs);
    let offline_refs: Vec<&MediaItem> = working_items
        .iter()
        .enumerate()
        .filter(|(idx, _)| matches!(status_by_idx[*idx], MediaStatus::Offline))
        .map(|(_, item)| item)
        .collect();

    prepare_index_hashes_for_offline(&offline_refs, &mut index);

    let analyzed_media: Vec<AnalyzedMediaItem> = working_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let original_path = item.primary_original_path().unwrap_or_default().to_owned();
            let file_name = extract_file_name(&original_path);
            let status = status_by_idx[idx].clone();
            let suggestions = if matches!(status, MediaStatus::Offline) {
                suggest_relinks(item, &original_path, &index, options.max_suggestions)
            } else {
                Vec::new()
            };

            AnalyzedMediaItem {
                object_id: item.object_id.clone(),
                title: item.title.clone(),
                original_path,
                file_name,
                is_proxy: item.is_proxy,
                used_in_sequences: item.used_in_sequences.clone(),
                bin_paths: item.bin_paths.clone(),
                expected_size: item.expected_size,
                expected_partial_hash: item.expected_partial_hash.clone(),
                status,
                suggestions,
            }
        })
        .collect();

    let missing_media: Vec<AnalyzedMediaItem> = analyzed_media
        .iter()
        .filter(|m| m.is_offline())
        .cloned()
        .collect();

    // 3. Detect duplicates (exact path, identical content hash, and filename collisions).
    let duplicates = detect_duplicates(&analyzed_media);

    // 4. Detect unused media (non-synthetic media not referenced by any sequence).
    let unused_media: Vec<UnusedMediaItem> = analyzed_media
        .iter()
        .filter(|m| !matches!(m.status, MediaStatus::Synthetic) && m.used_in_sequences.is_empty())
        .map(|m| {
            let (is_online, size_bytes) = match &m.status {
                MediaStatus::Online { size_bytes, .. } => (true, Some(*size_bytes)),
                MediaStatus::Offline | MediaStatus::Synthetic => (false, m.expected_size),
            };
            UnusedMediaItem {
                object_id: m.object_id.clone(),
                title: m.title.clone(),
                original_path: m.original_path.clone(),
                file_name: m.file_name.clone(),
                is_online,
                size_bytes,
                bin_paths: m.bin_paths.clone(),
            }
        })
        .collect();

    // 5. Optional Adobe Media Cache report.
    let cache = if options.include_cache {
        Some(analyze_media_cache(
            Some(project),
            &CacheScanOptions {
                include_default_os_paths: options.include_default_cache_paths,
                custom_dirs: options.cache_dirs.clone(),
                include_external_scratch_paths: options.include_external_scratch_paths,
                include_unrelated_cache_files: options.include_unrelated_cache_files,
            },
        ))
    } else {
        None
    };

    let summary = compute_summary(
        project,
        &analyzed_media,
        &missing_media,
        &duplicates,
        &unused_media,
        cache.as_ref(),
    );

    Ok(AnalysisReport {
        generated_at: Utc::now(),
        project_path: project.source_path.clone(),
        premiere_version: project.premiere_version.clone(),
        was_gzipped: project.was_gzipped,
        compressed_size_bytes: project.compressed_size_bytes,
        xml_size_bytes: project.xml_size_bytes,
        search_dirs: options.search_dirs.clone(),
        indexed_candidate_count: index.len(),
        summary,
        sequences: project.sequences.clone(),
        media: analyzed_media,
        missing_media,
        duplicates,
        unused_media,
        cache,
    })
}

/// Builds a sidecar [`ProjectFingerprint`] from all currently online media files in `project`.
///
/// Saving this manifest while a project is healthy enables exact partial-hash relinking even
/// if media files are later moved AND renamed across drives.
pub fn build_project_fingerprint(project: &PremiereProject) -> ProjectFingerprint {
    let project_dir = project
        .source_path
        .parent()
        .unwrap_or_else(|| Path::new("."));

    let entries: Vec<FingerprintEntry> = project
        .media_items
        .par_iter()
        .filter(|m| !m.is_synthetic)
        .filter_map(|item| {
            let orig = item.primary_original_path()?;
            let existing = resolve_existing_media_path(
                project_dir,
                item.actual_media_file_path.as_deref(),
                item.file_path.as_deref(),
                item.relative_path.as_deref(),
            )?;
            let (size_bytes, partial_hash) = compute_partial_hash(&existing).ok()?;
            Some(FingerprintEntry {
                object_id: item.object_id.clone(),
                original_path: orig.to_owned(),
                file_name: extract_file_name(orig),
                size_bytes,
                partial_hash,
            })
        })
        .collect();

    let project_name = project.source_path.file_name().map_or_else(
        || "project.prproj".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );

    ProjectFingerprint {
        schema_version: 1,
        created_at: Utc::now(),
        project_name,
        entries,
    }
}

fn apply_fingerprint_hints(items: &mut [MediaItem], fp: &ProjectFingerprint) {
    let mut by_id: HashMap<&str, &FingerprintEntry> = HashMap::new();
    let mut by_norm_path: HashMap<String, &FingerprintEntry> = HashMap::new();
    let mut by_name_counts: HashMap<String, usize> = HashMap::new();
    let mut by_name: HashMap<String, &FingerprintEntry> = HashMap::new();

    for entry in &fp.entries {
        by_id.insert(entry.object_id.as_str(), entry);
        by_norm_path.insert(normalize_path_key(&entry.original_path), entry);
        let lower = entry.file_name.to_lowercase();
        *by_name_counts.entry(lower.clone()).or_insert(0) += 1;
        by_name.insert(lower, entry);
    }

    for item in items {
        if item.is_synthetic {
            continue;
        }
        let matched = by_id
            .get(item.object_id.as_str())
            .copied()
            .or_else(|| {
                item.primary_original_path()
                    .and_then(|p| by_norm_path.get(&normalize_path_key(p)).copied())
            })
            .or_else(|| {
                let name_lower = item
                    .primary_original_path()
                    .map(|p| extract_file_name(p).to_lowercase())?;
                if by_name_counts.get(&name_lower) == Some(&1) {
                    by_name.get(&name_lower).copied()
                } else {
                    None
                }
            });

        if let Some(entry) = matched {
            if item.expected_size.is_none() {
                item.expected_size = Some(entry.size_bytes);
            }
            if item.expected_partial_hash.is_none() {
                item.expected_partial_hash = Some(entry.partial_hash.clone());
            }
        }
    }
}

fn detect_duplicates(media: &[AnalyzedMediaItem]) -> Vec<DuplicateGroup> {
    let non_synth: Vec<&AnalyzedMediaItem> = media
        .iter()
        .filter(|m| !matches!(m.status, MediaStatus::Synthetic) && !m.original_path.is_empty())
        .collect();

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    let mut exact_path_member_ids: HashSet<String> = HashSet::new();
    let mut content_hash_member_ids: HashSet<String> = HashSet::new();

    // 1. Exact Path Duplicates: multiple `<Media>` nodes pointing to the same normalized path.
    let mut by_path: BTreeMap<String, Vec<&AnalyzedMediaItem>> = BTreeMap::new();
    for m in &non_synth {
        let key = match &m.status {
            MediaStatus::Online { resolved_path, .. } => {
                let canon =
                    std::fs::canonicalize(resolved_path).unwrap_or_else(|_| resolved_path.clone());
                normalize_path_key(&canon.to_string_lossy())
            }
            MediaStatus::Offline | MediaStatus::Synthetic => normalize_path_key(&m.original_path),
        };
        by_path.entry(key).or_default().push(*m);
    }

    for (path_key, list) in by_path {
        if list.len() > 1 {
            let file_size = list.iter().find_map(|m| match &m.status {
                MediaStatus::Online { size_bytes, .. } => Some(*size_bytes),
                MediaStatus::Offline | MediaStatus::Synthetic => m.expected_size,
            });
            for m in &list {
                exact_path_member_ids.insert(m.object_id.clone());
            }
            groups.push(DuplicateGroup {
                kind: DuplicateKind::ExactPath,
                key: path_key,
                file_size_bytes: file_size,
                reclaimable_bytes: 0, // Same physical file on disk; project XML bloat only.
                entries: list.into_iter().map(to_duplicate_entry).collect(),
            });
        }
    }

    // 2. Identical Content Duplicates: distinct physical files on disk sharing identical
    //    size + partial hash AND verified by full BLAKE3 hash.
    let mut by_size_partial: HashMap<(u64, String), Vec<(&AnalyzedMediaItem, PathBuf)>> =
        HashMap::new();
    for m in &non_synth {
        if let MediaStatus::Online {
            resolved_path,
            size_bytes,
            partial_hash: Some(ph),
        } = &m.status
            && *size_bytes > 0
        {
            let canon =
                std::fs::canonicalize(resolved_path).unwrap_or_else(|_| resolved_path.clone());
            by_size_partial
                .entry((*size_bytes, ph.clone()))
                .or_default()
                .push((*m, canon));
        }
    }

    for ((size_bytes, _partial), candidates) in by_size_partial {
        let unique_disk_paths: HashSet<&Path> =
            candidates.iter().map(|(_, p)| p.as_path()).collect();
        if unique_disk_paths.len() < 2 {
            continue;
        }

        // Confirm with full BLAKE3 hash per distinct physical path.
        let path_hashes: HashMap<PathBuf, String> = unique_disk_paths
            .into_iter()
            .map(Path::to_path_buf)
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter_map(|p| compute_full_hash(&p).ok().map(|h| (p, h)))
            .collect();

        let mut by_full_hash: BTreeMap<String, Vec<(&AnalyzedMediaItem, PathBuf)>> =
            BTreeMap::new();
        for (m, canon) in candidates {
            if let Some(full_hash) = path_hashes.get(&canon) {
                by_full_hash
                    .entry(full_hash.clone())
                    .or_default()
                    .push((m, canon));
            }
        }

        for (full_hash, list) in by_full_hash {
            let distinct_paths: HashSet<&Path> = list.iter().map(|(_, p)| p.as_path()).collect();
            if distinct_paths.len() < 2 {
                continue;
            }
            let reclaimable = size_bytes.saturating_mul((distinct_paths.len() - 1) as u64);
            for (m, _) in &list {
                content_hash_member_ids.insert(m.object_id.clone());
            }
            groups.push(DuplicateGroup {
                kind: DuplicateKind::IdenticalContent,
                key: full_hash[..16.min(full_hash.len())].to_owned(),
                file_size_bytes: Some(size_bytes),
                reclaimable_bytes: reclaimable,
                entries: list
                    .into_iter()
                    .map(|(m, _)| to_duplicate_entry(m))
                    .collect(),
            });
        }
    }

    // 3. Same Filename Collisions across distinct paths (excluding groups fully explained above).
    let mut by_filename: BTreeMap<String, Vec<&AnalyzedMediaItem>> = BTreeMap::new();
    for m in &non_synth {
        if !m.file_name.is_empty() {
            by_filename
                .entry(m.file_name.to_lowercase())
                .or_default()
                .push(*m);
        }
    }

    for (fname_lower, list) in by_filename {
        let distinct_norm_paths: HashSet<String> = list
            .iter()
            .map(|m| normalize_path_key(&m.original_path))
            .collect();
        if distinct_norm_paths.len() < 2 {
            continue;
        }
        // Skip if every item in this filename bucket is already captured in an IdenticalContent group.
        let all_in_content = list
            .iter()
            .all(|m| content_hash_member_ids.contains(&m.object_id));
        if all_in_content {
            continue;
        }
        // Skip if all members are already only exact-path duplicates (shouldn't happen due to distinct_norm_paths >= 2).
        let _ = &exact_path_member_ids;

        groups.push(DuplicateGroup {
            kind: DuplicateKind::SameFilename,
            key: fname_lower,
            file_size_bytes: None,
            reclaimable_bytes: 0,
            entries: list.into_iter().map(to_duplicate_entry).collect(),
        });
    }

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
            .then_with(|| b.entries.len().cmp(&a.entries.len()))
            .then_with(|| a.key.cmp(&b.key))
    });

    groups
}

const fn kind_rank(kind: DuplicateKind) -> u8 {
    match kind {
        DuplicateKind::IdenticalContent => 0,
        DuplicateKind::ExactPath => 1,
        DuplicateKind::SameFilename => 2,
    }
}

fn to_duplicate_entry(m: &AnalyzedMediaItem) -> DuplicateEntry {
    DuplicateEntry {
        object_id: m.object_id.clone(),
        title: m.title.clone(),
        path: match &m.status {
            MediaStatus::Online { resolved_path, .. } => {
                resolved_path.to_string_lossy().into_owned()
            }
            MediaStatus::Offline | MediaStatus::Synthetic => m.original_path.clone(),
        },
        is_online: m.is_online(),
        used_in_sequences: m.used_in_sequences.clone(),
    }
}

fn compute_summary(
    project: &PremiereProject,
    media: &[AnalyzedMediaItem],
    missing: &[AnalyzedMediaItem],
    duplicates: &[DuplicateGroup],
    unused: &[UnusedMediaItem],
    cache: Option<&crate::core::model::CacheReport>,
) -> ProjectSummary {
    let synthetic_media = media
        .iter()
        .filter(|m| matches!(m.status, MediaStatus::Synthetic))
        .count();
    let total_media = media.len().saturating_sub(synthetic_media);
    let online_media = media.iter().filter(|m| m.is_online()).count();
    let offline_media = missing.len();

    let offline_with_suggestions = missing.iter().filter(|m| !m.suggestions.is_empty()).count();
    let offline_high_confidence = missing
        .iter()
        .filter(|m| {
            m.best_suggestion()
                .is_some_and(|s| s.confidence >= MatchConfidence::High)
        })
        .count();

    let mut unique_online_paths: HashSet<PathBuf> = HashSet::new();
    let mut total_online_bytes = 0u64;
    for m in media {
        if let MediaStatus::Online {
            resolved_path,
            size_bytes,
            ..
        } = &m.status
        {
            let key =
                std::fs::canonicalize(resolved_path).unwrap_or_else(|_| resolved_path.clone());
            if unique_online_paths.insert(key) {
                total_online_bytes = total_online_bytes.saturating_add(*size_bytes);
            }
        }
    }

    let duplicate_groups = duplicates.len();
    let duplicate_entries: usize = duplicates.iter().map(|g| g.entries.len()).sum();
    let duplicate_reclaimable_bytes: u64 = duplicates.iter().map(|g| g.reclaimable_bytes).sum();

    let unused_media_count = unused.len();
    let unused_online_bytes: u64 = unused
        .iter()
        .filter(|u| u.is_online)
        .filter_map(|u| u.size_bytes)
        .sum();

    // Compute intuitive 0..=100 health score.
    let mut score: f64 = 100.0;
    if total_media > 0 && offline_media > 0 {
        let ratio = (offline_media as f64) / (total_media as f64);
        score -= (ratio * 60.0).max(15.0);
    }
    let severe_dups = duplicates
        .iter()
        .filter(|d| !matches!(d.kind, DuplicateKind::SameFilename))
        .count();
    score -= ((severe_dups as f64) * 3.0).min(15.0);

    if total_media > 0 && unused_media_count > 0 {
        let unused_ratio = (unused_media_count as f64) / (total_media as f64);
        score -= (unused_ratio * 15.0).min(15.0);
    }
    if let Some(c) = cache {
        const TEN_GIB: u64 = 10 * 1024 * 1024 * 1024;
        const FIFTY_GIB: u64 = 50 * 1024 * 1024 * 1024;
        if c.total_bytes >= FIFTY_GIB {
            score -= 10.0;
        } else if c.total_bytes >= TEN_GIB {
            score -= 5.0;
        }
    }

    let health_score = score.round().clamp(0.0, 100.0) as u8;

    ProjectSummary {
        total_media,
        online_media,
        offline_media,
        offline_with_suggestions,
        offline_high_confidence,
        synthetic_media,
        duplicate_groups,
        duplicate_entries,
        duplicate_reclaimable_bytes,
        unused_media: unused_media_count,
        unused_online_bytes,
        sequence_count: project.sequences.len(),
        bin_count: project.bins.len(),
        total_online_bytes,
        health_score,
    }
}
