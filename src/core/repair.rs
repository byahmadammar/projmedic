use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use chrono::Local;
use flate2::Compression;
use flate2::write::GzEncoder;
use quick_xml::escape::escape;
use tempfile::NamedTempFile;

use crate::core::error::{ProjMedicError, Result};
use crate::core::hash::compute_full_hash;
use crate::core::model::{
    AnalysisReport, MatchConfidence, PathFieldSpan, PremiereProject, RelinkAction, RepairOutcome,
    RepairPlan,
};
use crate::core::path_utils::{
    compute_relative_path, format_repaired_path, strip_windows_extended_prefix,
};
use crate::core::prproj::load_project;

#[derive(Debug, Clone)]
struct BytePatch {
    start: usize,
    end: usize,
    replacement: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum ExpectedRelativePath {
    #[default]
    Unchanged,
    Exact(String),
    Cleared,
}

#[derive(Debug, Clone, Default)]
struct ExpectedItemPaths {
    absolute: Option<String>,
    relative: ExpectedRelativePath,
}

/// Computes the default non-destructive repaired output path (`<stem>_repaired.prproj`).
pub fn default_output_path(source_path: &Path) -> PathBuf {
    let parent = source_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = source_path.file_stem().map_or_else(
        || "project".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let ext = source_path
        .extension()
        .map_or_else(|| "prproj".to_owned(), |e| e.to_string_lossy().into_owned());
    parent.join(format!("{stem}_repaired.{ext}"))
}

/// Computes a unique timestamped backup path (`<stem>.backup-YYYYMMDD-HHMMSS.prproj`).
pub fn default_backup_path(source_path: &Path, backup_dir: Option<&Path>) -> PathBuf {
    let dir = backup_dir
        .or_else(|| source_path.parent())
        .unwrap_or_else(|| Path::new("."));
    let stem = source_path.file_stem().map_or_else(
        || "project".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let ext = source_path
        .extension()
        .map_or_else(|| "prproj".to_owned(), |e| e.to_string_lossy().into_owned());
    let ts = Local::now().format("%Y%m%d-%H%M%S");

    let base = dir.join(format!("{stem}.backup-{ts}.{ext}"));
    if fs::symlink_metadata(&base).is_err() {
        return base;
    }
    for n in 1..=9999u32 {
        let candidate = dir.join(format!("{stem}.backup-{ts}-{n}.{ext}"));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    base
}

/// Collects automatic [`RelinkAction`] entries from an [`AnalysisReport`] whose best suggestion
/// meets or exceeds `min_confidence`.
pub fn actions_from_report(
    report: &AnalysisReport,
    min_confidence: MatchConfidence,
) -> Vec<RelinkAction> {
    report
        .missing_media
        .iter()
        .filter_map(|item| {
            let best = item.best_suggestion()?;
            if best.confidence >= min_confidence {
                Some(RelinkAction {
                    object_id: item.object_id.clone(),
                    original_path: item.original_path.clone(),
                    new_path: best.candidate_path.clone(),
                    confidence: best.confidence,
                    reasons: best.reasons.clone(),
                })
            } else {
                None
            }
        })
        .collect()
}

/// Builds a validated non-destructive [`RepairPlan`], refusing any output path that resolves
/// to the original `.prproj` file or collides with the backup file.
pub fn build_repair_plan(
    project: &PremiereProject,
    actions: Vec<RelinkAction>,
    output_path: Option<PathBuf>,
    backup_dir: Option<&Path>,
    dry_run: bool,
) -> Result<RepairPlan> {
    let output_path = output_path.unwrap_or_else(|| default_output_path(&project.source_path));
    ensure_not_same_file(&project.source_path, &output_path)?;

    let backup_path = default_backup_path(&project.source_path, backup_dir);
    ensure_not_same_file(&project.source_path, &backup_path)?;
    ensure_not_same_file(&backup_path, &output_path)?;

    Ok(RepairPlan {
        source_path: project.source_path.clone(),
        output_path,
        backup_path,
        preserve_gzip: project.was_gzipped,
        dry_run,
        actions,
    })
}

/// Executes a safe, non-destructive `.prproj` repair:
///
/// 1. Refuses to overwrite the original `.prproj` file or collide output with backup.
/// 2. Applies surgical byte-span XML replacements, leaving 100% of untouched Premiere XML
///    metadata, attributes, ordering, and formatting intact.
/// 3. Stages the repaired `.prproj` in a temp file, syncs it, and re-parses + verifies XML
///    validity and every patched media path *before* persisting to `output_path`.
/// 4. Creates a verified BLAKE3-checked, non-clobbering backup copy of the original `.prproj`.
/// 5. Atomically persists the verified repaired `.prproj` copy.
pub fn execute_repair(project: &PremiereProject, plan: &RepairPlan) -> Result<RepairOutcome> {
    ensure_not_same_file(&plan.source_path, &plan.output_path)?;
    ensure_not_same_file(&plan.source_path, &plan.backup_path)?;
    ensure_not_same_file(&plan.backup_path, &plan.output_path)?;

    let output_dir = plan.output_path.parent().map_or(Path::new("."), |p| {
        if p.as_os_str().is_empty() {
            Path::new(".")
        } else {
            p
        }
    });
    let abs_output_dir = resolve_path_for_comparison(output_dir);

    let (patches, applied_actions, expected_paths_by_id) = collect_repair_patches(
        project,
        &plan.actions,
        &abs_output_dir,
        resolve_path_for_comparison,
    )?;

    let xml_tags_updated = patches.len();
    let patched_xml = apply_byte_patches(&project.raw_xml, patches)?;

    if plan.dry_run {
        return Ok(RepairOutcome {
            source_path: plan.source_path.clone(),
            output_path: plan.output_path.clone(),
            backup_path: None,
            backup_blake3: None,
            output_blake3: None,
            applied_actions,
            xml_tags_updated,
            verified_ok: true,
            dry_run: true,
        });
    }

    // 1. Stage repaired .prproj to a synced temp file and verify XML + patched paths BEFORE
    //    touching the destination path or creating a backup for an unverified output.
    let staged_output = stage_project_temp(&plan.output_path, &patched_xml, plan.preserve_gzip)?;
    verify_repaired_project(
        staged_output.path(),
        &plan.output_path,
        &expected_paths_by_id,
    )?;
    let output_blake3 = compute_full_hash(staged_output.path())?;

    // 2. Create and cryptographically verify non-clobbering backup of original .prproj.
    let backup_blake3 = create_verified_backup(&plan.source_path, &plan.backup_path)?;

    // 3. Atomically persist the already-verified repaired .prproj copy.
    staged_output
        .persist(&plan.output_path)
        .map_err(|err| ProjMedicError::Io {
            path: plan.output_path.clone(),
            source: err.error,
        })?;

    Ok(RepairOutcome {
        source_path: plan.source_path.clone(),
        output_path: plan.output_path.clone(),
        backup_path: Some(plan.backup_path.clone()),
        backup_blake3: Some(backup_blake3),
        output_blake3: Some(output_blake3),
        applied_actions,
        xml_tags_updated,
        verified_ok: true,
        dry_run: false,
    })
}

#[allow(clippy::type_complexity)]
fn collect_repair_patches(
    project: &PremiereProject,
    actions: &[RelinkAction],
    abs_output_dir: &Path,
    resolve_new_path: impl Fn(&Path) -> PathBuf,
) -> Result<(
    Vec<BytePatch>,
    Vec<RelinkAction>,
    HashMap<String, ExpectedItemPaths>,
)> {
    let media_by_id: HashMap<&str, &crate::core::model::MediaItem> = project
        .media_items
        .iter()
        .map(|m| (m.object_id.as_str(), m))
        .collect();

    let mut patches: Vec<BytePatch> = Vec::new();
    let mut applied_actions: Vec<RelinkAction> = Vec::new();
    let mut expected_paths_by_id: HashMap<String, ExpectedItemPaths> = HashMap::new();

    for action in actions {
        let Some(&media_item) = media_by_id.get(action.object_id.as_str()) else {
            continue;
        };

        let abs_new_path = resolve_new_path(&action.new_path);
        let formatted_path = format_repaired_path(&action.original_path, &abs_new_path);

        let mut tags_patched_for_item = 0usize;
        let mut expected = ExpectedItemPaths::default();

        if let Some(ref span) = media_item.actual_path_span {
            patches.push(make_span_patch(&project.raw_xml, span, &formatted_path)?);
            expected.absolute = Some(formatted_path.clone());
            tags_patched_for_item += 1;
        }
        if let Some(ref span) = media_item.file_path_span {
            patches.push(make_span_patch(&project.raw_xml, span, &formatted_path)?);
            expected.absolute = Some(formatted_path.clone());
            tags_patched_for_item += 1;
        }
        if let Some(ref span) = media_item.relative_path_span {
            if let Some(rel) = compute_relative_path(abs_output_dir, &abs_new_path) {
                patches.push(make_span_patch(&project.raw_xml, span, &rel)?);
                expected.relative = ExpectedRelativePath::Exact(rel);
                tags_patched_for_item += 1;
            } else if tags_patched_for_item > 0 && media_item.relative_path.is_some() {
                // Cross-drive or incomparable root: clear stale `<RelativePath>` instead of
                // leaving a pre-repair relative path that could resolve to the wrong file.
                patches.push(make_span_patch(&project.raw_xml, span, "")?);
                expected.relative = ExpectedRelativePath::Cleared;
                tags_patched_for_item += 1;
            }
        }

        if tags_patched_for_item > 0 {
            expected_paths_by_id.insert(action.object_id.clone(), expected);
            applied_actions.push(action.clone());
        }
    }

    Ok((patches, applied_actions, expected_paths_by_id))
}

fn verify_repaired_project(
    staged_path: &Path,
    reported_output_path: &Path,
    expected_paths_by_id: &HashMap<String, ExpectedItemPaths>,
) -> Result<()> {
    let reparsed =
        load_project(staged_path).map_err(|e| ProjMedicError::RepairVerificationFailed {
            output_path: reported_output_path.to_path_buf(),
            details: format!("re-parse failed: {e}"),
        })?;
    verify_reparsed_project(&reparsed, reported_output_path, expected_paths_by_id)
}

fn verify_reparsed_project(
    reparsed: &PremiereProject,
    reported_output_path: &Path,
    expected_paths_by_id: &HashMap<String, ExpectedItemPaths>,
) -> Result<()> {
    let reparsed_by_id: HashMap<&str, &crate::core::model::MediaItem> = reparsed
        .media_items
        .iter()
        .map(|m| (m.object_id.as_str(), m))
        .collect();

    for (object_id, expected) in expected_paths_by_id {
        let Some(&item) = reparsed_by_id.get(object_id.as_str()) else {
            return Err(ProjMedicError::RepairVerificationFailed {
                output_path: reported_output_path.to_path_buf(),
                details: format!("Media ObjectID={object_id} missing after repair"),
            });
        };
        if let Some(ref expected_abs) = expected.absolute {
            let abs_matches = item.actual_media_file_path.as_deref() == Some(expected_abs.as_str())
                || item.file_path.as_deref() == Some(expected_abs.as_str());
            if !abs_matches {
                return Err(ProjMedicError::RepairVerificationFailed {
                    output_path: reported_output_path.to_path_buf(),
                    details: format!(
                        "Media ObjectID={object_id} path did not match expected '{expected_abs}'"
                    ),
                });
            }
        }
        match &expected.relative {
            ExpectedRelativePath::Unchanged => {}
            ExpectedRelativePath::Exact(expected_rel) => {
                if item.relative_path.as_deref() != Some(expected_rel.as_str()) {
                    return Err(ProjMedicError::RepairVerificationFailed {
                        output_path: reported_output_path.to_path_buf(),
                        details: format!(
                            "Media ObjectID={object_id} relative path did not match expected '{expected_rel}'"
                        ),
                    });
                }
            }
            ExpectedRelativePath::Cleared => {
                if item.relative_path.is_some() {
                    return Err(ProjMedicError::RepairVerificationFailed {
                        output_path: reported_output_path.to_path_buf(),
                        details: format!(
                            "Media ObjectID={object_id} stale relative path was not cleared"
                        ),
                    });
                }
            }
        }
    }

    Ok(())
}

const fn is_illegal_xml_1_0_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0xFFFE | 0xFFFF
    )
}

fn validate_xml_text_value(value: &str) -> Result<()> {
    if let Some(bad) = value.chars().find(|&ch| is_illegal_xml_1_0_char(ch)) {
        return Err(ProjMedicError::PatchConflict {
            details: format!(
                "replacement path contains illegal XML 1.0 control character U+{:04X}",
                bad as u32
            ),
        });
    }
    Ok(())
}

fn make_span_patch(raw_xml: &str, span: &PathFieldSpan, new_value: &str) -> Result<BytePatch> {
    validate_xml_text_value(new_value)?;
    let escaped = escape(new_value);
    let replacement = if span.is_empty_element {
        let raw_empty =
            raw_xml
                .get(span.start..span.end)
                .ok_or_else(|| ProjMedicError::PatchConflict {
                    details: format!(
                        "empty-element span {}..{} out of bounds for XML of length {}",
                        span.start,
                        span.end,
                        raw_xml.len()
                    ),
                })?;
        let opening = raw_empty
            .trim_end()
            .strip_suffix("/>")
            .map(str::trim_end)
            .ok_or_else(|| ProjMedicError::PatchConflict {
                details: format!(
                    "empty-element span {}..{} for <{}> does not end with '/>'",
                    span.start, span.end, span.tag_name
                ),
            })?;
        format!("{opening}>{escaped}</{}>", span.tag_name)
    } else {
        escaped.into_owned()
    };
    Ok(BytePatch {
        start: span.start,
        end: span.end,
        replacement,
    })
}

fn apply_byte_patches(raw_xml: &str, mut patches: Vec<BytePatch>) -> Result<String> {
    if patches.is_empty() {
        return Ok(raw_xml.to_owned());
    }

    patches.sort_by_key(|p| (p.start, p.end));

    // Validate bounds and non-overlap (including duplicate zero-length spans).
    let mut prev_span: Option<(usize, usize)> = None;
    for patch in &patches {
        if patch.start > patch.end || patch.end > raw_xml.len() {
            return Err(ProjMedicError::PatchConflict {
                details: format!(
                    "span {}..{} out of bounds for XML of length {}",
                    patch.start,
                    patch.end,
                    raw_xml.len()
                ),
            });
        }
        if !raw_xml.is_char_boundary(patch.start) || !raw_xml.is_char_boundary(patch.end) {
            return Err(ProjMedicError::PatchConflict {
                details: format!(
                    "span {}..{} is not on UTF-8 char boundaries",
                    patch.start, patch.end
                ),
            });
        }
        if let Some((prev_start, prev_end)) = prev_span
            && (patch.start < prev_end || (patch.start == prev_start && patch.end == prev_end))
        {
            return Err(ProjMedicError::PatchConflict {
                details: format!("overlapping patch spans around byte offset {}", patch.start),
            });
        }
        prev_span = Some((patch.start, patch.end));
    }

    let mut out = String::with_capacity(raw_xml.len() + patches.len() * 64);
    let mut cursor = 0usize;
    for patch in patches {
        out.push_str(&raw_xml[cursor..patch.start]);
        out.push_str(&patch.replacement);
        cursor = patch.end;
    }
    out.push_str(&raw_xml[cursor..]);
    Ok(out)
}

fn create_verified_backup(source_path: &Path, backup_path: &Path) -> Result<String> {
    use std::io::Read;

    if let Some(parent) = backup_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| ProjMedicError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let parent_dir = backup_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut src = fs::File::open(source_path).map_err(|source| ProjMedicError::Io {
        path: source_path.to_path_buf(),
        source,
    })?;
    let mut tmp = NamedTempFile::new_in(parent_dir).map_err(|source| ProjMedicError::Io {
        path: backup_path.to_path_buf(),
        source,
    })?;

    // Stream source -> backup temp file while computing source BLAKE3 in a single pass.
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                tmp.write_all(&buf[..n])
                    .map_err(|source| ProjMedicError::Io {
                        path: backup_path.to_path_buf(),
                        source,
                    })?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(source) => {
                return Err(ProjMedicError::Io {
                    path: source_path.to_path_buf(),
                    source,
                });
            }
        }
    }
    let source_hash = hasher.finalize().to_hex().to_string();

    tmp.flush().map_err(|source| ProjMedicError::Io {
        path: backup_path.to_path_buf(),
        source,
    })?;
    tmp.as_file()
        .sync_all()
        .map_err(|source| ProjMedicError::Io {
            path: backup_path.to_path_buf(),
            source,
        })?;

    // Verify backup digest on disk BEFORE persisting into final backup path.
    let staged_hash = compute_full_hash(tmp.path())?;
    if staged_hash != source_hash {
        return Err(ProjMedicError::BackupVerificationFailed {
            backup_path: backup_path.to_path_buf(),
        });
    }

    // Refuse to clobber any pre-existing backup file at `backup_path`.
    tmp.persist_noclobber(backup_path)
        .map_err(|err| ProjMedicError::Io {
            path: backup_path.to_path_buf(),
            source: err.error,
        })?;

    let backup_hash = compute_full_hash(backup_path)?;
    if backup_hash != source_hash {
        return Err(ProjMedicError::BackupVerificationFailed {
            backup_path: backup_path.to_path_buf(),
        });
    }

    Ok(backup_hash)
}

fn stage_project_temp(output_path: &Path, xml: &str, gzip: bool) -> Result<NamedTempFile> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| ProjMedicError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let parent_dir = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut tmp = NamedTempFile::new_in(parent_dir).map_err(|source| ProjMedicError::Io {
        path: output_path.to_path_buf(),
        source,
    })?;

    if gzip {
        let mut encoder = GzEncoder::new(&mut tmp, Compression::default());
        encoder
            .write_all(xml.as_bytes())
            .map_err(|source| ProjMedicError::Io {
                path: output_path.to_path_buf(),
                source,
            })?;
        encoder.finish().map_err(|source| ProjMedicError::Io {
            path: output_path.to_path_buf(),
            source,
        })?;
    } else {
        tmp.write_all(xml.as_bytes())
            .map_err(|source| ProjMedicError::Io {
                path: output_path.to_path_buf(),
                source,
            })?;
    }

    tmp.flush().map_err(|source| ProjMedicError::Io {
        path: output_path.to_path_buf(),
        source,
    })?;
    tmp.as_file()
        .sync_all()
        .map_err(|source| ProjMedicError::Io {
            path: output_path.to_path_buf(),
            source,
        })?;

    Ok(tmp)
}

/// Resolves a path for safe identity comparison and relative-path calculation, canonicalizing
/// existing prefixes (including symlinks) while lexically normalizing non-existent `..`/`.`
/// segments so paths like `<dir>/new_sub/../edit.prproj` cannot bypass overwrite checks.
fn resolve_path_for_comparison(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut resolved = PathBuf::new();
    for comp in absolute.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
                if let Ok(canon) = fs::canonicalize(&resolved) {
                    resolved = canon;
                }
            }
            Component::Prefix(_) | Component::RootDir => {
                resolved.push(comp.as_os_str());
            }
            Component::Normal(part) => {
                resolved.push(part);
                if let Ok(canon) = fs::canonicalize(&resolved) {
                    resolved = canon;
                }
            }
        }
    }
    resolved
}

fn paths_refer_to_same_target(a: &Path, b: &Path, case_insensitive: bool) -> bool {
    if a == b {
        return true;
    }
    let a_str = strip_windows_extended_prefix(&a.to_string_lossy());
    let b_str = strip_windows_extended_prefix(&b.to_string_lossy());
    if case_insensitive {
        a_str.to_lowercase() == b_str.to_lowercase()
    } else {
        a_str == b_str
    }
}

/// Ensures `target` does not resolve to the same filesystem path as `source`, comparing
/// case-insensitively on Windows and macOS so case-differing non-existent paths cannot collide.
pub fn ensure_not_same_file(source: &Path, target: &Path) -> Result<()> {
    ensure_not_same_file_with_case(source, target, cfg!(any(windows, target_os = "macos")))
}

fn ensure_not_same_file_with_case(
    source: &Path,
    target: &Path,
    case_insensitive: bool,
) -> Result<()> {
    let src_canon = resolve_path_for_comparison(source);
    let tgt_canon = resolve_path_for_comparison(target);

    if paths_refer_to_same_target(&src_canon, &tgt_canon, case_insensitive) {
        return Err(ProjMedicError::UnsafeOutputPath {
            source_path: source.to_path_buf(),
            output_path: target.to_path_buf(),
        });
    }
    Ok(())
}

/// Atomically writes UTF-8 text to `path` via a synced temp file in the destination directory.
pub fn write_atomic_text_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| ProjMedicError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let parent_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut tmp = NamedTempFile::new_in(parent_dir).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    tmp.write_all(content.as_bytes())
        .map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    tmp.flush().map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    tmp.as_file()
        .sync_all()
        .map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    tmp.persist(path).map_err(|err| ProjMedicError::Io {
        path: path.to_path_buf(),
        source: err.error,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|source| {
            ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::prproj::parse_project_xml;
    use tempfile::TempDir;

    #[test]
    fn cross_drive_repair_clears_stale_relative_path_and_strips_verbatim_prefix() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>CrossDriveClip</Title>
    <ActualMediaFilePath>C:\OldShoot\Clip.mp4</ActualMediaFilePath>
    <FilePath>C:\OldShoot\Clip.mp4</FilePath>
    <RelativePath>..\OldShoot\Clip.mp4</RelativePath>
  </Media>
</PremiereData>"#;

        let proj = parse_project_xml(
            Path::new("edit.prproj"),
            xml.to_owned(),
            false,
            xml.len() as u64,
        )
        .expect("parse xml");
        let actions = vec![RelinkAction {
            object_id: "1".to_owned(),
            original_path: r"C:\OldShoot\Clip.mp4".to_owned(),
            new_path: PathBuf::from(r"\\?\D:\NewMedia\Clip.mp4"),
            confidence: MatchConfidence::Exact,
            reasons: Vec::new(),
        }];

        let (patches, applied, expected) = collect_repair_patches(
            &proj,
            &actions,
            Path::new(r"\\?\C:\Projects\Edit"),
            Path::to_path_buf,
        )
        .expect("collect patches");
        assert_eq!(applied.len(), 1);
        assert_eq!(patches.len(), 3);
        assert_eq!(expected["1"].relative, ExpectedRelativePath::Cleared);

        let patched_xml = apply_byte_patches(&proj.raw_xml, patches).expect("apply patches");
        assert!(
            patched_xml
                .contains(r"<ActualMediaFilePath>D:\NewMedia\Clip.mp4</ActualMediaFilePath>")
        );
        assert!(patched_xml.contains(r"<FilePath>D:\NewMedia\Clip.mp4</FilePath>"));
        assert!(patched_xml.contains("<RelativePath></RelativePath>"));
        assert!(!patched_xml.contains(r"\\?\"));
        assert!(!patched_xml.contains(r"..\OldShoot\Clip.mp4"));

        let reparsed = parse_project_xml(Path::new("repaired.prproj"), patched_xml, false, 0)
            .expect("reparse");
        verify_reparsed_project(&reparsed, Path::new("repaired.prproj"), &expected)
            .expect("verify reparsed");
        assert_eq!(reparsed.media_items[0].relative_path, None);
    }

    #[test]
    fn expanding_self_closing_tag_preserves_xml_attributes() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>AttrClip</Title>
    <FilePath Encoding="UTF-8" Version="1" />
    <RelativePath Mode="Rel"/>
  </Media>
</PremiereData>"#;

        let proj = parse_project_xml(
            Path::new("edit.prproj"),
            xml.to_owned(),
            false,
            xml.len() as u64,
        )
        .expect("parse");
        let actions = vec![RelinkAction {
            object_id: "1".to_owned(),
            original_path: String::new(),
            new_path: PathBuf::from("/work/media/R&D.mp4"),
            confidence: MatchConfidence::Exact,
            reasons: Vec::new(),
        }];

        let (patches, _, expected) =
            collect_repair_patches(&proj, &actions, Path::new("/work/edit"), Path::to_path_buf)
                .expect("collect patches");
        let patched_xml = apply_byte_patches(&proj.raw_xml, patches).expect("apply");
        assert!(
            patched_xml.contains(
                r#"<FilePath Encoding="UTF-8" Version="1">/work/media/R&amp;D.mp4</FilePath>"#
            ),
            "expected attributes preserved on <FilePath>, got:\n{patched_xml}"
        );
        assert!(
            patched_xml.contains(r#"<RelativePath Mode="Rel">"#)
                && patched_xml.contains("</RelativePath>"),
            "expected attributes preserved on <RelativePath>, got:\n{patched_xml}"
        );

        let reparsed =
            parse_project_xml(Path::new("out.prproj"), patched_xml, false, 0).expect("reparse");
        verify_reparsed_project(&reparsed, Path::new("out.prproj"), &expected).expect("verify");
    }

    #[test]
    fn rejects_illegal_xml_1_0_control_characters_in_replacement_path() {
        let span = PathFieldSpan {
            start: 10,
            end: 15,
            is_empty_element: false,
            tag_name: "FilePath".to_owned(),
        };
        let raw = "<FilePath>hello</FilePath>";
        for bad in [
            '\x00', '\x07', '\x08', '\x0B', '\x0C', '\x0E', '\x1B', '\x1F',
        ] {
            let value = format!("/media/clip{bad}.mp4");
            let err = make_span_patch(raw, &span, &value)
                .expect_err("must reject illegal XML 1.0 control character");
            assert!(matches!(err, ProjMedicError::PatchConflict { .. }));
        }
        // Legal XML 1.0 whitespace characters remain allowed.
        assert!(make_span_patch(raw, &span, "/media/clip\tname.mp4").is_ok());
    }

    #[test]
    fn ensure_not_same_file_detects_case_differing_nonexistent_collisions_on_ci_fs() {
        let tmp = TempDir::new().expect("tempdir");
        let backup = tmp.path().join("Project.backup-20261228-120000.prproj");
        let output_diff_case = tmp.path().join("project.BACKUP-20261228-120000.PRPROJ");

        // On case-insensitive filesystems (Windows/macOS), case-differing non-existent paths collide.
        let err = ensure_not_same_file_with_case(&backup, &output_diff_case, true)
            .expect_err("must reject case-differing collision when case_insensitive=true");
        assert!(matches!(err, ProjMedicError::UnsafeOutputPath { .. }));

        // On case-sensitive filesystems (Linux), distinct-case paths are distinct.
        assert!(ensure_not_same_file_with_case(&backup, &output_diff_case, false).is_ok());

        // Verbatim prefix difference is also detected as the same target.
        assert!(paths_refer_to_same_target(
            Path::new(r"\\?\D:\Projects\Edit.prproj"),
            Path::new(r"d:\projects\edit.prproj"),
            true,
        ));
    }
}
