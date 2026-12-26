use std::path::{Component, Path, PathBuf};

/// Strips Windows extended-length path prefixes (`\\?\` or `\\?\UNC\`).
pub fn strip_windows_extended_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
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
/// and lowercases Windows drive letters (`C:` -> `c:`).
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

    let mut normalized = Vec::with_capacity(parts.len());
    for (idx, part) in parts.into_iter().enumerate() {
        if idx == 0 && is_windows_drive(part) {
            normalized.push(part.to_ascii_lowercase());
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

/// Counts how many trailing parent directory segments match (case-insensitively)
/// between an original `.prproj` path and a candidate disk path.
///
/// The filename itself is excluded so this strictly measures folder hierarchy similarity
/// (e.g., `ShootDay1/CamA/A001.mp4` vs `/mnt/raid/ShootDay1/CamA/A001.mp4` returns `2`).
pub fn matching_parent_segments(original_raw: &str, candidate: &Path) -> usize {
    let mut orig = split_cross_platform_segments(original_raw);
    let mut cand = split_cross_platform_segments(&candidate.to_string_lossy());

    // Drop filenames
    orig.pop();
    cand.pop();

    let mut matched = 0usize;
    while let (Some(a), Some(b)) = (orig.pop(), cand.pop()) {
        if is_windows_drive(&a) || is_windows_drive(&b) {
            break;
        }
        if a.eq_ignore_ascii_case(&b) {
            matched += 1;
        } else {
            break;
        }
    }
    matched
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
/// Always uses the real resolved filesystem path; preserves Windows extended prefix
/// only if the original used `\\?\` AND the new path is a Windows drive path.
pub fn format_repaired_path(original_raw: &str, new_path: &Path) -> String {
    let raw = new_path.to_string_lossy().into_owned();
    if original_raw.trim_start().starts_with(r"\\?\")
        && raw.len() >= 3
        && raw.as_bytes()[1] == b':'
        && (raw.as_bytes()[2] == b'\\' || raw.as_bytes()[2] == b'/')
    {
        format!(r"\\?\{}", raw.replace('/', r"\"))
    } else {
        raw
    }
}

/// Computes a clean relative path from `base_dir` to `target` when both are absolute.
pub fn compute_relative_path(base_dir: &Path, target: &Path) -> Option<String> {
    let base_comps: Vec<Component<'_>> = base_dir.components().collect();
    let target_comps: Vec<Component<'_>> = target.components().collect();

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
            "c:/Projects/Media/Clip.mp4"
        );
        assert_eq!(
            normalize_path_key("c:/Projects/Media/Clip.mp4"),
            "c:/Projects/Media/Clip.mp4"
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
}
