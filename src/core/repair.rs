use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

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
use crate::core::path_utils::{compute_relative_path, format_repaired_path};
use crate::core::prproj::load_project;

#[derive(Debug, Clone)]
struct BytePatch {
    start: usize,
    end: usize,
    replacement: String,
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
    if !base.exists() {
        return base;
    }
    for n in 1..=9999u32 {
        let candidate = dir.join(format!("{stem}.backup-{ts}-{n}.{ext}"));
        if !candidate.exists() {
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
/// to the original `.prproj` file.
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
/// 1. Refuses to overwrite the original `.prproj` file.
/// 2. Applies surgical byte-span XML replacements, leaving 100% of untouched Premiere XML
///    metadata, attributes, ordering, and formatting intact.
/// 3. Creates a verified BLAKE3-checked backup copy of the original `.prproj`.
/// 4. Atomically writes the repaired `.prproj` via temp-file + persist (preserving gzip format).
/// 5. Re-parses the newly written `.prproj` to verify well-formed XML and confirm every applied
///    relink path landed cleanly.
pub fn execute_repair(project: &PremiereProject, plan: &RepairPlan) -> Result<RepairOutcome> {
    ensure_not_same_file(&plan.source_path, &plan.output_path)?;
    ensure_not_same_file(&plan.source_path, &plan.backup_path)?;

    let media_by_id: HashMap<&str, &crate::core::model::MediaItem> = project
        .media_items
        .iter()
        .map(|m| (m.object_id.as_str(), m))
        .collect();

    let output_dir = plan.output_path.parent().map_or(Path::new("."), |p| {
        if p.as_os_str().is_empty() {
            Path::new(".")
        } else {
            p
        }
    });
    let abs_output_dir = fs::canonicalize(output_dir).unwrap_or_else(|_| output_dir.to_path_buf());

    let mut patches: Vec<BytePatch> = Vec::new();
    let mut applied_actions: Vec<RelinkAction> = Vec::new();
    let mut expected_paths_by_id: HashMap<String, String> = HashMap::new();

    for action in &plan.actions {
        let Some(&media_item) = media_by_id.get(action.object_id.as_str()) else {
            continue;
        };

        let abs_new_path =
            fs::canonicalize(&action.new_path).unwrap_or_else(|_| action.new_path.clone());
        let formatted_path = format_repaired_path(&action.original_path, &abs_new_path);

        let mut tags_patched_for_item = 0usize;

        if let Some(ref span) = media_item.actual_path_span {
            patches.push(make_span_patch(span, &formatted_path));
            tags_patched_for_item += 1;
        }
        if let Some(ref span) = media_item.file_path_span {
            patches.push(make_span_patch(span, &formatted_path));
            tags_patched_for_item += 1;
        }
        if let Some(ref span) = media_item.relative_path_span
            && let Some(rel) = compute_relative_path(&abs_output_dir, &abs_new_path)
        {
            patches.push(make_span_patch(span, &rel));
            tags_patched_for_item += 1;
        }

        if tags_patched_for_item > 0 {
            expected_paths_by_id.insert(action.object_id.clone(), formatted_path);
            applied_actions.push(action.clone());
        }
    }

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

    // 1. Create and cryptographically verify backup of original .prproj.
    let backup_blake3 = create_verified_backup(&plan.source_path, &plan.backup_path)?;

    // 2. Atomically write repaired .prproj copy.
    write_project_atomic(&plan.output_path, &patched_xml, plan.preserve_gzip)?;

    // 3. Re-parse repaired output and verify XML validity + every patched media path.
    let reparsed =
        load_project(&plan.output_path).map_err(|e| ProjMedicError::RepairVerificationFailed {
            output_path: plan.output_path.clone(),
            details: format!("re-parse failed: {e}"),
        })?;

    let reparsed_by_id: HashMap<&str, &crate::core::model::MediaItem> = reparsed
        .media_items
        .iter()
        .map(|m| (m.object_id.as_str(), m))
        .collect();

    for (object_id, expected_path) in &expected_paths_by_id {
        let Some(&item) = reparsed_by_id.get(object_id.as_str()) else {
            return Err(ProjMedicError::RepairVerificationFailed {
                output_path: plan.output_path.clone(),
                details: format!("Media ObjectID={object_id} missing after repair"),
            });
        };
        let actual_matches = item.actual_media_file_path.as_deref() == Some(expected_path.as_str())
            || item.file_path.as_deref() == Some(expected_path.as_str());
        if !actual_matches {
            return Err(ProjMedicError::RepairVerificationFailed {
                output_path: plan.output_path.clone(),
                details: format!(
                    "Media ObjectID={object_id} path did not match expected '{expected_path}'"
                ),
            });
        }
    }

    let output_blake3 = compute_full_hash(&plan.output_path)?;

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

fn make_span_patch(span: &PathFieldSpan, new_value: &str) -> BytePatch {
    let escaped = escape(new_value);
    let replacement = if span.is_empty_element {
        format!("<{}>{escaped}</{}>", span.tag_name, span.tag_name)
    } else {
        escaped.into_owned()
    };
    BytePatch {
        start: span.start,
        end: span.end,
        replacement,
    }
}

fn apply_byte_patches(raw_xml: &str, mut patches: Vec<BytePatch>) -> Result<String> {
    if patches.is_empty() {
        return Ok(raw_xml.to_owned());
    }

    patches.sort_by_key(|p| (p.start, p.end));

    // Validate bounds and non-overlap.
    let mut prev_end = 0usize;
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
        if patch.start < prev_end {
            return Err(ProjMedicError::PatchConflict {
                details: format!("overlapping patch spans around byte offset {}", patch.start),
            });
        }
        prev_end = patch.end;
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
    let source_hash = compute_full_hash(source_path)?;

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

    let mut tmp = NamedTempFile::new_in(parent_dir).map_err(|source| ProjMedicError::Io {
        path: backup_path.to_path_buf(),
        source,
    })?;
    let bytes = fs::read(source_path).map_err(|source| ProjMedicError::Io {
        path: source_path.to_path_buf(),
        source,
    })?;
    tmp.write_all(&bytes).map_err(|source| ProjMedicError::Io {
        path: backup_path.to_path_buf(),
        source,
    })?;
    tmp.flush().map_err(|source| ProjMedicError::Io {
        path: backup_path.to_path_buf(),
        source,
    })?;
    tmp.persist(backup_path).map_err(|err| ProjMedicError::Io {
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

fn write_project_atomic(output_path: &Path, xml: &str, gzip: bool) -> Result<()> {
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
    tmp.persist(output_path).map_err(|err| ProjMedicError::Io {
        path: output_path.to_path_buf(),
        source: err.error,
    })?;

    Ok(())
}

fn ensure_not_same_file(source: &Path, target: &Path) -> Result<()> {
    let src_canon = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    let tgt_canon = fs::canonicalize(target).unwrap_or_else(|_| {
        if let (Some(parent), Some(name)) = (target.parent(), target.file_name()) {
            let p = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            fs::canonicalize(p).map_or_else(|_| target.to_path_buf(), |cp| cp.join(name))
        } else {
            target.to_path_buf()
        }
    });

    if src_canon == tgt_canon {
        return Err(ProjMedicError::UnsafeOutputPath {
            source_path: source.to_path_buf(),
            output_path: target.to_path_buf(),
        });
    }
    Ok(())
}
