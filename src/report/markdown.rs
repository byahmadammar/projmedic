use std::fmt::Write as _;

use crate::core::model::{AnalysisReport, Language, RepairOutcome};
use crate::core::sanitize::sanitize_display_text;
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};

/// Renders a structured, injection-hardened GitHub-Flavored Markdown diagnostics report
/// in English or Arabic.
pub fn render_markdown(
    report: &AnalysisReport,
    repair: Option<&RepairOutcome>,
    lang: Language,
) -> String {
    let l = Labels::for_lang(lang);
    let mut out = String::with_capacity(8192);

    let _ = writeln!(out, "# {}\n", l.report_title);
    let _ = writeln!(
        out,
        "- **{}**: {}",
        l.project_file,
        format_inline_code(&report.project_path.display().to_string())
    );
    let _ = writeln!(
        out,
        "- **{}**: {}",
        l.generated_at,
        report.generated_at.format("%Y-%m-%d %H:%M:%S UTC")
    );
    if let Some(ref ver) = report.premiere_version {
        let _ = writeln!(out, "- **{}**: {}", l.premiere_version, escape_cell(ver));
    }
    let storage_label = if report.was_gzipped {
        l.gzipped_xml
    } else {
        l.plain_xml
    };
    let _ = writeln!(
        out,
        "- **{}**: {} ({} / XML {})",
        l.project_format,
        storage_label,
        fmt_bytes(report.compressed_size_bytes, lang),
        fmt_bytes(report.xml_size_bytes, lang)
    );
    let _ = writeln!(
        out,
        "- **{}**: **{} / 100**\n",
        l.health_score, report.summary.health_score
    );

    // Executive Summary
    let _ = writeln!(out, "## {}\n", l.summary_heading);
    let _ = writeln!(out, "| {} | {} |", l.col_metric, l.col_value);
    let _ = writeln!(out, "| --- | ---: |");
    let _ = writeln!(
        out,
        "| {} | {} |",
        l.total_media, report.summary.total_media
    );
    let _ = writeln!(
        out,
        "| {} | {} ({}) |",
        l.online_media,
        report.summary.online_media,
        fmt_bytes(report.summary.total_online_bytes, lang)
    );
    let _ = writeln!(
        out,
        "| {} | {} |",
        l.offline_media, report.summary.offline_media
    );
    let _ = writeln!(
        out,
        "| {} | {} ({}: {}) |",
        l.relink_suggestions,
        report.summary.offline_with_suggestions,
        l.high_confidence,
        report.summary.offline_high_confidence
    );
    let _ = writeln!(
        out,
        "| {} | {} |",
        l.synthetic_media, report.summary.synthetic_media
    );
    let _ = writeln!(
        out,
        "| {} | {} ({}: {}) |",
        l.duplicate_groups,
        report.summary.duplicate_groups,
        l.duplicate_reclaimable,
        fmt_bytes(report.summary.duplicate_reclaimable_bytes, lang)
    );
    let _ = writeln!(
        out,
        "| {} | {} ({}) |",
        l.unused_media,
        report.summary.unused_media,
        fmt_bytes(report.summary.unused_online_bytes, lang)
    );
    let _ = writeln!(
        out,
        "| {} | {} |",
        l.sequences, report.summary.sequence_count
    );
    let _ = writeln!(out, "| {} | {} |", l.bins, report.summary.bin_count);
    if let Some(ref cache) = report.cache {
        let _ = writeln!(
            out,
            "| {} | {} ({} {}) |",
            l.cache_total_size,
            fmt_bytes(cache.total_bytes, lang),
            cache.total_files,
            l.col_files
        );
    }
    out.push('\n');

    // Missing / Offline Media
    let _ = writeln!(out, "## {}\n", l.missing_heading);
    if report.missing_media.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_missing_media);
    } else {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            l.col_media,
            l.col_original_path,
            l.col_sequences,
            l.col_suggested_path,
            l.col_confidence,
            l.col_reasons
        );
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
        for item in &report.missing_media {
            let seqs = if item.used_in_sequences.is_empty() {
                "-".to_owned()
            } else {
                escape_cell(&item.used_in_sequences.join(", "))
            };
            let (sugg_path, conf_str, reasons_str) = match item.best_suggestion() {
                Some(best) => (
                    format_table_code(&best.candidate_path.display().to_string()),
                    format!(
                        "{} ({}%)",
                        confidence_label(best.confidence, lang),
                        best.score
                    ),
                    escape_cell(&join_reasons(&best.reasons, lang)),
                ),
                None => (l.no_suggestion.to_owned(), "-".to_owned(), "-".to_owned()),
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} |",
                escape_cell(&item.file_name),
                format_table_code(&item.original_path),
                seqs,
                sugg_path,
                conf_str,
                reasons_str
            );
        }
        out.push('\n');
    }

    // Duplicate Media
    let _ = writeln!(out, "## {}\n", l.duplicates_heading);
    if report.duplicates.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_duplicates);
    } else {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            l.col_type, l.col_files, l.col_reclaimable, l.col_original_path
        );
        let _ = writeln!(out, "| --- | ---: | ---: | --- |");
        for group in &report.duplicates {
            let paths = group
                .entries
                .iter()
                .map(|e| format_table_code(&e.path))
                .collect::<Vec<_>>()
                .join("<br>");
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                duplicate_kind_label(group.kind, lang),
                group.entries.len(),
                fmt_bytes(group.reclaimable_bytes, lang),
                paths
            );
        }
        out.push('\n');
    }

    // Unused Media
    let _ = writeln!(out, "## {}\n", l.unused_heading);
    if report.unused_media.is_empty() {
        let _ = writeln!(out, "{}\n", l.no_unused_media);
    } else {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            l.col_media, l.col_bin, l.col_status, l.col_size, l.col_original_path
        );
        let _ = writeln!(out, "| --- | --- | --- | ---: | --- |");
        for u in &report.unused_media {
            let bin = if u.bin_paths.is_empty() {
                "-".to_owned()
            } else {
                escape_cell(&u.bin_paths.join(", "))
            };
            let status = if u.is_online {
                l.status_online
            } else {
                l.status_offline
            };
            let size = u
                .size_bytes
                .map_or_else(|| "-".to_owned(), |b| fmt_bytes(b, lang));
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                escape_cell(&u.file_name),
                bin,
                status,
                size,
                format_table_code(&u.original_path)
            );
        }
        out.push('\n');
    }

    // Media Cache Size Report
    if let Some(ref cache) = report.cache {
        let _ = writeln!(out, "## {}\n", l.cache_heading);
        if cache.total_files == 0 {
            let _ = writeln!(out, "{}\n", l.no_cache_found);
        } else {
            let _ = writeln!(
                out,
                "- **{}**: {} ({} {})",
                l.cache_total_size,
                fmt_bytes(cache.total_bytes, lang),
                cache.total_files,
                l.col_files
            );
            let _ = writeln!(
                out,
                "- **{}**: {} ({} {})\n",
                l.cache_project_matched,
                fmt_bytes(cache.project_matched_bytes, lang),
                cache.project_matched_files,
                l.col_files
            );

            let _ = writeln!(out, "### {}\n", l.cache_categories);
            let _ = writeln!(
                out,
                "| {} | {} | {} |",
                l.col_category, l.col_files, l.col_size
            );
            let _ = writeln!(out, "| --- | ---: | ---: |");
            for cat in &cache.categories {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} |",
                    cache_category_label(cat.category, lang),
                    cat.file_count,
                    fmt_bytes(cat.total_bytes, lang)
                );
            }
            out.push('\n');

            let _ = writeln!(out, "### {}\n", l.cache_locations);
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                l.col_location, l.col_files, l.col_size, l.col_original_path
            );
            let _ = writeln!(out, "| --- | ---: | ---: | --- |");
            for loc in &cache.scanned_locations {
                if !loc.exists && loc.file_count == 0 {
                    continue;
                }
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} |",
                    escape_cell(&loc.label),
                    loc.file_count,
                    fmt_bytes(loc.total_bytes, lang),
                    format_table_code(&loc.path.display().to_string())
                );
            }
            out.push('\n');

            if !cache.largest_files.is_empty() {
                let _ = writeln!(out, "### {}\n", l.cache_largest_files);
                let _ = writeln!(
                    out,
                    "| {} | {} | {} |",
                    l.col_category, l.col_size, l.col_file
                );
                let _ = writeln!(out, "| --- | ---: | --- |");
                for f in &cache.largest_files {
                    let _ = writeln!(
                        out,
                        "| {} | {} | {} |",
                        cache_category_label(f.category, lang),
                        fmt_bytes(f.size_bytes, lang),
                        format_table_code(&f.path.display().to_string())
                    );
                }
                out.push('\n');
            }
        }
    }

    // Repair Audit Trail
    if let Some(outcome) = repair {
        let _ = writeln!(out, "## {}\n", l.repair_heading);
        if outcome.dry_run {
            let _ = writeln!(out, "> **{}**\n", l.repair_dry_run_badge);
        }
        if let Some(ref bpath) = outcome.backup_path {
            let hash_display = outcome
                .backup_blake3
                .as_deref()
                .map_or_else(|| "-".to_owned(), format_inline_code);
            let _ = writeln!(
                out,
                "- **{}**: {} (BLAKE3: {})",
                l.repair_backup_path,
                format_inline_code(&bpath.display().to_string()),
                hash_display
            );
        }
        let _ = writeln!(
            out,
            "- **{}**: {}",
            l.repair_output_path,
            format_inline_code(&outcome.output_path.display().to_string())
        );
        let _ = writeln!(
            out,
            "- **{}**: {}\n",
            l.repair_verified,
            if outcome.verified_ok {
                l.status_yes
            } else {
                l.status_no
            }
        );

        if !outcome.applied_actions.is_empty() {
            let _ = writeln!(
                out,
                "| {} | {} | {} |",
                l.col_original_path, l.col_suggested_path, l.col_confidence
            );
            let _ = writeln!(out, "| --- | --- | --- |");
            for act in &outcome.applied_actions {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} |",
                    format_table_code(&act.original_path),
                    format_table_code(&act.new_path.display().to_string()),
                    confidence_label(act.confidence, lang)
                );
            }
            out.push('\n');
        }
    }

    out
}

/// Sanitizes and escapes untrusted text for safe placement in Markdown prose or GFM table cells,
/// neutralizing `BiDi` Trojan-Source overrides, ANSI escapes, control chars, raw HTML tags,
/// Markdown link/image syntax, backtick code spans, and table pipe breaks.
pub fn escape_cell(raw: &str) -> String {
    let sanitized = sanitize_display_text(raw);
    let mut out = String::with_capacity(sanitized.len() + 8);
    for ch in sanitized.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '|' => out.push_str(r"\|"),
            '[' => out.push_str(r"\["),
            ']' => out.push_str(r"\]"),
            '`' => out.push_str(r"\`"),
            _ => out.push(ch),
        }
    }
    if out.trim().is_empty() {
        "-".to_owned()
    } else {
        out
    }
}

/// Escapes untrusted text for a Markdown inline code span outside a GFM table.
fn format_inline_code(raw: &str) -> String {
    let sanitized = sanitize_display_text(raw).replace('`', "'");
    if sanitized.trim().is_empty() {
        "-".to_owned()
    } else {
        format!("`{sanitized}`")
    }
}

/// Escapes untrusted text for a Markdown inline code span inside a GFM table cell.
fn format_table_code(raw: &str) -> String {
    let sanitized = sanitize_display_text(raw)
        .replace('`', "'")
        .replace('|', r"\|");
    if sanitized.trim().is_empty() {
        "-".to_owned()
    } else {
        format!("`{sanitized}`")
    }
}
