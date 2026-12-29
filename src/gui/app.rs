use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{FontFamily, FontId, ProgressBar, ScrollArea, Stroke, TextEdit, Ui, vec2};

use crate::core::analyzer::AnalyzeOptions;
use crate::core::model::{
    AnalysisReport, AnalyzedMediaItem, Language, MatchConfidence, PremiereProject, RelinkAction,
    RepairOutcome,
};
use crate::core::repair::{default_output_path, ensure_not_same_file, write_atomic_text_file};
use crate::core::sanitize::{
    sanitize_display_path, sanitize_display_text, sanitize_multiline_text,
};
use crate::gui::rtl;
use crate::gui::theme::{Palette, apply_theme, banner_frame, card_frame, subtle_frame};
use crate::gui::worker::{BackgroundWorker, WorkerRequest, WorkerResponse};
use crate::report::html::render_html;
use crate::report::i18n::{
    Labels, cache_category_label, confidence_label, duplicate_kind_label, fmt_bytes, join_reasons,
};
use crate::report::markdown::render_markdown;

/// Launch parameters for starting the `ProjMedic` GUI.
#[derive(Debug, Clone, Default)]
pub struct GuiLaunchConfig {
    pub initial_project: Option<PathBuf>,
    pub initial_search_dirs: Vec<PathBuf>,
    pub initial_language: Language,
    pub initial_dark_mode: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveTab {
    Dashboard,
    Missing,
    Duplicates,
    Unused,
    Cache,
    Repair,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BusyKind {
    Analyzing,
    Repairing,
    Fingerprinting,
}

/// Main `ProjMedic` egui application state.
pub struct ProjMedicApp {
    language: Language,
    dark_mode: bool,
    active_tab: ActiveTab,

    project_path: Option<PathBuf>,
    search_dirs: Vec<PathBuf>,
    cache_dirs: Vec<PathBuf>,
    include_os_cache: bool,
    fingerprint_path: Option<PathBuf>,

    project: Option<Arc<PremiereProject>>,
    report: Option<Arc<AnalysisReport>>,
    last_repair: Option<RepairOutcome>,

    /// Selected missing-media `object_id`s to include in the repair copy.
    selected_relinks: BTreeSet<String>,
    /// Chosen suggestion index per `object_id` (defaults to 0 = highest-ranked suggestion).
    chosen_suggestion_idx: BTreeMap<String, usize>,
    /// Optional manual file override per `object_id` chosen via file dialog.
    manual_overrides: BTreeMap<String, PathBuf>,

    /// Optional custom output path string for repaired `.prproj` copy.
    custom_output_path: String,
    /// Optional custom backup directory.
    custom_backup_dir: String,

    filter_query: String,
    duplicates_filter: String,
    unused_filter: String,
    latest_analyze_id: u64,
    busy: Option<(u64, BusyKind)>,
    status_message: Option<(String, bool)>, // (sanitized message, is_error)
    worker: BackgroundWorker,
}

impl ProjMedicApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: GuiLaunchConfig) -> Self {
        Self::new_with_ctx(&cc.egui_ctx, config)
    }

    pub(crate) fn new_with_ctx(ctx: &egui::Context, config: GuiLaunchConfig) -> Self {
        let dark_mode = config.initial_dark_mode;
        apply_theme(ctx, dark_mode);

        let worker = BackgroundWorker::spawn(ctx.clone());
        let mut app = Self {
            language: config.initial_language,
            dark_mode,
            active_tab: ActiveTab::Dashboard,
            project_path: config.initial_project,
            search_dirs: config.initial_search_dirs,
            cache_dirs: Vec::new(),
            include_os_cache: true,
            fingerprint_path: None,
            project: None,
            report: None,
            last_repair: None,
            selected_relinks: BTreeSet::new(),
            chosen_suggestion_idx: BTreeMap::new(),
            manual_overrides: BTreeMap::new(),
            custom_output_path: String::new(),
            custom_backup_dir: String::new(),
            filter_query: String::new(),
            duplicates_filter: String::new(),
            unused_filter: String::new(),
            latest_analyze_id: 0,
            busy: None,
            status_message: None,
            worker,
        };

        if let Some(ref p) = app.project_path {
            app.custom_output_path = default_output_path(p).display().to_string();
            app.trigger_analyze();
        }

        app
    }

    fn open_project(&mut self, path: PathBuf) {
        let changed = self.project_path.as_ref() != Some(&path);
        self.custom_output_path = default_output_path(&path).display().to_string();
        self.project_path = Some(path);
        if changed {
            self.last_repair = None;
            self.selected_relinks.clear();
            self.chosen_suggestion_idx.clear();
            self.manual_overrides.clear();
            self.filter_query.clear();
            self.duplicates_filter.clear();
            self.unused_filter.clear();
            self.active_tab = ActiveTab::Dashboard;
        }
        self.trigger_analyze();
    }

    fn trigger_analyze(&mut self) {
        let Some(ref project_path) = self.project_path else {
            return;
        };
        let request_id = self.worker.next_request_id();
        self.latest_analyze_id = request_id;
        self.busy = Some((request_id, BusyKind::Analyzing));
        self.status_message = None;
        self.worker.send(WorkerRequest::Analyze {
            request_id,
            project_path: project_path.clone(),
            options: AnalyzeOptions {
                search_dirs: self.search_dirs.clone(),
                cache_dirs: self.cache_dirs.clone(),
                include_cache: true,
                include_default_cache_paths: self.include_os_cache,
                fingerprint_path: self.fingerprint_path.clone(),
                max_suggestions: 5,
                compute_online_hashes: true,
                ..AnalyzeOptions::default()
            },
        });
    }

    fn trigger_repair(&mut self, dry_run: bool) {
        let Some(project) = self.project.as_ref().map(Arc::clone) else {
            return;
        };
        if !dry_run && self.is_output_path_unsafe() {
            let l = Labels::for_lang(self.language);
            self.status_message = Some((l.overwrite_guard_warning.to_owned(), true));
            return;
        }
        let actions = self.collect_selected_actions();
        let output_path = self.parsed_custom_output_path();
        let backup_dir = {
            let trimmed = self.custom_backup_dir.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        };

        let request_id = self.worker.next_request_id();
        self.busy = Some((request_id, BusyKind::Repairing));
        self.status_message = None;
        self.worker.send(WorkerRequest::Repair {
            request_id,
            project,
            actions,
            output_path,
            backup_dir,
            dry_run,
        });
    }

    fn parsed_custom_output_path(&self) -> Option<PathBuf> {
        let trimmed = self.custom_output_path.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    }

    /// Returns `true` when the configured output path resolves to the loaded source `.prproj`.
    pub(crate) fn is_output_path_unsafe(&self) -> bool {
        let Some(ref proj) = self.project else {
            return false;
        };
        let candidate = self
            .parsed_custom_output_path()
            .unwrap_or_else(|| default_output_path(&proj.source_path));
        ensure_not_same_file(&proj.source_path, &candidate).is_err()
    }

    pub(crate) fn clear_manual_override(&mut self, object_id: &str) {
        self.manual_overrides.remove(object_id);
        let has_suggestions = self.report.as_ref().is_some_and(|r| {
            r.missing_media
                .iter()
                .find(|m| m.object_id == object_id)
                .is_some_and(|m| !m.suggestions.is_empty())
        });
        if !has_suggestions {
            self.selected_relinks.remove(object_id);
        }
    }

    fn collect_selected_actions(&self) -> Vec<RelinkAction> {
        let Some(ref report) = self.report else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        for item in &report.missing_media {
            if !self.selected_relinks.contains(&item.object_id) {
                continue;
            }
            if let Some(manual_path) = self.manual_overrides.get(&item.object_id) {
                actions.push(RelinkAction {
                    object_id: item.object_id.clone(),
                    original_path: item.original_path.clone(),
                    new_path: manual_path.clone(),
                    confidence: MatchConfidence::Exact,
                    reasons: Vec::new(),
                });
            } else {
                let idx = self
                    .chosen_suggestion_idx
                    .get(&item.object_id)
                    .copied()
                    .unwrap_or(0);
                if let Some(sugg) = item.suggestions.get(idx) {
                    actions.push(RelinkAction {
                        object_id: item.object_id.clone(),
                        original_path: item.original_path.clone(),
                        new_path: sugg.candidate_path.clone(),
                        confidence: sugg.confidence,
                        reasons: sugg.reasons.clone(),
                    });
                }
            }
        }
        actions
    }

    fn select_by_confidence(&mut self, min_conf: MatchConfidence) {
        self.selected_relinks.clear();
        if let Some(ref report) = self.report {
            for item in &report.missing_media {
                if self.manual_overrides.contains_key(&item.object_id) {
                    self.selected_relinks.insert(item.object_id.clone());
                    continue;
                }
                let idx = self
                    .chosen_suggestion_idx
                    .get(&item.object_id)
                    .copied()
                    .unwrap_or(0);
                if let Some(sugg) = item.suggestions.get(idx)
                    && sugg.confidence >= min_conf
                {
                    self.selected_relinks.insert(item.object_id.clone());
                }
            }
        }
    }

    fn poll_worker(&mut self) {
        while let Some(resp) = self.worker.try_recv() {
            self.apply_worker_response(resp);
        }
    }

    pub(crate) fn apply_worker_response(&mut self, resp: WorkerResponse) {
        let resp_id = resp.request_id();
        if self.busy.as_ref().is_some_and(|(id, _)| *id == resp_id) {
            self.busy = None;
        }
        match resp {
            WorkerResponse::Analyzed { request_id, result } => {
                // Never allow a stale Analyze response to clobber a newer project/options run.
                if request_id != self.latest_analyze_id {
                    return;
                }
                match result {
                    Ok((proj, report)) => {
                        let same_source = self
                            .project
                            .as_ref()
                            .is_some_and(|prev| prev.source_path == proj.source_path);
                        if !same_source {
                            self.last_repair = None;
                        }
                        self.custom_output_path =
                            default_output_path(&proj.source_path).display().to_string();
                        self.project = Some(proj);
                        self.report = Some(report);
                        self.chosen_suggestion_idx.clear();
                        self.manual_overrides.clear();
                        self.select_by_confidence(MatchConfidence::High);
                        self.status_message = Some((
                            match self.language {
                                Language::En => "Project analysis completed.".to_owned(),
                                Language::Ar => "تم فحص المشروع بنجاح.".to_owned(),
                            },
                            false,
                        ));
                    }
                    Err(err) => {
                        self.status_message = Some((sanitize_multiline_text(&err), true));
                    }
                }
            }
            WorkerResponse::Repaired {
                result: Ok(outcome),
                ..
            } => {
                let safe_out = sanitize_display_path(&outcome.output_path);
                let msg = if outcome.dry_run {
                    match self.language {
                        Language::En => format!(
                            "Dry-run verified: {} relinks ready ({} XML tags).",
                            outcome.applied_actions.len(),
                            outcome.xml_tags_updated
                        ),
                        Language::Ar => format!(
                            "تمت المعاينة التجريبية: {} عملية إعادة ربط جاهزة ({} وسم XML).",
                            outcome.applied_actions.len(),
                            outcome.xml_tags_updated
                        ),
                    }
                } else {
                    match self.language {
                        Language::En => format!("Repaired copy written and verified: {safe_out}"),
                        Language::Ar => {
                            format!("تم حفظ النسخة المُصلحة والتحقق منها بنجاح: {safe_out}")
                        }
                    }
                };
                self.last_repair = Some(outcome);
                self.status_message = Some((msg, false));
            }
            WorkerResponse::FingerprintSaved {
                result: Ok((path, count)),
                ..
            } => {
                let safe_path = sanitize_display_path(&path);
                let msg = match self.language {
                    Language::En => format!("Saved {count} media fingerprints to {safe_path}"),
                    Language::Ar => format!("تم حفظ {count} بصمة وسائط في {safe_path}"),
                };
                self.status_message = Some((msg, false));
            }
            WorkerResponse::Repaired {
                result: Err(err), ..
            }
            | WorkerResponse::FingerprintSaved {
                result: Err(err), ..
            } => {
                self.status_message = Some((sanitize_multiline_text(&err), true));
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut new_project: Option<PathBuf> = None;
        let mut added_dir = false;
        let mut ignored_any = false;

        for file in dropped {
            let path = file.path().to_path_buf();
            if path.as_os_str().is_empty() {
                continue;
            }
            if path.is_dir() {
                if !self.search_dirs.contains(&path) {
                    self.search_dirs.push(path);
                    added_dir = true;
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("prproj") || e.eq_ignore_ascii_case("xml"))
            {
                new_project = Some(path);
            } else {
                ignored_any = true;
            }
        }

        if let Some(proj) = new_project {
            self.open_project(proj);
        } else if added_dir && self.project_path.is_some() {
            self.trigger_analyze();
        } else if ignored_any && !added_dir {
            let l = Labels::for_lang(self.language);
            self.status_message = Some((l.drop_unsupported_notice.to_owned(), true));
        }
    }

    fn export_report_dialog(&mut self, format: ExportFormat) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let (ext, filter_name) = match format {
            ExportFormat::Html => ("html", "HTML Report"),
            ExportFormat::Markdown => ("md", "Markdown Report"),
            ExportFormat::Json => ("json", "JSON Report"),
        };
        let default_name = self
            .project_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(
                || format!("projmedic_report.{ext}"),
                |s| {
                    format!(
                        "{}_report.{ext}",
                        sanitize_display_text(&s.to_string_lossy())
                    )
                },
            );

        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(default_name)
            .add_filter(filter_name, &[ext])
            .save_file()
        {
            let res = export_report_to_path(
                self.project_path.as_deref(),
                &report,
                self.last_repair.as_ref(),
                self.language,
                format,
                &path,
            );
            match res {
                Ok(()) => {
                    let safe_path = sanitize_display_path(&path);
                    let msg = match self.language {
                        Language::En => format!("Exported report to {safe_path}"),
                        Language::Ar => format!("تم تصدير التقرير إلى {safe_path}"),
                    };
                    self.status_message = Some((msg, false));
                }
                Err(err) => {
                    self.status_message = Some((sanitize_multiline_text(&err), true));
                }
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut Ui, palette: Palette) {
        let l = Labels::for_lang(self.language);
        let rtl_mode = self.language.is_rtl();

        egui::Panel::top("projmedic_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0, palette.border))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                rtl::row(ui, rtl_mode, |ui| {
                    rtl::colored_inline(ui, l.app_title, rtl_mode, 17.5, palette.accent);

                    if let Some(ref p) = self.project_path {
                        ui.add_space(6.0);
                        rtl::colored_inline(ui, "|", false, 14.0, palette.border_strong);
                        ui.add_space(6.0);
                        let file_name = p.file_name().map_or_else(
                            || sanitize_display_path(p),
                            |n| sanitize_display_text(&n.to_string_lossy()),
                        );
                        rtl::path_label_truncated(ui, &file_name, 34, palette.ink)
                            .on_hover_text(sanitize_display_path(p));
                    }

                    ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                        // Instant Language Toggle (EN <-> العربية)
                        let lang_btn_label = match self.language {
                            Language::En => "العربية",
                            Language::Ar => "English",
                        };
                        if rtl::button(ui, lang_btn_label, !rtl_mode).clicked() {
                            self.language = match self.language {
                                Language::En => Language::Ar,
                                Language::Ar => Language::En,
                            };
                        }

                        // True Light / Dark Theme Toggle
                        let theme_lbl = if self.dark_mode {
                            l.light_theme
                        } else {
                            l.dark_theme
                        };
                        if rtl::button(ui, theme_lbl, rtl_mode).clicked() {
                            self.dark_mode = !self.dark_mode;
                            apply_theme(ui.ctx(), self.dark_mode);
                        }

                        // Analyze Button
                        let can_analyze = self.project_path.is_some() && self.busy.is_none();
                        if rtl::filled_button(
                            ui,
                            can_analyze,
                            l.btn_analyze,
                            rtl_mode,
                            palette.accent_button,
                            palette.on_accent,
                        )
                        .clicked()
                        {
                            self.trigger_analyze();
                        }

                        // Open .prproj Button
                        if ui
                            .add_enabled(
                                self.busy.is_none(),
                                egui::Button::new(rtl::bidi_layout_job(
                                    l.btn_open_project,
                                    rtl_mode,
                                    egui::TextStyle::Button.resolve(ui.style()),
                                    palette.ink,
                                )),
                            )
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .add_filter("Premiere Pro Project", &["prproj", "xml"])
                                .pick_file()
                        {
                            self.open_project(path);
                        }
                    });
                });
            });
    }

    fn render_sidebar(&mut self, ui: &mut Ui, palette: Palette) {
        let rtl_mode = self.language.is_rtl();
        let panel = if rtl_mode {
            egui::Panel::right("projmedic_sidebar")
        } else {
            egui::Panel::left("projmedic_sidebar")
        };

        panel
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0, palette.border))
                    .inner_margin(egui::Margin::same(12)),
            )
            .resizable(true)
            .default_size(264.0)
            .min_size(228.0)
            .max_size(340.0)
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                        self.render_sidebar_contents(ui, palette, rtl_mode);
                    });
                });
            });
    }

    fn render_sidebar_contents(&mut self, ui: &mut Ui, palette: Palette, rtl_mode: bool) {
        let l = Labels::for_lang(self.language);
        let has_report = self.report.is_some();
        let is_idle = self.busy.is_none();

        let missing_cnt = self.report.as_ref().map(|r| r.summary.offline_media);
        let dup_cnt = self.report.as_ref().map(|r| r.summary.duplicate_groups);
        let unused_cnt = self.report.as_ref().map(|r| r.summary.unused_media);

        rtl::colored(ui, l.nav_section_views, rtl_mode, 11.0, palette.muted);
        ui.add_space(2.0);

        let nav_items: [(ActiveTab, &str, Option<usize>, bool); 6] = [
            (ActiveTab::Dashboard, l.nav_dashboard, None, true),
            (ActiveTab::Missing, l.nav_missing, missing_cnt, has_report),
            (ActiveTab::Duplicates, l.nav_duplicates, dup_cnt, has_report),
            (ActiveTab::Unused, l.nav_unused, unused_cnt, has_report),
            (ActiveTab::Cache, l.nav_cache, None, has_report),
            (ActiveTab::Repair, l.nav_repair, None, has_report),
        ];

        for (tab, label_text, count, enabled) in nav_items {
            let selected = self.active_tab == tab;
            let resp = rtl::nav_item(ui, selected, enabled, label_text, count, rtl_mode, palette);
            if resp.clicked() {
                self.active_tab = tab;
            } else if !enabled {
                resp.on_disabled_hover_text(l.tab_requires_project);
            }
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        // Search Directories
        rtl::strong(ui, l.search_dirs_label, rtl_mode);
        ui.add_space(2.0);
        if ui
            .add_enabled(
                is_idle,
                egui::Button::new(rtl::bidi_layout_job(
                    l.btn_add_search_dir,
                    rtl_mode,
                    egui::TextStyle::Button.resolve(ui.style()),
                    palette.ink,
                )),
            )
            .clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
            && !self.search_dirs.contains(&dir)
        {
            self.search_dirs.push(dir);
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }

        let mut remove_search_idx = None;
        for (idx, dir) in self.search_dirs.iter().enumerate() {
            rtl::row(ui, rtl_mode, |ui| {
                if ui
                    .add_enabled(is_idle, egui::Button::new("×").small())
                    .clicked()
                {
                    remove_search_idx = Some(idx);
                }
                rtl::path_label_truncated(ui, &dir.display().to_string(), 26, palette.path);
            });
        }
        if let Some(idx) = remove_search_idx {
            self.search_dirs.remove(idx);
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        // Cache Directories
        rtl::strong(ui, l.cache_dirs_label, rtl_mode);
        ui.add_space(2.0);
        if rtl::checkbox(
            ui,
            &mut self.include_os_cache,
            l.include_os_cache,
            rtl_mode,
            palette.muted,
        ) && self.project_path.is_some()
            && is_idle
        {
            self.trigger_analyze();
        }
        ui.add_space(2.0);
        if ui
            .add_enabled(
                is_idle,
                egui::Button::new(rtl::bidi_layout_job(
                    l.btn_add_cache_dir,
                    rtl_mode,
                    egui::TextStyle::Button.resolve(ui.style()),
                    palette.ink,
                )),
            )
            .clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
            && !self.cache_dirs.contains(&dir)
        {
            self.cache_dirs.push(dir);
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }
        let mut remove_cache_idx = None;
        for (idx, dir) in self.cache_dirs.iter().enumerate() {
            rtl::row(ui, rtl_mode, |ui| {
                if ui
                    .add_enabled(is_idle, egui::Button::new("×").small())
                    .clicked()
                {
                    remove_cache_idx = Some(idx);
                }
                rtl::path_label_truncated(ui, &dir.display().to_string(), 26, palette.muted);
            });
        }
        if let Some(idx) = remove_cache_idx {
            self.cache_dirs.remove(idx);
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        // Fingerprint Controls
        rtl::colored(ui, l.nav_section_fingerprint, rtl_mode, 11.0, palette.muted);
        ui.add_space(2.0);
        if ui
            .add_enabled(
                is_idle,
                egui::Button::new(rtl::bidi_layout_job(
                    l.btn_load_fingerprint,
                    rtl_mode,
                    egui::TextStyle::Button.resolve(ui.style()),
                    palette.ink,
                )),
            )
            .clicked()
            && let Some(fp) = rfd::FileDialog::new()
                .add_filter("ProjMedic Fingerprint", &["json"])
                .pick_file()
        {
            self.fingerprint_path = Some(fp);
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }
        let mut remove_fingerprint = false;
        if let Some(ref fp) = self.fingerprint_path {
            rtl::row(ui, rtl_mode, |ui| {
                if ui
                    .add_enabled(is_idle, egui::Button::new("×").small())
                    .clicked()
                {
                    remove_fingerprint = true;
                }
                rtl::path_label_truncated(ui, &fp.display().to_string(), 26, palette.ok);
            });
        }
        if remove_fingerprint {
            self.fingerprint_path = None;
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }

        if let Some(proj) = self.project.as_ref().map(Arc::clone)
            && ui
                .add_enabled(
                    is_idle,
                    egui::Button::new(rtl::bidi_layout_job(
                        l.btn_save_fingerprint,
                        rtl_mode,
                        egui::TextStyle::Button.resolve(ui.style()),
                        palette.ink,
                    )),
                )
                .clicked()
            && let Some(save_path) = rfd::FileDialog::new()
                .set_file_name("project.projmedic.json")
                .add_filter("JSON", &["json"])
                .save_file()
        {
            if let Err(err) = ensure_not_same_file(&proj.source_path, &save_path) {
                self.status_message = Some((sanitize_multiline_text(&err.to_string()), true));
            } else {
                let request_id = self.worker.next_request_id();
                self.busy = Some((request_id, BusyKind::Fingerprinting));
                self.status_message = None;
                self.worker.send(WorkerRequest::SaveFingerprint {
                    request_id,
                    project: proj,
                    output_path: save_path,
                });
            }
        }
    }

    fn render_central(&mut self, ui: &mut Ui, palette: Palette) {
        let rtl_mode = self.language.is_rtl();
        let l = Labels::for_lang(self.language);
        let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_canvas)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ui, |ui| {
                // Drag-and-drop hover cue
                if hovering_files {
                    banner_frame(palette.accent_tint, palette.accent).show(ui, |ui| {
                        rtl::row(ui, rtl_mode, |ui| {
                            rtl::colored_inline(
                                ui,
                                l.drop_zone_active,
                                rtl_mode,
                                13.0,
                                palette.accent,
                            );
                        });
                    });
                    ui.add_space(10.0);
                }

                // Compact Busy or Status banner (NEVER expands vertically)
                if let Some((_, ref busy)) = self.busy {
                    let text = match busy {
                        BusyKind::Analyzing | BusyKind::Fingerprinting => l.busy_analyzing,
                        BusyKind::Repairing => l.busy_repairing,
                    };
                    banner_frame(palette.accent_tint, palette.accent).show(ui, |ui| {
                        rtl::row(ui, rtl_mode, |ui| {
                            ui.spinner();
                            rtl::colored(ui, text, rtl_mode, 13.0, palette.ink);
                        });
                    });
                    ui.add_space(10.0);
                } else if let Some((msg, is_err)) = self.status_message.clone() {
                    let (fg, bg, border) = if is_err {
                        (palette.err, palette.err_tint, palette.err)
                    } else {
                        (palette.ok, palette.ok_tint, palette.ok)
                    };
                    let mut dismiss = false;
                    banner_frame(bg, border).show(ui, |ui| {
                        rtl::row(ui, rtl_mode, |ui| {
                            rtl::colored(ui, &msg, rtl_mode, 13.0, fg);
                            ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                                if ui.small_button("×").clicked() {
                                    dismiss = true;
                                }
                            });
                        });
                    });
                    if dismiss {
                        self.status_message = None;
                    }
                    ui.add_space(10.0);
                }

                if self.report.is_none() {
                    self.render_empty_state(ui, palette, rtl_mode);
                    return;
                }

                ScrollArea::vertical().show(ui, |ui| {
                    ui.with_layout(rtl::column_layout(rtl_mode), |ui| match self.active_tab {
                        ActiveTab::Dashboard => self.render_dashboard_tab(ui, palette),
                        ActiveTab::Missing => self.render_missing_tab(ui, palette),
                        ActiveTab::Duplicates => self.render_duplicates_tab(ui, palette),
                        ActiveTab::Unused => self.render_unused_tab(ui, palette),
                        ActiveTab::Cache => self.render_cache_tab(ui, palette),
                        ActiveTab::Repair => self.render_repair_tab(ui, palette),
                    });
                });
            });
    }

    fn render_empty_state(&mut self, ui: &mut Ui, palette: Palette, rtl_mode: bool) {
        let l = Labels::for_lang(self.language);
        let avail = ui.available_size();
        let card_w = avail.x.clamp(300.0, 540.0);
        let top_pad = ((avail.y - 240.0) * 0.35).max(24.0);

        ui.add_space(top_pad);
        ui.vertical_centered(|ui| {
            ui.set_max_width(card_w);
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::colored(ui, l.app_title, rtl_mode, 12.0, palette.accent);
                    ui.add_space(2.0);
                    rtl::heading(ui, l.empty_heading, rtl_mode);
                    ui.add_space(6.0);
                    rtl::muted_with_color(ui, l.drop_hint, rtl_mode, palette.muted);
                    ui.add_space(14.0);
                    if rtl::filled_button(
                        ui,
                        self.busy.is_none(),
                        l.btn_open_project,
                        rtl_mode,
                        palette.accent_button,
                        palette.on_accent,
                    )
                    .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Premiere Pro Project", &["prproj", "xml"])
                            .pick_file()
                    {
                        self.open_project(path);
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);
                    rtl::muted_with_color(ui, l.empty_safe_note, rtl_mode, palette.muted);
                });
            });
        });
    }

    fn render_dashboard_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        // Project header + Health card
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                let health = report.summary.health_score.min(100);
                let h_color = palette.health_color(health);

                rtl::row(ui, rtl_mode, |ui| {
                    rtl::heading(ui, l.summary_heading, rtl_mode);
                    ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                        rtl::tabular_value(ui, &format!("{health} / 100"), 15.0, h_color);
                        rtl::muted_with_color(ui, l.health_score, rtl_mode, palette.muted);
                    });
                });

                ui.add_space(4.0);
                rtl::path_label(ui, &report.project_path.display().to_string(), palette.path);

                let storage_fmt = if report.was_gzipped {
                    l.gzipped_xml
                } else {
                    l.plain_xml
                };
                let mut meta_parts = vec![format!(
                    "{}: {} ({} / XML {})",
                    l.project_format,
                    storage_fmt,
                    fmt_bytes(report.compressed_size_bytes, lang),
                    fmt_bytes(report.xml_size_bytes, lang)
                )];
                if let Some(ref ver) = report.premiere_version {
                    meta_parts.push(format!(
                        "{}: {}",
                        l.premiere_version,
                        sanitize_display_text(ver)
                    ));
                }
                ui.add_space(2.0);
                rtl::muted_with_color(ui, &meta_parts.join("  |  "), rtl_mode, palette.muted);

                ui.add_space(8.0);
                ui.add(
                    ProgressBar::new(f32::from(health) / 100.0)
                        .fill(h_color)
                        .desired_height(7.0),
                );
            });
        });

        ui.add_space(10.0);

        // KPI Grid: 2 explicit horizontal rows x 3 equal cards for crisp alignment
        let cache_str = report
            .cache
            .as_ref()
            .map_or_else(|| "-".to_owned(), |c| fmt_bytes(c.total_bytes, lang));

        let row1: [(&str, String, String, egui::Color32); 3] = [
            (
                l.total_media,
                report.summary.total_media.to_string(),
                format!("{}: {}", l.synthetic_media, report.summary.synthetic_media),
                palette.ink,
            ),
            (
                l.online_media,
                report.summary.online_media.to_string(),
                fmt_bytes(report.summary.total_online_bytes, lang),
                palette.ok,
            ),
            (
                l.offline_media,
                report.summary.offline_media.to_string(),
                format!(
                    "{}: {} ({}: {})",
                    l.relink_suggestions,
                    report.summary.offline_with_suggestions,
                    l.high_confidence,
                    report.summary.offline_high_confidence
                ),
                if report.summary.offline_media == 0 {
                    palette.ok
                } else {
                    palette.err
                },
            ),
        ];

        let row2: [(&str, String, String, egui::Color32); 3] = [
            (
                l.duplicate_groups,
                report.summary.duplicate_groups.to_string(),
                fmt_bytes(report.summary.duplicate_reclaimable_bytes, lang),
                if report.summary.duplicate_groups == 0 {
                    palette.ok
                } else {
                    palette.warn
                },
            ),
            (
                l.unused_media,
                report.summary.unused_media.to_string(),
                fmt_bytes(report.summary.unused_online_bytes, lang),
                if report.summary.unused_media == 0 {
                    palette.ok
                } else {
                    palette.warn
                },
            ),
            (
                l.cache_total_size,
                cache_str,
                format!(
                    "{}: {}  |  {}: {}",
                    l.sequences, report.summary.sequence_count, l.bins, report.summary.bin_count
                ),
                palette.accent,
            ),
        ];

        render_kpi_row(ui, &row1, palette, rtl_mode);
        ui.add_space(8.0);
        render_kpi_row(ui, &row2, palette, rtl_mode);
        ui.add_space(10.0);

        // Export action strip (full-width card matching KPI grid)
        card_frame(palette).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            rtl::row_wrapped(ui, rtl_mode, |ui| {
                if rtl::button(ui, l.btn_export_html, rtl_mode).clicked() {
                    self.export_report_dialog(ExportFormat::Html);
                }
                if rtl::button(ui, l.btn_export_md, rtl_mode).clicked() {
                    self.export_report_dialog(ExportFormat::Markdown);
                }
                if rtl::button(ui, l.btn_export_json, rtl_mode).clicked() {
                    self.export_report_dialog(ExportFormat::Json);
                }
            });
        });
    }

    fn render_missing_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        rtl::heading(ui, l.missing_heading, rtl_mode);
        ui.add_space(6.0);

        if report.missing_media.is_empty() {
            banner_frame(palette.ok_tint, palette.ok).show(ui, |ui| {
                rtl::colored(ui, l.no_missing_media, rtl_mode, 13.5, palette.ok);
            });
            return;
        }

        // Filter & bulk selection controls
        card_frame(palette).show(ui, |ui| {
            rtl::row_wrapped(ui, rtl_mode, |ui| {
                let hint_job = rtl::bidi_layout_job(
                    l.filter_placeholder,
                    rtl_mode,
                    egui::TextStyle::Body.resolve(ui.style()),
                    palette.muted,
                );
                ui.add(
                    TextEdit::singleline(&mut self.filter_query)
                        .hint_text(hint_job)
                        .desired_width(220.0),
                );
                if !self.filter_query.is_empty() && ui.small_button("×").clicked() {
                    self.filter_query.clear();
                }
                if rtl::button(ui, l.btn_select_high_conf, rtl_mode).clicked() {
                    self.select_by_confidence(MatchConfidence::High);
                }
                if rtl::button(ui, l.btn_select_all_suggested, rtl_mode).clicked() {
                    self.select_by_confidence(MatchConfidence::Low);
                }
                if rtl::button(ui, l.btn_clear_selection, rtl_mode).clicked() {
                    self.selected_relinks.clear();
                }
                rtl::badge(
                    ui,
                    &format!("{}: {}", l.selected_for_repair, self.selected_relinks.len()),
                    rtl_mode,
                    palette.accent,
                    palette.accent_tint,
                    palette.border_strong,
                );
            });
        });

        ui.add_space(8.0);
        let q = self.filter_query.trim().to_lowercase();
        let mut shown = 0usize;

        for item in &report.missing_media {
            if !q.is_empty()
                && !item.file_name.to_lowercase().contains(&q)
                && !item.original_path.to_lowercase().contains(&q)
            {
                continue;
            }
            shown += 1;
            self.render_missing_card(ui, palette, item, lang, rtl_mode);
            ui.add_space(6.0);
        }

        if shown == 0 {
            subtle_frame(palette).show(ui, |ui| {
                rtl::muted_with_color(ui, l.no_filter_matches, rtl_mode, palette.muted);
            });
        }
    }

    fn render_missing_card(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        item: &AnalyzedMediaItem,
        lang: Language,
        rtl_mode: bool,
    ) {
        let l = Labels::for_lang(lang);
        let has_manual = self.manual_overrides.contains_key(&item.object_id);
        let can_select = has_manual || !item.suggestions.is_empty();
        let mut is_selected = self.selected_relinks.contains(&item.object_id);

        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::row_wrapped(ui, rtl_mode, |ui| {
                    if ui
                        .add_enabled(can_select, egui::Checkbox::without_text(&mut is_selected))
                        .changed()
                    {
                        if is_selected {
                            self.selected_relinks.insert(item.object_id.clone());
                        } else {
                            self.selected_relinks.remove(&item.object_id);
                        }
                    }

                    rtl::strong(ui, &item.file_name, false);

                    if !item.used_in_sequences.is_empty() {
                        rtl::badge(
                            ui,
                            &format!("{}: {}", l.col_sequences, item.used_in_sequences.join(", ")),
                            rtl_mode,
                            palette.muted,
                            palette.bg_subtle,
                            palette.border,
                        );
                    }

                    if rtl::button(ui, l.btn_browse_manual, rtl_mode).clicked()
                        && let Some(picked) = rfd::FileDialog::new().pick_file()
                    {
                        self.manual_overrides.insert(item.object_id.clone(), picked);
                        self.selected_relinks.insert(item.object_id.clone());
                    }
                });

                ui.add_space(4.0);
                rtl::muted_with_color(ui, l.col_original_path, rtl_mode, palette.muted);
                rtl::path_label(ui, &item.original_path, palette.err);

                if let Some(manual) = self.manual_overrides.get(&item.object_id).cloned() {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    rtl::row_wrapped(ui, rtl_mode, |ui| {
                        rtl::badge(
                            ui,
                            l.custom_path_label,
                            rtl_mode,
                            palette.ok,
                            palette.ok_tint,
                            palette.ok,
                        );
                        if rtl::button(ui, l.btn_clear, rtl_mode).clicked() {
                            self.clear_manual_override(&item.object_id);
                        }
                    });
                    rtl::path_label(ui, &manual.display().to_string(), palette.ok);
                } else if item.suggestions.is_empty() {
                    ui.add_space(6.0);
                    rtl::badge(
                        ui,
                        l.no_suggestion,
                        rtl_mode,
                        palette.muted,
                        palette.bg_subtle,
                        palette.border,
                    );
                } else {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    let chosen = self
                        .chosen_suggestion_idx
                        .get(&item.object_id)
                        .copied()
                        .unwrap_or(0);

                    for (s_idx, sugg) in item.suggestions.iter().enumerate() {
                        let conf_color = palette.confidence_color(sugg.confidence);
                        let conf_fill = palette.confidence_tint(sugg.confidence);
                        let conf_tag = format!(
                            "{} ({}%)",
                            confidence_label(sugg.confidence, lang),
                            sugg.score
                        );
                        let reasons_text = join_reasons(&sugg.reasons, lang);

                        rtl::row_wrapped(ui, rtl_mode, |ui| {
                            if ui.radio(chosen == s_idx, "").clicked() {
                                self.chosen_suggestion_idx
                                    .insert(item.object_id.clone(), s_idx);
                                self.selected_relinks.insert(item.object_id.clone());
                            }
                            rtl::badge(ui, &conf_tag, rtl_mode, conf_color, conf_fill, conf_color);
                            rtl::muted_with_color(ui, &reasons_text, rtl_mode, palette.muted);
                        });
                        rtl::path_label(
                            ui,
                            &sugg.candidate_path.display().to_string(),
                            palette.path,
                        );
                        ui.add_space(4.0);
                    }
                }
            });
        });
    }

    fn render_duplicates_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        rtl::heading(ui, l.duplicates_heading, rtl_mode);
        ui.add_space(6.0);

        if report.duplicates.is_empty() {
            banner_frame(palette.ok_tint, palette.ok).show(ui, |ui| {
                rtl::colored(ui, l.no_duplicates, rtl_mode, 13.5, palette.ok);
            });
            return;
        }

        card_frame(palette).show(ui, |ui| {
            rtl::row_wrapped(ui, rtl_mode, |ui| {
                let hint_job = rtl::bidi_layout_job(
                    l.filter_placeholder,
                    rtl_mode,
                    egui::TextStyle::Body.resolve(ui.style()),
                    palette.muted,
                );
                ui.add(
                    TextEdit::singleline(&mut self.duplicates_filter)
                        .hint_text(hint_job)
                        .desired_width(240.0),
                );
                if !self.duplicates_filter.is_empty() && ui.small_button("×").clicked() {
                    self.duplicates_filter.clear();
                }
                rtl::badge(
                    ui,
                    &format!(
                        "{}: {}",
                        l.duplicate_reclaimable,
                        fmt_bytes(report.summary.duplicate_reclaimable_bytes, lang)
                    ),
                    rtl_mode,
                    palette.warn,
                    palette.warn_tint,
                    palette.warn,
                );
            });
        });

        ui.add_space(8.0);
        let q = self.duplicates_filter.trim().to_lowercase();
        let mut shown = 0usize;

        for group in &report.duplicates {
            if !q.is_empty()
                && !group.key.to_lowercase().contains(&q)
                && !group
                    .entries
                    .iter()
                    .any(|e| e.path.to_lowercase().contains(&q))
            {
                continue;
            }
            shown += 1;
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::row_wrapped(ui, rtl_mode, |ui| {
                        rtl::badge(
                            ui,
                            duplicate_kind_label(group.kind, lang),
                            rtl_mode,
                            palette.warn,
                            palette.warn_tint,
                            palette.warn,
                        );
                        rtl::muted_with_color(
                            ui,
                            &format!(
                                "{} {}  |  {}: {}",
                                group.entries.len(),
                                l.col_files,
                                l.col_reclaimable,
                                fmt_bytes(group.reclaimable_bytes, lang)
                            ),
                            rtl_mode,
                            palette.muted,
                        );
                    });
                    ui.add_space(4.0);
                    for entry in &group.entries {
                        rtl::path_label(ui, &entry.path, palette.path);
                    }
                });
            });
            ui.add_space(6.0);
        }

        if shown == 0 {
            subtle_frame(palette).show(ui, |ui| {
                rtl::muted_with_color(ui, l.no_filter_matches, rtl_mode, palette.muted);
            });
        }
    }

    fn render_unused_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        rtl::heading(ui, l.unused_heading, rtl_mode);
        ui.add_space(6.0);

        if report.unused_media.is_empty() {
            banner_frame(palette.ok_tint, palette.ok).show(ui, |ui| {
                rtl::colored(ui, l.no_unused_media, rtl_mode, 13.5, palette.ok);
            });
            return;
        }

        card_frame(palette).show(ui, |ui| {
            rtl::row_wrapped(ui, rtl_mode, |ui| {
                let hint_job = rtl::bidi_layout_job(
                    l.filter_placeholder,
                    rtl_mode,
                    egui::TextStyle::Body.resolve(ui.style()),
                    palette.muted,
                );
                ui.add(
                    TextEdit::singleline(&mut self.unused_filter)
                        .hint_text(hint_job)
                        .desired_width(240.0),
                );
                if !self.unused_filter.is_empty() && ui.small_button("×").clicked() {
                    self.unused_filter.clear();
                }
                rtl::badge(
                    ui,
                    &format!(
                        "{}: {}",
                        l.unused_disk_size,
                        fmt_bytes(report.summary.unused_online_bytes, lang)
                    ),
                    rtl_mode,
                    palette.warn,
                    palette.warn_tint,
                    palette.warn,
                );
            });
        });

        ui.add_space(8.0);
        let q = self.unused_filter.trim().to_lowercase();
        let mut shown = 0usize;

        for u in &report.unused_media {
            if !q.is_empty()
                && !u.file_name.to_lowercase().contains(&q)
                && !u.original_path.to_lowercase().contains(&q)
            {
                continue;
            }
            shown += 1;
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::row_wrapped(ui, rtl_mode, |ui| {
                        rtl::strong(ui, &u.file_name, false);
                        let (st_lbl, st_color, st_fill) = if u.is_online {
                            (l.status_online, palette.ok, palette.ok_tint)
                        } else {
                            (l.status_offline, palette.err, palette.err_tint)
                        };
                        rtl::badge(ui, st_lbl, rtl_mode, st_color, st_fill, st_color);
                        if let Some(sz) = u.size_bytes {
                            rtl::tabular_value(ui, &fmt_bytes(sz, lang), 12.0, palette.muted);
                        }
                        if !u.bin_paths.is_empty() {
                            rtl::muted_with_color(
                                ui,
                                &u.bin_paths.join(", "),
                                rtl_mode,
                                palette.muted,
                            );
                        }
                    });
                    ui.add_space(2.0);
                    rtl::path_label(ui, &u.original_path, palette.path);
                });
            });
            ui.add_space(5.0);
        }

        if shown == 0 {
            subtle_frame(palette).show(ui, |ui| {
                rtl::muted_with_color(ui, l.no_filter_matches, rtl_mode, palette.muted);
            });
        }
    }

    fn render_cache_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let Some(report) = self.report.as_ref().map(Arc::clone) else {
            return;
        };
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        rtl::heading(ui, l.cache_heading, rtl_mode);
        ui.add_space(6.0);

        let Some(ref cache) = report.cache else {
            subtle_frame(palette).show(ui, |ui| {
                rtl::muted_with_color(ui, l.no_cache_found, rtl_mode, palette.muted);
            });
            return;
        };

        if cache.total_files == 0 {
            subtle_frame(palette).show(ui, |ui| {
                rtl::muted_with_color(ui, l.no_cache_found, rtl_mode, palette.muted);
            });
            return;
        }

        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::row_wrapped(ui, rtl_mode, |ui| {
                    rtl::muted_with_color(ui, l.cache_total_size, rtl_mode, palette.muted);
                    rtl::tabular_value(
                        ui,
                        &format!(
                            "{} ({} {})",
                            fmt_bytes(cache.total_bytes, lang),
                            cache.total_files,
                            l.col_files
                        ),
                        15.0,
                        palette.accent,
                    );
                });
                ui.add_space(2.0);
                rtl::muted_with_color(
                    ui,
                    &format!(
                        "{}: {} ({} {})",
                        l.cache_project_matched,
                        fmt_bytes(cache.project_matched_bytes, lang),
                        cache.project_matched_files,
                        l.col_files
                    ),
                    rtl_mode,
                    palette.muted,
                );
            });
        });

        ui.add_space(8.0);
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::strong(ui, l.cache_categories, rtl_mode);
                ui.add_space(6.0);
                let total = cache.total_bytes.max(1) as f32;
                for cat in &cache.categories {
                    let frac = (cat.total_bytes as f32 / total).clamp(0.01, 1.0);
                    rtl::row(ui, rtl_mode, |ui| {
                        rtl::label(ui, cache_category_label(cat.category, lang), rtl_mode);
                        ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                            rtl::tabular_value(
                                ui,
                                &format!(
                                    "{} ({} {})",
                                    fmt_bytes(cat.total_bytes, lang),
                                    cat.file_count,
                                    l.col_files
                                ),
                                12.0,
                                palette.muted,
                            );
                        });
                    });
                    ui.add(
                        ProgressBar::new(frac)
                            .fill(palette.accent)
                            .desired_height(6.0),
                    );
                    ui.add_space(6.0);
                }
            });
        });

        ui.add_space(8.0);
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::strong(ui, l.cache_locations, rtl_mode);
                ui.add_space(4.0);
                for loc in &cache.scanned_locations {
                    if !loc.exists && loc.file_count == 0 {
                        continue;
                    }
                    rtl::row(ui, rtl_mode, |ui| {
                        rtl::label(ui, &loc.label, rtl_mode);
                        ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                            rtl::tabular_value(
                                ui,
                                &format!(
                                    "{} ({} {})",
                                    fmt_bytes(loc.total_bytes, lang),
                                    loc.file_count,
                                    l.col_files
                                ),
                                12.0,
                                palette.muted,
                            );
                        });
                    });
                    rtl::path_label(ui, &loc.path.display().to_string(), palette.path);
                    ui.add_space(6.0);
                }
            });
        });

        if !cache.largest_files.is_empty() {
            ui.add_space(8.0);
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::strong(ui, l.cache_largest_files, rtl_mode);
                    ui.add_space(4.0);
                    for entry in &cache.largest_files {
                        rtl::row(ui, rtl_mode, |ui| {
                            rtl::badge(
                                ui,
                                cache_category_label(entry.category, lang),
                                rtl_mode,
                                palette.muted,
                                palette.bg_subtle,
                                palette.border,
                            );
                            ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                                rtl::tabular_value(
                                    ui,
                                    &fmt_bytes(entry.size_bytes, lang),
                                    12.0,
                                    palette.ink,
                                );
                            });
                        });
                        rtl::path_label(ui, &entry.path.display().to_string(), palette.path);
                        ui.add_space(4.0);
                    }
                });
            });
        }
    }

    fn render_repair_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);
        let is_idle = self.busy.is_none();

        rtl::heading(ui, l.repair_heading, rtl_mode);
        ui.add_space(6.0);

        banner_frame(palette.ok_tint, palette.ok).show(ui, |ui| {
            rtl::colored(ui, l.safe_copy_notice, rtl_mode, 12.5, palette.ok);
        });
        ui.add_space(10.0);

        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                // Output Path + Browse button
                rtl::muted_with_color(ui, l.repair_output_path, rtl_mode, palette.muted);
                rtl::row(ui, rtl_mode, |ui| {
                    let field_w = (ui.available_width() - 160.0).max(180.0);
                    ui.add(
                        TextEdit::singleline(&mut self.custom_output_path)
                            .font(FontId::new(12.5, FontFamily::Monospace))
                            .desired_width(field_w),
                    );
                    if ui
                        .add_enabled(
                            is_idle,
                            egui::Button::new(rtl::bidi_layout_job(
                                l.btn_browse_output,
                                rtl_mode,
                                egui::TextStyle::Button.resolve(ui.style()),
                                palette.ink,
                            )),
                        )
                        .clicked()
                    {
                        let default_name = self.project_path.as_deref().map_or_else(
                            || "project_repaired.prproj".to_owned(),
                            |p| {
                                default_output_path(p).file_name().map_or_else(
                                    || "project_repaired.prproj".to_owned(),
                                    |n| sanitize_display_text(&n.to_string_lossy()),
                                )
                            },
                        );
                        if let Some(save_path) = rfd::FileDialog::new()
                            .set_file_name(default_name)
                            .add_filter("Premiere Pro Project", &["prproj", "xml"])
                            .save_file()
                        {
                            self.custom_output_path = save_path.display().to_string();
                        }
                    }
                });

                let unsafe_output = self.is_output_path_unsafe();
                if unsafe_output {
                    ui.add_space(6.0);
                    banner_frame(palette.err_tint, palette.err).show(ui, |ui| {
                        rtl::colored(ui, l.overwrite_guard_warning, rtl_mode, 12.5, palette.err);
                    });
                }

                ui.add_space(10.0);

                // Backup Directory + Browse / Clear buttons
                rtl::muted_with_color(ui, l.repair_backup_path, rtl_mode, palette.muted);
                rtl::row(ui, rtl_mode, |ui| {
                    let has_backup = !self.custom_backup_dir.trim().is_empty();
                    let reserved = if has_backup { 210.0 } else { 150.0 };
                    let field_w = (ui.available_width() - reserved).max(160.0);
                    ui.add(
                        TextEdit::singleline(&mut self.custom_backup_dir)
                            .font(FontId::new(12.5, FontFamily::Monospace))
                            .desired_width(field_w),
                    );
                    if ui
                        .add_enabled(
                            is_idle,
                            egui::Button::new(rtl::bidi_layout_job(
                                l.btn_browse_backup,
                                rtl_mode,
                                egui::TextStyle::Button.resolve(ui.style()),
                                palette.ink,
                            )),
                        )
                        .clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        self.custom_backup_dir = dir.display().to_string();
                    }
                    if has_backup && rtl::button(ui, l.btn_clear, rtl_mode).clicked() {
                        self.custom_backup_dir.clear();
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                let actions = self.collect_selected_actions();
                rtl::row_wrapped(ui, rtl_mode, |ui| {
                    rtl::strong(
                        ui,
                        &format!("{}: {}", l.selected_for_repair, actions.len()),
                        rtl_mode,
                    );
                    if actions.is_empty()
                        && self
                            .report
                            .as_ref()
                            .is_some_and(|r| !r.missing_media.is_empty())
                        && rtl::button(ui, l.btn_jump_missing, rtl_mode).clicked()
                    {
                        self.active_tab = ActiveTab::Missing;
                    }
                });

                if actions.is_empty() {
                    ui.add_space(4.0);
                    rtl::muted_with_color(ui, l.no_relinks_selected_hint, rtl_mode, palette.muted);
                }

                ui.add_space(10.0);

                // Clear Safe vs Write action hierarchy: Dry-Run (secondary) vs Apply (primary safe button)
                let can_dry_run = !actions.is_empty() && is_idle;
                let can_apply = can_dry_run && !unsafe_output;
                rtl::row_wrapped(ui, rtl_mode, |ui| {
                    if ui
                        .add_enabled(
                            can_dry_run,
                            egui::Button::new(rtl::bidi_layout_job(
                                l.btn_dry_run_repair,
                                rtl_mode,
                                egui::TextStyle::Button.resolve(ui.style()),
                                palette.ink,
                            )),
                        )
                        .clicked()
                    {
                        self.trigger_repair(true);
                    }
                    if rtl::filled_button(
                        ui,
                        can_apply,
                        l.btn_apply_repair,
                        rtl_mode,
                        palette.ok_button,
                        palette.on_accent,
                    )
                    .clicked()
                    {
                        self.trigger_repair(false);
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                rtl::row_wrapped(ui, rtl_mode, |ui| {
                    if rtl::button(ui, l.btn_export_html, rtl_mode).clicked() {
                        self.export_report_dialog(ExportFormat::Html);
                    }
                    if rtl::button(ui, l.btn_export_md, rtl_mode).clicked() {
                        self.export_report_dialog(ExportFormat::Markdown);
                    }
                    if rtl::button(ui, l.btn_export_json, rtl_mode).clicked() {
                        self.export_report_dialog(ExportFormat::Json);
                    }
                });
            });
        });

        if let Some(ref outcome) = self.last_repair {
            ui.add_space(10.0);
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::row_wrapped(ui, rtl_mode, |ui| {
                        let (ver_lbl, ver_color, ver_fill) = if outcome.verified_ok {
                            (l.status_yes, palette.ok, palette.ok_tint)
                        } else {
                            (l.status_no, palette.err, palette.err_tint)
                        };
                        rtl::badge(
                            ui,
                            &format!("{}: {ver_lbl}", l.repair_verified),
                            rtl_mode,
                            ver_color,
                            ver_fill,
                            ver_color,
                        );
                        if outcome.dry_run {
                            rtl::badge(
                                ui,
                                l.repair_dry_run_badge,
                                rtl_mode,
                                palette.warn,
                                palette.warn_tint,
                                palette.warn,
                            );
                        }
                        rtl::muted_with_color(
                            ui,
                            &format!(
                                "{}: {}  |  {}: {}",
                                l.relinks_applied_label,
                                outcome.applied_actions.len(),
                                l.xml_tags_updated_label,
                                outcome.xml_tags_updated
                            ),
                            rtl_mode,
                            palette.muted,
                        );
                    });

                    ui.add_space(6.0);
                    if let Some(ref bpath) = outcome.backup_path {
                        rtl::muted_with_color(ui, l.repair_backup_path, rtl_mode, palette.muted);
                        rtl::path_label(ui, &bpath.display().to_string(), palette.path);
                    }
                    if let Some(ref bhash) = outcome.backup_blake3 {
                        rtl::muted_with_color(ui, l.backup_hash_label, rtl_mode, palette.muted);
                        rtl::path_label(ui, bhash, palette.muted);
                    }
                    rtl::muted_with_color(ui, l.repair_output_path, rtl_mode, palette.muted);
                    rtl::path_label(ui, &outcome.output_path.display().to_string(), palette.ok);
                });
            });
        }
    }
}

fn render_kpi_row(
    ui: &mut Ui,
    items: &[(&str, String, String, egui::Color32); 3],
    palette: Palette,
    rtl_mode: bool,
) {
    ui.columns(3, |cols| {
        for (idx, (title, val, sub, color)) in items.iter().enumerate() {
            let col_idx = if rtl_mode { 2 - idx } else { idx };
            card_frame(palette).show(&mut cols[col_idx], |ui| {
                ui.set_min_size(vec2(ui.available_width().max(0.0), 86.0));
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    rtl::muted_with_color(ui, title, rtl_mode, palette.muted);
                    ui.add_space(4.0);
                    rtl::tabular_value(ui, val, 21.0, *color);
                    ui.add_space(4.0);
                    rtl::muted_with_color(ui, sub, rtl_mode, palette.muted);
                });
            });
        }
    });
}

#[derive(Debug, Clone, Copy)]
enum ExportFormat {
    Html,
    Markdown,
    Json,
}

fn export_report_to_path(
    loaded_project_path: Option<&Path>,
    report: &AnalysisReport,
    last_repair: Option<&RepairOutcome>,
    language: Language,
    format: ExportFormat,
    dest_path: &Path,
) -> Result<(), String> {
    ensure_not_same_file(&report.project_path, dest_path).map_err(|e| e.to_string())?;
    if let Some(loaded_path) = loaded_project_path {
        ensure_not_same_file(loaded_path, dest_path).map_err(|e| e.to_string())?;
    }

    let content = match format {
        ExportFormat::Html => render_html(report, last_repair, language),
        ExportFormat::Markdown => render_markdown(report, last_repair, language),
        ExportFormat::Json => serde_json::to_string_pretty(report).map_err(|e| e.to_string())?,
    };

    write_atomic_text_file(dest_path, &content).map_err(|e| e.to_string())
}

impl eframe::App for ProjMedicApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_worker();
        self.handle_dropped_files(ui.ctx());

        let palette = Palette::for_mode(self.dark_mode);
        self.render_top_bar(ui, palette);
        self.render_sidebar(ui, palette);
        self.render_central(ui, palette);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::analyzer::{AnalyzeOptions, analyze_project};
    use crate::core::prproj::parse_project_xml;
    use tempfile::TempDir;

    fn make_test_project_and_report(
        prproj: &Path,
        xml: &str,
    ) -> (Arc<PremiereProject>, Arc<AnalysisReport>) {
        fs::write(prproj, xml).expect("write prproj");
        let proj =
            parse_project_xml(prproj, xml.to_owned(), false, xml.len() as u64).expect("parse xml");
        let rep = analyze_project(
            &proj,
            &AnalyzeOptions {
                include_cache: false,
                ..AnalyzeOptions::default()
            },
        )
        .expect("analyze");
        (Arc::new(proj), Arc::new(rep))
    }

    #[test]
    fn export_report_to_path_refuses_to_overwrite_loaded_prproj_and_writes_atomically() {
        let tmp = TempDir::new().expect("tempdir");
        let prproj = tmp.path().join("edit.prproj");
        let xml =
            r#"<?xml version="1.0" encoding="UTF-8"?><PremiereData Version="3"></PremiereData>"#;
        let (_proj, report) = make_test_project_and_report(&prproj, xml);

        for fmt in [
            ExportFormat::Html,
            ExportFormat::Markdown,
            ExportFormat::Json,
        ] {
            let err =
                export_report_to_path(Some(&prproj), &report, None, Language::En, fmt, &prproj)
                    .expect_err("must refuse overwriting loaded .prproj");
            assert!(err.contains("Refusing to overwrite"));
            assert_eq!(fs::read_to_string(&prproj).expect("read prproj"), xml);
        }

        let safe_html = tmp.path().join("out").join("report.html");
        export_report_to_path(
            Some(&prproj),
            &report,
            None,
            Language::Ar,
            ExportFormat::Html,
            &safe_html,
        )
        .expect("atomic export");
        let html = fs::read_to_string(&safe_html).expect("read html");
        assert!(html.contains(r#"dir="rtl""#));
    }

    #[test]
    fn stale_analyze_response_does_not_clobber_newer_state_or_clear_busy() {
        let tmp = TempDir::new().expect("tempdir");
        let xml =
            r#"<?xml version="1.0" encoding="UTF-8"?><PremiereData Version="3"></PremiereData>"#;
        let p_old = tmp.path().join("old.prproj");
        let p_new = tmp.path().join("new.prproj");
        let (proj_old, rep_old) = make_test_project_and_report(&p_old, xml);
        let (proj_new, rep_new) = make_test_project_and_report(&p_new, xml);

        let mut app = ProjMedicApp {
            language: Language::En,
            dark_mode: false,
            active_tab: ActiveTab::Dashboard,
            project_path: Some(p_new.clone()),
            search_dirs: Vec::new(),
            cache_dirs: Vec::new(),
            include_os_cache: false,
            fingerprint_path: None,
            project: None,
            report: None,
            last_repair: None,
            selected_relinks: BTreeSet::new(),
            chosen_suggestion_idx: BTreeMap::new(),
            manual_overrides: BTreeMap::new(),
            custom_output_path: String::new(),
            custom_backup_dir: String::new(),
            filter_query: String::new(),
            duplicates_filter: String::new(),
            unused_filter: String::new(),
            latest_analyze_id: 2,
            busy: Some((2, BusyKind::Analyzing)),
            status_message: None,
            worker: BackgroundWorker::spawn(egui::Context::default()),
        };

        // Stale response (id=1) arrives while id=2 is active -> ignored, busy remains set.
        app.apply_worker_response(WorkerResponse::Analyzed {
            request_id: 1,
            result: Ok((proj_old, rep_old)),
        });
        assert!(app.project.is_none());
        assert!(app.report.is_none());
        assert_eq!(app.busy, Some((2, BusyKind::Analyzing)));

        // Stale error response (id=1) also ignored.
        app.apply_worker_response(WorkerResponse::Analyzed {
            request_id: 1,
            result: Err("stale error".to_owned()),
        });
        assert!(app.status_message.is_none());
        assert_eq!(app.busy, Some((2, BusyKind::Analyzing)));

        // Current response (id=2) applies cleanly and clears busy.
        app.apply_worker_response(WorkerResponse::Analyzed {
            request_id: 2,
            result: Ok((proj_new, rep_new)),
        });
        assert_eq!(
            app.project.as_ref().map(|p| p.source_path.as_path()),
            Some(p_new.as_path())
        );
        assert!(app.report.is_some());
        assert!(app.busy.is_none());
    }

    #[test]
    fn overwrite_guard_manual_override_clear_and_headless_all_tabs_render_cleanly() {
        let tmp = TempDir::new().expect("tempdir");
        let prproj = tmp.path().join("adv.prproj");
        // Adversarial project containing BiDi RLO, ANSI escapes, Arabic, emoji, and \\?\ path
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>Adversarial</Title>
    <ActualMediaFilePath>\\?\D:\المونتاج\clip&#x202E;4pm.exe</ActualMediaFilePath>
    <FilePath>\\?\D:\المونتاج\clip&#x202E;4pm.exe</FilePath>
  </Media>
</PremiereData>"#;
        let (proj, rep) = make_test_project_and_report(&prproj, xml);

        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);

        let mut app = ProjMedicApp::new_with_ctx(&ctx, GuiLaunchConfig::default());
        app.latest_analyze_id = 1;
        app.project_path = Some(prproj.clone());
        app.apply_worker_response(WorkerResponse::Analyzed {
            request_id: 1,
            result: Ok((proj, rep)),
        });

        // 1. Live overwrite guard detects same path as loaded source .prproj
        assert!(!app.is_output_path_unsafe());
        app.custom_output_path = prproj.display().to_string();
        assert!(app.is_output_path_unsafe());
        app.custom_output_path = default_output_path(&prproj).display().to_string();
        assert!(!app.is_output_path_unsafe());

        // 2. Clearing manual override on an item with no suggestions also unselects it
        app.manual_overrides
            .insert("1".to_owned(), tmp.path().join("replacement.mp4"));
        app.selected_relinks.insert("1".to_owned());
        assert_eq!(app.collect_selected_actions().len(), 1);
        app.clear_manual_override("1");
        assert!(!app.selected_relinks.contains("1"));
        assert_eq!(app.collect_selected_actions().len(), 0);

        // 3. Render every tab in Light/Dark x EN/AR without panicking
        for dark in [false, true] {
            app.dark_mode = dark;
            apply_theme(&ctx, dark);
            for lang in [Language::En, Language::Ar] {
                app.language = lang;
                for tab in [
                    ActiveTab::Dashboard,
                    ActiveTab::Missing,
                    ActiveTab::Duplicates,
                    ActiveTab::Unused,
                    ActiveTab::Cache,
                    ActiveTab::Repair,
                ] {
                    app.active_tab = tab;
                    let palette = Palette::for_mode(app.dark_mode);
                    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                        app.render_top_bar(ui, palette);
                        app.render_sidebar(ui, palette);
                        app.render_central(ui, palette);
                    });
                    out.textures_delta.clear();
                }
            }
        }
    }
}
