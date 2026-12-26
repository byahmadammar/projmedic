use std::fmt::Write as _;

use crate::core::model::{AnalysisReport, Language, MatchConfidence, RepairOutcome};
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};

/// Renders a 100% self-contained offline HTML5 diagnostics report with full
/// English (LTR) and Arabic (RTL) layout support.
pub fn render_html(
    report: &AnalysisReport,
    repair: Option<&RepairOutcome>,
    lang: Language,
) -> String {
    let l = Labels::for_lang(lang);
    let dir = lang.html_dir();
    let health = report.summary.health_score;
    let health_color = if health >= 85 {
        "#22c55e"
    } else if health >= 60 {
        "#f59e0b"
    } else {
        "#ef4444"
    };

    let mut html = String::with_capacity(24 * 1024);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="{lang_code}" dir="{dir}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title}</title>
<style>
:root {{
  --bg: #0f172a;
  --surface: #1e293b;
  --surface-2: #162033;
  --border: #334155;
  --text: #f1f5f9;
  --muted: #94a3b8;
  --accent: #38bdf8;
  --ok: #22c55e;
  --warn: #f59e0b;
  --err: #ef4444;
  --radius: 12px;
}}
@media (prefers-color-scheme: light) {{
  :root {{
    --bg: #f8fafc;
    --surface: #ffffff;
    --surface-2: #f1f5f9;
    --border: #e2e8f0;
    --text: #0f172a;
    --muted: #475569;
    --accent: #0284c7;
  }}
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0;
  padding: 2rem 1.25rem 4rem;
  background: var(--bg);
  color: var(--text);
  font-family: 'Segoe UI', 'Cairo', 'Noto Sans Arabic', 'Tahoma', system-ui, -apple-system, sans-serif;
  line-height: 1.55;
}}
.container {{ max-width: 1280px; margin: 0 auto; }}
header {{
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
  gap: 1.5rem;
  padding: 1.5rem 1.75rem;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  margin-bottom: 1.5rem;
}}
h1 {{ margin: 0 0 0.4rem; font-size: 1.55rem; }}
h2 {{ margin: 2rem 0 0.9rem; font-size: 1.2rem; display: flex; align-items: center; gap: 0.5rem; }}
h3 {{ margin: 1.25rem 0 0.6rem; font-size: 1rem; color: var(--muted); }}
.meta {{ color: var(--muted); font-size: 0.9rem; display: flex; flex-wrap: wrap; gap: 0.5rem 1.5rem; }}
.health-box {{
  display: flex;
  align-items: center;
  gap: 0.9rem;
  background: var(--surface-2);
  padding: 0.75rem 1.15rem;
  border-radius: var(--radius);
  border: 1px solid var(--border);
}}
.health-ring {{
  width: 64px;
  height: 64px;
  border-radius: 50%;
  background: conic-gradient({health_color} calc({health} * 1%), var(--border) 0);
  display: grid;
  place-items: center;
}}
.health-ring span {{
  width: 48px;
  height: 48px;
  border-radius: 50%;
  background: var(--surface);
  display: grid;
  place-items: center;
  font-weight: 700;
  font-size: 1rem;
}}
.grid {{
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
  gap: 0.9rem;
  margin-bottom: 1.5rem;
}}
.card {{
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 1rem 1.15rem;
}}
.card .label {{ color: var(--muted); font-size: 0.82rem; margin-bottom: 0.35rem; }}
.card .value {{ font-size: 1.45rem; font-weight: 700; }}
.card .sub {{ color: var(--muted); font-size: 0.8rem; margin-top: 0.25rem; }}
.panel {{
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 1.15rem 1.25rem;
  overflow-x: auto;
}}
.filter-bar {{
  margin-bottom: 0.85rem;
  display: flex;
  gap: 0.6rem;
}}
.filter-bar input {{
  width: 100%;
  max-width: 380px;
  padding: 0.5rem 0.75rem;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
}}
table {{ width: 100%; border-collapse: collapse; font-size: 0.88rem; }}
th, td {{
  padding: 0.65rem 0.7rem;
  border-bottom: 1px solid var(--border);
  text-align: start;
  vertical-align: top;
}}
th {{ color: var(--muted); font-weight: 600; background: var(--surface-2); }}
tr:last-child td {{ border-bottom: none; }}
.path {{
  font-family: ui-monospace, 'Cascadia Mono', 'DejaVu Sans Mono', Consolas, monospace;
  font-size: 0.8rem;
  direction: ltr;
  unicode-bidi: isolate;
  display: inline-block;
  word-break: break-all;
  color: var(--accent);
}}
.badge {{
  display: inline-block;
  padding: 0.18rem 0.55rem;
  border-radius: 999px;
  font-size: 0.76rem;
  font-weight: 600;
  white-space: nowrap;
}}
.b-exact {{ background: rgba(34, 197, 94, 0.16); color: #22c55e; }}
.b-high {{ background: rgba(56, 189, 248, 0.18); color: #38bdf8; }}
.b-med {{ background: rgba(245, 158, 11, 0.18); color: #f59e0b; }}
.b-low {{ background: rgba(239, 68, 68, 0.18); color: #ef4444; }}
.b-neutral {{ background: rgba(148, 163, 184, 0.18); color: var(--muted); }}
.bar-row {{ margin: 0.55rem 0; }}
.bar-head {{ display: flex; justify-content: space-between; font-size: 0.86rem; margin-bottom: 0.25rem; }}
.bar-track {{ height: 10px; border-radius: 999px; background: var(--surface-2); overflow: hidden; }}
.bar-fill {{ height: 100%; background: var(--accent); border-radius: 999px; }}
.empty {{ color: var(--muted); padding: 0.6rem 0; }}
</style>
</head>
<body>
<div class="container">
<header>
  <div>
    <h1>{title}</h1>
    <div class="meta">
      <span><strong>{lbl_proj}:</strong> <span class="path">{proj_path}</span></span>
      <span><strong>{lbl_gen}:</strong> {gen_at}</span>
      <span><strong>{lbl_fmt}:</strong> {storage_fmt} ({comp_sz} / XML {xml_sz})</span>
      {ver_span}
    </div>
  </div>
  <div class="health-box">
    <div class="health-ring"><span>{health}</span></div>
    <div>
      <div style="font-size:0.82rem;color:var(--muted)">{lbl_health}</div>
      <div style="font-weight:700;font-size:1.1rem">{health} / 100</div>
    </div>
  </div>
</header>
"#,
        lang_code = lang.code(),
        dir = dir,
        title = escape_html(l.report_title),
        health_color = health_color,
        health = health,
        lbl_proj = escape_html(l.project_file),
        proj_path = escape_html(&report.project_path.display().to_string()),
        lbl_gen = escape_html(l.generated_at),
        gen_at = report.generated_at.format("%Y-%m-%d %H:%M:%S UTC"),
        lbl_fmt = escape_html(l.project_format),
        storage_fmt = escape_html(if report.was_gzipped {
            l.gzipped_xml
        } else {
            l.plain_xml
        }),
        comp_sz = escape_html(&fmt_bytes(report.compressed_size_bytes, lang)),
        xml_sz = escape_html(&fmt_bytes(report.xml_size_bytes, lang)),
        ver_span = report
            .premiere_version
            .as_ref()
            .map_or_else(String::new, |v| {
                format!(
                    "<span><strong>{}:</strong> {}</span>",
                    escape_html(l.premiere_version),
                    escape_html(v)
                )
            }),
        lbl_health = escape_html(l.health_score),
    );

    // KPI Grid
    let cache_size_display = report
        .cache
        .as_ref()
        .map_or_else(|| "-".to_owned(), |c| fmt_bytes(c.total_bytes, lang));
    let _ = writeln!(html, r#"<section class="grid">"#);
    push_kpi(
        &mut html,
        l.total_media,
        &report.summary.total_media.to_string(),
        &format!("{}: {}", l.synthetic_media, report.summary.synthetic_media),
    );
    push_kpi(
        &mut html,
        l.online_media,
        &report.summary.online_media.to_string(),
        &fmt_bytes(report.summary.total_online_bytes, lang),
    );
    push_kpi(
        &mut html,
        l.offline_media,
        &report.summary.offline_media.to_string(),
        &format!(
            "{}: {} ({}: {})",
            l.relink_suggestions,
            report.summary.offline_with_suggestions,
            l.high_confidence,
            report.summary.offline_high_confidence
        ),
    );
    push_kpi(
        &mut html,
        l.duplicate_groups,
        &report.summary.duplicate_groups.to_string(),
        &format!(
            "{}: {}",
            l.duplicate_reclaimable,
            fmt_bytes(report.summary.duplicate_reclaimable_bytes, lang)
        ),
    );
    push_kpi(
        &mut html,
        l.unused_media,
        &report.summary.unused_media.to_string(),
        &fmt_bytes(report.summary.unused_online_bytes, lang),
    );
    push_kpi(
        &mut html,
        l.cache_total_size,
        &cache_size_display,
        &format!(
            "{}: {} · {}: {}",
            l.sequences, report.summary.sequence_count, l.bins, report.summary.bin_count
        ),
    );
    let _ = writeln!(html, "</section>");

    // Missing Media Section
    let _ = writeln!(html, "<h2>{}</h2>", escape_html(l.missing_heading));
    let _ = writeln!(html, r#"<section class="panel">"#);
    if report.missing_media.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty">{}</div>"#,
            escape_html(l.no_missing_media)
        );
    } else {
        let _ = writeln!(
            html,
            r#"<div class="filter-bar"><input type="search" placeholder="{}" oninput="filterTable('missing-tbl', this.value)" /></div>"#,
            escape_html(l.filter_placeholder)
        );
        let _ = writeln!(
            html,
            r#"<table id="missing-tbl"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>"#,
            escape_html(l.col_media),
            escape_html(l.col_original_path),
            escape_html(l.col_sequences),
            escape_html(l.col_suggested_path),
            escape_html(l.col_confidence),
            escape_html(l.col_reasons),
        );
        for item in &report.missing_media {
            let seqs = if item.used_in_sequences.is_empty() {
                "-".to_owned()
            } else {
                escape_html(&item.used_in_sequences.join(", "))
            };
            let (sugg_cell, conf_cell, reason_cell) = match item.best_suggestion() {
                Some(best) => (
                    format!(
                        r#"<span class="path">{}</span>"#,
                        escape_html(&best.candidate_path.display().to_string())
                    ),
                    format!(
                        r#"<span class="badge {}">{} ({}%)</span>"#,
                        confidence_badge_class(best.confidence),
                        escape_html(confidence_label(best.confidence, lang)),
                        best.score
                    ),
                    escape_html(&join_reasons(&best.reasons, lang)),
                ),
                None => (
                    format!(
                        r#"<span class="badge b-neutral">{}</span>"#,
                        escape_html(l.no_suggestion)
                    ),
                    "-".to_owned(),
                    "-".to_owned(),
                ),
            };
            let _ = writeln!(
                html,
                r#"<tr><td>{}</td><td><span class="path">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>"#,
                escape_html(&item.file_name),
                escape_html(&item.original_path),
                seqs,
                sugg_cell,
                conf_cell,
                reason_cell,
            );
        }
        let _ = writeln!(html, "</tbody></table>");
    }
    let _ = writeln!(html, "</section>");

    // Duplicates Section
    let _ = writeln!(html, "<h2>{}</h2>", escape_html(l.duplicates_heading));
    let _ = writeln!(html, r#"<section class="panel">"#);
    if report.duplicates.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty">{}</div>"#,
            escape_html(l.no_duplicates)
        );
    } else {
        let _ = writeln!(
            html,
            "<table><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
            escape_html(l.col_type),
            escape_html(l.col_files),
            escape_html(l.col_reclaimable),
            escape_html(l.col_original_path),
        );
        for group in &report.duplicates {
            let paths = group.entries.iter().fold(String::new(), |mut acc, e| {
                let _ = write!(
                    acc,
                    r#"<div><span class="path">{}</span></div>"#,
                    escape_html(&e.path)
                );
                acc
            });
            let _ = writeln!(
                html,
                r#"<tr><td><span class="badge b-med">{}</span></td><td>{}</td><td>{}</td><td>{}</td></tr>"#,
                escape_html(duplicate_kind_label(group.kind, lang)),
                group.entries.len(),
                escape_html(&fmt_bytes(group.reclaimable_bytes, lang)),
                paths
            );
        }
        let _ = writeln!(html, "</tbody></table>");
    }
    let _ = writeln!(html, "</section>");

    // Unused Media Section
    let _ = writeln!(html, "<h2>{}</h2>", escape_html(l.unused_heading));
    let _ = writeln!(html, r#"<section class="panel">"#);
    if report.unused_media.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty">{}</div>"#,
            escape_html(l.no_unused_media)
        );
    } else {
        let _ = writeln!(
            html,
            "<table><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
            escape_html(l.col_media),
            escape_html(l.col_bin),
            escape_html(l.col_status),
            escape_html(l.col_size),
            escape_html(l.col_original_path),
        );
        for u in &report.unused_media {
            let bin = if u.bin_paths.is_empty() {
                "-".to_owned()
            } else {
                escape_html(&u.bin_paths.join(", "))
            };
            let (st_cls, st_lbl) = if u.is_online {
                ("b-exact", l.status_online)
            } else {
                ("b-low", l.status_offline)
            };
            let size = u
                .size_bytes
                .map_or_else(|| "-".to_owned(), |b| fmt_bytes(b, lang));
            let _ = writeln!(
                html,
                r#"<tr><td>{}</td><td>{}</td><td><span class="badge {}">{}</span></td><td>{}</td><td><span class="path">{}</span></td></tr>"#,
                escape_html(&u.file_name),
                bin,
                st_cls,
                escape_html(st_lbl),
                escape_html(&size),
                escape_html(&u.original_path)
            );
        }
        let _ = writeln!(html, "</tbody></table>");
    }
    let _ = writeln!(html, "</section>");

    // Media Cache Size Section
    if let Some(ref cache) = report.cache {
        let _ = writeln!(html, "<h2>{}</h2>", escape_html(l.cache_heading));
        let _ = writeln!(html, r#"<section class="panel">"#);
        if cache.total_files == 0 {
            let _ = writeln!(
                html,
                r#"<div class="empty">{}</div>"#,
                escape_html(l.no_cache_found)
            );
        } else {
            let _ = writeln!(
                html,
                r#"<div class="meta" style="margin-bottom:1rem"><span><strong>{}:</strong> {} ({} {})</span><span><strong>{}:</strong> {} ({} {})</span></div>"#,
                escape_html(l.cache_total_size),
                escape_html(&fmt_bytes(cache.total_bytes, lang)),
                cache.total_files,
                escape_html(l.col_files),
                escape_html(l.cache_project_matched),
                escape_html(&fmt_bytes(cache.project_matched_bytes, lang)),
                cache.project_matched_files,
                escape_html(l.col_files),
            );

            let _ = writeln!(html, "<h3>{}</h3>", escape_html(l.cache_categories));
            let denom = cache.total_bytes.max(1) as f64;
            for cat in &cache.categories {
                let pct = ((cat.total_bytes as f64) / denom * 100.0).clamp(0.5, 100.0);
                let _ = writeln!(
                    html,
                    r#"<div class="bar-row"><div class="bar-head"><span>{} ({})</span><span>{}</span></div><div class="bar-track"><div class="bar-fill" style="width:{pct:.1}%"></div></div></div>"#,
                    escape_html(cache_category_label(cat.category, lang)),
                    cat.file_count,
                    escape_html(&fmt_bytes(cat.total_bytes, lang)),
                );
            }

            let _ = writeln!(html, "<h3>{}</h3>", escape_html(l.cache_locations));
            let _ = writeln!(
                html,
                "<table><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
                escape_html(l.col_location),
                escape_html(l.col_files),
                escape_html(l.col_size),
                escape_html(l.col_original_path),
            );
            for loc in &cache.scanned_locations {
                if !loc.exists && loc.file_count == 0 {
                    continue;
                }
                let _ = writeln!(
                    html,
                    r#"<tr><td>{}</td><td>{}</td><td>{}</td><td><span class="path">{}</span></td></tr>"#,
                    escape_html(&loc.label),
                    loc.file_count,
                    escape_html(&fmt_bytes(loc.total_bytes, lang)),
                    escape_html(&loc.path.display().to_string()),
                );
            }
            let _ = writeln!(html, "</tbody></table>");
        }
        let _ = writeln!(html, "</section>");
    }

    // Repair Audit Section
    if let Some(outcome) = repair {
        let _ = writeln!(html, "<h2>{}</h2>", escape_html(l.repair_heading));
        let _ = writeln!(html, r#"<section class="panel">"#);
        if outcome.dry_run {
            let _ = writeln!(
                html,
                r#"<div style="margin-bottom:0.75rem"><span class="badge b-med">{}</span></div>"#,
                escape_html(l.repair_dry_run_badge)
            );
        }
        let _ = writeln!(html, r#"<div class="meta" style="margin-bottom:1rem">"#);
        if let Some(ref bpath) = outcome.backup_path {
            let _ = writeln!(
                html,
                r#"<span><strong>{}:</strong> <span class="path">{}</span></span>"#,
                escape_html(l.repair_backup_path),
                escape_html(&bpath.display().to_string())
            );
        }
        let _ = writeln!(
            html,
            r#"<span><strong>{}:</strong> <span class="path">{}</span></span>"#,
            escape_html(l.repair_output_path),
            escape_html(&outcome.output_path.display().to_string())
        );
        let _ = writeln!(
            html,
            r#"<span><strong>{}:</strong> <span class="badge {}">{}</span></span>"#,
            escape_html(l.repair_verified),
            if outcome.verified_ok {
                "b-exact"
            } else {
                "b-low"
            },
            escape_html(if outcome.verified_ok {
                l.status_yes
            } else {
                l.status_no
            })
        );
        let _ = writeln!(html, "</div>");

        if !outcome.applied_actions.is_empty() {
            let _ = writeln!(
                html,
                "<table><thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
                escape_html(l.col_original_path),
                escape_html(l.col_suggested_path),
                escape_html(l.col_confidence),
            );
            for act in &outcome.applied_actions {
                let _ = writeln!(
                    html,
                    r#"<tr><td><span class="path">{}</span></td><td><span class="path">{}</span></td><td><span class="badge {}">{}</span></td></tr>"#,
                    escape_html(&act.original_path),
                    escape_html(&act.new_path.display().to_string()),
                    confidence_badge_class(act.confidence),
                    escape_html(confidence_label(act.confidence, lang))
                );
            }
            let _ = writeln!(html, "</tbody></table>");
        }
        let _ = writeln!(html, "</section>");
    }

    let _ = writeln!(
        html,
        "</div>
<script>
function filterTable(id, query) {{
  const q = (query || '').toLowerCase().trim();
  const rows = document.querySelectorAll('#' + id + ' tbody tr');
  for (const row of rows) {{
    row.style.display = !q || row.textContent.toLowerCase().includes(q) ? '' : 'none';
  }}
}}
</script>
</body>
</html>"
    );

    html
}

fn push_kpi(html: &mut String, label: &str, value: &str, sub: &str) {
    let _ = writeln!(
        html,
        r#"<div class="card"><div class="label">{}</div><div class="value">{}</div><div class="sub">{}</div></div>"#,
        escape_html(label),
        escape_html(value),
        escape_html(sub),
    );
}

const fn confidence_badge_class(conf: MatchConfidence) -> &'static str {
    match conf {
        MatchConfidence::Exact => "b-exact",
        MatchConfidence::High => "b-high",
        MatchConfidence::Medium => "b-med",
        MatchConfidence::Low => "b-low",
    }
}

/// Escapes HTML special characters to guarantee safe offline report rendering.
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}
