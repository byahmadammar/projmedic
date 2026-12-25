use std::collections::HashSet;

use crate::core::model::{
    IndexedFile, MatchConfidence, MatchReason, MediaItem, RelinkSuggestion,
};
use crate::core::path_utils::{
    extensions_compatible, extract_file_name, extract_stem_and_ext_lower,
    matching_parent_segments, normalize_media_stem,
};
use crate::core::scanner::{MediaIndex, is_likely_cache_artifact};

/// Prepares lazy partial hashes on `index` only for candidate files that could benefit
/// from hash verification (size matches or exact/normalized filename matches of offline items).
pub fn prepare_index_hashes_for_offline(offline_items: &[&MediaItem], index: &mut MediaIndex) {
    if offline_items.is_empty() || index.is_empty() {
        return;
    }

    let mut target_sizes: HashSet<u64> = HashSet::new();
    let mut needs_full_hash_scan = false;
    let mut candidate_indices: HashSet<usize> = HashSet::new();

    for item in offline_items {
        if let Some(sz) = item.expected_size
            && sz > 0
        {
            target_sizes.insert(sz);
        } else if item.expected_partial_hash.is_some() {
            // Expected hash known without an expected size -> hash entire index in parallel.
            needs_full_hash_scan = true;
        }

        if let Some(orig) = item.primary_original_path() {
            let file_name = extract_file_name(orig);
            let name_lower = file_name.to_lowercase();
            let (stem_lower, _) = extract_stem_and_ext_lower(&file_name);
            let norm_stem = normalize_media_stem(&stem_lower);

            for list in [
                index.by_name_lower.get(&name_lower),
                index.by_stem_lower.get(&stem_lower),
                index.by_normalized_stem.get(&norm_stem),
            ]
            .into_iter()
            .flatten()
            {
                for &idx in list {
                    candidate_indices.insert(idx);
                }
            }
        }
    }

    if needs_full_hash_scan {
        index.ensure_all_partial_hashes();
    } else {
        index.ensure_partial_hashes_for_sizes(&target_sizes);
        let indices_vec: Vec<usize> = candidate_indices.into_iter().collect();
        index.compute_hashes_for_indices(&indices_vec);
    }
}

/// Computes ranked smart relink suggestions for a single offline [`MediaItem`].
pub fn suggest_relinks(
    item: &MediaItem,
    original_path: &str,
    index: &MediaIndex,
    max_suggestions: usize,
) -> Vec<RelinkSuggestion> {
    if index.is_empty() || max_suggestions == 0 {
        return Vec::new();
    }

    let orig_file_name = extract_file_name(original_path);
    let orig_name_lower = orig_file_name.to_lowercase();
    let (orig_stem_lower, orig_ext_lower) = extract_stem_and_ext_lower(&orig_file_name);
    let orig_norm_stem = normalize_media_stem(&orig_stem_lower);

    let mut candidate_pool: HashSet<usize> = HashSet::new();

    if let Some(expected_hash) = item.expected_partial_hash.as_deref()
        && let Some(list) = index.by_partial_hash.get(expected_hash)
    {
        candidate_pool.extend(list.iter().copied());
    }
    if let Some(expected_size) = item.expected_size
        && expected_size > 0
        && let Some(list) = index.by_size.get(&expected_size)
    {
        candidate_pool.extend(list.iter().copied());
    }
    if !orig_name_lower.is_empty()
        && let Some(list) = index.by_name_lower.get(&orig_name_lower)
    {
        candidate_pool.extend(list.iter().copied());
    }
    if !orig_stem_lower.is_empty()
        && let Some(list) = index.by_stem_lower.get(&orig_stem_lower)
    {
        candidate_pool.extend(list.iter().copied());
    }
    if !orig_norm_stem.is_empty()
        && let Some(list) = index.by_normalized_stem.get(&orig_norm_stem)
    {
        candidate_pool.extend(list.iter().copied());
    }

    let exact_name_count = index
        .by_name_lower
        .get(&orig_name_lower)
        .map_or(0, Vec::len);

    let mut scored: Vec<(RelinkSuggestion, usize)> = Vec::new();

    for idx in candidate_pool {
        let Some(cand) = index.files.get(idx) else {
            continue;
        };

        let hash_matched = item
            .expected_partial_hash
            .as_deref()
            .is_some_and(|h| cand.partial_hash.as_deref() == Some(h));
        let exact_name_ci = !orig_name_lower.is_empty() && cand.file_name_lower == orig_name_lower;

        // Avoid recommending cache/peak sidecar files unless exact hash or exact filename matched.
        if is_likely_cache_artifact(&cand.path) && !hash_matched && !exact_name_ci {
            continue;
        }

        if let Some((suggestion, matched_segments)) = score_candidate(
            item,
            original_path,
            &orig_file_name,
            &orig_name_lower,
            &orig_stem_lower,
            &orig_norm_stem,
            &orig_ext_lower,
            exact_name_count,
            cand,
        ) {
            scored.push((suggestion, matched_segments));
        }
    }

    scored.sort_by(|(a, a_seg), (b, b_seg)| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.confidence.cmp(&a.confidence))
            .then_with(|| b_seg.cmp(a_seg))
            .then_with(|| a.candidate_path.cmp(&b.candidate_path))
    });

    // Deduplicate by candidate path.
    let mut seen_paths: HashSet<std::path::PathBuf> = HashSet::new();
    let mut out = Vec::with_capacity(max_suggestions.min(scored.len()));
    for (sugg, _) in scored {
        if !seen_paths.insert(sugg.candidate_path.clone()) {
            continue;
        }
        out.push(sugg);
        if out.len() >= max_suggestions {
            break;
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn score_candidate(
    item: &MediaItem,
    original_path: &str,
    orig_file_name: &str,
    orig_name_lower: &str,
    orig_stem_lower: &str,
    orig_norm_stem: &str,
    orig_ext_lower: &str,
    exact_name_count: usize,
    cand: &IndexedFile,
) -> Option<(RelinkSuggestion, usize)> {
    let mut score: u16 = 0;
    let mut reasons: Vec<MatchReason> = Vec::new();
    let mut hash_matched = false;

    // 1. Partial BLAKE3 hash match (strongest possible identity signal — catches renamed files).
    if let Some(expected_hash) = item.expected_partial_hash.as_deref()
        && cand.partial_hash.as_deref() == Some(expected_hash)
    {
        score += 65;
        hash_matched = true;
        reasons.push(MatchReason::PartialHashMatch);
    }

    // 2. Exact byte size match (when expected_size is known and > 0).
    let size_matched = item
        .expected_size
        .is_some_and(|sz| sz > 0 && cand.size_bytes == sz);
    if size_matched {
        score += 35;
        reasons.push(MatchReason::ExactSizeMatch);
    }

    // 3. Filename / stem similarity.
    let mut name_matched = false;
    if !orig_file_name.is_empty() && cand.file_name == orig_file_name {
        score += 55;
        name_matched = true;
        reasons.push(MatchReason::ExactFilename);
    } else if !orig_name_lower.is_empty() && cand.file_name_lower == orig_name_lower {
        score += 50;
        name_matched = true;
        reasons.push(MatchReason::CaseInsensitiveFilename);
    } else {
        let cand_norm_stem = normalize_media_stem(&cand.stem_lower);
        let stem_matches = (!orig_stem_lower.is_empty() && cand.stem_lower == orig_stem_lower)
            || (!orig_norm_stem.is_empty() && cand_norm_stem == orig_norm_stem);
        if stem_matches {
            score += 28;
            reasons.push(MatchReason::NormalizedStemMatch);
            if extensions_compatible(orig_ext_lower, &cand.extension_lower) {
                score += 12;
                reasons.push(MatchReason::CompatibleExtension);
            }
        } else if (hash_matched || size_matched)
            && extensions_compatible(orig_ext_lower, &cand.extension_lower)
        {
            score += 10;
            reasons.push(MatchReason::CompatibleExtension);
        }
    }

    // 4. Parent folder suffix similarity (disambiguates duplicate camera card names like C0001.MP4).
    let matched_segments = matching_parent_segments(original_path, &cand.path);
    if matched_segments > 0 {
        let bonus = u16::try_from((matched_segments * 12).min(24)).unwrap_or(24);
        score += bonus;
        reasons.push(MatchReason::PathSuffixMatch { matched_segments });
    }

    // 5. Uniqueness bonus when filename uniquely matches a single candidate across all search roots.
    if name_matched && exact_name_count == 1 {
        score += 15;
        reasons.push(MatchReason::UniqueFilenameInSearch);
    }

    // Filter out weak size-only coincidences when size is tiny (< 1 KiB) and nothing else matches.
    if reasons.is_empty()
        || (reasons.len() == 1
            && matches!(reasons[0], MatchReason::ExactSizeMatch)
            && cand.size_bytes < 1024)
    {
        return None;
    }

    let final_score = u8::try_from(score.min(100)).unwrap_or(100);
    let confidence = MatchConfidence::from_score(final_score, hash_matched);

    Some((
        RelinkSuggestion {
            candidate_path: cand.path.clone(),
            score: final_score,
            confidence,
            size_bytes: cand.size_bytes,
            partial_hash: cand.partial_hash.clone(),
            reasons,
        },
        matched_segments,
    ))
}
