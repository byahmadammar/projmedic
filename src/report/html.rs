use std::fmt::Write as _;

use crate::core::model::{AnalysisReport, Language, MatchConfidence, RepairOutcome};
use crate::core::sanitize::sanitize_display_text;
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};

/// Strict offline Content-Security-Policy embedded in every generated HTML report.
pub const REPORT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:;";

/// Renders a 100% self-contained, zero-JavaScript, CSP-hardened offline HTML5 diagnostics report
/// in the Aegis Native Light/Dark design system with full English (LTR) and Arabic (RTL) support.
pub fn render_html(
    report: &AnalysisReport,
    repair: Option<&RepairOutcome>,
    lang: Language,
) -> String {
    let l = Labels::for_lang(lang);
    let dir = lang.html_dir();
    let health = report.summary.health_score.min(100);
    let health_class = if health >= 85 {
        "tone-ok"
    } else if health >= 60 {
        "tone-warn"
    } else {
        "tone-err"
    };

    let mut html = String::with_capacity(28 * 1024);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="{lang_code}" dir="{dir}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<meta http-equiv="Content-Security-Policy" content="{csp}" />
<title>{title}</title>
<style>
:root {{
  color-scheme: light dark;
}}
.page {{
  --bg: #F6F8FB;
  --surface: #FFFFFF;
  --surface-subtle: #EEF2F6;
  --border: #DCE3EC;
  --border-strong: #C6D1DF;
  --ink: #0B1220;
  --muted: #4A5568;
  --accent: #0067C0;
  --accent-tint: rgba(0, 103, 192, 0.08);
  --accent-border: rgba(0, 103, 192, 0.24);
  --path: #0F4C81;
  --ok: #107C41;
  --ok-tint: rgba(16, 124, 65, 0.09);
  --ok-border: rgba(16, 124, 65, 0.28);
  --warn: #9A6700;
  --warn-tint: rgba(154, 103, 0, 0.09);
  --warn-border: rgba(154, 103, 0, 0.28);
  --err: #C42B1C;
  --err-tint: rgba(196, 43, 28, 0.09);
  --err-border: rgba(196, 43, 28, 0.28);
  --radius-card: 6px;
  --radius-sm: 4px;
  background: var(--bg);
  color: var(--ink);
  min-height: 100vh;
  padding: 1.75rem 1.25rem 3.5rem;
}}
.theme-checkbox {{
  position: absolute;
  opacity: 0;
  pointer-events: none;
}}
.theme-checkbox:checked ~ .page {{
  --bg: #111318;
  --surface: #181B22;
  --surface-subtle: #1F242E;
  --border: #2A303C;
  --border-strong: #394252;
  --ink: #F1F5F9;
  --muted: #94A3B8;
  --accent: #3B82F6;
  --accent-tint: rgba(59, 130, 246, 0.14);
  --accent-border: rgba(59, 130, 246, 0.34);
  --path: #93C5FD;
  --ok: #34D399;
  --ok-tint: rgba(52, 211, 153, 0.12);
  --ok-border: rgba(52, 211, 153, 0.32);
  --warn: #FBBF24;
  --warn-tint: rgba(251, 191, 36, 0.12);
  --warn-border: rgba(251, 191, 36, 0.32);
  --err: #F87171;
  --err-tint: rgba(248, 113, 113, 0.12);
  --err-border: rgba(248, 113, 113, 0.32);
}}
@media (prefers-color-scheme: dark) {{
  .page {{
    --bg: #111318;
    --surface: #181B22;
    --surface-subtle: #1F242E;
    --border: #2A303C;
    --border-strong: #394252;
    --ink: #F1F5F9;
    --muted: #94A3B8;
    --accent: #3B82F6;
    --accent-tint: rgba(59, 130, 246, 0.14);
    --accent-border: rgba(59, 130, 246, 0.34);
    --path: #93C5FD;
    --ok: #34D399;
    --ok-tint: rgba(52, 211, 153, 0.12);
    --ok-border: rgba(52, 211, 153, 0.32);
    --warn: #FBBF24;
    --warn-tint: rgba(251, 191, 36, 0.12);
    --warn-border: rgba(251, 191, 36, 0.32);
    --err: #F87171;
    --err-tint: rgba(248, 113, 113, 0.12);
    --err-border: rgba(248, 113, 113, 0.32);
  }}
  .theme-checkbox:checked ~ .page {{
    --bg: #F6F8FB;
    --surface: #FFFFFF;
    --surface-subtle: #EEF2F6;
    --border: #DCE3EC;
    --border-strong: #C6D1DF;
    --ink: #0B1220;
    --muted: #4A5568;
    --accent: #0067C0;
    --accent-tint: rgba(0, 103, 192, 0.08);
    --accent-border: rgba(0, 103, 192, 0.24);
    --path: #0F4C81;
    --ok: #107C41;
    --ok-tint: rgba(16, 124, 65, 0.09);
    --ok-border: rgba(16, 124, 65, 0.28);
    --warn: #9A6700;
    --warn-tint: rgba(154, 103, 0, 0.09);
    --warn-border: rgba(154, 103, 0, 0.28);
    --err: #C42B1C;
    --err-tint: rgba(196, 43, 28, 0.09);
    --err-border: rgba(196, 43, 28, 0.28);
  }}
}}
*, *::before, *::after {{ box-sizing: border-box; }}
html, body {{
  margin: 0;
  padding: 0;
  font-family: 'Segoe UI Variable Text', 'Segoe UI', 'Noto Sans Arabic', 'Tahoma', system-ui, -apple-system, sans-serif;
  font-size: 14px;
  line-height: 1.55;
  -webkit-font-smoothing: antialiased;
}}
.container {{ max-width: 1240px; margin: 0 auto; }}
.num {{ font-variant-numeric: tabular-nums; white-space: nowrap; }}
.ltr-inline {{ direction: ltr; unicode-bidi: isolate; display: inline-block; }}
header.report-header {{
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-card);
  padding: 1.35rem 1.5rem;
  margin-bottom: 1rem;
}}
.header-top {{
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: flex-start;
  gap: 1rem 1.5rem;
  padding-bottom: 1rem;
  border-bottom: 1px solid var(--border);
}}
.brand-kicker {{
  font-size: 0.72rem;
  font-weight: 600;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--accent);
  margin-bottom: 0.2rem;
}}
h1 {{
  margin: 0 0 0.35rem;
  font-size: 1.35rem;
  font-weight: 650;
  line-height: 1.3;
  color: var(--ink);
}}
.header-controls {{
  display: flex;
  align-items: center;
  gap: 0.75rem;
  flex-wrap: wrap;
}}
.health-card {{
  min-width: 210px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  padding: 0.6rem 0.85rem;
}}
.health-row {{
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 0.75rem;
  margin-bottom: 0.4rem;
}}
.health-label {{
  font-size: 0.78rem;
  color: var(--muted);
  font-weight: 500;
}}
.health-score {{
  font-size: 1rem;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}}
.health-track {{
  height: 6px;
  background: var(--border);
  border-radius: 3px;
  overflow: hidden;
}}
.health-fill {{
  height: 100%;
  border-radius: 3px;
}}
.tone-ok {{ color: var(--ok); }}
.tone-warn {{ color: var(--warn); }}
.tone-err {{ color: var(--err); }}
.tone-accent {{ color: var(--accent); }}
.health-fill.tone-ok {{ background: var(--ok); }}
.health-fill.tone-warn {{ background: var(--warn); }}
.health-fill.tone-err {{ background: var(--err); }}
.theme-switch {{
  display: inline-flex;
  align-items: center;
  padding: 0.42rem 0.75rem;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-sm);
  background: var(--surface);
  color: var(--ink);
  font-size: 0.8rem;
  font-weight: 500;
  cursor: pointer;
  user-select: none;
}}
.theme-switch:hover {{
  background: var(--surface-subtle);
}}
.theme-lbl-light {{ display: none; }}
.theme-lbl-dark {{ display: inline; }}
.theme-checkbox:checked ~ .page .theme-lbl-dark {{ display: none; }}
.theme-checkbox:checked ~ .page .theme-lbl-light {{ display: inline; }}
@media (prefers-color-scheme: dark) {{
  .theme-lbl-dark {{ display: none; }}
  .theme-lbl-light {{ display: inline; }}
  .theme-checkbox:checked ~ .page .theme-lbl-light {{ display: none; }}
  .theme-checkbox:checked ~ .page .theme-lbl-dark {{ display: inline; }}
}}
.meta-strip {{
  display: flex;
  flex-wrap: wrap;
  gap: 0.45rem 1.5rem;
  padding-top: 0.85rem;
  font-size: 0.84rem;
  color: var(--muted);
}}
.meta-item strong {{
  color: var(--ink);
  font-weight: 600;
}}
nav.section-nav {{
  display: flex;
  flex-wrap: wrap;
  gap: 0.45rem;
  margin-bottom: 1.15rem;
}}
nav.section-nav a {{
  display: inline-flex;
  align-items: center;
  gap: 0.4rem;
  padding: 0.35rem 0.7rem;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  color: var(--ink);
  text-decoration: none;
  font-size: 0.82rem;
  font-weight: 500;
}}
nav.section-nav a:hover {{
  border-color: var(--accent);
  color: var(--accent);
}}
.nav-count {{
  font-variant-numeric: tabular-nums;
  font-size: 0.75rem;
  color: var(--muted);
  background: var(--surface-subtle);
  padding: 0.05rem 0.38rem;
  border-radius: 3px;
}}
.grid {{
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 0.75rem;
  margin-bottom: 1.5rem;
}}
@media (max-width: 900px) {{
  .grid {{ grid-template-columns: repeat(2, minmax(0, 1fr)); }}
}}
@media (max-width: 560px) {{
  .grid {{ grid-template-columns: 1fr; }}
}}
.card {{
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-card);
  padding: 0.95rem 1.1rem;
}}
.card .label {{
  color: var(--muted);
  font-size: 0.78rem;
  font-weight: 500;
  margin-bottom: 0.3rem;
}}
.card .value {{
  font-size: 1.5rem;
  font-weight: 650;
  line-height: 1.25;
  font-variant-numeric: tabular-nums;
  color: var(--ink);
}}
.card .value.tone-ok {{ color: var(--ok); }}
.card .value.tone-warn {{ color: var(--warn); }}
.card .value.tone-err {{ color: var(--err); }}
.card .value.tone-accent {{ color: var(--accent); }}
.card .sub {{
  color: var(--muted);
  font-size: 0.78rem;
  margin-top: 0.25rem;
  font-variant-numeric: tabular-nums;
}}
.section-block {{ margin-top: 1.5rem; }}
h2 {{
  margin: 0 0 0.65rem;
  font-size: 1.05rem;
  font-weight: 650;
  color: var(--ink);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.5rem;
}}
h3 {{
  margin: 1.15rem 0 0.55rem;
  font-size: 0.85rem;
  font-weight: 600;
  color: var(--muted);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}}
.panel {{
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-card);
  padding: 0;
  overflow-x: auto;
}}
.panel-padded {{
  padding: 1rem 1.15rem;
}}
table {{
  width: 100%;
  border-collapse: collapse;
  font-size: 0.85rem;
}}
th, td {{
  padding: 0.62rem 0.85rem;
  border-bottom: 1px solid var(--border);
  text-align: start;
  vertical-align: top;
}}
thead th {{
  color: var(--muted);
  font-size: 0.76rem;
  font-weight: 600;
  background: var(--surface-subtle);
  white-space: nowrap;
  border-bottom: 1px solid var(--border-strong);
}}
tbody tr:last-child td {{ border-bottom: none; }}
tbody tr:hover {{ background: var(--surface-subtle); }}
.col-num {{
  text-align: end;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}}
.filename {{
  font-weight: 600;
  color: var(--ink);
  direction: ltr;
  unicode-bidi: isolate;
  display: inline-block;
  min-width: 170px;
  word-break: normal;
  overflow-wrap: anywhere;
}}
.path {{
  font-family: 'Cascadia Mono', 'DejaVu Sans Mono', ui-monospace, Consolas, monospace;
  font-size: 0.78rem;
  direction: ltr;
  unicode-bidi: isolate;
  display: inline-block;
  word-break: break-all;
  color: var(--path);
  line-height: 1.45;
}}
.path-list > div + div {{
  margin-top: 0.25rem;
  padding-top: 0.25rem;
  border-top: 1px dashed var(--border);
}}
.tag {{
  display: inline-block;
  padding: 0.14rem 0.48rem;
  border-radius: var(--radius-sm);
  border: 1px solid transparent;
  font-size: 0.75rem;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  line-height: 1.4;
}}
.t-ok {{ background: var(--ok-tint); color: var(--ok); border-color: var(--ok-border); }}
.t-accent {{ background: var(--accent-tint); color: var(--accent); border-color: var(--accent-border); }}
.t-warn {{ background: var(--warn-tint); color: var(--warn); border-color: var(--warn-border); }}
.t-err {{ background: var(--err-tint); color: var(--err); border-color: var(--err-border); }}
.t-neutral {{ background: var(--surface-subtle); color: var(--muted); border-color: var(--border); }}
.bar-row {{ margin: 0.6rem 0; }}
.bar-head {{
  display: flex;
  justify-content: space-between;
  gap: 0.75rem;
  font-size: 0.83rem;
  margin-bottom: 0.28rem;
}}
.bar-track {{
  height: 7px;
  border-radius: 3px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
  overflow: hidden;
}}
.bar-fill {{
  height: 100%;
  background: var(--accent);
}}
.empty {{
  color: var(--muted);
  padding: 0.95rem 1.15rem;
  font-size: 0.86rem;
}}
.empty-ok {{
  color: var(--ok);
  border-inline-start: 3px solid var(--ok);
}}
.summary-strip {{
  display: flex;
  flex-wrap: wrap;
  gap: 0.5rem 1.5rem;
  padding-bottom: 0.85rem;
  margin-bottom: 0.85rem;
  border-bottom: 1px solid var(--border);
  font-size: 0.86rem;
}}
@media print {{
  .page {{
    background: #FFFFFF !important;
    color: #0B1220 !important;
    padding: 0 !important;
  }}
  .theme-switch, nav.section-nav {{ display: none !important; }}
  .card, .panel, header.report-header {{
    border-color: #CBD5E1 !important;
    background: #FFFFFF !important;
    break-inside: avoid;
  }}
  tr {{ break-inside: avoid; }}
  tbody tr:hover {{ background: transparent !important; }}
}}
</style>
</head>
<body>
<input id="theme-toggle" class="theme-checkbox" type="checkbox" />
<div class="page">
<div class="container">
<header class="report-header">
  <div class="header-top">
    <div>
      <div class="brand-kicker">ProjMedic</div>
      <h1>{title}</h1>
      <div class="path">{proj_path}</div>
    </div>
    <div class="header-controls">
      <div class="health-card">
        <div class="health-row">
          <span class="health-label">{lbl_health}</span>
          <span class="health-score {health_class}"><span class="ltr-inline">{health} / 100</span></span>
        </div>
        <div class="health-track"><div class="health-fill {health_class}" style="width:{health}%"></div></div>
      </div>
      <label class="theme-switch" for="theme-toggle"><span class="theme-lbl-dark">{lbl_dark}</span><span class="theme-lbl-light">{lbl_light}</span></label>
    </div>
  </div>
  <div class="meta-strip">
    <span class="meta-item"><strong>{lbl_gen}:</strong> <span class="num ltr-inline">{gen_at}</span></span>
    <span class="meta-item"><strong>{lbl_fmt}:</strong> {storage_fmt} (<span class="num">{comp_sz}</span> / XML <span class="num">{xml_sz}</span>)</span>
    {ver_span}
  </div>
</header>
"#,
        lang_code = lang.code(),
        dir = dir,
        csp = REPORT_CSP,
        title = escape_html(l.report_title),
        proj_path = escape_html(&report.project_path.display().to_string()),
        lbl_health = escape_html(l.health_score),
        health_class = health_class,
        health = health,
        lbl_dark = escape_html(l.theme_switch_dark),
        lbl_light = escape_html(l.theme_switch_light),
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
                    r#"<span class="meta-item"><strong>{}:</strong> {}</span>"#,
                    escape_html(l.premiere_version),
                    escape_html(v)
                )
            }),
    );

    // Static section jump navigation (zero JS)
    let _ = writeln!(html, r#"<nav class="section-nav">"#);
    let _ = writeln!(
        html,
        r##"<a href="#missing">{} <span class="nav-count">{}</span></a>"##,
        escape_html(l.nav_missing),
        report.summary.offline_media
    );
    let _ = writeln!(
        html,
        r##"<a href="#duplicates">{} <span class="nav-count">{}</span></a>"##,
        escape_html(l.nav_duplicates),
        report.summary.duplicate_groups
    );
    let _ = writeln!(
        html,
        r##"<a href="#unused">{} <span class="nav-count">{}</span></a>"##,
        escape_html(l.nav_unused),
        report.summary.unused_media
    );
    if let Some(ref cache) = report.cache {
        let _ = writeln!(
            html,
            r##"<a href="#cache">{} <span class="nav-count">{}</span></a>"##,
            escape_html(l.nav_cache),
            escape_html(&fmt_bytes(cache.total_bytes, lang))
        );
    }
    if repair.is_some() {
        let _ = writeln!(
            html,
            r##"<a href="#repair">{}</a>"##,
            escape_html(l.nav_repair)
        );
    }
    let _ = writeln!(html, "</nav>");

    // KPI Grid (2 rows x 3 cards)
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
        "",
    );
    push_kpi(
        &mut html,
        l.online_media,
        &report.summary.online_media.to_string(),
        &fmt_bytes(report.summary.total_online_bytes, lang),
        "tone-ok",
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
        if report.summary.offline_media == 0 {
            "tone-ok"
        } else {
            "tone-err"
        },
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
        if report.summary.duplicate_groups == 0 {
            "tone-ok"
        } else {
            "tone-warn"
        },
    );
    push_kpi(
        &mut html,
        l.unused_media,
        &report.summary.unused_media.to_string(),
        &fmt_bytes(report.summary.unused_online_bytes, lang),
        if report.summary.unused_media == 0 {
            "tone-ok"
        } else {
            "tone-warn"
        },
    );
    push_kpi(
        &mut html,
        l.cache_total_size,
        &cache_size_display,
        &format!(
            "{}: {} · {}: {}",
            l.sequences, report.summary.sequence_count, l.bins, report.summary.bin_count
        ),
        "tone-accent",
    );
    let _ = writeln!(html, "</section>");

    // Missing Media Section
    let _ = writeln!(html, r#"<section id="missing" class="section-block">"#);
    let _ = writeln!(
        html,
        r#"<h2><span>{}</span><span class="tag {}">{}</span></h2>"#,
        escape_html(l.missing_heading),
        if report.missing_media.is_empty() {
            "t-ok"
        } else {
            "t-err"
        },
        report.missing_media.len()
    );
    let _ = writeln!(html, r#"<div class="panel">"#);
    if report.missing_media.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty empty-ok">{}</div>"#,
            escape_html(l.no_missing_media)
        );
    } else {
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
                        r#"<span class="tag {}">{} ({}%)</span>"#,
                        confidence_tag_class(best.confidence),
                        escape_html(confidence_label(best.confidence, lang)),
                        best.score
                    ),
                    escape_html(&join_reasons(&best.reasons, lang)),
                ),
                None => (
                    format!(
                        r#"<span class="tag t-neutral">{}</span>"#,
                        escape_html(l.no_suggestion)
                    ),
                    "-".to_owned(),
                    "-".to_owned(),
                ),
            };
            let _ = writeln!(
                html,
                r#"<tr><td><span class="filename">{}</span></td><td><span class="path">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>"#,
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
    let _ = writeln!(html, "</div></section>");

    // Duplicates Section
    let _ = writeln!(html, r#"<section id="duplicates" class="section-block">"#);
    let _ = writeln!(
        html,
        r#"<h2><span>{}</span><span class="tag {}">{}</span></h2>"#,
        escape_html(l.duplicates_heading),
        if report.duplicates.is_empty() {
            "t-ok"
        } else {
            "t-warn"
        },
        report.duplicates.len()
    );
    let _ = writeln!(html, r#"<div class="panel">"#);
    if report.duplicates.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty empty-ok">{}</div>"#,
            escape_html(l.no_duplicates)
        );
    } else {
        let _ = writeln!(
            html,
            r#"<table><thead><tr><th>{}</th><th class="col-num">{}</th><th class="col-num">{}</th><th>{}</th></tr></thead><tbody>"#,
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
                r#"<tr><td><span class="tag t-warn">{}</span></td><td class="col-num">{}</td><td class="col-num">{}</td><td class="path-list">{}</td></tr>"#,
                escape_html(duplicate_kind_label(group.kind, lang)),
                group.entries.len(),
                escape_html(&fmt_bytes(group.reclaimable_bytes, lang)),
                paths
            );
        }
        let _ = writeln!(html, "</tbody></table>");
    }
    let _ = writeln!(html, "</div></section>");

    // Unused Media Section
    let _ = writeln!(html, r#"<section id="unused" class="section-block">"#);
    let _ = writeln!(
        html,
        r#"<h2><span>{}</span><span class="tag {}">{}</span></h2>"#,
        escape_html(l.unused_heading),
        if report.unused_media.is_empty() {
            "t-ok"
        } else {
            "t-warn"
        },
        report.unused_media.len()
    );
    let _ = writeln!(html, r#"<div class="panel">"#);
    if report.unused_media.is_empty() {
        let _ = writeln!(
            html,
            r#"<div class="empty empty-ok">{}</div>"#,
            escape_html(l.no_unused_media)
        );
    } else {
        let _ = writeln!(
            html,
            r#"<table><thead><tr><th>{}</th><th>{}</th><th>{}</th><th class="col-num">{}</th><th>{}</th></tr></thead><tbody>"#,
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
                ("t-ok", l.status_online)
            } else {
                ("t-err", l.status_offline)
            };
            let size = u
                .size_bytes
                .map_or_else(|| "-".to_owned(), |b| fmt_bytes(b, lang));
            let _ = writeln!(
                html,
                r#"<tr><td><span class="filename">{}</span></td><td>{}</td><td><span class="tag {}">{}</span></td><td class="col-num">{}</td><td><span class="path">{}</span></td></tr>"#,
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
    let _ = writeln!(html, "</div></section>");

    // Media Cache Size Section
    if let Some(ref cache) = report.cache {
        let _ = writeln!(html, r#"<section id="cache" class="section-block">"#);
        let _ = writeln!(
            html,
            r#"<h2><span>{}</span><span class="tag t-accent">{}</span></h2>"#,
            escape_html(l.cache_heading),
            escape_html(&fmt_bytes(cache.total_bytes, lang))
        );
        let _ = writeln!(html, r#"<div class="panel panel-padded">"#);
        if cache.total_files == 0 {
            let _ = writeln!(
                html,
                r#"<div class="empty" style="padding:0">{}</div>"#,
                escape_html(l.no_cache_found)
            );
        } else {
            let _ = writeln!(
                html,
                r#"<div class="summary-strip"><span><strong>{}:</strong> <span class="num">{}</span> (<span class="num">{}</span> {})</span><span><strong>{}:</strong> <span class="num">{}</span> (<span class="num">{}</span> {})</span></div>"#,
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
                let raw_pct = (cat.total_bytes as f64) / denom * 100.0;
                let pct = if raw_pct.is_finite() {
                    raw_pct.clamp(0.5, 100.0)
                } else {
                    0.5
                };
                let _ = writeln!(
                    html,
                    r#"<div class="bar-row"><div class="bar-head"><span>{} (<span class="num">{}</span>)</span><span class="num">{}</span></div><div class="bar-track"><div class="bar-fill" style="width:{pct:.1}%"></div></div></div>"#,
                    escape_html(cache_category_label(cat.category, lang)),
                    cat.file_count,
                    escape_html(&fmt_bytes(cat.total_bytes, lang)),
                );
            }

            let _ = writeln!(html, "<h3>{}</h3>", escape_html(l.cache_locations));
            let _ = writeln!(
                html,
                r#"<table><thead><tr><th>{}</th><th class="col-num">{}</th><th class="col-num">{}</th><th>{}</th></tr></thead><tbody>"#,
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
                    r#"<tr><td>{}</td><td class="col-num">{}</td><td class="col-num">{}</td><td><span class="path">{}</span></td></tr>"#,
                    escape_html(&loc.label),
                    loc.file_count,
                    escape_html(&fmt_bytes(loc.total_bytes, lang)),
                    escape_html(&loc.path.display().to_string()),
                );
            }
            let _ = writeln!(html, "</tbody></table>");

            if !cache.largest_files.is_empty() {
                let _ = writeln!(html, "<h3>{}</h3>", escape_html(l.cache_largest_files));
                let _ = writeln!(
                    html,
                    r#"<table><thead><tr><th>{}</th><th class="col-num">{}</th><th>{}</th></tr></thead><tbody>"#,
                    escape_html(l.col_category),
                    escape_html(l.col_size),
                    escape_html(l.col_file),
                );
                for f in &cache.largest_files {
                    let _ = writeln!(
                        html,
                        r#"<tr><td><span class="tag t-neutral">{}</span></td><td class="col-num">{}</td><td><span class="path">{}</span></td></tr>"#,
                        escape_html(cache_category_label(f.category, lang)),
                        escape_html(&fmt_bytes(f.size_bytes, lang)),
                        escape_html(&f.path.display().to_string()),
                    );
                }
                let _ = writeln!(html, "</tbody></table>");
            }
        }
        let _ = writeln!(html, "</div></section>");
    }

    // Repair Audit Section
    if let Some(outcome) = repair {
        let _ = writeln!(html, r#"<section id="repair" class="section-block">"#);
        let _ = writeln!(
            html,
            r#"<h2><span>{}</span><span class="tag {}">{}</span></h2>"#,
            escape_html(l.repair_heading),
            if outcome.verified_ok { "t-ok" } else { "t-err" },
            escape_html(if outcome.verified_ok {
                l.status_yes
            } else {
                l.status_no
            })
        );
        let _ = writeln!(html, r#"<div class="panel panel-padded">"#);
        if outcome.dry_run {
            let _ = writeln!(
                html,
                r#"<div style="margin-bottom:0.75rem"><span class="tag t-warn">{}</span></div>"#,
                escape_html(l.repair_dry_run_badge)
            );
        }
        let _ = writeln!(html, r#"<div class="summary-strip">"#);
        if let Some(ref bpath) = outcome.backup_path {
            let _ = writeln!(
                html,
                r#"<span><strong>{}:</strong> <span class="path">{}</span></span>"#,
                escape_html(l.repair_backup_path),
                escape_html(&bpath.display().to_string())
            );
        }
        if let Some(ref bhash) = outcome.backup_blake3 {
            let _ = writeln!(
                html,
                r#"<span><strong>{}:</strong> <span class="path">{}</span></span>"#,
                escape_html(l.backup_hash_label),
                escape_html(bhash)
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
            r#"<span><strong>{}:</strong> <span class="tag {}">{}</span></span>"#,
            escape_html(l.repair_verified),
            if outcome.verified_ok { "t-ok" } else { "t-err" },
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
                    r#"<tr><td><span class="path">{}</span></td><td><span class="path">{}</span></td><td><span class="tag {}">{}</span></td></tr>"#,
                    escape_html(&act.original_path),
                    escape_html(&act.new_path.display().to_string()),
                    confidence_tag_class(act.confidence),
                    escape_html(confidence_label(act.confidence, lang))
                );
            }
            let _ = writeln!(html, "</tbody></table>");
        }
        let _ = writeln!(html, "</div></section>");
    }

    let _ = writeln!(html, "</div>\n</div>\n</body>\n</html>");

    html
}

fn push_kpi(html: &mut String, label: &str, value: &str, sub: &str, tone_class: &str) {
    let val_class = if tone_class.is_empty() {
        "value".to_owned()
    } else {
        format!("value {tone_class}")
    };
    let _ = writeln!(
        html,
        r#"<div class="card"><div class="label">{}</div><div class="{val_class}">{}</div><div class="sub">{}</div></div>"#,
        escape_html(label),
        escape_html(value),
        escape_html(sub),
    );
}

const fn confidence_tag_class(conf: MatchConfidence) -> &'static str {
    match conf {
        MatchConfidence::Exact => "t-ok",
        MatchConfidence::High => "t-accent",
        MatchConfidence::Medium => "t-warn",
        MatchConfidence::Low => "t-err",
    }
}

/// Sanitizes untrusted display text (stripping `BiDi` Trojan-Source controls, ANSI escapes,
/// and C0/C1 control characters) and escapes HTML special characters for safe offline rendering.
pub fn escape_html(raw: &str) -> String {
    let sanitized = sanitize_display_text(raw);
    let mut out = String::with_capacity(sanitized.len() + 8);
    for ch in sanitized.chars() {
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
