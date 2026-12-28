mod common;

use std::fs;
use std::path::PathBuf;

use common::{TestMediaSpec, build_premiere_xml, write_deterministic_file, write_prproj};
use projmedic::core::analyzer::{AnalyzeOptions, analyze_project, build_project_fingerprint};
use projmedic::core::cache::{CacheScanOptions, analyze_media_cache};
use projmedic::core::error::ProjMedicError;
use projmedic::core::hash::{compute_full_hash, compute_partial_hash, save_fingerprint};
use projmedic::core::model::{
    CacheCategory, DuplicateKind, Language, MatchConfidence, MatchReason,
};
use projmedic::core::prproj::load_project;
use projmedic::core::repair::{actions_from_report, build_repair_plan, execute_repair};
use projmedic::report::html::render_html;
use projmedic::report::markdown::render_markdown;
use tempfile::TempDir;

#[test]
fn parses_gzipped_and_plain_prproj_and_excludes_synthetic_media() {
    let tmp = TempDir::new().expect("tempdir");
    let online_clip = write_deterministic_file(&tmp.path().join("media/A001.mp4"), 12_000, 1);

    let specs = vec![
        TestMediaSpec {
            id: "501".into(),
            uid: "uid-501".into(),
            title: "Opening Shot".into(),
            actual_path: Some(online_clip.display().to_string()),
            file_path: Some(online_clip.display().to_string()),
            relative_path: Some("media/A001.mp4".into()),
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Footage".into(),
        },
        TestMediaSpec {
            id: "502".into(),
            uid: "uid-502".into(),
            title: "Black Video".into(),
            actual_path: None,
            file_path: None,
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: Some("ImporterBlackVideo".into()),
            used_in_seq: true,
            bin_name: "Graphics".into(),
        },
    ];

    let xml = build_premiere_xml("Main Edit", &specs, None);
    let gz_path = tmp.path().join("edit_gz.prproj");
    let plain_path = tmp.path().join("edit_plain.prproj");
    write_prproj(&gz_path, &xml, true);
    write_prproj(&plain_path, &xml, false);

    let proj_gz = load_project(&gz_path).expect("load gzipped prproj");
    let proj_plain = load_project(&plain_path).expect("load plain prproj");

    assert!(proj_gz.was_gzipped);
    assert!(!proj_plain.was_gzipped);
    assert_eq!(
        proj_gz.premiere_version.as_deref(),
        Some("PremiereData v3 / Project v41")
    );
    assert_eq!(proj_gz.sequences.len(), 1);
    assert_eq!(proj_gz.sequences[0].name, "Main Edit");
    assert_eq!(proj_gz.media_items.len(), 2);

    let report = analyze_project(
        &proj_gz,
        &AnalyzeOptions {
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");

    assert_eq!(report.summary.total_media, 1);
    assert_eq!(report.summary.online_media, 1);
    assert_eq!(report.summary.offline_media, 0);
    assert_eq!(report.summary.synthetic_media, 1);
    assert_eq!(report.summary.health_score, 100);
}

#[test]
fn rejects_non_premiere_xml_and_corrupt_gzip() {
    let tmp = TempDir::new().expect("tempdir");

    let bad_xml = tmp.path().join("other.prproj");
    fs::write(&bad_xml, "<?xml version=\"1.0\"?><NotPremiere/>").expect("write");
    let err = load_project(&bad_xml).expect_err("should fail");
    assert!(matches!(err, ProjMedicError::NotPremiereProject { .. }));

    let bad_gz = tmp.path().join("corrupt.prproj");
    fs::write(&bad_gz, [0x1F, 0x8B, 0x08, 0x00, 0xFF, 0xFF, 0xAA]).expect("write");
    let err_gz = load_project(&bad_gz).expect_err("should fail gzip");
    assert!(matches!(err_gz, ProjMedicError::GzipDecompress { .. }));
}

#[test]
fn smart_relink_handles_filename_path_suffix_partial_hash_proxy_and_arabic_names() {
    let tmp = TempDir::new().expect("tempdir");
    let search_root = tmp.path().join("RecoveredDrive");

    // 1. Unique exact filename (Arabic Unicode filename!)
    let arabic_recovered =
        write_deterministic_file(&search_root.join("المونتاج/مشهد_رئيسي.mov"), 40_000, 10);

    // 2. Ambiguous camera filenames (C0001.MP4 in CamA and CamB) -> disambiguated by parent path suffix!
    let cam_a = write_deterministic_file(&search_root.join("ShootDay2/CamA/C0001.MP4"), 60_000, 21);
    let _cam_b =
        write_deterministic_file(&search_root.join("ShootDay2/CamB/C0001.MP4"), 60_000, 22);

    // 3. Large renamed file (> 300 KiB) matched purely by size + partial BLAKE3 hash via sidecar fingerprint!
    let renamed_target = write_deterministic_file(
        &search_root.join("Archive/Renamed_Master_Take99.mxf"),
        320_000,
        33,
    );
    let (renamed_size, renamed_hash) =
        compute_partial_hash(&renamed_target).expect("partial hash renamed");

    // 4. Proxy / transcode stem variation (Interview_04.mov -> Interview_04_Proxy.mp4)
    let proxy_cand = write_deterministic_file(
        &search_root.join("Proxies/Interview_04_Proxy.mp4"),
        25_000,
        44,
    );

    let specs = vec![
        TestMediaSpec {
            id: "101".into(),
            uid: "u-101".into(),
            title: "مشهد رئيسي".into(),
            actual_path: Some(r"D:\OldDisk\مشهد_رئيسي.mov".into()),
            file_path: Some(r"D:\OldDisk\مشهد_رئيسي.mov".into()),
            relative_path: Some(String::new()),
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Scenes".into(),
        },
        TestMediaSpec {
            id: "102".into(),
            uid: "u-102".into(),
            title: "Cam A Clip".into(),
            actual_path: Some(r"\\?\E:\Client\ShootDay2\CamA\C0001.MP4".into()),
            file_path: Some(r"E:\Client\ShootDay2\CamA\C0001.MP4".into()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "CamA".into(),
        },
        TestMediaSpec {
            id: "103".into(),
            uid: "u-103".into(),
            title: "Original Name Before Rename".into(),
            actual_path: Some("/Volumes/OldRAID/Original_A099.mxf".into()),
            file_path: Some("/Volumes/OldRAID/Original_A099.mxf".into()),
            relative_path: None,
            expected_size: Some(renamed_size),
            expected_partial_hash: Some(renamed_hash),
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Masters".into(),
        },
        TestMediaSpec {
            id: "104".into(),
            uid: "u-104".into(),
            title: "Interview".into(),
            actual_path: Some("/Volumes/OldRAID/Interview_04.mov".into()),
            file_path: Some("/Volumes/OldRAID/Interview_04.mov".into()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: false,
            bin_name: "Interviews".into(),
        },
    ];

    let prproj = tmp.path().join("offline_edit.prproj");
    write_prproj(&prproj, &build_premiere_xml("Reel 1", &specs, None), true);

    let project = load_project(&prproj).expect("load project");
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: vec![search_root],
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze project");

    assert_eq!(report.missing_media.len(), 4);

    // 1. Arabic unique filename match (no size/hash proof -> capped strictly at Medium)
    let m101 = report
        .missing_media
        .iter()
        .find(|m| m.object_id == "101")
        .expect("101");
    let best101 = m101.best_suggestion().expect("suggestion 101");
    assert_eq!(best101.candidate_path, arabic_recovered);
    assert_eq!(best101.confidence, MatchConfidence::Medium);
    assert!(best101.score <= 69);

    // 2. Ambiguous C0001.MP4 disambiguated to CamA (and still capped <= Medium without size/hash)
    let m102 = report
        .missing_media
        .iter()
        .find(|m| m.object_id == "102")
        .expect("102");
    assert_eq!(m102.suggestions.len(), 2);
    assert_eq!(m102.suggestions[0].candidate_path, cam_a);
    assert!(m102.suggestions[0].score > m102.suggestions[1].score);
    assert!(m102.suggestions[0].confidence <= MatchConfidence::Medium);
    assert!(m102.suggestions[0].reasons.iter().any(|r| matches!(
        r,
        MatchReason::PathSuffixMatch { matched_segments } if *matched_segments >= 2
    )));

    // 3. Renamed large file matched by partial hash + size -> Exact (100%)
    let m103 = report
        .missing_media
        .iter()
        .find(|m| m.object_id == "103")
        .expect("103");
    let best103 = m103.best_suggestion().expect("suggestion 103");
    assert_eq!(best103.candidate_path, renamed_target);
    assert_eq!(best103.confidence, MatchConfidence::Exact);
    assert_eq!(best103.score, 100);
    assert!(best103.reasons.contains(&MatchReason::PartialHashMatch));
    assert!(best103.reasons.contains(&MatchReason::ExactSizeMatch));

    // 4. Stem/proxy match
    let m104 = report
        .missing_media
        .iter()
        .find(|m| m.object_id == "104")
        .expect("104");
    let best104 = m104.best_suggestion().expect("suggestion 104");
    assert_eq!(best104.candidate_path, proxy_cand);
    assert!(best104.reasons.contains(&MatchReason::NormalizedStemMatch));
}

#[test]
fn fingerprint_manifest_enables_renamed_relink_after_files_move() {
    let tmp = TempDir::new().expect("tempdir");
    let orig_media = write_deterministic_file(&tmp.path().join("orig/HeroShot.mov"), 280_000, 77);

    let specs = vec![TestMediaSpec {
        id: "701".into(),
        uid: "u-701".into(),
        title: "Hero Shot".into(),
        actual_path: Some(orig_media.display().to_string()),
        file_path: Some(orig_media.display().to_string()),
        relative_path: None,
        expected_size: None,
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Hero".into(),
    }];

    let prproj = tmp.path().join("healthy.prproj");
    write_prproj(&prproj, &build_premiere_xml("Cut 1", &specs, None), true);

    // Step 1: Create fingerprint while project is healthy.
    let healthy_proj = load_project(&prproj).expect("load healthy");
    let fp = build_project_fingerprint(&healthy_proj);
    assert_eq!(fp.entries.len(), 1);
    let fp_path = tmp.path().join("healthy.projmedic.json");
    save_fingerprint(&fp_path, &fp).expect("save fingerprint");

    // Step 2: Move AND rename the media file to another folder.
    let moved_dir = tmp.path().join("new_nas");
    fs::create_dir_all(&moved_dir).expect("mkdir");
    let moved_renamed = moved_dir.join("Client_Approved_Final_v3.mov");
    fs::rename(&orig_media, &moved_renamed).expect("move and rename");

    // Step 3: Re-analyze with fingerprint -> exact partial-hash match!
    let report = analyze_project(
        &healthy_proj,
        &AnalyzeOptions {
            search_dirs: vec![moved_dir],
            fingerprint_path: Some(fp_path),
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze with fingerprint");

    assert_eq!(report.missing_media.len(), 1);
    let best = report.missing_media[0]
        .best_suggestion()
        .expect("relink via fingerprint");
    assert_eq!(best.candidate_path, moved_renamed);
    assert_eq!(best.confidence, MatchConfidence::Exact);
    assert!(best.reasons.contains(&MatchReason::PartialHashMatch));
}

#[test]
fn detects_duplicates_and_unused_media_accurately() {
    let tmp = TempDir::new().expect("tempdir");

    // Exact same content stored in two different folders (reclaimable bytes = 50_000)
    let copy1 = write_deterministic_file(&tmp.path().join("disk_a/music.wav"), 50_000, 9);
    let copy2 = write_deterministic_file(&tmp.path().join("disk_b/music_dup.wav"), 50_000, 9);

    // Different content but same filename collision
    let logo1 = write_deterministic_file(&tmp.path().join("v1/logo.png"), 4_000, 11);
    let logo2 = write_deterministic_file(&tmp.path().join("v2/logo.png"), 4_500, 12);

    let specs = vec![
        // Exact-path duplicate pair (ids 1 and 2 point to copy1)
        TestMediaSpec {
            id: "1".into(),
            uid: "u-1".into(),
            title: "Music A".into(),
            actual_path: Some(copy1.display().to_string()),
            file_path: Some(copy1.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "Audio".into(),
        },
        TestMediaSpec {
            id: "2".into(),
            uid: "u-2".into(),
            title: "Music A Imported Twice".into(),
            actual_path: Some(copy1.display().to_string()),
            file_path: Some(copy1.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: false,
            bin_name: "Audio".into(),
        },
        // Identical content copy in another folder (unused!)
        TestMediaSpec {
            id: "3".into(),
            uid: "u-3".into(),
            title: "Music Backup Copy".into(),
            actual_path: Some(copy2.display().to_string()),
            file_path: Some(copy2.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: false,
            bin_name: "AudioBackup".into(),
        },
        // Same filename collision
        TestMediaSpec {
            id: "4".into(),
            uid: "u-4".into(),
            title: "Logo Old".into(),
            actual_path: Some(logo1.display().to_string()),
            file_path: Some(logo1.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: true,
            bin_name: "GFX".into(),
        },
        TestMediaSpec {
            id: "5".into(),
            uid: "u-5".into(),
            title: "Logo New".into(),
            actual_path: Some(logo2.display().to_string()),
            file_path: Some(logo2.display().to_string()),
            relative_path: None,
            expected_size: None,
            expected_partial_hash: None,
            is_synthetic: false,
            importer_id: None,
            used_in_seq: false,
            bin_name: "GFX".into(),
        },
    ];

    let prproj = tmp.path().join("dups.prproj");
    write_prproj(&prproj, &build_premiere_xml("Timeline", &specs, None), true);
    let project = load_project(&prproj).expect("load");
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");

    // Verify all 3 duplicate categories
    assert!(
        report
            .duplicates
            .iter()
            .any(|g| g.kind == DuplicateKind::ExactPath)
    );
    let content_dup = report
        .duplicates
        .iter()
        .find(|g| g.kind == DuplicateKind::IdenticalContent)
        .expect("identical content group");
    assert_eq!(content_dup.reclaimable_bytes, 50_000);
    assert!(
        report
            .duplicates
            .iter()
            .any(|g| g.kind == DuplicateKind::SameFilename && g.key == "logo.png")
    );

    // Verify unused media (ids 2, 3, 5)
    let unused_ids: Vec<&str> = report
        .unused_media
        .iter()
        .map(|u| u.object_id.as_str())
        .collect();
    assert_eq!(unused_ids.len(), 3);
    assert!(unused_ids.contains(&"2"));
    assert!(unused_ids.contains(&"3"));
    assert!(unused_ids.contains(&"5"));
}

#[test]
fn analyzes_media_cache_categories_and_project_local_folders() {
    let tmp = TempDir::new().expect("tempdir");
    let clip = write_deterministic_file(&tmp.path().join("footage/Broll_Cairo.mp4"), 10_000, 1);
    let custom_cache = tmp.path().join("CustomAdobeCache");
    let scratch_dir = tmp.path().join("CustomScratchPreviews");

    // Populate custom cache with .cfa, .pek, .ims
    write_deterministic_file(&custom_cache.join("Broll_Cairo_48000.cfa"), 120_000, 2);
    write_deterministic_file(&custom_cache.join("Broll_Cairo.pek"), 15_000, 3);
    write_deterministic_file(&custom_cache.join("UnrelatedClip.cfa"), 80_000, 4);
    write_deterministic_file(&custom_cache.join("index.ims"), 5_000, 5);

    // Project-local Premiere folders next to .prproj
    write_deterministic_file(
        &tmp.path()
            .join("Adobe Premiere Pro Video Previews/seq1.mpeg"),
        200_000,
        6,
    );
    write_deterministic_file(
        &tmp.path()
            .join("Adobe Premiere Pro Auto-Save/proj-1.prproj"),
        30_000,
        7,
    );
    write_deterministic_file(&scratch_dir.join("render_01.mov"), 150_000, 8);

    let specs = vec![TestMediaSpec {
        id: "1".into(),
        uid: "u-1".into(),
        title: "Broll Cairo".into(),
        actual_path: Some(clip.display().to_string()),
        file_path: Some(clip.display().to_string()),
        relative_path: None,
        expected_size: None,
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Footage".into(),
    }];

    let prproj = tmp.path().join("cache_proj.prproj");
    write_prproj(
        &prproj,
        &build_premiere_xml("Main", &specs, Some(&scratch_dir.display().to_string())),
        true,
    );
    let project = load_project(&prproj).expect("load");

    let cache = analyze_media_cache(
        Some(&project),
        &CacheScanOptions {
            include_default_os_paths: false,
            custom_dirs: vec![custom_cache],
            ..CacheScanOptions::default()
        },
    );

    assert_eq!(cache.total_files, 7);
    assert_eq!(
        cache.total_bytes,
        120_000 + 15_000 + 80_000 + 5_000 + 200_000 + 30_000 + 150_000
    );
    // Broll_Cairo matched in .cfa + .pek = 2 files, 135_000 bytes
    assert_eq!(cache.project_matched_files, 2);
    assert_eq!(cache.project_matched_bytes, 135_000);
    assert!(
        cache
            .categories
            .iter()
            .any(|c| c.category == CacheCategory::ConformedAudio && c.total_bytes == 200_000)
    );
    assert!(
        cache
            .categories
            .iter()
            .any(|c| c.category == CacheCategory::VideoPreviews && c.total_bytes == 350_000)
    );
    assert!(
        cache
            .categories
            .iter()
            .any(|c| c.category == CacheCategory::AutoSave && c.total_bytes == 30_000)
    );
}

#[test]
fn safe_non_destructive_repair_preserves_original_creates_verified_backup_and_fixes_all_paths() {
    let tmp = TempDir::new().expect("tempdir");
    let media_dir = tmp.path().join("RelinkPool");
    // Include `&` and Arabic characters to test XML escaping + UTF-8 round-trip!
    let recovered = write_deterministic_file(&media_dir.join("R&D_مشهد_01.mp4"), 45_000, 55);

    let specs = vec![TestMediaSpec {
        id: "42".into(),
        uid: "u-42".into(),
        title: "R&D Scene".into(),
        actual_path: Some(r"Z:\DeadDrive\R&D_مشهد_01.mp4".into()),
        file_path: Some(r"Z:\DeadDrive\R&D_مشهد_01.mp4".into()),
        relative_path: Some(String::new()),
        expected_size: Some(45_000),
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Main".into(),
    }];

    let prproj = tmp.path().join("commercial.prproj");
    write_prproj(&prproj, &build_premiere_xml("Master", &specs, None), true);
    let orig_hash_before = compute_full_hash(&prproj).expect("hash before");

    let project = load_project(&prproj).expect("load");
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: vec![media_dir],
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");

    let actions = actions_from_report(&report, MatchConfidence::High);
    assert_eq!(actions.len(), 1);

    // 1. Refuse overwriting the original file!
    let unsafe_err =
        build_repair_plan(&project, actions.clone(), Some(prproj.clone()), None, false)
            .expect_err("must refuse overwriting original");
    assert!(matches!(
        unsafe_err,
        ProjMedicError::UnsafeOutputPath { .. }
    ));

    // 2. Dry-run writes nothing.
    let dry_out = tmp.path().join("dry_repaired.prproj");
    let dry_plan = build_repair_plan(&project, actions.clone(), Some(dry_out.clone()), None, true)
        .expect("dry plan");
    let dry_outcome = execute_repair(&project, &dry_plan).expect("dry run");
    assert!(dry_outcome.dry_run);
    assert!(dry_outcome.verified_ok);
    assert!(!dry_out.exists());
    assert!(dry_outcome.backup_path.is_none());

    // 3. Execute real safe repair with backup.
    let backup_dir = tmp.path().join("backups");
    let repaired_out = tmp.path().join("commercial_repaired.prproj");
    let plan = build_repair_plan(
        &project,
        actions,
        Some(repaired_out.clone()),
        Some(&backup_dir),
        false,
    )
    .expect("real plan");
    let outcome = execute_repair(&project, &plan).expect("execute repair");

    assert!(!outcome.dry_run);
    assert!(outcome.verified_ok);
    assert_eq!(outcome.applied_actions.len(), 1);
    assert!(outcome.xml_tags_updated >= 2);

    // Original file must remain 100% byte-for-byte identical.
    let orig_hash_after = compute_full_hash(&prproj).expect("hash after");
    assert_eq!(orig_hash_before, orig_hash_after);

    // Verified backup must exist and match original hash.
    let bpath = outcome.backup_path.as_ref().expect("backup path");
    assert!(bpath.is_file());
    assert_eq!(
        compute_full_hash(bpath).expect("backup hash"),
        orig_hash_before
    );

    // Repaired project must be gzipped, preserve untouched CDATA blob verbatim, and have 0 offline media!
    let repaired_proj = load_project(&repaired_out).expect("load repaired");
    assert!(repaired_proj.was_gzipped);
    assert!(
        repaired_proj
            .raw_xml
            .contains("KEEP_EXACT_BYTES_12345 & <raw>")
    );
    let expected_formatted = projmedic::core::path_utils::format_repaired_path(
        r"Z:\DeadDrive\R&D_مشهد_01.mp4",
        &recovered.canonicalize().expect("canon"),
    );
    assert_eq!(
        repaired_proj.media_items[0]
            .actual_media_file_path
            .as_deref(),
        Some(expected_formatted.as_str())
    );

    let reanalyzed = analyze_project(
        &repaired_proj,
        &AnalyzeOptions {
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("reanalyze repaired");
    assert_eq!(reanalyzed.summary.offline_media, 0);
    assert_eq!(reanalyzed.summary.online_media, 1);

    // 4. HTML & Markdown exports in both English (LTR) and Arabic (RTL).
    let html_en = render_html(&report, Some(&outcome), Language::En);
    assert!(html_en.contains(r#"lang="en" dir="ltr""#));
    assert!(html_en.contains("R&amp;D_مشهد_01.mp4"));

    let html_ar = render_html(&report, Some(&outcome), Language::Ar);
    assert!(html_ar.contains(r#"lang="ar" dir="rtl""#));
    assert!(html_ar.contains("تقرير فحص مشروع أدوبي بريمير برو"));
    assert!(html_ar.contains("سجل الإصلاح الآمن غير المتلف"));

    let md_en = render_markdown(&report, Some(&outcome), Language::En);
    assert!(md_en.contains("ProjMedic"));
    assert!(md_en.contains("Safe Non-Destructive Repair Audit"));

    let md_ar = render_markdown(&report, Some(&outcome), Language::Ar);
    assert!(md_ar.contains("الوسائط المفقودة"));
    assert!(md_ar.contains("تم التحقق بنجاح"));
}

#[test]
fn handles_nested_sequences_cyclic_refs_and_escapes_html_xss() {
    let tmp = TempDir::new().expect("tempdir");
    let nested_clip = write_deterministic_file(&tmp.path().join("nested_clip.mov"), 8_000, 3);

    // Custom Premiere XML featuring:
    // - Master Sequence -> Nested Sequence -> TrackItem -> Media (must be marked USED)
    // - Intentional reference cycle between TrackItem & SubClip (must NOT infinite-loop!)
    // - Untrusted `<script>` payload in a clip title and filename (must be HTML-escaped!)
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="10" ObjectUID="u-nested">
    <Title>Nested Clip</Title>
    <ActualMediaFilePath>{nested}</ActualMediaFilePath>
    <FilePath>{nested}</FilePath>
  </Media>
  <Media ObjectID="11" ObjectUID="u-xss">
    <Title>&lt;script&gt;alert(1)&lt;/script&gt;</Title>
    <ActualMediaFilePath>/missing/&lt;img src=x&gt;.mp4</ActualMediaFilePath>
    <FilePath/>
  </Media>
  <VideoMediaSource ObjectID="20"><Media ObjectURef="u-nested"/></VideoMediaSource>
  <VideoClip ObjectID="21"><Source ObjectRef="20"/></VideoClip>
  <SubClip ObjectID="22"><Clip ObjectRef="21"/><LoopBack ObjectRef="23"/></SubClip>
  <VideoClipTrackItem ObjectID="23"><SubClip ObjectRef="22"/></VideoClipTrackItem>
  <Sequence ObjectID="30"><Name>Inner Sequence</Name><TrackItem ObjectRef="23"/></Sequence>
  <Sequence ObjectID="31"><Name>Master Sequence</Name><Nested ObjectRef="30"/></Sequence>
</PremiereData>
"#,
        nested = quick_xml::escape::escape(nested_clip.display().to_string())
    );

    let prproj = tmp.path().join("nested_cycle.prproj");
    write_prproj(&prproj, &xml, true);

    let project = load_project(&prproj).expect("load nested cyclic project");
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze nested");

    // Nested clip is reachable from BOTH Inner Sequence and Master Sequence!
    let m10 = report
        .media
        .iter()
        .find(|m| m.object_id == "10")
        .expect("10");
    assert!(m10.used_in_sequences.contains(&"Inner Sequence".to_owned()));
    assert!(
        m10.used_in_sequences
            .contains(&"Master Sequence".to_owned())
    );
    // Only id 11 is unused
    assert_eq!(report.unused_media.len(), 1);
    assert_eq!(report.unused_media[0].object_id, "11");

    // HTML report must escape <script> and <img src=x> cleanly!
    let html = render_html(&report, None, Language::En);
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(!html.contains("<img src=x>"));
    assert!(html.contains("&lt;img src=x&gt;.mp4"));

    // Repairing a self-closing <FilePath/> expands cleanly into <FilePath>...</FilePath>
    let repaired = tmp.path().join("nested_repaired.prproj");
    let plan = build_repair_plan(
        &project,
        vec![projmedic::core::model::RelinkAction {
            object_id: "11".into(),
            original_path: "/missing/<img src=x>.mp4".into(),
            new_path: nested_clip,
            confidence: MatchConfidence::Exact,
            reasons: Vec::new(),
        }],
        Some(repaired.clone()),
        None,
        false,
    )
    .expect("plan");
    let outcome = execute_repair(&project, &plan).expect("repair self-closing tag");
    assert!(outcome.verified_ok);
    assert_eq!(outcome.xml_tags_updated, 2);
}

#[test]
fn repair_blocks_dotdot_overwrite_backup_collision_and_existing_backup_clobber() {
    let tmp = TempDir::new().expect("tempdir");
    let media_dir = tmp.path().join("media");
    fs::create_dir_all(&media_dir).expect("mkdir");
    let clip = media_dir.join("clip.mp4");
    fs::write(&clip, b"CLIP_DATA_123456").expect("write clip");

    let specs = vec![TestMediaSpec {
        id: "1".into(),
        uid: "u-1".into(),
        title: "Clip".into(),
        actual_path: Some("/missing/clip.mp4".into()),
        file_path: Some("/missing/clip.mp4".into()),
        relative_path: Some("old/clip.mp4".into()),
        expected_size: None,
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Bin".into(),
    }];

    let prproj = tmp.path().join("edit.prproj");
    write_prproj(&prproj, &build_premiere_xml("Seq", &specs, None), false);
    let orig_hash = compute_full_hash(&prproj).expect("hash");
    let project = load_project(&prproj).expect("load");
    let action = projmedic::core::model::RelinkAction {
        object_id: "1".into(),
        original_path: "/missing/clip.mp4".into(),
        new_path: clip.clone(),
        confidence: MatchConfidence::Exact,
        reasons: Vec::new(),
    };

    // 1. Nonexistent parent + `..` resolving back to source must be rejected without creating parent.
    let sneaky_out = tmp
        .path()
        .join("nonexistent_sub")
        .join("..")
        .join("edit.prproj");
    let err = build_repair_plan(
        &project,
        vec![action.clone()],
        Some(sneaky_out),
        None,
        false,
    )
    .expect_err("must reject traversal back to source");
    assert!(matches!(err, ProjMedicError::UnsafeOutputPath { .. }));
    assert!(!tmp.path().join("nonexistent_sub").exists());
    assert_eq!(compute_full_hash(&prproj).expect("hash"), orig_hash);

    // 2. Output path colliding with backup path must be rejected so backup is never overwritten.
    let mut colliding_plan = build_repair_plan(
        &project,
        vec![action.clone()],
        Some(tmp.path().join("out.prproj")),
        None,
        false,
    )
    .expect("plan");
    colliding_plan.output_path = colliding_plan.backup_path.clone();
    let err = execute_repair(&project, &colliding_plan)
        .expect_err("must reject output_path == backup_path");
    assert!(matches!(err, ProjMedicError::UnsafeOutputPath { .. }));
    assert!(!colliding_plan.backup_path.exists());

    // 3. Pre-existing file at backup_path must not be clobbered (persist_noclobber).
    let plan = build_repair_plan(
        &project,
        vec![action],
        Some(tmp.path().join("repaired.prproj")),
        None,
        false,
    )
    .expect("plan");
    fs::write(&plan.backup_path, b"EXISTING_BACKUP_SENTINEL").expect("seed backup");
    let err = execute_repair(&project, &plan).expect_err("must not overwrite existing backup");
    assert!(matches!(err, ProjMedicError::Io { .. }));
    assert_eq!(
        fs::read(&plan.backup_path).expect("read backup"),
        b"EXISTING_BACKUP_SENTINEL"
    );
    assert!(!plan.output_path.exists());
}

#[test]
fn repair_rejects_duplicate_empty_span_patches_and_supports_relative_path_only_items() {
    let tmp = TempDir::new().expect("tempdir");
    let media_dir = tmp.path().join("media");
    fs::create_dir_all(&media_dir).expect("mkdir");
    let clip = media_dir.join("scene.mov");
    fs::write(&clip, b"SCENE_BYTES").expect("write clip");

    // Case A: empty <FilePath></FilePath> with duplicate RelinkAction must fail cleanly
    // without modifying any pre-existing output file.
    let empty_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1"><Title>Empty</Title><FilePath></FilePath></Media>
</PremiereData>"#;
    let empty_prproj = tmp.path().join("empty_span.prproj");
    write_prproj(&empty_prproj, empty_xml, false);
    let empty_proj = load_project(&empty_prproj).expect("load");
    let pre_existing_out = tmp.path().join("prior_valid.prproj");
    fs::write(&pre_existing_out, b"PRIOR_VALID_OUTPUT").expect("seed prior");

    let dup_action = projmedic::core::model::RelinkAction {
        object_id: "1".into(),
        original_path: String::new(),
        new_path: clip.clone(),
        confidence: MatchConfidence::Exact,
        reasons: Vec::new(),
    };
    let plan = build_repair_plan(
        &empty_proj,
        vec![dup_action.clone(), dup_action],
        Some(pre_existing_out.clone()),
        None,
        false,
    )
    .expect("plan");
    let err = execute_repair(&empty_proj, &plan).expect_err("duplicate empty span must conflict");
    assert!(matches!(err, ProjMedicError::PatchConflict { .. }));
    assert_eq!(
        fs::read(&pre_existing_out).expect("prior preserved"),
        b"PRIOR_VALID_OUTPUT"
    );

    // Case B: <RelativePath>-only <Media> item + non-existent output subdirectory must patch
    // and verify <RelativePath> accurately.
    let rel_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="7" ObjectUID="u-7"><Title>RelOnly</Title><RelativePath>old/missing.mov</RelativePath></Media>
</PremiereData>"#;
    let rel_prproj = tmp.path().join("rel_only.prproj");
    write_prproj(&rel_prproj, rel_xml, false);
    let rel_proj = load_project(&rel_prproj).expect("load");
    let nested_out = tmp.path().join("brand_new_dir").join("rel_fixed.prproj");
    let rel_plan = build_repair_plan(
        &rel_proj,
        vec![projmedic::core::model::RelinkAction {
            object_id: "7".into(),
            original_path: "old/missing.mov".into(),
            new_path: clip,
            confidence: MatchConfidence::Exact,
            reasons: Vec::new(),
        }],
        Some(nested_out.clone()),
        None,
        false,
    )
    .expect("plan");
    let outcome = execute_repair(&rel_proj, &rel_plan).expect("repair RelativePath-only item");
    assert!(outcome.verified_ok);
    let reparsed = load_project(&nested_out).expect("reload");
    let expected_rel = PathBuf::from("..")
        .join("media")
        .join("scene.mov")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        reparsed.media_items[0].relative_path.as_deref(),
        Some(expected_rel.as_str())
    );
}

#[test]
fn xml_parser_rejects_truncated_and_mismatched_closing_tags() {
    let tmp = TempDir::new().expect("tempdir");

    let truncated = tmp.path().join("truncated.prproj");
    fs::write(
        &truncated,
        r#"<?xml version="1.0"?><PremiereData Version="3"><Media ObjectID="1"><ActualMediaFilePath>/a.mp4</ActualMediaFilePath></Media><Media ObjectID="2"><ActualMediaFilePath>/b.mp4"#,
    )
    .expect("write truncated");
    let err = load_project(&truncated).expect_err("must reject unclosed XML at EOF");
    assert!(matches!(err, ProjMedicError::XmlParse { .. }));

    let mismatched = tmp.path().join("mismatched.prproj");
    fs::write(
        &mismatched,
        r#"<?xml version="1.0"?><PremiereData Version="3"><Media ObjectID="1"><FilePath>/a.mp4</WrongTag></Media></PremiereData>"#,
    )
    .expect("write mismatched");
    let err = load_project(&mismatched).expect_err("must reject mismatched end tag");
    assert!(matches!(err, ProjMedicError::XmlParse { .. }));
}

#[test]
fn privacy_confines_untrusted_scratch_paths_filters_unrelated_cache_and_redacts_reports() {
    use projmedic::core::path_utils::{
        redact_analysis_report, redact_fingerprint, redact_path_str,
    };

    let tmp = TempDir::new().expect("tempdir");
    let project_dir = tmp.path().join("StudioProject");
    let outside_sensitive_dir = tmp.path().join("OtherClientDocs");
    let global_cache_dir = tmp.path().join("FakeAdobeCommon");

    fs::create_dir_all(&project_dir).expect("project dir");
    fs::create_dir_all(&outside_sensitive_dir).expect("outside dir");
    fs::create_dir_all(&global_cache_dir).expect("global cache");

    write_deterministic_file(
        &outside_sensitive_dir.join("ClientSecret_Contract.pdf"),
        50_000,
        1,
    );
    write_deterministic_file(
        &global_cache_dir.join("UnrelatedClient_Interview.cfa"),
        90_000,
        2,
    );
    write_deterministic_file(&global_cache_dir.join("MyClip_01.cfa"), 40_000, 3);

    let specs = vec![TestMediaSpec {
        id: "1".into(),
        uid: "u-1".into(),
        title: "MyClip_01".into(),
        actual_path: Some(r"C:\Users\synthetic.editor\Footage\MyClip_01.mp4".into()),
        file_path: Some(r"\\studio-nas-01\clients\MyClip_01.mp4".into()),
        relative_path: None,
        expected_size: None,
        expected_partial_hash: None,
        is_synthetic: false,
        importer_id: None,
        used_in_seq: true,
        bin_name: "Footage".into(),
    }];

    // Untrusted `.prproj` points its XML scratch path to `outside_sensitive_dir` (outside `project_dir`).
    let prproj = project_dir.join("untrusted.prproj");
    write_prproj(
        &prproj,
        &build_premiere_xml(
            "Main",
            &specs,
            Some(&outside_sensitive_dir.display().to_string()),
        ),
        false,
    );

    let project = load_project(&prproj).expect("load untrusted project");

    // 1. Default cache scan MUST NOT traverse outside_sensitive_dir AND MUST omit unrelated global cache filenames from largest_files.
    let cache = analyze_media_cache(
        Some(&project),
        &CacheScanOptions {
            include_default_os_paths: false,
            custom_dirs: vec![global_cache_dir.clone()],
            ..CacheScanOptions::default()
        },
    );
    assert!(
        !cache
            .scanned_locations
            .iter()
            .any(|loc| loc.path == outside_sensitive_dir),
        "external XML scratch path must not be scanned without opt-in"
    );
    assert!(
        !cache
            .largest_files
            .iter()
            .any(|f| f.path.to_string_lossy().contains("ClientSecret_Contract")),
        "external directory files must not appear in report"
    );
    assert!(
        !cache.largest_files.iter().any(|f| f
            .path
            .to_string_lossy()
            .contains("UnrelatedClient_Interview")),
        "unrelated project cache filenames must not leak into largest_files by default"
    );
    assert!(
        cache
            .largest_files
            .iter()
            .any(|f| f.path.to_string_lossy().contains("MyClip_01.cfa")),
        "matching project cache files should still be listed"
    );

    // 2. Explicit opt-in allows scanning external XML scratch paths.
    let opted_in_cache = analyze_media_cache(
        Some(&project),
        &CacheScanOptions {
            include_default_os_paths: false,
            custom_dirs: vec![],
            include_external_scratch_paths: true,
            include_unrelated_cache_files: false,
        },
    );
    assert!(
        opted_in_cache
            .scanned_locations
            .iter()
            .any(|loc| loc.path == outside_sensitive_dir)
    );

    // 3. Report & fingerprint path redaction scrubs Windows/Unix usernames and UNC hostnames.
    assert_eq!(
        redact_path_str(r"C:\Users\synthetic.editor\Projects\edit.prproj"),
        r"C:\Users\<redacted>\Projects\edit.prproj"
    );
    assert_eq!(
        redact_path_str(r"\\studio-nas-01\clients\MyClip_01.mp4"),
        r"\\<redacted>\clients\MyClip_01.mp4"
    );
    assert_eq!(
        redact_path_str("/home/synthetic.editor/video/a.mp4"),
        "/home/<redacted>/video/a.mp4"
    );

    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            include_cache: true,
            include_default_cache_paths: false,
            cache_dirs: vec![global_cache_dir],
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");
    let redacted = redact_analysis_report(&report);
    let json = serde_json::to_string(&redacted).expect("json");
    assert!(!json.contains("synthetic.editor"));
    assert!(!json.contains("studio-nas-01"));

    let fp = redact_fingerprint(&build_project_fingerprint(&project));
    let fp_json = serde_json::to_string(&fp).expect("fp json");
    assert!(!fp_json.contains("synthetic.editor"));
}

#[test]
fn cache_bounded_top20_scanner_dedup_and_atomic_fingerprint_regression() {
    use projmedic::core::hash::load_fingerprint;
    use projmedic::core::model::ProjectFingerprint;
    use projmedic::core::scanner::MediaIndex;

    let tmp = TempDir::new().expect("tempdir");

    // 1. Overlapping scan roots deduplicate accurately without per-file canonicalize.
    let root = tmp.path().join("footage");
    let sub = root.join("reel_a");
    fs::create_dir_all(&sub).expect("mkdir");
    fs::write(sub.join("clip1.mp4"), b"123456").expect("clip1");
    fs::write(sub.join("clip2.mp4"), b"12345678").expect("clip2");
    let idx = MediaIndex::scan_directories(&[root, sub]);
    assert_eq!(idx.len(), 2);

    // 2. Bounded top-20 cache scan retains exact largest 20 files and accurate totals.
    let cdir = tmp.path().join("adobe_cache");
    fs::create_dir_all(&cdir).expect("cdir");
    let mut expected_bytes = 0u64;
    for i in 1..=50u64 {
        let size = i * 100;
        expected_bytes += size;
        fs::write(
            cdir.join(format!("item_{i:02}.cfa")),
            vec![0u8; size as usize],
        )
        .expect("cfa");
    }
    let rep = analyze_media_cache(
        None,
        &CacheScanOptions {
            include_default_os_paths: false,
            custom_dirs: vec![cdir],
            ..CacheScanOptions::default()
        },
    );
    assert_eq!(rep.total_files, 50);
    assert_eq!(rep.total_bytes, expected_bytes);
    assert_eq!(rep.largest_files.len(), 20);
    assert_eq!(rep.largest_files[0].size_bytes, 5000);
    assert_eq!(rep.largest_files[19].size_bytes, 3100);

    // 3. Atomic save_fingerprint replaces existing file cleanly and leaves zero temp files.
    let fp_dir = tmp.path().join("fp_out");
    fs::create_dir_all(&fp_dir).expect("fp_dir");
    let fp_path = fp_dir.join("project.fp.json");
    fs::write(&fp_path, b"corrupt previous").expect("seed");
    let fp = ProjectFingerprint {
        schema_version: 1,
        created_at: chrono::Utc::now(),
        project_name: "demo.prproj".to_string(),
        entries: Vec::new(),
    };
    save_fingerprint(&fp_path, &fp).expect("save_fingerprint");
    let loaded = load_fingerprint(&fp_path).expect("load_fingerprint");
    assert_eq!(loaded.project_name, "demo.prproj");
    let remaining: Vec<String> = fs::read_dir(&fp_dir)
        .expect("read_dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(remaining, vec!["project.fp.json"]);
}

#[test]
#[ignore = "micro-benchmark; run with `cargo test --no-default-features --release --test integration_core perf_benchmark_scanner_and_cache_analysis -- --ignored --nocapture`"]
fn perf_benchmark_scanner_and_cache_analysis() {
    use projmedic::core::scanner::MediaIndex;
    use std::time::Instant;

    let tmp = TempDir::new().expect("tempdir");
    let media_root = tmp.path().join("media");
    let cache_root = tmp.path().join("cache");

    // Create 3,000 synthetic media files across 30 subdirectories.
    for d in 0..30usize {
        let mdir = media_root.join(format!("day_{d:02}"));
        let cdir = cache_root.join(format!("bucket_{d:02}"));
        fs::create_dir_all(&mdir).expect("mdir");
        fs::create_dir_all(&cdir).expect("cdir");
        for f in 0..100usize {
            let idx = d * 100 + f;
            fs::write(mdir.join(format!("A001_C{idx:04}.mp4")), b"clipdata").expect("mfile");
            fs::write(
                cdir.join(format!("clip_{idx:04}.pek")),
                vec![0u8; (idx % 512) + 16],
            )
            .expect("cfile");
        }
    }

    let t0 = Instant::now();
    let index = MediaIndex::scan_directories(&[media_root.clone(), media_root.join("day_00")]);
    let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(index.len(), 3_000);

    let t1 = Instant::now();
    let cache_rep = analyze_media_cache(
        None,
        &CacheScanOptions {
            include_default_os_paths: false,
            custom_dirs: vec![cache_root],
            ..CacheScanOptions::default()
        },
    );
    let cache_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(cache_rep.total_files, 3_000);
    assert_eq!(cache_rep.largest_files.len(), 20);
    println!("BENCH projmedic scan_3k_files={scan_ms:.2}ms cache_3k_files={cache_ms:.2}ms");
}

#[test]
fn audit_hardening_camera_cards_xml_surgical_patching_and_windows_case_dups() {
    let tmp = TempDir::new().expect("tempdir");

    // Day-2 camera cards with identical camera folder layouts & filenames, different footage.
    let day2_sony = write_deterministic_file(
        &tmp.path().join("Day2Card/PRIVATE/M4ROOT/CLIP/C0001.MP4"),
        18_000,
        91,
    );
    let _day2_canon = write_deterministic_file(
        &tmp.path().join("Day2Canon/DCIM/100CANON/MVI_0001.MP4"),
        22_000,
        92,
    );
    let graded_replacement =
        write_deterministic_file(&tmp.path().join("Recovered/GradedShot.mov"), 16_000, 93);

    // Custom XML exercising:
    // - Sony Day-1 & Canon Day-1 clips without size/hash (must NOT auto-relink at High!)
    // - Nested <Effect><LUT><FilePath> before direct <FilePath Encoding="UTF-8" Version="1"/>
    // - Empty <ActualMediaFilePath/> without IsSynthetic (must surface as Offline, not Synthetic!)
    // - Two offline Windows paths differing only in case (must detect ExactPath duplicate!)
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>Sony Day1</Title>
    <ActualMediaFilePath>D:\Day1Card\PRIVATE\M4ROOT\CLIP\C0001.MP4</ActualMediaFilePath>
    <FilePath>D:\Day1Card\PRIVATE\M4ROOT\CLIP\C0001.MP4</FilePath>
  </Media>
  <Media ObjectID="2" ObjectUID="u-2">
    <Title>Canon Day1</Title>
    <ActualMediaFilePath>E:\Day1Canon\DCIM\100CANON\MVI_0001.MP4</ActualMediaFilePath>
    <FilePath>E:\Day1Canon\DCIM\100CANON\MVI_0001.MP4</FilePath>
  </Media>
  <Media ObjectID="3" ObjectUID="u-3">
    <Title>Graded With LUT</Title>
    <Effects><LUT><FilePath>/luts/Kodak2383.cube</FilePath></LUT></Effects>
    <ActualMediaFilePath>/missing/GradedShot.mov</ActualMediaFilePath>
    <FilePath Encoding="UTF-8" Version="1"/>
  </Media>
  <Media ObjectID="4" ObjectUID="u-4">
    <Title>Lost Empty Tag Clip</Title>
    <ActualMediaFilePath/>
  </Media>
  <Media ObjectID="5" ObjectUID="u-5">
    <Title>Win Case Dup A</Title>
    <ActualMediaFilePath>D:\Client\Footage\Interview.mp4</ActualMediaFilePath>
  </Media>
  <Media ObjectID="6" ObjectUID="u-6">
    <Title>Win Case Dup B</Title>
    <ActualMediaFilePath>d:\client\footage\INTERVIEW.MP4</ActualMediaFilePath>
  </Media>
</PremiereData>"#;

    let prproj = tmp.path().join("hardening.prproj");
    write_prproj(&prproj, xml, false);
    let project = load_project(&prproj).expect("load");
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: vec![tmp.path().to_path_buf()],
            include_cache: false,
            ..AnalyzeOptions::default()
        },
    )
    .expect("analyze");

    // 1. Day-2 camera cards must NEVER produce High/Exact automatic relink actions without size/hash.
    assert!(
        actions_from_report(&report, MatchConfidence::High).is_empty(),
        "unverified filename/camera-card matches must never auto-relink at High"
    );
    let sony = report
        .missing_media
        .iter()
        .find(|m| m.object_id == "1")
        .expect("sony");
    assert_eq!(
        sony.best_suggestion().expect("sony sugg").candidate_path,
        day2_sony
    );
    assert_eq!(
        sony.best_suggestion().expect("sony sugg").confidence,
        MatchConfidence::Low
    );

    // 2. Empty <ActualMediaFilePath/> clip is surfaced as Offline, NOT Synthetic.
    assert_eq!(report.summary.synthetic_media, 0);
    assert!(report.missing_media.iter().any(|m| m.object_id == "4"));

    // 3. Windows case-differing offline paths are caught as an ExactPath duplicate group.
    assert!(report.duplicates.iter().any(|g| {
        g.kind == DuplicateKind::ExactPath
            && g.entries.iter().any(|e| e.object_id == "5")
            && g.entries.iter().any(|e| e.object_id == "6")
    }));

    // 4. Surgical repair on ObjectID=3 preserves nested LUT <FilePath> and expands direct
    //    <FilePath Encoding="UTF-8" Version="1"/> without dropping its attributes.
    let repaired = tmp.path().join("hardening_repaired.prproj");
    let plan = build_repair_plan(
        &project,
        vec![projmedic::core::model::RelinkAction {
            object_id: "3".into(),
            original_path: "/missing/GradedShot.mov".into(),
            new_path: graded_replacement,
            confidence: MatchConfidence::Exact,
            reasons: Vec::new(),
        }],
        Some(repaired.clone()),
        None,
        false,
    )
    .expect("plan");
    let outcome = execute_repair(&project, &plan).expect("repair");
    assert!(outcome.verified_ok);

    let repaired_xml = fs::read_to_string(&repaired).expect("read repaired");
    assert!(
        repaired_xml.contains("<LUT><FilePath>/luts/Kodak2383.cube</FilePath></LUT>"),
        "nested LUT <FilePath> must remain untouched"
    );
    assert!(
        repaired_xml.contains(r#"<FilePath Encoding="UTF-8" Version="1">"#),
        "self-closing direct <FilePath> must retain its attributes when expanded"
    );
}
