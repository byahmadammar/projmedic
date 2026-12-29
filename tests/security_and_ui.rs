use std::path::PathBuf;

use chrono::Utc;
use projmedic::cli::display::{
    format_analysis_terminal, format_cache_terminal, format_repair_terminal,
};
use projmedic::core::analyzer::{AnalyzeOptions, analyze_project};
use projmedic::core::error::ProjMedicError;
use projmedic::core::model::{
    AnalysisReport, AnalyzedMediaItem, CacheCategory, CacheCategorySummary, CacheFileEntry,
    CacheLocationSummary, CacheReport, DuplicateEntry, DuplicateGroup, DuplicateKind, Language,
    MatchConfidence, MatchReason, MediaStatus, ProjectSummary, RelinkAction, RelinkSuggestion,
    RepairOutcome, UnusedMediaItem,
};
use projmedic::core::path_utils::{redact_analysis_report, redact_path_str};
use projmedic::core::prproj::parse_project_xml;
use projmedic::core::sanitize::{
    sanitize_display_text, sanitize_multiline_text, truncate_display_middle,
};
use projmedic::report::html::{REPORT_CSP, escape_html, render_html};
use projmedic::report::markdown::{escape_cell, render_markdown};

fn build_adversarial_report() -> (AnalysisReport, RepairOutcome) {
    let bidi_spoof = "invoice\u{202E}4pm.exe";
    let ansi_payload =
        "\x1b[31mRED\x1b[0m\x1b]52;c;ZGF0YQ==\x07\x1b]8;;https://evil.example\x07LINK\x1b]8;;\x07";
    let xss_payload =
        r#"</style><script>alert(1)</script><img src=x onerror="alert(2)">" onmouseover="alert(3)"#;
    let md_inject = "clip\r\n## Injected\n[click](javascript:alert(1))![t](https://evil.example/p.png)|col|`break`";

    let missing_item = AnalyzedMediaItem {
        object_id: "1".to_owned(),
        title: Some(format!("{xss_payload} {bidi_spoof}")),
        original_path: format!(
            r"\\?\D:\المونتاج\{bidi_spoof}\{ansi_payload}\javascript:alert(1).mp4"
        ),
        file_name: format!("{bidi_spoof}_{xss_payload}_{md_inject}.mp4"),
        is_proxy: false,
        used_in_sequences: vec![
            format!("Seq_{xss_payload}"),
            format!("Seq_{md_inject}"),
            format!("Seq_{ansi_payload}"),
        ],
        bin_paths: vec![format!("Bin/{md_inject}")],
        expected_size: Some(123_456),
        expected_partial_hash: None,
        status: MediaStatus::Offline,
        suggestions: vec![RelinkSuggestion {
            candidate_path: PathBuf::from(format!(
                "/pool/{bidi_spoof}/{xss_payload}/{ansi_payload}.mp4"
            )),
            score: 95,
            confidence: MatchConfidence::Exact,
            size_bytes: 123_456,
            partial_hash: None,
            reasons: vec![MatchReason::ExactFilename, MatchReason::ExactSizeMatch],
        }],
    };

    let cache = CacheReport {
        scanned_locations: vec![CacheLocationSummary {
            label: format!("Cache {xss_payload} {md_inject} {ansi_payload}"),
            path: PathBuf::from(format!("/tmp/cache/{bidi_spoof}/{ansi_payload}")),
            exists: true,
            file_count: 2,
            total_bytes: 4096,
            is_project_local: true,
        }],
        categories: vec![CacheCategorySummary {
            category: CacheCategory::ConformedAudio,
            file_count: 2,
            total_bytes: 4096,
        }],
        largest_files: vec![CacheFileEntry {
            path: PathBuf::from(format!(
                "/tmp/cache/{xss_payload}_{bidi_spoof}_{ansi_payload}.cfa"
            )),
            size_bytes: 2048,
            category: CacheCategory::ConformedAudio,
            matches_project_media: true,
        }],
        total_files: 2,
        total_bytes: 4096,
        project_matched_files: 1,
        project_matched_bytes: 2048,
    };

    let report = AnalysisReport {
        generated_at: Utc::now(),
        project_path: PathBuf::from(format!(
            "/projects/{bidi_spoof}_{xss_payload}_{ansi_payload}.prproj"
        )),
        premiere_version: Some(format!(
            "v41 {xss_payload} {md_inject} {ansi_payload} \u{2066}iso\u{2069}"
        )),
        was_gzipped: true,
        compressed_size_bytes: 2048,
        xml_size_bytes: 16_384,
        search_dirs: vec![PathBuf::from("/pool")],
        indexed_candidate_count: 1,
        summary: ProjectSummary {
            total_media: 2,
            online_media: 1,
            offline_media: 1,
            offline_with_suggestions: 1,
            offline_high_confidence: 1,
            synthetic_media: 0,
            duplicate_groups: 1,
            duplicate_entries: 2,
            duplicate_reclaimable_bytes: 1024,
            unused_media: 1,
            unused_online_bytes: 1024,
            sequence_count: 1,
            bin_count: 1,
            total_online_bytes: 1024,
            health_score: 55,
        },
        sequences: Vec::new(),
        media: vec![missing_item.clone()],
        missing_media: vec![missing_item],
        duplicates: vec![DuplicateGroup {
            kind: DuplicateKind::ExactPath,
            key: format!("dup_{md_inject}"),
            file_size_bytes: Some(1024),
            reclaimable_bytes: 1024,
            entries: vec![DuplicateEntry {
                object_id: "2".to_owned(),
                title: None,
                path: format!("/media/{xss_payload}/{bidi_spoof}/{ansi_payload}.wav"),
                is_online: true,
                used_in_sequences: Vec::new(),
            }],
        }],
        unused_media: vec![UnusedMediaItem {
            object_id: "3".to_owned(),
            title: None,
            original_path: format!("/unused/{xss_payload}/{md_inject}/{bidi_spoof}.mov"),
            file_name: format!("unused_{xss_payload}_{md_inject}_{bidi_spoof}.mov"),
            is_online: true,
            size_bytes: Some(1024),
            bin_paths: vec![format!("Bin/{xss_payload}/{md_inject}")],
        }],
        cache: Some(cache),
    };

    let outcome = RepairOutcome {
        source_path: report.project_path.clone(),
        output_path: PathBuf::from(format!(
            "/out/{bidi_spoof}_{xss_payload}_{ansi_payload}_repaired.prproj"
        )),
        backup_path: Some(PathBuf::from(format!(
            "/bak/{bidi_spoof}_{xss_payload}.backup.prproj"
        ))),
        backup_blake3: Some(format!("deadbeef{ansi_payload}{xss_payload}")),
        output_blake3: Some("cafebabe".to_owned()),
        applied_actions: vec![RelinkAction {
            object_id: "1".to_owned(),
            original_path: format!("/orig/{bidi_spoof}/{xss_payload}/{ansi_payload}.mp4"),
            new_path: PathBuf::from(format!(
                "/new/{bidi_spoof}/{xss_payload}/{ansi_payload}.mp4"
            )),
            confidence: MatchConfidence::Exact,
            reasons: vec![MatchReason::ExactFilename],
        }],
        xml_tags_updated: 2,
        verified_ok: true,
        dry_run: false,
    };

    (report, outcome)
}

#[test]
fn html_report_enforces_strict_csp_zero_js_and_neutralizes_xss_bidi_and_ansi() {
    let (report, outcome) = build_adversarial_report();
    let expected_csp_tag =
        format!(r#"<meta http-equiv="Content-Security-Policy" content="{REPORT_CSP}" />"#);

    for lang in [Language::En, Language::Ar] {
        let html = render_html(&report, Some(&outcome), lang);

        // 1. Exact strict CSP meta tag present
        assert!(
            html.contains(&expected_csp_tag),
            "missing strict CSP meta tag in {lang} HTML report"
        );

        // 2. Zero JavaScript & zero unescaped event attributes & zero external CDN URLs
        let lower = html.to_ascii_lowercase();
        assert!(
            !lower.contains("<script"),
            "HTML report must not contain any <script> tags"
        );
        assert!(
            !lower.contains("<img "),
            "HTML report must not contain unescaped <img> tags"
        );
        assert!(
            !lower.contains("oninput="),
            "HTML report must not contain inline JS handlers"
        );
        assert!(
            !lower.contains("onerror=\""),
            "HTML report must not contain unescaped onerror attribute"
        );
        assert!(
            !lower.contains("onmouseover=\""),
            "HTML report must not contain unescaped onmouseover attribute"
        );
        assert!(
            !lower.contains("href=\"javascript:"),
            "HTML report must not contain javascript: hrefs"
        );
        assert!(
            !lower.contains("src=\"http"),
            "HTML report must not reference external CDNs"
        );
        assert!(
            !lower.contains("href=\"http"),
            "HTML report must not link external CDNs"
        );

        // 3. `</style>` breakout neutralized cleanly
        assert_eq!(
            lower.matches("</style>").count(),
            1,
            "only the report's own single closing </style> tag may exist"
        );

        // 4. Zero BiDi Trojan-Source overrides/isolates/marks or raw ESC/C0/C1 controls
        for bad in [
            '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
            '\u{2068}', '\u{2069}', '\u{200E}', '\u{200F}', '\u{061C}', '\x1b', '\x07', '\0',
        ] {
            assert!(
                !html.contains(bad),
                "HTML report ({lang}) leaked control/BiDi char U+{:04X}",
                bad as u32
            );
        }

        // 5. ANSI parameters stripped cleanly (not left as `[31m` or `]52;c;`)
        assert!(!html.contains("[31m"));
        assert!(!html.contains("52;c;"));
        assert!(html.contains("REDLINK"));

        // 6. RTL direction attribute & Arabic content intact
        assert!(html.contains(&format!(r#"dir="{}""#, lang.html_dir())));
        assert!(html.contains("المونتاج"));
    }

    // Direct escape_html unit assertions
    let escaped = escape_html("<script>\"'&</style>\u{202E}\x1b[31mhi\x1b[0m");
    assert_eq!(escaped, "&lt;script&gt;&quot;&#39;&amp;&lt;/style&gt;hi");
}

/// Strips properly balanced inline code spans (`` `...` ``) from a Markdown line,
/// asserting that no untrusted backtick broke out of a code span.
fn strip_inline_code_spans(line: &str) -> String {
    let mut outside = String::with_capacity(line.len());
    let mut in_code = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && !in_code {
            outside.push(ch);
            if let Some(next) = chars.next() {
                outside.push(next);
            }
            continue;
        }
        if ch == '`' {
            in_code = !in_code;
            continue;
        }
        if !in_code {
            outside.push(ch);
        }
    }
    assert!(
        !in_code,
        "unbalanced inline code span detected (possible backtick breakout) on line: {line}"
    );
    outside
}

#[test]
fn markdown_report_blocks_link_image_html_table_bidi_and_ansi_injection() {
    let (report, outcome) = build_adversarial_report();

    for lang in [Language::En, Language::Ar] {
        let md = render_markdown(&report, Some(&outcome), lang);

        // 1. Outside properly balanced inline code spans, zero raw HTML tags or
        //    Markdown link/image payloads may appear.
        for line in md.lines() {
            let prose = strip_inline_code_spans(line);
            assert!(
                !prose.contains("<script"),
                "unescaped <script> outside code span: {prose}"
            );
            assert!(
                !prose.contains("<img "),
                "unescaped <img> outside code span: {prose}"
            );
            assert!(
                !prose.contains("[click](javascript:"),
                "unescaped markdown javascript: link leaked: {prose}"
            );
            assert!(
                !prose.contains("![t](https://evil.example"),
                "unescaped markdown tracking image leaked: {prose}"
            );
        }

        // 2. Newline heading injection neutralized
        assert!(
            !md.contains("\n## Injected"),
            "newline heading injection broke out of field"
        );

        // 3. Zero BiDi / ANSI / C0 controls anywhere (including inside code spans)
        for bad in [
            '\u{202E}', '\u{2066}', '\u{2069}', '\u{200F}', '\x1b', '\x07', '\0',
        ] {
            assert!(
                !md.contains(bad),
                "Markdown report ({lang}) leaked control/BiDi char U+{:04X}",
                bad as u32
            );
        }
        assert!(!md.contains("[31m"));
        assert!(!md.contains("52;c;"));

        // 5. Table rows remain structurally intact (no unescaped pipe splitting into extra columns)
        let mut in_table = false;
        let mut expected_cols = 0usize;
        for line in md.lines() {
            if line.starts_with("| ") && line.ends_with(" |") {
                let cols = count_unescaped_pipes(line);
                if in_table {
                    assert_eq!(
                        cols, expected_cols,
                        "GFM table column count broke on line: {line}"
                    );
                } else {
                    in_table = true;
                    expected_cols = cols;
                }
            } else {
                in_table = false;
            }
        }
    }

    assert_eq!(
        escape_cell("[x](javascript:alert(1))|<b>\u{202E}\n"),
        r"\[x\](javascript:alert(1))\|&lt;b&gt; "
    );
}

fn count_unescaped_pipes(line: &str) -> usize {
    let mut count = 0usize;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            count += 1;
        }
    }
    count
}

#[test]
fn cli_display_strips_all_ansi_osc_bidi_and_control_characters() {
    let (report, outcome) = build_adversarial_report();

    // Verify with NO_COLOR logic bypassed by checking that NO attacker escape payloads survive.
    // Even if comfy-table adds SGR color codes when NO_COLOR is unset, attacker payloads like
    // OSC 52, OSC 8, BiDi RLO, BEL, NUL, and `[31m` from untrusted filenames must never appear.
    for lang in [Language::En, Language::Ar] {
        let term = format_analysis_terminal(&report, lang);
        let cache_term = format_cache_terminal(report.cache.as_ref().expect("cache"), lang);
        let repair_term = format_repair_terminal(&outcome, lang);

        for output in [&term, &cache_term, &repair_term] {
            for bad in [
                '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
                '\u{2068}', '\u{2069}', '\u{200E}', '\u{200F}', '\u{061C}', '\x07', '\0',
            ] {
                assert!(
                    !output.contains(bad),
                    "CLI output leaked control/BiDi char U+{:04X}",
                    bad as u32
                );
            }
            assert!(!output.contains("52;c;"), "OSC 52 payload leaked into CLI");
            assert!(!output.contains("]8;;"), "OSC 8 hyperlink leaked into CLI");
            assert!(!output.contains("\x1b]"), "OSC introducer leaked into CLI");
        }
    }
}

#[test]
fn utf8_and_untrusted_prproj_torture_suite_never_panics() {
    let tmp = tempfile::TempDir::new().expect("tempdir");

    // 1. Extreme XML nesting (3000 nested tags) rejected cleanly without stack overflow
    let deep_xml = format!(
        r#"<?xml version="1.0"?><PremiereData Version="3">{}{}</PremiereData>"#,
        "<A>".repeat(3000),
        "</A>".repeat(3000)
    );
    let err = parse_project_xml(&tmp.path().join("deep.prproj"), deep_xml, false, 0)
        .expect_err("must reject extreme nesting");
    assert!(matches!(err, ProjMedicError::XmlParse { .. }));

    // 2. Malformed / empty / garbage XML inputs never panic
    for bad_xml in [
        "",
        "   ",
        "<",
        "<PremiereData",
        "<PremiereData><Media ObjectID=\"1\"><FilePath>\0</FilePath></Media></PremiereData>",
        "<?xml version=\"1.0\"?><PremiereData></Wrong>",
        "<PremiereData><Media><ActualMediaFilePath><![CDATA[unclosed",
    ] {
        let _ = parse_project_xml(
            &tmp.path().join("bad.prproj"),
            bad_xml.to_owned(),
            false,
            bad_xml.len() as u64,
        );
    }

    // 3. UTF-8 redaction torture: Arabic, emoji, ZWJ, NUL, and \\?\ paths right after Windows drive!
    // Regression test for multi-byte UTF-8 char boundary panic in `redact_path_str`.
    let torture_paths = [
        r"C:\أحمد\المونتاج\مشهد_01.mp4",
        r"C:\🎬\clip.mp4",
        r"C:\ab🎬de\clip.mp4",
        r"D:\👨‍👩‍👧‍👦\Users\أحمد_مستخدم\project.prproj",
        r"C:\Users\أحمد\Documents\edit.prproj",
        r"\\?\C:\Users\editor\مشهد_🎬.mov",
        r"\\?\UNC\nas-srv\share\المونتاج\a.mp4",
        "/home/أحمد/🎬/clip\0name.mp4",
        &format!(r"\\?\D:\{}\clip.mp4", "مجلد_طويل_".repeat(50)),
    ];

    for p in torture_paths {
        let redacted = redact_path_str(p);
        let sanitized = sanitize_display_text(&redacted);
        let truncated = truncate_display_middle(&sanitized, 28);
        assert!(truncated.chars().count() <= 28);
        assert!(!sanitized.contains('\0'));
    }
    assert_eq!(
        redact_path_str(r"C:\Users\أحمد\Documents\edit.prproj"),
        r"C:\Users\<redacted>\Documents\edit.prproj"
    );
    assert_eq!(
        redact_path_str(r"C:\أحمد\المونتاج\مشهد_01.mp4"),
        r"C:\أحمد\المونتاج\مشهد_01.mp4"
    );

    // 4. Full pipeline (parse -> analyze -> redact -> HTML/MD/CLI) with Arabic/emoji/ZWJ/long/\\?\ paths
    let long_segment = "مشهد_طويل_🎬_".repeat(25);
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>مشهد 🎬 👨‍👩‍👧‍👦</Title>
    <ActualMediaFilePath>\\?\C:\أحمد\{long_segment}\clip.mp4</ActualMediaFilePath>
    <FilePath>C:\Users\أحمد\Desktop\clip.mp4</FilePath>
  </Media>
</PremiereData>"#
    );
    let prproj = tmp.path().join("utf8_torture.prproj");
    let proj = parse_project_xml(&prproj, xml.clone(), false, xml.len() as u64).expect("parse");
    let rep = analyze_project(
        &proj,
        &AnalyzeOptions {
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");
    let redacted_rep = redact_analysis_report(&rep);

    let html_en = render_html(&redacted_rep, None, Language::En);
    let html_ar = render_html(&redacted_rep, None, Language::Ar);
    let md_ar = render_markdown(&redacted_rep, None, Language::Ar);
    let cli_ar = format_analysis_terminal(&redacted_rep, Language::Ar);

    assert!(html_en.contains("clip.mp4"));
    assert!(html_ar.contains(r#"dir="rtl""#));
    assert!(md_ar.contains("clip.mp4"));
    assert!(cli_ar.contains("clip.mp4"));
    assert_eq!(sanitize_multiline_text("ok\r\n\x1b[2Jline2"), "ok\nline2");
}

#[cfg(feature = "gui")]
#[test]
fn gui_palette_tokens_rtl_sanitization_and_headless_torture_render() {
    use egui::Color32;
    use projmedic::gui::rtl::{bidi_layout_job, compute_visual_runs, ltr_path_job};
    use projmedic::gui::theme::{Palette, apply_theme, wcag_contrast_ratio};

    // Verify exact Aegis Native palette tokens
    let light = Palette::light();
    assert_eq!(light.bg_canvas, Color32::from_rgb(0xF6, 0xF8, 0xFB));
    assert_eq!(light.bg_card, Color32::from_rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(light.border, Color32::from_rgb(0xDC, 0xE3, 0xEC));
    assert_eq!(light.ink, Color32::from_rgb(0x0B, 0x12, 0x20));
    assert_eq!(light.accent, Color32::from_rgb(0x00, 0x67, 0xC0));
    assert_eq!(light.ok, Color32::from_rgb(0x10, 0x7C, 0x41));
    assert_eq!(light.warn, Color32::from_rgb(0x9A, 0x67, 0x00));
    assert_eq!(light.err, Color32::from_rgb(0xC4, 0x2B, 0x1C));

    let dark = Palette::dark();
    assert_eq!(dark.bg_canvas, Color32::from_rgb(0x11, 0x13, 0x18));
    assert_eq!(dark.bg_card, Color32::from_rgb(0x18, 0x1B, 0x22));
    assert_eq!(dark.border, Color32::from_rgb(0x2A, 0x30, 0x3C));
    assert_eq!(dark.ink, Color32::from_rgb(0xF1, 0xF5, 0xF9));
    assert_eq!(dark.accent, Color32::from_rgb(0x3B, 0x82, 0xF6));
    assert_eq!(dark.ok, Color32::from_rgb(0x34, 0xD3, 0x99));
    assert_eq!(dark.warn, Color32::from_rgb(0xFB, 0xBF, 0x24));
    assert_eq!(dark.err, Color32::from_rgb(0xF8, 0x71, 0x71));

    assert!(wcag_contrast_ratio(light.ink, light.bg_card) >= 15.0);
    assert!(wcag_contrast_ratio(dark.ink, dark.bg_card) >= 15.0);

    // BiDi spoofing + ANSI stripping in GUI text/path helpers
    let spoof = "المونتاج\u{202E}4pm.exe\x1b]52;c;abc\x07\0";
    let runs = compute_visual_runs(spoof, true);
    let combined: String = runs.iter().map(|r| r.text.as_str()).collect();
    assert!(!combined.contains('\u{202E}'));
    assert!(!combined.contains('\x1b'));
    assert!(!combined.contains('\0'));
    assert!(combined.contains("المونتاج"));

    let spoof_path = concat!(r"\\?\D:\المونتاج\clip", "\u{202E}", "4pm.exe");
    let path_job = ltr_path_job(spoof_path, 12.0, light.path);
    assert!(path_job.text.contains("المونتاج"));
    assert!(!path_job.text.contains('\u{202E}'));
    assert!(path_job.text.ends_with("clip4pm.exe"));

    // Theme switching + Arabic/emoji/ZWJ torture rendering in headless egui
    let ctx = egui::Context::default();
    projmedic::gui::configure_fonts(&ctx);
    for dark_mode in [false, true] {
        apply_theme(&ctx, dark_mode);
        let p = Palette::for_mode(dark_mode);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label(bidi_layout_job(
                    "فحص مشروع 🎬 👨‍👩‍👧‍👦 \u{202E}spoof (42)",
                    true,
                    egui::FontId::proportional(14.0),
                    p.ink,
                ));
                let long_evil_path = format!(
                    "\\\\?\\C:\\أحمد\\clip\u{202E}{}\x1b[31m.mp4",
                    "a".repeat(300)
                );
                ui.label(ltr_path_job(&long_evil_path, 12.0, p.path));
            });
        });
        out.textures_delta.clear();
    }
}
