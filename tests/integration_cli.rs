mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use common::{TestMediaSpec, build_premiere_xml, write_deterministic_file, write_prproj};
use tempfile::TempDir;

fn projmedic_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_projmedic"))
}

#[test]
fn cli_inspect_repair_cache_report_and_fingerprint_end_to_end() {
    let tmp = TempDir::new().expect("tempdir");

    let online_file = write_deterministic_file(&tmp.path().join("media/OnlineClip.mp4"), 24_000, 1);
    let search_dir = tmp.path().join("found_media");
    let found_clip = write_deterministic_file(&search_dir.join("MissingScene.mov"), 36_000, 2);

    let cache_dir = tmp.path().join("my_cache");
    write_deterministic_file(&cache_dir.join("OnlineClip.cfa"), 90_000, 3);
    write_deterministic_file(&cache_dir.join("OnlineClip.pek"), 10_000, 4);

    let specs = vec![
        TestMediaSpec {
            id: "1".into(),
            uid: "u-1".into(),
            title: "Online Clip".into(),
            actual_path: Some(online_file.display().to_string()),
            file_path: Some(online_file.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Footage".into(),
        },
        TestMediaSpec {
            id: "2".into(),
            uid: "u-2".into(),
            title: "Missing Scene".into(),
            actual_path: Some("/Volumes/MissingSSD/MissingScene.mov".into()),
            file_path: Some("/Volumes/MissingSSD/MissingScene.mov".into()),
            relative_path: None,
            expected_size: Some(36_000),
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Footage".into(),
        },
    ];

    let prproj = tmp.path().join("docu.prproj");
    write_prproj(
        &prproj,
        &build_premiere_xml("Docu Main", &specs, None),
        true,
    );

    // 1. CLI inspect --format json
    let inspect_out = projmedic_cmd()
        .args([
            "inspect",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--cache-dir",
            cache_dir.to_str().expect("str"),
            "--no-default-cache",
            "--format",
            "json",
        ])
        .output()
        .expect("run inspect");
    assert!(
        inspect_out.status.success(),
        "inspect failed: {}",
        String::from_utf8_lossy(&inspect_out.stderr)
    );
    let json_val: serde_json::Value =
        serde_json::from_slice(&inspect_out.stdout).expect("valid inspect json");
    assert_eq!(json_val["summary"]["offline_media"], 1);
    assert_eq!(json_val["summary"]["online_media"], 1);
    assert_eq!(json_val["cache"]["total_bytes"], 100_000);

    // 2. CLI fingerprint
    let fp_file = tmp.path().join("docu.projmedic.json");
    let fp_out = projmedic_cmd()
        .args([
            "fingerprint",
            prproj.to_str().expect("str"),
            "--output",
            fp_file.to_str().expect("str"),
        ])
        .output()
        .expect("run fingerprint");
    assert!(fp_out.status.success());
    assert!(fp_file.is_file());

    // 3. CLI cache --json
    let cache_out = projmedic_cmd()
        .args([
            "cache",
            "--project",
            prproj.to_str().expect("str"),
            "--cache-dir",
            cache_dir.to_str().expect("str"),
            "--no-default-cache",
            "--json",
        ])
        .output()
        .expect("run cache");
    assert!(cache_out.status.success());
    let cache_json: serde_json::Value =
        serde_json::from_slice(&cache_out.stdout).expect("valid cache json");
    assert_eq!(cache_json["total_files"], 2);
    assert_eq!(cache_json["total_bytes"], 100_000);

    // 4. CLI report (Arabic HTML + English Markdown)
    let html_report = tmp.path().join("report_ar.html");
    let md_report = tmp.path().join("report_en.md");

    let rep_html = projmedic_cmd()
        .args([
            "report",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--no-default-cache",
            "--format",
            "html",
            "--lang",
            "ar",
            "--output",
            html_report.to_str().expect("str"),
        ])
        .output()
        .expect("run html report");
    assert!(rep_html.status.success());
    let html_text = fs::read_to_string(&html_report).expect("read html");
    assert!(html_text.contains(r#"dir="rtl""#));
    assert!(html_text.contains("MissingScene.mov"));

    let rep_md = projmedic_cmd()
        .args([
            "report",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--no-default-cache",
            "--format",
            "markdown",
            "--lang",
            "en",
            "--output",
            md_report.to_str().expect("str"),
        ])
        .output()
        .expect("run md report");
    assert!(rep_md.status.success());
    let md_text = fs::read_to_string(&md_report).expect("read md");
    assert!(md_text.contains("MissingScene.mov"));

    // 5. CLI repair refusing to overwrite source
    let unsafe_repair = projmedic_cmd()
        .args([
            "repair",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--output",
            prproj.to_str().expect("str"),
        ])
        .output()
        .expect("run unsafe repair");
    assert!(!unsafe_repair.status.success());

    // 6. CLI repair creating safe copy + backup + audit reports
    let repaired_file = tmp.path().join("docu_fixed.prproj");
    let backup_dir = tmp.path().join("cli_backups");
    let repair_html = tmp.path().join("repair_audit.html");
    let repair_out = projmedic_cmd()
        .args([
            "repair",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--output",
            repaired_file.to_str().expect("str"),
            "--backup-dir",
            backup_dir.to_str().expect("str"),
            "--report-html",
            repair_html.to_str().expect("str"),
            "--json",
        ])
        .output()
        .expect("run safe repair");
    assert!(
        repair_out.status.success(),
        "repair failed: {}",
        String::from_utf8_lossy(&repair_out.stderr)
    );
    let repair_json: serde_json::Value =
        serde_json::from_slice(&repair_out.stdout).expect("valid repair json");
    assert_eq!(repair_json["verified_ok"], true);
    assert_eq!(
        repair_json["applied_actions"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        repair_json["applied_actions"][0]["new_path"].as_str(),
        Some(found_clip.to_str().expect("found path"))
    );
    assert!(repaired_file.is_file());
    assert!(repair_html.is_file());

    // 7. CLI inspect --lang ar table output
    let ar_table = projmedic_cmd()
        .args([
            "inspect",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--no-cache",
            "--lang",
            "ar",
        ])
        .env("NO_COLOR", "1")
        .output()
        .expect("run ar inspect");
    assert!(ar_table.status.success());
    let ar_stdout = String::from_utf8_lossy(&ar_table.stdout);
    assert!(ar_stdout.contains("تقرير فحص مشروع أدوبي بريمير برو"));
    assert!(ar_stdout.contains("الوسائط المفقودة"));

    // 8. CLI --help and --version smoke checks
    let help_out = projmedic_cmd().arg("--help").output().expect("help");
    assert!(help_out.status.success());
    let ver_out = projmedic_cmd().arg("--version").output().expect("version");
    assert!(ver_out.status.success());
}

#[test]
fn cli_dry_run_writes_no_files_and_report_or_fingerprint_refuses_source_overwrite() {
    let tmp = TempDir::new().expect("tempdir");
    let search_dir = tmp.path().join("media");
    fs::create_dir_all(&search_dir).expect("mkdir");
    let clip = search_dir.join("Clip.mov");
    fs::write(&clip, b"SYNTHETIC_MEDIA_BYTES").expect("write clip");

    let specs = vec![TestMediaSpec {
        id: "1".into(),
        uid: "u-1".into(),
        title: "Clip".into(),
        actual_path: Some("/old/Clip.mov".into()),
        file_path: Some("/old/Clip.mov".into()),
        relative_path: Some("old/Clip.mov".into()),
        expected_size: None,
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Bin".into(),
    }];
    let prproj = tmp.path().join("project.prproj");
    write_prproj(&prproj, &build_premiere_xml("Main", &specs, None), true);
    let orig_bytes = fs::read(&prproj).expect("read original");

    // 1. repair --dry-run must not create --report-html or --report-md files
    let dry_html = tmp.path().join("dry_report.html");
    let dry_md = tmp.path().join("dry_report.md");
    let dry_out = projmedic_cmd()
        .args([
            "repair",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--dry-run",
            "--report-html",
            dry_html.to_str().expect("str"),
            "--report-md",
            dry_md.to_str().expect("str"),
        ])
        .output()
        .expect("run dry-run");
    assert!(dry_out.status.success());
    assert!(!dry_html.exists(), "--dry-run must not write --report-html");
    assert!(!dry_md.exists(), "--dry-run must not write --report-md");

    // 2. report, fingerprint, and repair --report-html must refuse overwriting source .prproj
    for args in [
        vec![
            "report",
            prproj.to_str().expect("str"),
            "--no-cache",
            "--format",
            "html",
            "--output",
            prproj.to_str().expect("str"),
        ],
        vec![
            "fingerprint",
            prproj.to_str().expect("str"),
            "--output",
            prproj.to_str().expect("str"),
        ],
        vec![
            "repair",
            prproj.to_str().expect("str"),
            "--search-dir",
            search_dir.to_str().expect("str"),
            "--report-html",
            prproj.to_str().expect("str"),
        ],
    ] {
        let out = projmedic_cmd().args(&args).output().expect("run cmd");
        assert!(
            !out.status.success(),
            "command {args:?} must refuse to overwrite source .prproj"
        );
        assert_eq!(fs::read(&prproj).expect("read source"), orig_bytes);
    }

    // 3. Default repair (--min-confidence high) must NOT auto-relink unverified filename-only matches.
    let high_dry = projmedic_cmd()
        .current_dir(tmp.path())
        .args([
            "repair",
            "project.prproj",
            "--search-dir",
            "media",
            "--dry-run",
            "--json",
        ])
        .output()
        .expect("run high dry-run");
    assert!(high_dry.status.success());
    let high_json: serde_json::Value =
        serde_json::from_slice(&high_dry.stdout).expect("high dry json");
    assert_eq!(
        high_json["applied_actions"].as_array().map(Vec::len),
        Some(0),
        "filename-only match without size/hash must not auto-relink at High"
    );

    // 4. Explicit --min-confidence medium with relative output inside non-existent subdir updates <RelativePath>.
    let rel_repair = projmedic_cmd()
        .current_dir(tmp.path())
        .args([
            "repair",
            "project.prproj",
            "--search-dir",
            "media",
            "--min-confidence",
            "medium",
            "--output",
            "out_sub/fixed.prproj",
        ])
        .output()
        .expect("run relative repair");
    assert!(
        rel_repair.status.success(),
        "relative repair failed: {}",
        String::from_utf8_lossy(&rel_repair.stderr)
    );
    let fixed = projmedic::core::prproj::load_project(&tmp.path().join("out_sub/fixed.prproj"))
        .expect("load fixed");
    let expected_rel = PathBuf::from("..")
        .join("media")
        .join("Clip.mov")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        fixed.media_items[0].relative_path.as_deref(),
        Some(expected_rel.as_str())
    );
}
