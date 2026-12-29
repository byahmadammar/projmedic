use std::fmt::Write as _;

use comfy_table::presets::UTF8_FULL;
use comfy_table::{Cell, CellAlignment, Color, ContentArrangement, Table};

use crate::core::model::{AnalysisReport, CacheReport, Language, MatchConfidence, RepairOutcome};
use crate::core::sanitize::{sanitize_display_path, sanitize_display_text};
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

fn styled_table() -> Table {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL.with_rounded_corners())
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

fn safe_cell(text: &str) -> Cell {
    Cell::new(sanitize_display_text(text))
}

fn right_cell(text: impl Into<String>) -> Cell {
    Cell::new(sanitize_display_text(&text.into())).set_alignment(CellAlignment::Right)
}

fn colored_cell(text: impl Into<String>, color: Color) -> Cell {
    let cell = Cell::new(sanitize_display_text(&text.into()));
    if use_color() { cell.fg(color) } else { cell }
}

fn colored_right_cell(text: impl Into<String>, color: Color) -> Cell {
    colored_cell(text, color).set_alignment(CellAlignment::Right)
}

fn section_rule(title: &str) -> String {
    let safe = sanitize_display_text(title);
    format!("{safe}\n{}", "─".repeat(safe.chars().count().clamp(16, 72)))
}

/// Renders a human-friendly, terminal-safe diagnostics report for `projmedic inspect`.
pub fn format_analysis_terminal(report: &AnalysisReport, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(4096);

    let _ = writeln!(out, "{}", section_rule(l.report_title));
    let _ = writeln!(
        out,
        "{}: {} ({}, XML {})",
        l.project_file,
        sanitize_display_path(&report.project_path),
        if report.was_gzipped {
            l.gzipped_xml
        } else {
            l.plain_xml
        },
        fmt_bytes(report.xml_size_bytes, lang)
    );
    if let Some(ref ver) = report.premiere_version {
        let _ = writeln!(
            out,
            "{}: {}",
            l.premiere_version,
            sanitize_display_text(ver)
        );
    }
    let _ = writeln!(
        out,
        "{}: {}/100\n",
        l.health_score, report.summary.health_score
    );

    // Summary Table
    let mut summary = styled_table();
    summary.set_header(vec![
        Cell::new(l.col_metric),
        Cell::new(l.col_value).set_alignment(CellAlignment::Right),
    ]);
    summary.add_row(vec![
        Cell::new(l.total_media),
        right_cell(format!(
            "{} ({}: {})",
            report.summary.total_media, l.synthetic_media, report.summary.synthetic_media
        )),
    ]);
    summary.add_row(vec![
        Cell::new(l.online_media),
        colored_right_cell(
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
        colored_right_cell(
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
        colored_right_cell(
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
        Cell::new(l.unused_media),
        right_cell(format!(
            "{} ({})",
            report.summary.unused_media,
            fmt_bytes(report.summary.unused_online_bytes, lang)
        )),
    ]);
    summary.add_row(vec![
        Cell::new(format!("{} / {}", l.sequences, l.bins)),
        right_cell(format!(
            "{} / {}",
            report.summary.sequence_count, report.summary.bin_count
        )),
    ]);
    if let Some(ref cache) = report.cache {
        summary.add_row(vec![
            Cell::new(l.cache_total_size),
            right_cell(format!(
                "{} ({} {})",
                fmt_bytes(cache.total_bytes, lang),
                cache.total_files,
                l.col_files
            )),
        ]);
    }
    let _ = writeln!(out, "{summary}\n");

    // Missing Media Table
    let _ = writeln!(out, "{}", section_rule(l.missing_heading));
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
                        MatchConfidence::High => Color::Blue,
                        MatchConfidence::Medium => Color::Yellow,
                        MatchConfidence::Low => Color::Red,
                    };
                    tbl.add_row(vec![
                        safe_cell(&item.file_name),
                        safe_cell(&item.original_path),
                        Cell::new(sanitize_display_path(&best.candidate_path)),
                        colored_cell(
                            format!(
                                "{} ({}%)",
                                confidence_label(best.confidence, lang),
                                best.score
                            ),
                            color,
                        ),
                        safe_cell(&join_reasons(&best.reasons, lang)),
                    ]);
                }
                None => {
                    tbl.add_row(vec![
                        safe_cell(&item.file_name),
                        safe_cell(&item.original_path),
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
    let _ = writeln!(out, "{}", section_rule(l.duplicates_heading));
    if report.duplicates.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_duplicates);
    } else {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            Cell::new(l.col_type),
            Cell::new(l.col_files).set_alignment(CellAlignment::Right),
            Cell::new(l.col_reclaimable).set_alignment(CellAlignment::Right),
            Cell::new(l.col_original_path),
        ]);
        for group in &report.duplicates {
            let paths = group
                .entries
                .iter()
                .map(|e| sanitize_display_text(&e.path))
                .collect::<Vec<_>>()
                .join("\n");
            tbl.add_row(vec![
                Cell::new(duplicate_kind_label(group.kind, lang)),
                right_cell(group.entries.len().to_string()),
                right_cell(fmt_bytes(group.reclaimable_bytes, lang)),
                Cell::new(paths),
            ]);
        }
        let _ = writeln!(out, "{tbl}\n");
    }

    // Unused Media Table
    let _ = writeln!(out, "{}", section_rule(l.unused_heading));
    if report.unused_media.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_unused_media);
    } else {
        let mut tbl = styled_table();
        tbl.set_header(vec![
            Cell::new(l.col_media),
            Cell::new(l.col_bin),
            Cell::new(l.col_status),
            Cell::new(l.col_size).set_alignment(CellAlignment::Right),
            Cell::new(l.col_original_path),
        ]);
        for u in &report.unused_media {
            let bin = if u.bin_paths.is_empty() {
                "-".to_owned()
            } else {
                sanitize_display_text(&u.bin_paths.join(", "))
            };
            let status_cell = if u.is_online {
                colored_cell(l.status_online, Color::Green)
            } else {
                colored_cell(l.status_offline, Color::Red)
            };
            let size = u
                .size_bytes
                .map_or_else(|| "-".to_owned(), |b| fmt_bytes(b, lang));
            tbl.add_row(vec![
                safe_cell(&u.file_name),
                Cell::new(bin),
                status_cell,
                right_cell(size),
                safe_cell(&u.original_path),
            ]);
        }
        let _ = writeln!(out, "{tbl}\n");
    }

    if let Some(ref cache) = report.cache {
        let _ = write!(out, "{}", format_cache_terminal(cache, lang));
    }

    out
}

/// Renders a terminal-safe summary of a [`CacheReport`].
pub fn format_cache_terminal(cache: &CacheReport, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(1024);

    let _ = writeln!(out, "{}", section_rule(l.cache_heading));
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
    cat_tbl.set_header(vec![
        Cell::new(l.col_category),
        Cell::new(l.col_files).set_alignment(CellAlignment::Right),
        Cell::new(l.col_size).set_alignment(CellAlignment::Right),
    ]);
    for cat in &cache.categories {
        cat_tbl.add_row(vec![
            Cell::new(cache_category_label(cat.category, lang)),
            right_cell(cat.file_count.to_string()),
            right_cell(fmt_bytes(cat.total_bytes, lang)),
        ]);
    }
    let _ = writeln!(out, "{cat_tbl}\n");

    let mut loc_tbl = styled_table();
    loc_tbl.set_header(vec![
        Cell::new(l.col_location),
        Cell::new(l.col_files).set_alignment(CellAlignment::Right),
        Cell::new(l.col_size).set_alignment(CellAlignment::Right),
        Cell::new(l.col_original_path),
    ]);
    for loc in &cache.scanned_locations {
        if !loc.exists && loc.file_count == 0 {
            continue;
        }
        loc_tbl.add_row(vec![
            safe_cell(&loc.label),
            right_cell(loc.file_count.to_string()),
            right_cell(fmt_bytes(loc.total_bytes, lang)),
            Cell::new(sanitize_display_path(&loc.path)),
        ]);
    }
    let _ = writeln!(out, "{loc_tbl}\n");

    if !cache.largest_files.is_empty() {
        let mut large_tbl = styled_table();
        large_tbl.set_header(vec![
            Cell::new(l.col_category),
            Cell::new(l.col_size).set_alignment(CellAlignment::Right),
            Cell::new(l.col_file),
        ]);
        for entry in &cache.largest_files {
            large_tbl.add_row(vec![
                Cell::new(cache_category_label(entry.category, lang)),
                right_cell(fmt_bytes(entry.size_bytes, lang)),
                Cell::new(sanitize_display_path(&entry.path)),
            ]);
        }
        let _ = writeln!(out, "{}\n{large_tbl}\n", l.cache_largest_files);
    }

    out
}

/// Renders a terminal-safe summary of a [`RepairOutcome`].
pub fn format_repair_terminal(outcome: &RepairOutcome, lang: Language) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(1024);

    let _ = writeln!(out, "{}", section_rule(l.repair_heading));
    if outcome.dry_run {
        let _ = writeln!(out, "[{}]", l.repair_dry_run_badge);
    }
    if let Some(ref bpath) = outcome.backup_path {
        let _ = writeln!(
            out,
            "{}: {} (BLAKE3: {})",
            l.repair_backup_path,
            sanitize_display_path(bpath),
            outcome
                .backup_blake3
                .as_deref()
                .map_or_else(|| "-".to_owned(), sanitize_display_text)
        );
    }
    let _ = writeln!(
        out,
        "{}: {}",
        l.repair_output_path,
        sanitize_display_path(&outcome.output_path)
    );
    let _ = writeln!(
        out,
        "{}: {} ({}: {}, {}: {})\n",
        l.repair_verified,
        if outcome.verified_ok {
            l.status_yes
        } else {
            l.status_no
        },
        l.relinks_applied_label,
        outcome.applied_actions.len(),
        l.xml_tags_updated_label,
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
                safe_cell(&act.original_path),
                Cell::new(sanitize_display_path(&act.new_path)),
                Cell::new(confidence_label(act.confidence, lang)),
            ]);
        }
        let _ = writeln!(out, "{tbl}");
    }

    out
}
