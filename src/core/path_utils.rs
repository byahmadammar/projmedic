use std::path::{Component, Path, PathBuf};

/// Strips Windows extended-length path prefixes (`\\?\` or `\\?\UNC\`).
pub fn strip_windows_extended_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(r"\\?\")
        && trimmed
            .get(4..8)
            .is_some_and(|s| s.eq_ignore_ascii_case(r"unc\"))
    {
        return format!(r"\\{}", trimmed.get(8..).unwrap_or_default());
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    trimmed.to_owned()
}

/// Splits a raw Windows, macOS, or Linux path string into normalized segments.
///
/// Works identically regardless of the host OS so Windows `.prproj` paths
/// (`C:\Shoot\CamA\A001.mp4`) can be inspected cleanly on Linux/macOS and vice versa.
pub fn split_cross_platform_segments(raw: &str) -> Vec<String> {
    let cleaned = strip_windows_extended_prefix(raw);
    cleaned
        .split(['\\', '/'])
        .map(str::trim)
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .map(ToOwned::to_owned)
        .collect()
}

/// Extracts the filename component from any Windows, macOS, or Linux path string.
pub fn extract_file_name(raw: &str) -> String {
    split_cross_platform_segments(raw)
        .into_iter()
        .last()
        .unwrap_or_default()
}

/// Extracts the lowercased stem (filename without final extension) and lowercased extension.
pub fn extract_stem_and_ext_lower(file_name: &str) -> (String, String) {
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            (stem.to_lowercase(), ext.to_lowercase())
        }
        _ => (file_name.to_lowercase(), String::new()),
    }
}

/// Normalizes a media stem by stripping common copy/proxy suffixes such as
/// `_proxy`, `-proxy`, ` (1)`, `_copy`, or trailing duplicate counters.
pub fn normalize_media_stem(stem_lower: &str) -> String {
    let mut s = stem_lower.trim().to_owned();

    // Strip trailing "(1)", "(2)", "(copy)" style suffixes.
    loop {
        let before = s.clone();
        if let Some(idx) = s.rfind('(')
            && s.ends_with(')')
        {
            let inner = s[idx + 1..s.len() - 1].trim();
            if !inner.is_empty() && (inner.chars().all(|c| c.is_ascii_digit()) || inner == "copy") {
                s.truncate(idx);
                s = s.trim_end().to_owned();
            }
        }
        for suffix in ["_proxy", "-proxy", " proxy", "_copy", "-copy", " copy"] {
            if let Some(stripped) = s.strip_suffix(suffix)
                && !stripped.is_empty()
            {
                s = stripped.trim_end().to_owned();
            }
        }
        if s == before {
            break;
        }
    }

    s
}

/// Normalizes a raw path string for cross-platform duplicate detection.
///
/// Converts backslashes to forward slashes, strips `\\?\`, collapses redundant separators,
/// and lowercases Windows drive/UNC paths (`C:\Media\Clip.mp4` -> `c:/media/clip.mp4`).
pub fn normalize_path_key(raw: &str) -> String {
    let cleaned = strip_windows_extended_prefix(raw).replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    let is_abs_posix = cleaned.starts_with('/');
    let is_unc = cleaned.starts_with("//");

    for part in cleaned.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if let Some(last) = parts.last()
                && *last != ".."
                && !is_windows_drive(last)
            {
                parts.pop();
                continue;
            }
            if !is_abs_posix {
                parts.push("..");
            }
        } else {
            parts.push(part);
        }
    }

    let is_win_drive = parts.first().is_some_and(|part| is_windows_drive(part));
    let fold_case = is_win_drive || is_unc;

    let mut normalized = Vec::with_capacity(parts.len());
    for (idx, part) in parts.into_iter().enumerate() {
        if fold_case || (idx == 0 && is_windows_drive(part)) {
            normalized.push(part.to_lowercase());
        } else {
            normalized.push(part.to_owned());
        }
    }

    let joined = normalized.join("/");
    if is_unc {
        format!("//{joined}")
    } else if is_abs_posix {
        format!("/{joined}")
    } else {
        joined
    }
}

/// Returns `true` if `seg` looks like a Windows drive letter such as `C:`.
pub fn is_windows_drive(seg: &str) -> bool {
    let bytes = seg.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

/// Returns the matching trailing parent directory segment names (from innermost parent outward)
/// between an original `.prproj` path and a candidate disk path using Unicode case folding.
///
/// The filename itself is excluded so this strictly captures folder hierarchy similarity
/// (e.g., `ShootDay1/CamA/A001.mp4` vs `/mnt/raid/ShootDay1/CamA/A001.mp4` returns `["CamA", "ShootDay1"]`).
pub fn matched_parent_segment_names(original_raw: &str, candidate: &Path) -> Vec<String> {
    let mut orig = split_cross_platform_segments(original_raw);
    let mut cand = split_cross_platform_segments(&candidate.to_string_lossy());

    // Drop filenames
    orig.pop();
    cand.pop();

    let mut matched = Vec::new();
    while let (Some(a), Some(b)) = (orig.pop(), cand.pop()) {
        if is_windows_drive(&a) || is_windows_drive(&b) {
            break;
        }
        if a.to_lowercase() == b.to_lowercase() {
            matched.push(b);
        } else {
            break;
        }
    }
    matched
}

/// Counts how many trailing parent directory segments match (case-insensitively)
/// between an original `.prproj` path and a candidate disk path.
///
/// The filename itself is excluded so this strictly measures folder hierarchy similarity
/// (e.g., `ShootDay1/CamA/A001.mp4` vs `/mnt/raid/ShootDay1/CamA/A001.mp4` returns `2`).
pub fn matching_parent_segments(original_raw: &str, candidate: &Path) -> usize {
    matched_parent_segment_names(original_raw, candidate).len()
}

/// Checks if two file extensions belong to the same broad media family
/// (e.g., `.mov` and `.mp4`, or `.wav` and `.aif`).
pub fn extensions_compatible(ext_a: &str, ext_b: &str) -> bool {
    if ext_a.is_empty() || ext_b.is_empty() {
        return false;
    }
    if ext_a.eq_ignore_ascii_case(ext_b) {
        return true;
    }
    media_family(ext_a) == media_family(ext_b) && media_family(ext_a) != MediaFamily::Other
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaFamily {
    Video,
    Audio,
    Image,
    Subtitle,
    Other,
}

fn media_family(ext: &str) -> MediaFamily {
    match ext.to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "mxf" | "mkv" | "avi" | "mts" | "m2ts" | "r3d" | "braw" | "crm"
        | "webm" | "wmv" | "mpg" | "mpeg" | "m4v" | "flv" | "ts" | "prores" | "cine" | "ari" => {
            MediaFamily::Video
        }
        "wav" | "aif" | "aiff" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "wma" | "opus"
        | "ac3" => MediaFamily::Audio,
        "png" | "jpg" | "jpeg" | "tif" | "tiff" | "psd" | "ai" | "eps" | "exr" | "dpx" | "webp"
        | "bmp" | "gif" | "tga" | "heic" | "svg" => MediaFamily::Image,
        "srt" | "vtt" | "ass" | "scc" | "mcc" | "stl" | "xml" => MediaFamily::Subtitle,
        _ => MediaFamily::Other,
    }
}

/// Resolves a media path from `.prproj` against the local filesystem, trying
/// `actual_media_file_path`, `file_path`, and `relative_path` (resolved relative
/// to the directory containing the `.prproj` file).
pub fn resolve_existing_media_path(
    project_dir: &Path,
    actual_path: Option<&str>,
    file_path: Option<&str>,
    relative_path: Option<&str>,
) -> Option<PathBuf> {
    for candidate in [actual_path, file_path].into_iter().flatten() {
        let cleaned = strip_windows_extended_prefix(candidate);
        if cleaned.is_empty() {
            continue;
        }
        let pb = PathBuf::from(&cleaned);
        if pb.is_file() {
            return Some(pb);
        }
        // Also try with OS separator normalization in case a POSIX relative path
        // used backslashes (or vice versa).
        let os_norm = cleaned.replace('\\', std::path::MAIN_SEPARATOR_STR);
        let pb_norm = PathBuf::from(&os_norm);
        if pb_norm.is_file() {
            return Some(pb_norm);
        }
        if pb_norm.is_relative() {
            let joined = project_dir.join(&pb_norm);
            if joined.is_file() {
                return Some(joined);
            }
        }
    }

    if let Some(rel) = relative_path {
        let cleaned = strip_windows_extended_prefix(rel);
        if !cleaned.is_empty() {
            let os_norm = cleaned.replace('\\', std::path::MAIN_SEPARATOR_STR);
            let joined = project_dir.join(os_norm);
            if joined.is_file() {
                return Some(joined);
            }
        }
    }

    None
}

/// Formats a repaired filesystem path to match the original path style when appropriate.
///
/// Strips any Windows verbatim prefix (`\\?\` or `\\?\UNC\`) before formatting, and re-applies
/// `\\?\` (or `\\?\UNC\` for UNC paths) only if the original path used `\\?\` or the Windows
/// path reaches `MAX_PATH` (260 UTF-16 code units).
pub fn format_repaired_path(original_raw: &str, new_path: &Path) -> String {
    format_repaired_path_inner(original_raw, new_path, cfg!(windows))
}

fn format_repaired_path_inner(
    original_raw: &str,
    new_path: &Path,
    enforce_windows_max_path: bool,
) -> String {
    let raw = new_path.to_string_lossy();
    let cleaned = strip_windows_extended_prefix(&raw);
    let orig_used_extended = original_raw.trim_start().starts_with(r"\\?\");
    let exceeds_win_max_path = enforce_windows_max_path && cleaned.encode_utf16().count() >= 260;

    if orig_used_extended || exceeds_win_max_path {
        if is_windows_drive_path(&cleaned) {
            return format!(r"\\?\{}", cleaned.replace('/', r"\"));
        }
        if let Some(unc_rest) = cleaned.strip_prefix(r"\\")
            && !unc_rest.is_empty()
            && !cleaned.starts_with(r"\\.\")
        {
            return format!(r"\\?\UNC\{}", unc_rest.replace('/', r"\"));
        }
    }

    cleaned
}

/// Redacts OS usernames (`C:\Users\<user>`, `/Users/<user>`, `/home/<user>`) and
/// UNC server hostnames (`\\server\share`) from a path string for safe report sharing.
pub fn redact_path_str(input: &str) -> String {
    const REDACTED: &str = "<redacted>";
    let mut working = input.to_owned();

    // Mask UNC server name: `\\server\share\...` -> `\\<redacted>\share\...`
    // (skip extended-length local prefixes `\\?\` and device prefixes `\\.\`).
    if working.starts_with(r"\\")
        && !working.starts_with(r"\\?\")
        && !working.starts_with(r"\\.\")
        && let Some(rest) = working.strip_prefix(r"\\")
        && let Some(sep_idx) = rest.find(['\\', '/'])
    {
        let server = &rest[..sep_idx];
        if !server.is_empty() && server != REDACTED {
            working = format!(r"\\{REDACTED}{}", &rest[sep_idx..]);
        }
    }

    let bytes = working.as_bytes();
    let mut out = String::with_capacity(working.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // Windows `<drive>:\Users\<name>` or `<drive>:/Users/<name>`
        if i + 9 <= bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
            && bytes[i + 3..i + 8].eq_ignore_ascii_case(b"users")
            && (bytes[i + 8] == b'\\' || bytes[i + 8] == b'/')
        {
            let prefix_end = i + 9;
            let mut seg_end = prefix_end;
            while seg_end < bytes.len() && !matches!(bytes[seg_end], b'\\' | b'/') {
                seg_end += 1;
            }
            if let (Some(prefix), Some(seg)) =
                (working.get(i..prefix_end), working.get(prefix_end..seg_end))
                && !seg.is_empty()
                && !seg.eq_ignore_ascii_case("public")
                && !seg.eq_ignore_ascii_case("default")
                && seg != REDACTED
            {
                out.push_str(prefix);
                out.push_str(REDACTED);
                i = seg_end;
                continue;
            }
        }

        // macOS `/Users/<name>` and Linux `/home/<name>`
        let prev_is_boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_is_boundary && bytes[i] == b'/' {
            let mut matched = false;
            for marker in ["/Users/", "/home/"] {
                if bytes[i..].starts_with(marker.as_bytes()) {
                    let prefix_end = i + marker.len();
                    let mut seg_end = prefix_end;
                    while seg_end < bytes.len() && !matches!(bytes[seg_end], b'\\' | b'/') {
                        seg_end += 1;
                    }
                    if let Some(seg) = working.get(prefix_end..seg_end)
                        && !seg.is_empty()
                        && !seg.eq_ignore_ascii_case("shared")
                        && seg != REDACTED
                    {
                        out.push_str(marker);
                        out.push_str(REDACTED);
                        i = seg_end;
                        matched = true;
                        break;
                    }
                }
            }
            if matched {
                continue;
            }
        }

        if let Some(ch) = working.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

/// Returns a redacted copy of `path`.
pub fn redact_path_buf(path: &Path) -> PathBuf {
    PathBuf::from(redact_path_str(&path.to_string_lossy()))
}

/// Returns a path-redacted copy of a [`crate::core::model::CacheReport`].
pub fn redact_cache_report(
    report: &crate::core::model::CacheReport,
) -> crate::core::model::CacheReport {
    let mut out = report.clone();
    for loc in &mut out.scanned_locations {
        loc.path = redact_path_buf(&loc.path);
    }
    for entry in &mut out.largest_files {
        entry.path = redact_path_buf(&entry.path);
    }
    out
}

/// Returns a path-redacted copy of an [`crate::core::model::AnalysisReport`] safe for sharing.
pub fn redact_analysis_report(
    report: &crate::core::model::AnalysisReport,
) -> crate::core::model::AnalysisReport {
    let mut out = report.clone();
    out.project_path = redact_path_buf(&out.project_path);
    out.search_dirs = out.search_dirs.iter().map(|p| redact_path_buf(p)).collect();

    for item in out.media.iter_mut().chain(out.missing_media.iter_mut()) {
        item.original_path = redact_path_str(&item.original_path);
        if let crate::core::model::MediaStatus::Online { resolved_path, .. } = &mut item.status {
            *resolved_path = redact_path_buf(resolved_path);
        }
        for sug in &mut item.suggestions {
            sug.candidate_path = redact_path_buf(&sug.candidate_path);
        }
    }

    for group in &mut out.duplicates {
        group.key = redact_path_str(&group.key);
        for entry in &mut group.entries {
            entry.path = redact_path_str(&entry.path);
        }
    }

    for unused in &mut out.unused_media {
        unused.original_path = redact_path_str(&unused.original_path);
    }

    if let Some(ref cache) = out.cache {
        out.cache = Some(redact_cache_report(cache));
    }

    out
}

/// Returns a path-redacted copy of a [`crate::core::model::RepairOutcome`].
pub fn redact_repair_outcome(
    outcome: &crate::core::model::RepairOutcome,
) -> crate::core::model::RepairOutcome {
    let mut out = outcome.clone();
    out.source_path = redact_path_buf(&out.source_path);
    out.output_path = redact_path_buf(&out.output_path);
    if let Some(ref mut backup) = out.backup_path {
        *backup = redact_path_buf(backup);
    }
    for action in &mut out.applied_actions {
        action.original_path = redact_path_str(&action.original_path);
        action.new_path = redact_path_buf(&action.new_path);
    }
    out
}

/// Returns a path-redacted copy of a [`crate::core::model::ProjectFingerprint`].
pub fn redact_fingerprint(
    fp: &crate::core::model::ProjectFingerprint,
) -> crate::core::model::ProjectFingerprint {
    let mut out = fp.clone();
    for entry in &mut out.entries {
        entry.original_path = redact_path_str(&entry.original_path);
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
enum WindowsRoot {
    Drive(u8),
    Unc(String, String),
}

fn normalize_windows_segments(rest: &str) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    for part in rest.split(['\\', '/']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            segs.pop();
        } else {
            segs.push(part.to_owned());
        }
    }
    segs
}

fn parse_windows_absolute(cleaned: &str) -> Option<(WindowsRoot, Vec<String>)> {
    if is_windows_drive_path(cleaned) {
        let drive = cleaned.as_bytes()[0].to_ascii_uppercase();
        let rest = cleaned.get(3..).unwrap_or_default();
        return Some((WindowsRoot::Drive(drive), normalize_windows_segments(rest)));
    }
    if let Some(rest) = cleaned.strip_prefix(r"\\")
        && !cleaned.starts_with(r"\\?\")
        && !cleaned.starts_with(r"\\.\")
    {
        let mut parts = rest.split(['\\', '/']).filter(|s| !s.is_empty());
        let server = parts.next()?.to_ascii_lowercase();
        let share = parts.next()?.to_ascii_lowercase();
        let mut segs: Vec<String> = Vec::new();
        for part in parts {
            if part == "." {
                continue;
            }
            if part == ".." {
                segs.pop();
            } else {
                segs.push(part.to_owned());
            }
        }
        return Some((WindowsRoot::Unc(server, share), segs));
    }
    None
}

/// Computes a clean relative path from `base_dir` to `target` when both are absolute.
///
/// Strips Windows extended verbatim prefixes (`\\?\` / `\\?\UNC\`) from both inputs before
/// comparing roots so verbatim and standard paths on the same drive/share compute accurately,
/// while cross-drive or cross-share targets cleanly return `None`.
pub fn compute_relative_path(base_dir: &Path, target: &Path) -> Option<String> {
    let base_clean_str = strip_windows_extended_prefix(&base_dir.to_string_lossy());
    let target_clean_str = strip_windows_extended_prefix(&target.to_string_lossy());

    let base_win = parse_windows_absolute(&base_clean_str);
    let target_win = parse_windows_absolute(&target_clean_str);
    if base_win.is_some() || target_win.is_some() {
        let (base_root, base_segs) = base_win?;
        let (target_root, target_segs) = target_win?;
        if base_root != target_root {
            return None;
        }

        let mut common = 0usize;
        while common < base_segs.len()
            && common < target_segs.len()
            && base_segs[common].to_lowercase() == target_segs[common].to_lowercase()
        {
            common += 1;
        }

        let mut out_segs: Vec<&str> = vec![".."; base_segs.len() - common];
        for seg in &target_segs[common..] {
            out_segs.push(seg.as_str());
        }

        if out_segs.is_empty() {
            return None;
        }
        return Some(out_segs.join(r"\"));
    }

    let base_clean = PathBuf::from(&base_clean_str);
    let target_clean = PathBuf::from(&target_clean_str);
    let base_comps: Vec<Component<'_>> = base_clean.components().collect();
    let target_comps: Vec<Component<'_>> = target_clean.components().collect();

    if base_comps.is_empty() || target_comps.is_empty() {
        return None;
    }

    // Must share the same root/prefix.
    if base_comps.first() != target_comps.first() {
        return None;
    }

    let mut common = 0usize;
    while common < base_comps.len()
        && common < target_comps.len()
        && base_comps[common] == target_comps[common]
    {
        common += 1;
    }

    let mut out = PathBuf::new();
    for comp in &base_comps[common..] {
        if matches!(comp, Component::Normal(_)) {
            out.push("..");
        }
    }
    for comp in &target_comps[common..] {
        out.push(comp.as_os_str());
    }

    let rendered = out.to_string_lossy().into_owned();
    if rendered.is_empty() {
        None
    } else {
        Some(rendered)
    }
}

/// Formats a byte count into a clean human-readable string (e.g., `1.42 GB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit_idx = 0usize;
    while value >= 1024.0 && unit_idx < UNITS.len() - 1 {
        value /= 1024.0;
        unit_idx += 1;
    }
    format!("{value:.2} {}", UNITS[unit_idx])
}

/// Formats a byte count with Arabic units when displaying Arabic UI/reports.
pub fn format_bytes_ar(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["بايت", "ك.ب", "م.ب", "ج.ب", "ت.ب"];
    if bytes < 1024 {
        return format!("{bytes} بايت");
    }
    let mut value = bytes as f64;
    let mut unit_idx = 0usize;
    while value >= 1024.0 && unit_idx < UNITS.len() - 1 {
        value /= 1024.0;
        unit_idx += 1;
    }
    format!("{value:.2} {}", UNITS[unit_idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_filenames_across_os_styles() {
        assert_eq!(
            extract_file_name(r"\\?\C:\Projects\Shoot\CamA\A001_C001.MP4"),
            "A001_C001.MP4"
        );
        assert_eq!(
            extract_file_name("/Volumes/SSD/فيلم/مشهد_01.mov"),
            "مشهد_01.mov"
        );
        assert_eq!(extract_file_name("clip.wav"), "clip.wav");
    }

    #[test]
    fn normalizes_paths_consistently() {
        assert_eq!(
            normalize_path_key(r"\\?\C:\Projects\..\Projects\Media\Clip.mp4"),
            "c:/projects/media/clip.mp4"
        );
        assert_eq!(
            normalize_path_key("c:/Projects/Media/Clip.mp4"),
            "c:/projects/media/clip.mp4"
        );
        assert_eq!(
            normalize_path_key(r"D:\Media\Clip.mp4"),
            normalize_path_key(r"d:\media\CLIP.MP4")
        );
        assert_eq!(
            normalize_path_key(r"\\?\UNC\NAS\Share\Clip.mp4"),
            normalize_path_key(r"\\nas\share\clip.mp4")
        );
        // POSIX paths preserve segment casing.
        assert_ne!(
            normalize_path_key("/mnt/Media/Clip.mp4"),
            normalize_path_key("/mnt/media/clip.mp4")
        );
    }

    #[test]
    fn normalizes_proxy_and_copy_stems() {
        assert_eq!(normalize_media_stem("a001_proxy"), "a001");
        assert_eq!(normalize_media_stem("interview (1)"), "interview");
        assert_eq!(normalize_media_stem("broll_copy (2)"), "broll");
    }

    #[test]
    fn counts_matching_parent_segments() {
        let m = matching_parent_segments(
            r"D:\Client\ShootDay2\CamB\C0004.MP4",
            Path::new("/mnt/backup/Client/ShootDay2/CamB/C0004.MP4"),
        );
        assert_eq!(m, 3);

        // Unicode case folding on non-ASCII folder names.
        let unicode_m = matching_parent_segments(
            r"D:\Édition\Scène\clip.mp4",
            Path::new("/mnt/raid/édition/scène/clip.mp4"),
        );
        assert_eq!(unicode_m, 2);
    }

    #[test]
    fn computes_relative_paths() {
        let rel = compute_relative_path(
            Path::new("/work/proj/edit"),
            Path::new("/work/proj/media/clip.mp4"),
        );
        let expected = PathBuf::from("..")
            .join("media")
            .join("clip.mp4")
            .to_string_lossy()
            .into_owned();
        assert_eq!(rel.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn computes_relative_paths_across_windows_verbatim_and_unc_roots() {
        // Verbatim vs standard on the same drive computes cleanly.
        assert_eq!(
            compute_relative_path(
                Path::new(r"\\?\D:\Projects\Edit"),
                Path::new(r"D:\Projects\Media\Clip.mp4"),
            )
            .as_deref(),
            Some(r"..\Media\Clip.mp4")
        );

        // Cross-drive returns None so stale <RelativePath> can be cleared.
        assert_eq!(
            compute_relative_path(
                Path::new(r"\\?\C:\Projects\Edit"),
                Path::new(r"\\?\D:\Media\Clip.mp4"),
            ),
            None
        );

        // Verbatim UNC vs standard UNC on same server/share computes cleanly.
        assert_eq!(
            compute_relative_path(
                Path::new(r"\\?\UNC\nas\Share\Proj\Edit"),
                Path::new(r"\\NAS\share\Proj\Media\Clip.mp4"),
            )
            .as_deref(),
            Some(r"..\Media\Clip.mp4")
        );

        // Different UNC shares cannot traverse via `..`.
        assert_eq!(
            compute_relative_path(
                Path::new(r"\\?\UNC\nas\ShareA\Proj"),
                Path::new(r"\\nas\ShareB\Media\Clip.mp4"),
            ),
            None
        );
    }

    #[test]
    fn format_repaired_path_strips_windows_verbatim_prefixes_unless_requested_or_long() {
        // Standard original + verbatim canonicalized Windows drive path -> strips `\\?\`.
        assert_eq!(
            format_repaired_path(r"D:\Old\Clip.mp4", Path::new(r"\\?\D:\Media\Clip.mp4")),
            r"D:\Media\Clip.mp4"
        );

        // Standard original + verbatim canonicalized UNC path -> converts `\\?\UNC\` to `\\`.
        assert_eq!(
            format_repaired_path(
                r"\\oldnas\share\Clip.mp4",
                Path::new(r"\\?\UNC\nas\share\Clip.mp4"),
            ),
            r"\\nas\share\Clip.mp4"
        );

        // Verbatim original + verbatim drive path -> preserves `\\?\` without double-prefixing.
        assert_eq!(
            format_repaired_path(r"\\?\D:\Old\Clip.mp4", Path::new(r"\\?\D:\Media\Clip.mp4")),
            r"\\?\D:\Media\Clip.mp4"
        );

        // Verbatim original + UNC path -> uses valid `\\?\UNC\` prefix.
        assert_eq!(
            format_repaired_path(
                r"\\?\UNC\old\share\Clip.mp4",
                Path::new(r"\\?\UNC\nas\share\Clip.mp4"),
            ),
            r"\\?\UNC\nas\share\Clip.mp4"
        );

        // Paths >= 260 UTF-16 code units on Windows re-apply `\\?\`.
        let long_path = format!(r"D:\{}\Clip.mp4", "segment_".repeat(34));
        assert!(long_path.encode_utf16().count() >= 260);
        assert_eq!(
            format_repaired_path_inner(r"D:\Old\Clip.mp4", Path::new(&long_path), true),
            format!(r"\\?\{long_path}")
        );
        assert_eq!(
            format_repaired_path_inner(r"D:\Old\Clip.mp4", Path::new(&long_path), false),
            long_path
        );
    }
}
