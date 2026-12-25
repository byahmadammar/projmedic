use crate::core::model::{CacheCategory, DuplicateKind, Language, MatchConfidence, MatchReason};
use crate::core::path_utils::{format_bytes, format_bytes_ar};

/// Formats byte sizes according to the active language (`en` or `ar`).
pub fn fmt_bytes(bytes: u64, lang: Language) -> String {
    match lang {
        Language::En => format_bytes(bytes),
        Language::Ar => format_bytes_ar(bytes),
    }
}

/// Localized label for a [`MatchConfidence`] tier.
pub const fn confidence_label(conf: MatchConfidence, lang: Language) -> &'static str {
    match lang {
        Language::En => conf.label_en(),
        Language::Ar => conf.label_ar(),
    }
}

/// Localized label for a [`DuplicateKind`].
pub const fn duplicate_kind_label(kind: DuplicateKind, lang: Language) -> &'static str {
    match (kind, lang) {
        (DuplicateKind::ExactPath, Language::En) => "Exact Path Duplicate",
        (DuplicateKind::ExactPath, Language::Ar) => "تكرار نفس المسار",
        (DuplicateKind::IdenticalContent, Language::En) => "Identical Content (Hash Match)",
        (DuplicateKind::IdenticalContent, Language::Ar) => "محتوى مطابق تماماً (تطابق البصمة)",
        (DuplicateKind::SameFilename, Language::En) => "Same Filename Collision",
        (DuplicateKind::SameFilename, Language::Ar) => "تشابه اسم الملف",
    }
}

/// Localized label for a [`CacheCategory`].
pub const fn cache_category_label(cat: CacheCategory, lang: Language) -> &'static str {
    match (cat, lang) {
        (CacheCategory::ConformedAudio, Language::En) => "Conformed Audio (.cfa)",
        (CacheCategory::ConformedAudio, Language::Ar) => "صوت مهيأ (.cfa)",
        (CacheCategory::AudioPeaks, Language::En) => "Audio Peak Files (.pek)",
        (CacheCategory::AudioPeaks, Language::Ar) => "ملفات ذروة الصوت (.pek)",
        (CacheCategory::CacheDatabase, Language::En) => "Media Cache Database (.ims/.mcdb)",
        (CacheCategory::CacheDatabase, Language::Ar) => "قاعدة بيانات الكاش (.ims/.mcdb)",
        (CacheCategory::VideoPreviews, Language::En) => "Video Render Previews",
        (CacheCategory::VideoPreviews, Language::Ar) => "معاينات رندر الفيديو",
        (CacheCategory::AudioPreviews, Language::En) => "Audio Render Previews",
        (CacheCategory::AudioPreviews, Language::Ar) => "معاينات رندر الصوت",
        (CacheCategory::AutoSave, Language::En) => "Auto-Save Backups",
        (CacheCategory::AutoSave, Language::Ar) => "النسخ التلقائية (Auto-Save)",
        (CacheCategory::Other, Language::En) => "Other Cache Files",
        (CacheCategory::Other, Language::Ar) => "ملفات كاش أخرى",
    }
}

/// Localized human-readable description of a [`MatchReason`].
pub fn match_reason_label(reason: &MatchReason, lang: Language) -> String {
    match (reason, lang) {
        (MatchReason::PartialHashMatch, Language::En) => "Partial BLAKE3 hash".to_owned(),
        (MatchReason::PartialHashMatch, Language::Ar) => "بصمة جزئية BLAKE3".to_owned(),
        (MatchReason::ExactSizeMatch, Language::En) => "Exact file size".to_owned(),
        (MatchReason::ExactSizeMatch, Language::Ar) => "حجم الملف مطابق".to_owned(),
        (MatchReason::ExactFilename, Language::En) => "Exact filename".to_owned(),
        (MatchReason::ExactFilename, Language::Ar) => "اسم الملف مطابق".to_owned(),
        (MatchReason::CaseInsensitiveFilename, Language::En) => {
            "Filename match (case-insensitive)".to_owned()
        }
        (MatchReason::CaseInsensitiveFilename, Language::Ar) => {
            "تطابق الاسم (دون تمييز الأحرف)".to_owned()
        }
        (MatchReason::NormalizedStemMatch, Language::En) => "Stem / proxy match".to_owned(),
        (MatchReason::NormalizedStemMatch, Language::Ar) => "تطابق الجذر / البروكسي".to_owned(),
        (MatchReason::PathSuffixMatch { matched_segments }, Language::En) => {
            format!("Parent path ({matched_segments} folder(s))")
        }
        (MatchReason::PathSuffixMatch { matched_segments }, Language::Ar) => {
            format!("تشابه المسار ({matched_segments} مجلد)")
        }
        (MatchReason::CompatibleExtension, Language::En) => "Compatible media format".to_owned(),
        (MatchReason::CompatibleExtension, Language::Ar) => "صيغة وسائط متوافقة".to_owned(),
        (MatchReason::UniqueFilenameInSearch, Language::En) => "Unique name match".to_owned(),
        (MatchReason::UniqueFilenameInSearch, Language::Ar) => "اسم فريد في البحث".to_owned(),
    }
}

/// Joins a list of [`MatchReason`]s into a localized comma-separated summary.
pub fn join_reasons(reasons: &[MatchReason], lang: Language) -> String {
    let sep = match lang {
        Language::En => ", ",
        Language::Ar => "، ",
    };
    reasons
        .iter()
        .map(|r| match_reason_label(r, lang))
        .collect::<Vec<_>>()
        .join(sep)
}

/// Complete localized string table shared by reports and the egui GUI.
#[derive(Debug, Clone, Copy)]
pub struct Labels {
    pub app_title: &'static str,
    pub app_subtitle: &'static str,
    pub report_title: &'static str,
    pub generated_at: &'static str,
    pub project_file: &'static str,
    pub premiere_version: &'static str,
    pub project_format: &'static str,
    pub gzipped_xml: &'static str,
    pub plain_xml: &'static str,
    pub health_score: &'static str,
    pub summary_heading: &'static str,
    pub total_media: &'static str,
    pub online_media: &'static str,
    pub offline_media: &'static str,
    pub synthetic_media: &'static str,
    pub relink_suggestions: &'static str,
    pub high_confidence: &'static str,
    pub duplicate_groups: &'static str,
    pub duplicate_reclaimable: &'static str,
    pub unused_media: &'static str,
    pub unused_disk_size: &'static str,
    pub sequences: &'static str,
    pub bins: &'static str,
    pub online_footprint: &'static str,
    pub cache_total_size: &'static str,
    pub missing_heading: &'static str,
    pub no_missing_media: &'static str,
    pub duplicates_heading: &'static str,
    pub no_duplicates: &'static str,
    pub unused_heading: &'static str,
    pub no_unused_media: &'static str,
    pub cache_heading: &'static str,
    pub no_cache_found: &'static str,
    pub cache_locations: &'static str,
    pub cache_categories: &'static str,
    pub cache_largest_files: &'static str,
    pub cache_project_matched: &'static str,
    pub repair_heading: &'static str,
    pub repair_backup_path: &'static str,
    pub repair_output_path: &'static str,
    pub repair_verified: &'static str,
    pub repair_dry_run_badge: &'static str,
    pub col_media: &'static str,
    pub col_original_path: &'static str,
    pub col_suggested_path: &'static str,
    pub col_confidence: &'static str,
    pub col_reasons: &'static str,
    pub col_sequences: &'static str,
    pub col_bin: &'static str,
    pub col_status: &'static str,
    pub col_size: &'static str,
    pub col_location: &'static str,
    pub col_files: &'static str,
    pub col_category: &'static str,
    pub col_type: &'static str,
    pub col_reclaimable: &'static str,
    pub status_online: &'static str,
    pub status_offline: &'static str,
    pub status_not_found: &'static str,
    pub status_yes: &'static str,
    pub status_no: &'static str,
    pub no_suggestion: &'static str,
    pub nav_dashboard: &'static str,
    pub nav_missing: &'static str,
    pub nav_duplicates: &'static str,
    pub nav_unused: &'static str,
    pub nav_cache: &'static str,
    pub nav_repair: &'static str,
    pub btn_open_project: &'static str,
    pub btn_add_search_dir: &'static str,
    pub btn_add_cache_dir: &'static str,
    pub btn_load_fingerprint: &'static str,
    pub btn_save_fingerprint: &'static str,
    pub btn_analyze: &'static str,
    pub btn_select_high_conf: &'static str,
    pub btn_select_all_suggested: &'static str,
    pub btn_clear_selection: &'static str,
    pub btn_browse_manual: &'static str,
    pub btn_dry_run_repair: &'static str,
    pub btn_apply_repair: &'static str,
    pub btn_export_html: &'static str,
    pub btn_export_md: &'static str,
    pub btn_export_json: &'static str,
    pub btn_remove: &'static str,
    pub btn_clear: &'static str,
    pub search_dirs_label: &'static str,
    pub cache_dirs_label: &'static str,
    pub filter_placeholder: &'static str,
    pub drop_hint: &'static str,
    pub busy_analyzing: &'static str,
    pub busy_repairing: &'static str,
    pub dark_theme: &'static str,
    pub light_theme: &'static str,
    pub include_os_cache: &'static str,
    pub safe_copy_notice: &'static str,
    pub selected_for_repair: &'static str,
    pub custom_path_label: &'static str,
}

impl Labels {
    pub const fn for_lang(lang: Language) -> Self {
        match lang {
            Language::En => EN_LABELS,
            Language::Ar => AR_LABELS,
        }
    }
}

const EN_LABELS: Labels = Labels {
    app_title: "ProjMedic",
    app_subtitle: "Offline Adobe Premiere Pro (.prproj) Inspector & Safe Relink Tool",
    report_title: "ProjMedic — Premiere Pro Project Diagnostics Report",
    generated_at: "Generated",
    project_file: "Project File",
    premiere_version: "Premiere Format",
    project_format: "Storage",
    gzipped_xml: "Gzipped XML (.prproj)",
    plain_xml: "Uncompressed XML",
    health_score: "Project Health",
    summary_heading: "Executive Summary",
    total_media: "Total Media Assets",
    online_media: "Online Media",
    offline_media: "Missing / Offline",
    synthetic_media: "Synthetic Items",
    relink_suggestions: "With Relink Suggestions",
    high_confidence: "High / Exact Confidence",
    duplicate_groups: "Duplicate Groups",
    duplicate_reclaimable: "Reclaimable Duplicate Space",
    unused_media: "Unused Media Clips",
    unused_disk_size: "Unused Online Footprint",
    sequences: "Sequences",
    bins: "Project Bins",
    online_footprint: "Online Media Size",
    cache_total_size: "Media Cache Size",
    missing_heading: "Missing / Offline Media & Smart Relink Suggestions",
    no_missing_media: "All project media files are online. No offline assets detected.",
    duplicates_heading: "Duplicate Media Report",
    no_duplicates: "No duplicate media entries or identical duplicate files detected.",
    unused_heading: "Unused Media Report",
    no_unused_media: "Every imported media asset is used in at least one sequence.",
    cache_heading: "Media Cache Size Report",
    no_cache_found: "No Adobe Premiere Pro media cache files were found in the scanned paths.",
    cache_locations: "Scanned Cache Locations",
    cache_categories: "Cache Breakdown by Type",
    cache_largest_files: "Largest Cache Files",
    cache_project_matched: "Matched to This Project",
    repair_heading: "Safe Non-Destructive Repair Audit",
    repair_backup_path: "Verified Backup Copy",
    repair_output_path: "Repaired Project Copy",
    repair_verified: "Post-Write Verification",
    repair_dry_run_badge: "DRY RUN (No files written)",
    col_media: "Media / Clip",
    col_original_path: "Original Path",
    col_suggested_path: "Suggested Relink Path",
    col_confidence: "Confidence",
    col_reasons: "Match Signals",
    col_sequences: "Sequences",
    col_bin: "Bin",
    col_status: "Status",
    col_size: "Size",
    col_location: "Location",
    col_files: "Files",
    col_category: "Category",
    col_type: "Type",
    col_reclaimable: "Reclaimable",
    status_online: "Online",
    status_offline: "Offline",
    status_not_found: "Not found",
    status_yes: "Verified OK",
    status_no: "Failed",
    no_suggestion: "No suggestion found",
    nav_dashboard: "Dashboard",
    nav_missing: "Missing & Relink",
    nav_duplicates: "Duplicates",
    nav_unused: "Unused Media",
    nav_cache: "Media Cache",
    nav_repair: "Repair & Reports",
    btn_open_project: "Open .prproj",
    btn_add_search_dir: "Add Search Folder",
    btn_add_cache_dir: "Add Cache Folder",
    btn_load_fingerprint: "Load Fingerprint",
    btn_save_fingerprint: "Save Fingerprint",
    btn_analyze: "Analyze Project",
    btn_select_high_conf: "Select High Confidence",
    btn_select_all_suggested: "Select All Suggested",
    btn_clear_selection: "Clear Selection",
    btn_browse_manual: "Browse...",
    btn_dry_run_repair: "Preview Dry-Run",
    btn_apply_repair: "Repair & Save Safe Copy",
    btn_export_html: "Export HTML Report",
    btn_export_md: "Export Markdown Report",
    btn_export_json: "Export JSON",
    btn_remove: "Remove",
    btn_clear: "Clear",
    search_dirs_label: "Relink Search Folders",
    cache_dirs_label: "Extra Cache Folders",
    filter_placeholder: "Filter by filename or path...",
    drop_hint: "Drag and drop a .prproj file or media folder here, or click Open .prproj",
    busy_analyzing: "Analyzing Premiere Pro project and indexing media...",
    busy_repairing: "Creating verified backup and writing repaired .prproj copy...",
    dark_theme: "Dark",
    light_theme: "Light",
    include_os_cache: "Scan default OS Adobe cache folders",
    safe_copy_notice: "Non-destructive mode: the original .prproj file is never overwritten. A verified BLAKE3 backup and a separate *_repaired.prproj copy are written.",
    selected_for_repair: "Selected relinks",
    custom_path_label: "Manual override",
};

const AR_LABELS: Labels = Labels {
    app_title: "ProjMedic",
    app_subtitle: "فحص وإصلاح مشاريع أدوبي بريمير برو (.prproj) دون فتح البرنامج",
    report_title: "ProjMedic — تقرير فحص مشروع أدوبي بريمير برو",
    generated_at: "تاريخ التقرير",
    project_file: "ملف المشروع",
    premiere_version: "إصدار المشروع",
    project_format: "تنسيق التخزين",
    gzipped_xml: "ملف XML مضغوط بـ Gzip (.prproj)",
    plain_xml: "ملف XML غير مضغوط",
    health_score: "صحة المشروع",
    summary_heading: "ملخص الفحص",
    total_media: "إجمالي ملفات الوسائط",
    online_media: "وسائط متصلة",
    offline_media: "وسائط مفقودة / غير متصلة",
    synthetic_media: "عناصر مولّدة (Synthetic)",
    relink_suggestions: "لها اقتراحات إعادة ربط",
    high_confidence: "اقتراحات عالية / تامة الثقة",
    duplicate_groups: "مجموعات التكرار",
    duplicate_reclaimable: "المساحة القابلة للاسترداد من التكرار",
    unused_media: "وسائط غير مستخدمة",
    unused_disk_size: "حجم الوسائط غير المستخدمة",
    sequences: "التسلسلات (Sequences)",
    bins: "المجلدات (Bins)",
    online_footprint: "حجم الوسائط المتصلة",
    cache_total_size: "حجم ذاكرة التخزين المؤقت (Cache)",
    missing_heading: "الوسائط المفقودة واقتراحات إعادة الربط الذكي",
    no_missing_media: "جميع ملفات الوسائط متصلة وسليمة. لا توجد ملفات مفقودة.",
    duplicates_heading: "تقرير الوسائط المكررة",
    no_duplicates: "لم يتم العثور على أي ملفات أو روابط وسائط مكررة.",
    unused_heading: "تقرير الوسائط غير المستخدمة",
    no_unused_media: "جميع ملفات الوسائط المستوردة مستخدمة في تسلسل واحد على الأقل.",
    cache_heading: "تقرير حجم ذاكرة التخزين المؤقت للوسائط (Media Cache)",
    no_cache_found: "لم يتم العثور على ملفات كاش لأدوبي بريمير في المسارات المفحوصة.",
    cache_locations: "مواقع الكاش المفحوصة",
    cache_categories: "توزيع الكاش حسب النوع",
    cache_largest_files: "أكبر ملفات الكاش",
    cache_project_matched: "المرتبط بهذا المشروع",
    repair_heading: "سجل الإصلاح الآمن غير المتلف",
    repair_backup_path: "النسخة الاحتياطية الموثّقة",
    repair_output_path: "نسخة المشروع المُصلَحة",
    repair_verified: "التحقق بعد الكتابة",
    repair_dry_run_badge: "معاينة تجريبية (لم تُكتب أي ملفات)",
    col_media: "الوسيط / المقطع",
    col_original_path: "المسار الأصلي",
    col_suggested_path: "المسار المقترح لإعادة الربط",
    col_confidence: "درجة الثقة",
    col_reasons: "إشارات التطابق",
    col_sequences: "التسلسلات",
    col_bin: "المجلد",
    col_status: "الحالة",
    col_size: "الحجم",
    col_location: "الموقع",
    col_files: "الملفات",
    col_category: "الفئة",
    col_type: "النوع",
    col_reclaimable: "قابل للاسترداد",
    status_online: "متصل",
    status_offline: "مفقود",
    status_not_found: "غير موجود",
    status_yes: "تم التحقق بنجاح",
    status_no: "فشل التحقق",
    no_suggestion: "لا يوجد اقتراح",
    nav_dashboard: "لوحة الملخص",
    nav_missing: "المفقودة وإعادة الربط",
    nav_duplicates: "الملفات المكررة",
    nav_unused: "غير المستخدمة",
    nav_cache: "ذاكرة الكاش",
    nav_repair: "الإصلاح والتقارير",
    btn_open_project: "فتح ملف .prproj",
    btn_add_search_dir: "إضافة مجلد بحث",
    btn_add_cache_dir: "إضافة مجلد كاش",
    btn_load_fingerprint: "تحميل بصمة المشروع",
    btn_save_fingerprint: "حفظ بصمة المشروع",
    btn_analyze: "فحص المشروع",
    btn_select_high_conf: "تحديد عالية الثقة",
    btn_select_all_suggested: "تحديد كل المقترحات",
    btn_clear_selection: "إلغاء التحديد",
    btn_browse_manual: "استعراض...",
    btn_dry_run_repair: "معاينة قبل الإصلاح",
    btn_apply_repair: "إصلاح وحفظ نسخة آمنة",
    btn_export_html: "تصدير تقرير HTML",
    btn_export_md: "تصدير تقرير Markdown",
    btn_export_json: "تصدير JSON",
    btn_remove: "إزالة",
    btn_clear: "مسح",
    search_dirs_label: "مجلدات البحث لإعادة الربط",
    cache_dirs_label: "مجلدات كاش إضافية",
    filter_placeholder: "تصفية بالاسم أو المسار...",
    drop_hint: "اسحب وأفلت ملف .prproj أو مجلد وسائط هنا، أو اضغط فتح ملف .prproj",
    busy_analyzing: "جاري فحص مشروع بريمير وفهرسة ملفات الوسائط...",
    busy_repairing: "جاري إنشاء نسخة احتياطية موثقة وكتابة نسخة المشروع المُصلحة...",
    dark_theme: "داكن",
    light_theme: "فاتح",
    include_os_cache: "فحص مجلدات كاش أدوبي الافتراضية في النظام",
    safe_copy_notice: "وضع آمن غير متلف: لا يتم تعديل ملف .prproj الأصلي أبداً. يتم إنشاء نسخة احتياطية موثّقة بـ BLAKE3 وملف جديد باسم *_repaired.prproj.",
    selected_for_repair: "المحدد لإعادة الربط",
    custom_path_label: "اختيار يدوي",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_en_and_ar_labels_are_non_empty() {
        let en = Labels::for_lang(Language::En);
        let ar = Labels::for_lang(Language::Ar);
        assert_ne!(en.report_title, "");
        assert_ne!(ar.report_title, "");
        assert_ne!(en.safe_copy_notice, "");
        assert_ne!(ar.safe_copy_notice, "");

        for conf in [
            MatchConfidence::Exact,
            MatchConfidence::High,
            MatchConfidence::Medium,
            MatchConfidence::Low,
        ] {
            assert_ne!(confidence_label(conf, Language::En), "");
            assert_ne!(confidence_label(conf, Language::Ar), "");
        }

        for cat in [
            CacheCategory::ConformedAudio,
            CacheCategory::AudioPeaks,
            CacheCategory::CacheDatabase,
            CacheCategory::VideoPreviews,
            CacheCategory::AudioPreviews,
            CacheCategory::AutoSave,
            CacheCategory::Other,
        ] {
            assert_ne!(cache_category_label(cat, Language::En), "");
            assert_ne!(cache_category_label(cat, Language::Ar), "");
        }
    }
}
