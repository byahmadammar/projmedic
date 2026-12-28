use std::collections::HashSet;
use std::path::Path;

use crate::core::model::{IndexedFile, MatchConfidence, MatchReason, MediaItem, RelinkSuggestion};
use crate::core::path_utils::{
    extensions_compatible, extract_file_name, extract_stem_and_ext_lower,
    matched_parent_segment_names, normalize_media_stem, split_cross_platform_segments,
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

fn is_all_ascii_digits_min(s: &str, min_len: usize) -> bool {
    s.len() >= min_len && s.bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` when `stem_lower` matches a generic auto-incrementing camera filename
/// (`C0001`, `IMG_0001`, `MVI_0001`, `DSC0001`, `DSC_0001`, `DJI_0001`, `CLIP0001`, `GOPR0001`,
/// or 4+ digit AVCHD stems) that frequently collides across different camera cards / shoot days.
fn is_generic_camera_stem(stem_lower: &str) -> bool {
    let s = stem_lower.trim();
    if is_all_ascii_digits_min(s, 4) {
        return true;
    }
    if let Some(rest) = s.strip_prefix('c')
        && is_all_ascii_digits_min(rest, 4)
    {
        return true;
    }
    for prefix in ["img_", "mvi_", "dji_", "dsc_", "clip_", "gopr"] {
        if let Some(rest) = s.strip_prefix(prefix)
            && is_all_ascii_digits_min(rest, 1)
        {
            return true;
        }
    }
    for prefix in ["dsc", "clip"] {
        if let Some(rest) = s.strip_prefix(prefix)
            && is_all_ascii_digits_min(rest, 1)
        {
            return true;
        }
    }
    false
}

/// Returns `true` when `segment` is a standard generic camera card directory name
/// (`DCIM`, `CLIP`, `M4ROOT`, `PRIVATE`, `AVCHD`, `BDMV`, `100CANON`, `100MEDIA`, or DCF
/// `NNNXXXXX` camera folders) that provides no reliable cross-card disambiguation.
fn is_generic_camera_dir(segment: &str) -> bool {
    let upper = segment.trim().to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "DCIM"
            | "CLIP"
            | "M4ROOT"
            | "PRIVATE"
            | "AVCHD"
            | "BDMV"
            | "STREAM"
            | "XDROOT"
            | "BPAV"
            | "CLPR"
            | "100CANON"
            | "100MEDIA"
    ) {
        return true;
    }
    // DCF standard camera directories: 3 digits (100..=999) + 4..=6 ASCII letters (e.g. 101CANON, 100MSDCF).
    let bytes = upper.as_bytes();
    bytes.len() >= 7
        && bytes.len() <= 9
        && bytes[0..3].iter().all(u8::is_ascii_digit)
        && bytes[0] != b'0'
        && bytes[3..].iter().all(u8::is_ascii_alphabetic)
}

fn has_generic_camera_parent_dir(path: &Path) -> bool {
    let mut segs = split_cross_platform_segments(&path.to_string_lossy());
    segs.pop(); // drop filename
    segs.iter().rev().take(3).any(|s| is_generic_camera_dir(s))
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

    // 4. Parent folder suffix similarity — only award bonus for non-generic project/camera folders
    //    so identical camera-card layouts (PRIVATE/M4ROOT/CLIP, DCIM/100CANON) never inflate score.
    let matched_parents = matched_parent_segment_names(original_path, &cand.path);
    let specific_parent_segments = matched_parents
        .iter()
        .filter(|seg| !is_generic_camera_dir(seg))
        .count();
    let generic_matched_dirs = matched_parents
        .len()
        .saturating_sub(specific_parent_segments);
    if specific_parent_segments > 0 {
        let bonus = u16::try_from((specific_parent_segments * 12).min(24)).unwrap_or(24);
        score += bonus;
        reasons.push(MatchReason::PathSuffixMatch {
            matched_segments: specific_parent_segments,
        });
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

    // 6. Safety guard against false-positive High/Exact auto-relinking:
    //    Without cryptographic partial-hash or exact-byte-size proof, penalize generic camera
    //    filenames and camera-card folders, and cap score/confidence strictly at Medium.
    let verified_identity = hash_matched || size_matched;
    if !verified_identity {
        let generic_name =
            is_generic_camera_stem(&cand.stem_lower) || is_generic_camera_stem(orig_stem_lower);
        if generic_name {
            score = score.saturating_sub(20);
        }
        let generic_card_dir = specific_parent_segments == 0
            && (generic_matched_dirs > 0 || has_generic_camera_parent_dir(&cand.path));
        if generic_card_dir {
            score = score.saturating_sub(10);
        }
    }

    let max_score: u16 = if verified_identity { 100 } else { 69 };
    let final_score = u8::try_from(score.min(max_score)).unwrap_or(100);
    let mut confidence = MatchConfidence::from_score(final_score, hash_matched);
    if !verified_identity && confidence > MatchConfidence::Medium {
        confidence = MatchConfidence::Medium;
    }

    Some((
        RelinkSuggestion {
            candidate_path: cand.path.clone(),
            score: final_score,
            confidence,
            size_bytes: cand.size_bytes,
            partial_hash: cand.partial_hash.clone(),
            reasons,
        },
        specific_parent_segments,
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn make_media(
        original_path: &str,
        expected_size: Option<u64>,
        expected_partial_hash: Option<&str>,
    ) -> MediaItem {
        MediaItem {
            object_id: "1".to_owned(),
            object_uid: Some("u-1".to_owned()),
            title: None,
            actual_media_file_path: Some(original_path.to_owned()),
            file_path: Some(original_path.to_owned()),
            relative_path: None,
            actual_path_span: None,
            file_path_span: None,
            relative_path_span: None,
            expected_size,
            expected_partial_hash: expected_partial_hash.map(ToOwned::to_owned),
            content_state: None,
            file_key: None,
            importer_id: None,
            is_proxy: false,
            is_synthetic: false,
            bin_paths: Vec::new(),
            used_in_sequences: Vec::new(),
        }
    }

    fn make_indexed(path: &str, size_bytes: u64, partial_hash: Option<&str>) -> IndexedFile {
        let pb = PathBuf::from(path);
        let file_name = extract_file_name(path);
        let file_name_lower = file_name.to_lowercase();
        let (stem_lower, extension_lower) = extract_stem_and_ext_lower(&file_name);
        IndexedFile {
            path: pb,
            file_name,
            file_name_lower,
            stem_lower,
            extension_lower,
            size_bytes,
            partial_hash: partial_hash.map(ToOwned::to_owned),
        }
    }

    fn score_single(item: &MediaItem, orig: &str, cand: &IndexedFile) -> RelinkSuggestion {
        let orig_file_name = extract_file_name(orig);
        let orig_name_lower = orig_file_name.to_lowercase();
        let (orig_stem_lower, orig_ext_lower) = extract_stem_and_ext_lower(&orig_file_name);
        let orig_norm_stem = normalize_media_stem(&orig_stem_lower);
        score_candidate(
            item,
            orig,
            &orig_file_name,
            &orig_name_lower,
            &orig_stem_lower,
            &orig_norm_stem,
            &orig_ext_lower,
            1,
            cand,
        )
        .expect("suggestion")
        .0
    }

    #[test]
    fn recognizes_generic_camera_stems_and_directories() {
        for stem in [
            "c0001",
            "c01234",
            "img_0001",
            "mvi_0042",
            "dsc0001",
            "dsc_0100",
            "dji_0007",
            "clip001",
            "clip_0009",
            "gopr0012",
            "00001",
        ] {
            assert!(
                is_generic_camera_stem(stem),
                "expected generic stem: {stem}"
            );
        }
        for stem in ["heroshot", "interview_04", "broll_cairo", "clip", "c12"] {
            assert!(
                !is_generic_camera_stem(stem),
                "unexpected generic stem: {stem}"
            );
        }

        for dir in [
            "DCIM", "CLIP", "M4ROOT", "PRIVATE", "AVCHD", "BDMV", "100CANON", "100MEDIA",
            "101CANON", "102MSDCF",
        ] {
            assert!(is_generic_camera_dir(dir), "expected generic dir: {dir}");
        }
        for dir in ["ShootDay2", "CamA", "ClientProject", "Media", "Edit"] {
            assert!(!is_generic_camera_dir(dir), "unexpected generic dir: {dir}");
        }
    }

    #[test]
    fn day2_camera_cards_never_auto_relink_at_high_or_exact_without_size_or_hash() {
        let cases = [
            (
                r"D:\Day1Card\PRIVATE\M4ROOT\CLIP\C0001.MP4",
                "/mnt/Day2Card/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            ),
            (
                r"D:\Day1Card\DCIM\100CANON\MVI_0001.MP4",
                "/mnt/Day2Card/DCIM/100CANON/MVI_0001.MP4",
            ),
            (
                r"D:\Day1Card\DCIM\100MEDIA\DJI_0001.MP4",
                "/mnt/Day2Card/DCIM/100MEDIA/DJI_0001.MP4",
            ),
            (
                r"D:\Day1Card\AVCHD\BDMV\STREAM\00001.MTS",
                "/mnt/Day2Card/AVCHD/BDMV/STREAM/00001.MTS",
            ),
            (
                r"D:\Day1Card\DCIM\IMG_0001.MOV",
                "/mnt/Day2Card/DCIM/IMG_0001.MOV",
            ),
            (
                r"D:\Day1Card\DCIM\DSC0001.JPG",
                "/mnt/Day2Card/DCIM/DSC0001.JPG",
            ),
            (
                r"D:\Day1Card\CLIP\CLIP0001.MXF",
                "/mnt/Day2Card/CLIP/CLIP0001.MXF",
            ),
        ];

        for (orig, cand_path) in cases {
            let item = make_media(orig, None, None);
            let cand = make_indexed(cand_path, 250_000_000, None);
            let sugg = score_single(&item, orig, &cand);
            assert_eq!(
                sugg.confidence,
                MatchConfidence::Low,
                "Day-2 camera card {cand_path} should be penalized to Low (got {:?} score {})",
                sugg.confidence,
                sugg.score
            );
            assert!(
                sugg.score <= 44,
                "Day-2 camera card score should be <= 44, got {}",
                sugg.score
            );
            assert!(
                !sugg
                    .reasons
                    .iter()
                    .any(|r| matches!(r, MatchReason::PathSuffixMatch { .. })),
                "generic camera card folders must not award PathSuffixMatch"
            );
        }
    }

    #[test]
    fn unique_descriptive_filename_without_size_or_hash_is_capped_at_medium() {
        let orig = r"D:\ClientA\Commercial\Hero_Interview_Take04.mov";
        let cand_path = "/mnt/backup/ClientA/Commercial/Hero_Interview_Take04.mov";
        let item = make_media(orig, None, None);
        let cand = make_indexed(cand_path, 90_000_000, None);

        let sugg = score_single(&item, orig, &cand);
        assert_eq!(sugg.confidence, MatchConfidence::Medium);
        assert_eq!(sugg.score, 69);
    }

    #[test]
    fn exact_size_or_partial_hash_unlocks_high_and_exact_confidence() {
        let orig = r"D:\Day1Card\PRIVATE\M4ROOT\CLIP\C0001.MP4";
        let cand_path = "/mnt/Day1Backup/PRIVATE/M4ROOT/CLIP/C0001.MP4";

        // With exact byte size proof -> unlocks High/Exact.
        let item_size = make_media(orig, Some(512_345_678), None);
        let cand_size = make_indexed(cand_path, 512_345_678, None);
        let sugg_size = score_single(&item_size, orig, &cand_size);
        assert!(sugg_size.confidence >= MatchConfidence::High);
        assert!(sugg_size.reasons.contains(&MatchReason::ExactSizeMatch));

        // With partial hash proof -> Exact.
        let item_hash = make_media(orig, None, Some("deadbeef1234"));
        let cand_hash = make_indexed(cand_path, 512_345_678, Some("deadbeef1234"));
        let sugg_hash = score_single(&item_hash, orig, &cand_hash);
        assert_eq!(sugg_hash.confidence, MatchConfidence::Exact);
        assert!(sugg_hash.reasons.contains(&MatchReason::PartialHashMatch));
    }
}
