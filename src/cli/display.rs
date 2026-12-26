use std::fmt::Write as _;

use comfy_table::presets::UTF8_FULL;
use comfy_table::{Cell, Color, ContentArrangement, Table};

use crate::core::model::{AnalysisReport, CacheReport, Language, MatchConfidence, RepairOutcome};
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none()
}

fn styled_table() -> Table {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL.with_rounded_corners())
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

fn colored_cell(text: impl Into<String>, color: Color) -> Cell {
    let cell = Cell::new(text.into());
    if use_color() { cell.fg(color) } else { cell }
}

/// Renders a human-friendly terminal diagnostics report for `projmedic inspect`.
pub fn format_analysis_terminal(report: &AnalysisReport, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(4096);

    let _ = writeln!(out, "=== {} ===", l.report_title);
    let _ = writeln!(
        out,
        "{}: {} ({}, XML {})",
        l.project_file,
        report.project_path.display(),
        if report.was_gzipped {
            l.gzipped_xml
        } else {
            l.plain_xml
        },
        fmt_bytes(report.xml_size_bytes, lang)
    );
    if let Some(ref ver) = report.premiere_version {
        let _ = writeln!(out, "{}: {ver}", l.premiere_version);
    }
    let _ = writeln!(
        out,
        "{}: {}/100\n",
        l.health_score, report.summary.health_score
    );

    // Summary Table
    let mut summary = styled_table();
    summary.set_header(vec![l.summary_heading, ""]);
    summary.add_row(vec![
        l.total_media.to_owned(),
        format!(
            "{} ({}: {})",
            report.summary.total_media, l.synthetic_media, report.summary.synthetic_media
        ),
    ]);
    summary.add_row(vec![
        Cell::new(l.online_media),
        colored_cell(
            format!(
                "{} ({})",
                report.summary.online_media,
                fmt_bytes(report.summary.total_online_bytes, lang)
            ),
            Color::Green,
        ),
    ]);
    summary.add_row(vec![
        Cell::new(l.offline_media),
        colored_cell(
            format!(
                "{} ({}: {}, {}: {})",
                report.summary.offline_media,
                l.relink_suggestions,
                report.summary.offline_with_suggestions,
                l.high_confidence,
                report.summary.offline_high_confidence
            ),
            if report.summary.offline_media == 0 {
                Color::Green
            } else {
                Color::Red
            },
        ),
    ]);
    summary.add_row(vec![
        Cell::new(l.duplicate_groups),
        colored_cell(
            format!(
                "{} ({}: {})",
                report.summary.duplicate_groups,
                l.duplicate_reclaimable,
                fmt_bytes(report.summary.duplicate_reclaimable_bytes, lang)
            ),
            if report.summary.duplicate_groups == 0 {
                Color::Green
            } else {
                Color::Yellow
            },
        ),
    ]);
    summary.add_row(vec![
        l.unused_media.to_owned(),
        format!(
            "{} ({})",
            report.summary.unused_media,
            fmt_bytes(report.summary.unused_online_bytes, lang)
        ),
    ]);
    summary.add_row(vec![
        format!("{} / {}", l.sequences, l.bins),
        format!(
            "{} / {}",
            report.summary.sequence_count, report.summary.bin_count
        ),
    ]);
    if let Some(ref cache) = report.cache {
        summary.add_row(vec![
            l.cache_total_size.to_owned(),
            format!(
                "{} ({} {})",
                fmt_bytes(cache.total_bytes, lang),
                cache.total_files,
                l.col_files
            ),
        ]);
    }
    let _ = writeln!(out, "{summary}\n");

    // Missing Media Table
    let _ = writeln!(out, "## {}", l.missing_heading);
    if report.missing_media.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_missing_media);
    } else {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            l.col_media,
            l.col_original_path,
            l.col_suggested_path,
            l.col_confidence,
            l.col_reasons,
        ]);
        for item in &report.missing_media {
            match item.best_suggestion() {
                Some(best) => {
                    let color = match best.confidence {
                        MatchConfidence::Exact => Color::Green,
                        MatchConfidence::High => Color::Cyan,
                        MatchConfidence::Medium => Color::Yellow,
                        MatchConfidence::Low => Color::Red,
                    };
                    tbl.add_row(vec![
                        Cell::new(&item.file_name),
                        Cell::new(&item.original_path),
                        Cell::new(best.candidate_path.display().to_string()),
                        colored_cell(
                            format!(
                                "{} ({}%)",
                                confidence_label(best.confidence, lang),
                                best.score
                            ),
                            color,
                        ),
                        Cell::new(join_reasons(&best.reasons, lang)),
                    ]);
                }
                None => {
                    tbl.add_row(vec![
                        Cell::new(&item.file_name),
                        Cell::new(&item.original_path),
                        colored_cell(l.no_suggestion, Color::DarkGrey),
                        Cell::new("-"),
                        Cell::new("-"),
                    ]);
                }
            }
        }
        let _ = writeln!(out, "{tbl}\n");
    }

    // Duplicates Table
    let _ = writeln!(out, "## {}", l.duplicates_heading);
    if report.duplicates.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_duplicates);
    } else {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            l.col_type,
            l.col_files,
            l.col_reclaimable,
            l.col_original_path,
        ]);
        for group in &report.duplicates {
            let paths = group
                .entries
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            tbl.add_row(vec![
                duplicate_kind_label(group.kind, lang).to_owned(),
                group.entries.len().to_string(),
                fmt_bytes(group.reclaimable_bytes, lang),
                paths,
            ]);
        }
        let _ = writeln!(out, "{tbl}\n");
    }

    // Unused Media Table
    let _ = writeln!(out, "## {}", l.unused_heading);
    if report.unused_media.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_unused_media);
    } else {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            l.col_media,
            l.col_bin,
            l.col_status,
            l.col_size,
            l.col_original_path,
        ]);
        for u in &report.unused_media {
            let bin = if u.bin_paths.is_empty() {
                "-".to_owned()
            } else {
                u.bin_paths.join(", ")
            };
            let status = if u.is_online {
                l.status_online
            } else {
                l.status_offline
            };
            let size = u
                .size_bytes
                .map_or_else(|| "-".to_owned(), |b| fmt_bytes(b, lang));
            tbl.add_row(vec![
                u.file_name.clone(),
                bin,
                status.to_owned(),
                size,
                u.original_path.clone(),
            ]);
        }
        let _ = writeln!(out, "{tbl}\n");
    }

    if let Some(ref cache) = report.cache {
        let _ = write!(out, "{}", format_cache_terminal(cache, lang));
    }

    out
}

/// Renders a terminal summary of a [`CacheReport`].
pub fn format_cache_terminal(cache: &CacheReport, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(1024);

    let _ = writeln!(out, "## {}", l.cache_heading);
    if cache.total_files == 0 {
        let _ = writeln!(out, "{}\n", l.no_cache_found);
        return out;
    }

    let _ = writeln!(
        out,
        "{}: {} ({} {}) | {}: {} ({} {})",
        l.cache_total_size,
        fmt_bytes(cache.total_bytes, lang),
        cache.total_files,
        l.col_files,
        l.cache_project_matched,
        fmt_bytes(cache.project_matched_bytes, lang),
        cache.project_matched_files,
        l.col_files,
    );

    let mut cat_tbl = styled_table();
    cat_tbl.set_header(vec![l.col_category, l.col_files, l.col_size]);
    for cat in &cache.categories {
        cat_tbl.add_row(vec![
            cache_category_label(cat.category, lang).to_owned(),
            cat.file_count.to_string(),
            fmt_bytes(cat.total_bytes, lang),
        ]);
    }
    let _ = writeln!(out, "{cat_tbl}\n");

    let mut loc_tbl = styled_table();
    loc_tbl.set_header(vec![
        l.col_location,
        l.col_files,
        l.col_size,
        l.col_original_path,
    ]);
    for loc in &cache.scanned_locations {
        if !loc.exists && loc.file_count == 0 {
            continue;
        }
        loc_tbl.add_row(vec![
            loc.label.clone(),
            loc.file_count.to_string(),
            fmt_bytes(loc.total_bytes, lang),
            loc.path.display().to_string(),
        ]);
    }
    let _ = writeln!(out, "{loc_tbl}\n");

    out
}

/// Renders a terminal summary of a [`RepairOutcome`].
pub fn format_repair_terminal(outcome: &RepairOutcome, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(1024);

    let _ = writeln!(out, "=== {} ===", l.repair_heading);
    if outcome.dry_run {
        let _ = writeln!(out, "[{}]", l.repair_dry_run_badge);
    }
    if let Some(ref bpath) = outcome.backup_path {
        let _ = writeln!(
            out,
            "{}: {} (BLAKE3: {})",
            l.repair_backup_path,
            bpath.display(),
            outcome.backup_blake3.as_deref().unwrap_or("-")
        );
    }
    let _ = writeln!(
        out,
        "{}: {}",
        l.repair_output_path,
        outcome.output_path.display()
    );
    let _ = writeln!(
        out,
        "{}: {} ({} relinks, {} XML tags updated)\n",
        l.repair_verified,
        if outcome.verified_ok {
            l.status_yes
        } else {
            l.status_no
        },
        outcome.applied_actions.len(),
        outcome.xml_tags_updated
    );

    if !outcome.applied_actions.is_empty() {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            l.col_original_path,
            l.col_suggested_path,
            l.col_confidence,
        ]);
        for act in &outcome.applied_actions {
            tbl.add_row(vec![
                act.original_path.clone(),
                act.new_path.display().to_string(),
                confidence_label(act.confidence, lang).to_owned(),
            ]);
        }
        let _ = writeln!(out, "{tbl}");
    }

    out
}
