use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ProgressBar, ScrollArea, TextEdit, Ui};

use crate::core::analyzer::AnalyzeOptions;
use crate::core::model::{
    AnalysisReport, AnalyzedMediaItem, Language, MatchConfidence, PremiereProject, RelinkAction,
    RepairOutcome,
};
use crate::core::repair::{default_output_path, ensure_not_same_file, write_atomic_text_file};
use crate::gui::rtl;
use crate::gui::theme::{Palette, apply_theme, card_frame};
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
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
    latest_analyze_id: u64,
    busy: Option<(u64, BusyKind)>,
    status_message: Option<(String, bool)>, // (message, is_error)
    worker: BackgroundWorker,
}

impl ProjMedicApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: GuiLaunchConfig) -> Self {
        let dark_mode = true;
        apply_theme(&cc.egui_ctx, dark_mode);

        let worker = BackgroundWorker::spawn(cc.egui_ctx.clone());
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
        let actions = self.collect_selected_actions();
        let output_path = {
            let trimmed = self.custom_output_path.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        };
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

    fn apply_worker_response(&mut self, resp: WorkerResponse) {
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
                        self.status_message = Some((err, true));
                    }
                }
            }
            WorkerResponse::Repaired {
                result: Ok(outcome),
                ..
            } => {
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
                        Language::En => format!(
                            "Safe repaired copy written and verified: {}",
                            outcome.output_path.display()
                        ),
                        Language::Ar => format!(
                            "تم حفظ النسخة المُصلحة والتحقق منها بنجاح: {}",
                            outcome.output_path.display()
                        ),
                    }
                };
                self.last_repair = Some(outcome);
                self.status_message = Some((msg, false));
            }
            WorkerResponse::FingerprintSaved {
                result: Ok((path, count)),
                ..
            } => {
                let msg = match self.language {
                    Language::En => {
                        format!("Saved {count} media fingerprints to {}", path.display())
                    }
                    Language::Ar => {
                        format!("تم حفظ {count} بصمة وسائط في {}", path.display())
                    }
                };
                self.status_message = Some((msg, false));
            }
            WorkerResponse::Repaired {
                result: Err(err), ..
            }
            | WorkerResponse::FingerprintSaved {
                result: Err(err), ..
            } => {
                self.status_message = Some((err, true));
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut should_reanalyze = false;
        for file in dropped {
            let path = file.path().to_path_buf();
            if path.is_dir() {
                if !self.search_dirs.contains(&path) {
                    self.search_dirs.push(path);
                    should_reanalyze = true;
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("prproj") || e.eq_ignore_ascii_case("xml"))
            {
                self.project_path = Some(path);
                should_reanalyze = true;
            }
        }
        if should_reanalyze && self.project_path.is_some() {
            self.trigger_analyze();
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
                |s| format!("{}_report.{ext}", s.to_string_lossy()),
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
                    let msg = match self.language {
                        Language::En => format!("Exported report to {}", path.display()),
                        Language::Ar => format!("تم تصدير التقرير إلى {}", path.display()),
                    };
                    self.status_message = Some((msg, false));
                }
                Err(err) => {
                    self.status_message = Some((err, true));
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
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                    rtl::colored(ui, l.app_title, rtl_mode, 20.0, palette.accent);
                    ui.add_space(6.0);
                    rtl::muted(ui, l.app_subtitle, rtl_mode);

                    ui.with_layout(rtl::row_layout(!rtl_mode), |ui| {
                        // Instant Language Toggle (EN <-> العربية RTL)
                        let lang_btn_label = match self.language {
                            Language::En => "العربية (RTL)",
                            Language::Ar => "English (LTR)",
                        };
                        if rtl::button(ui, lang_btn_label, !rtl_mode).clicked() {
                            self.language = match self.language {
                                Language::En => Language::Ar,
                                Language::Ar => Language::En,
                            };
                        }

                        // Dark / Light Theme Toggle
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
                        if ui
                            .add_enabled(
                                can_analyze,
                                egui::Button::new(rtl::bidi_layout_job(
                                    l.btn_analyze,
                                    rtl_mode,
                                    egui::TextStyle::Button.resolve(ui.style()),
                                    Color32::WHITE,
                                ))
                                .fill(palette.accent),
                            )
                            .clicked()
                        {
                            self.trigger_analyze();
                        }

                        // Open .prproj Button
                        if rtl::button(ui, l.btn_open_project, rtl_mode).clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .add_filter("Premiere Pro Project", &["prproj", "xml"])
                                .pick_file()
                        {
                            self.project_path = Some(path);
                            self.trigger_analyze();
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
            .resizable(true)
            .default_size(270.0)
            .min_size(230.0)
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

        let missing_cnt = self.report.as_ref().map_or(0, |r| r.summary.offline_media);
        let dup_cnt = self
            .report
            .as_ref()
            .map_or(0, |r| r.summary.duplicate_groups);
        let unused_cnt = self.report.as_ref().map_or(0, |r| r.summary.unused_media);

        let nav_items: [(ActiveTab, String); 6] = [
            (ActiveTab::Dashboard, l.nav_dashboard.to_owned()),
            (
                ActiveTab::Missing,
                if missing_cnt > 0 {
                    format!("{} ({missing_cnt})", l.nav_missing)
                } else {
                    l.nav_missing.to_owned()
                },
            ),
            (
                ActiveTab::Duplicates,
                if dup_cnt > 0 {
                    format!("{} ({dup_cnt})", l.nav_duplicates)
                } else {
                    l.nav_duplicates.to_owned()
                },
            ),
            (
                ActiveTab::Unused,
                if unused_cnt > 0 {
                    format!("{} ({unused_cnt})", l.nav_unused)
                } else {
                    l.nav_unused.to_owned()
                },
            ),
            (ActiveTab::Cache, l.nav_cache.to_owned()),
            (ActiveTab::Repair, l.nav_repair.to_owned()),
        ];

        for (tab, label_text) in nav_items {
            let selected = self.active_tab == tab;
            if rtl::selectable_label(ui, selected, &label_text, rtl_mode).clicked() {
                self.active_tab = tab;
            }
        }

        ui.separator();

        // Search Directories
        rtl::strong(ui, l.search_dirs_label, rtl_mode);
        if rtl::button(ui, l.btn_add_search_dir, rtl_mode).clicked()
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
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() {
                    remove_search_idx = Some(idx);
                }
                rtl::path_label(ui, &dir.display().to_string(), palette.path);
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

        // Cache Directories
        rtl::strong(ui, l.cache_dirs_label, rtl_mode);
        ui.checkbox(&mut self.include_os_cache, "");
        rtl::muted(ui, l.include_os_cache, rtl_mode);
        if rtl::button(ui, l.btn_add_cache_dir, rtl_mode).clicked()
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
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() {
                    remove_cache_idx = Some(idx);
                }
                rtl::path_label(ui, &dir.display().to_string(), palette.muted);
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

        // Fingerprint Controls
        if rtl::button(ui, l.btn_load_fingerprint, rtl_mode).clicked()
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
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() {
                    remove_fingerprint = true;
                }
                rtl::path_label(ui, &fp.display().to_string(), palette.ok);
            });
        }
        if remove_fingerprint {
            self.fingerprint_path = None;
            if self.project_path.is_some() {
                self.trigger_analyze();
            }
        }

        if let Some(proj) = self.project.as_ref().map(Arc::clone)
            && rtl::button(ui, l.btn_save_fingerprint, rtl_mode).clicked()
            && let Some(save_path) = rfd::FileDialog::new()
                .set_file_name("project.projmedic.json")
                .add_filter("JSON", &["json"])
                .save_file()
        {
            if let Err(err) = ensure_not_same_file(&proj.source_path, &save_path) {
                self.status_message = Some((err.to_string(), true));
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

        egui::CentralPanel::default().show(ui, |ui| {
            // Busy or Status banner
            if let Some((_, ref busy)) = self.busy {
                let text = match busy {
                    BusyKind::Analyzing | BusyKind::Fingerprinting => l.busy_analyzing,
                    BusyKind::Repairing => l.busy_repairing,
                };
                card_frame(palette).show(ui, |ui| {
                    ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                        ui.spinner();
                        rtl::strong(ui, text, rtl_mode);
                    });
                });
                ui.add_space(8.0);
            } else if let Some((ref msg, is_err)) = self.status_message {
                let color = if is_err { palette.err } else { palette.ok };
                card_frame(palette).show(ui, |ui| {
                    ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                        rtl::colored(ui, msg, rtl_mode, 13.5, color);
                    });
                });
                ui.add_space(8.0);
            }

            if self.report.is_none() {
                ui.centered_and_justified(|ui| {
                    card_frame(palette).show(ui, |ui| {
                        ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                            rtl::heading(ui, l.app_title, rtl_mode);
                            ui.add_space(6.0);
                            rtl::label(ui, l.drop_hint, rtl_mode);
                            ui.add_space(12.0);
                            if rtl::button(ui, l.btn_open_project, rtl_mode).clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Premiere Pro Project", &["prproj", "xml"])
                                    .pick_file()
                            {
                                self.project_path = Some(path);
                                self.trigger_analyze();
                            }
                        });
                    });
                });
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
                rtl::heading(ui, l.summary_heading, rtl_mode);
                rtl::path_label(ui, &report.project_path.display().to_string(), palette.path);
                ui.add_space(6.0);

                let health = report.summary.health_score;
                let h_color = palette.health_color(health);
                rtl::colored(
                    ui,
                    &format!("{}: {health} / 100", l.health_score),
                    rtl_mode,
                    16.0,
                    h_color,
                );
                ui.add(
                    ProgressBar::new(f32::from(health) / 100.0)
                        .fill(h_color)
                        .desired_height(10.0),
                );
            });
        });

        ui.add_space(10.0);

        // KPI Grid (2 rows x 3 cards)
        let cache_str = report
            .cache
            .as_ref()
            .map_or_else(|| "-".to_owned(), |c| fmt_bytes(c.total_bytes, lang));

        let kpis: [(&str, String, String, Color32); 6] = [
            (
                l.total_media,
                report.summary.total_media.to_string(),
                format!("{}: {}", l.synthetic_media, report.summary.synthetic_media),
                palette.accent,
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
                palette.warn,
            ),
            (
                l.cache_total_size,
                cache_str,
                format!(
                    "{}: {} | {}: {}",
                    l.sequences, report.summary.sequence_count, l.bins, report.summary.bin_count
                ),
                palette.accent,
            ),
        ];

        ui.columns(3, |cols| {
            for (idx, (title, val, sub, color)) in kpis.iter().enumerate() {
                let col_idx = if rtl_mode { 2 - (idx % 3) } else { idx % 3 };
                card_frame(palette).show(&mut cols[col_idx], |ui| {
                    ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                        rtl::muted(ui, title, rtl_mode);
                        rtl::colored(ui, val, rtl_mode, 24.0, *color);
                        rtl::muted(ui, sub, rtl_mode);
                    });
                });
                cols[col_idx].add_space(8.0);
            }
        });

        ui.add_space(8.0);

        // Quick export bar
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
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
            card_frame(palette).show(ui, |ui| {
                rtl::colored(ui, l.no_missing_media, rtl_mode, 14.0, palette.ok);
            });
            return;
        }

        // Filter & bulk selection controls
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                let hint_job = rtl::bidi_layout_job(
                    l.filter_placeholder,
                    rtl_mode,
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().weak_text_color(),
                );
                ui.add(
                    TextEdit::singleline(&mut self.filter_query)
                        .hint_text(hint_job)
                        .desired_width(240.0),
                );
                if rtl::button(ui, l.btn_select_high_conf, rtl_mode).clicked() {
                    self.select_by_confidence(MatchConfidence::High);
                }
                if rtl::button(ui, l.btn_select_all_suggested, rtl_mode).clicked() {
                    self.select_by_confidence(MatchConfidence::Low);
                }
                if rtl::button(ui, l.btn_clear_selection, rtl_mode).clicked() {
                    self.selected_relinks.clear();
                }
                rtl::muted(
                    ui,
                    &format!("{}: {}", l.selected_for_repair, self.selected_relinks.len()),
                    rtl_mode,
                );
            });
        });

        ui.add_space(8.0);
        let q = self.filter_query.trim().to_lowercase();

        for item in &report.missing_media {
            if !q.is_empty()
                && !item.file_name.to_lowercase().contains(&q)
                && !item.original_path.to_lowercase().contains(&q)
            {
                continue;
            }
            self.render_missing_card(ui, palette, item, lang, rtl_mode);
            ui.add_space(6.0);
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
                ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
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

                    rtl::strong(ui, &item.file_name, rtl_mode);

                    if !item.used_in_sequences.is_empty() {
                        rtl::muted(
                            ui,
                            &format!(
                                "[{}: {}]",
                                l.col_sequences,
                                item.used_in_sequences.join(", ")
                            ),
                            rtl_mode,
                        );
                    }

                    if rtl::button(ui, l.btn_browse_manual, rtl_mode).clicked()
                        && let Some(picked) = rfd::FileDialog::new().pick_file()
                    {
                        self.manual_overrides.insert(item.object_id.clone(), picked);
                        self.selected_relinks.insert(item.object_id.clone());
                    }
                });

                rtl::muted(ui, l.col_original_path, rtl_mode);
                rtl::path_label(ui, &item.original_path, palette.err);

                if let Some(manual) = self.manual_overrides.get(&item.object_id).cloned() {
                    ui.add_space(4.0);
                    ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                        rtl::colored(ui, l.custom_path_label, rtl_mode, 12.5, palette.ok);
                        if rtl::button(ui, l.btn_clear, rtl_mode).clicked() {
                            self.manual_overrides.remove(&item.object_id);
                        }
                    });
                    rtl::path_label(ui, &manual.display().to_string(), palette.ok);
                } else if item.suggestions.is_empty() {
                    ui.add_space(4.0);
                    rtl::muted(ui, l.no_suggestion, rtl_mode);
                } else {
                    ui.add_space(4.0);
                    let chosen = self
                        .chosen_suggestion_idx
                        .get(&item.object_id)
                        .copied()
                        .unwrap_or(0);

                    for (s_idx, sugg) in item.suggestions.iter().enumerate() {
                        let conf_color = palette.confidence_color(sugg.confidence);
                        let badge = format!(
                            "{} ({}%) — {}",
                            confidence_label(sugg.confidence, lang),
                            sugg.score,
                            join_reasons(&sugg.reasons, lang)
                        );
                        ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                            if ui.radio(chosen == s_idx, "").clicked() {
                                self.chosen_suggestion_idx
                                    .insert(item.object_id.clone(), s_idx);
                                self.selected_relinks.insert(item.object_id.clone());
                            }
                            rtl::colored(ui, &badge, rtl_mode, 12.5, conf_color);
                        });
                        rtl::path_label(
                            ui,
                            &sugg.candidate_path.display().to_string(),
                            palette.path,
                        );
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
            card_frame(palette).show(ui, |ui| {
                rtl::colored(ui, l.no_duplicates, rtl_mode, 14.0, palette.ok);
            });
            return;
        }

        for group in &report.duplicates {
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                        rtl::colored(
                            ui,
                            duplicate_kind_label(group.kind, lang),
                            rtl_mode,
                            14.0,
                            palette.warn,
                        );
                        rtl::muted(
                            ui,
                            &format!(
                                "({} {} | {}: {})",
                                group.entries.len(),
                                l.col_files,
                                l.col_reclaimable,
                                fmt_bytes(group.reclaimable_bytes, lang)
                            ),
                            rtl_mode,
                        );
                    });
                    for entry in &group.entries {
                        rtl::path_label(ui, &entry.path, palette.path);
                    }
                });
            });
            ui.add_space(6.0);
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
            card_frame(palette).show(ui, |ui| {
                rtl::colored(ui, l.no_unused_media, rtl_mode, 14.0, palette.ok);
            });
            return;
        }

        for u in &report.unused_media {
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                        rtl::strong(ui, &u.file_name, rtl_mode);
                        let (st_lbl, st_col) = if u.is_online {
                            (l.status_online, palette.ok)
                        } else {
                            (l.status_offline, palette.err)
                        };
                        rtl::colored(ui, st_lbl, rtl_mode, 12.5, st_col);
                        if let Some(sz) = u.size_bytes {
                            rtl::muted(ui, &fmt_bytes(sz, lang), rtl_mode);
                        }
                        if !u.bin_paths.is_empty() {
                            rtl::muted(ui, &u.bin_paths.join(", "), rtl_mode);
                        }
                    });
                    rtl::path_label(ui, &u.original_path, palette.path);
                });
            });
            ui.add_space(5.0);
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
            card_frame(palette).show(ui, |ui| {
                rtl::muted(ui, l.no_cache_found, rtl_mode);
            });
            return;
        };

        if cache.total_files == 0 {
            card_frame(palette).show(ui, |ui| {
                rtl::muted(ui, l.no_cache_found, rtl_mode);
            });
            return;
        }

        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::colored(
                    ui,
                    &format!(
                        "{}: {} ({} {})",
                        l.cache_total_size,
                        fmt_bytes(cache.total_bytes, lang),
                        cache.total_files,
                        l.col_files
                    ),
                    rtl_mode,
                    16.0,
                    palette.accent,
                );
                rtl::muted(
                    ui,
                    &format!(
                        "{}: {} ({} {})",
                        l.cache_project_matched,
                        fmt_bytes(cache.project_matched_bytes, lang),
                        cache.project_matched_files,
                        l.col_files
                    ),
                    rtl_mode,
                );
            });
        });

        ui.add_space(8.0);
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::strong(ui, l.cache_categories, rtl_mode);
                ui.add_space(4.0);
                let total = cache.total_bytes.max(1) as f32;
                for cat in &cache.categories {
                    let frac = (cat.total_bytes as f32 / total).clamp(0.01, 1.0);
                    rtl::label(
                        ui,
                        &format!(
                            "{} — {} ({} {})",
                            cache_category_label(cat.category, lang),
                            fmt_bytes(cat.total_bytes, lang),
                            cat.file_count,
                            l.col_files
                        ),
                        rtl_mode,
                    );
                    ui.add(
                        ProgressBar::new(frac)
                            .fill(palette.accent)
                            .desired_height(8.0),
                    );
                    ui.add_space(4.0);
                }
            });
        });

        ui.add_space(8.0);
        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::strong(ui, l.cache_locations, rtl_mode);
                for loc in &cache.scanned_locations {
                    if !loc.exists && loc.file_count == 0 {
                        continue;
                    }
                    rtl::label(
                        ui,
                        &format!(
                            "{} — {} ({} {})",
                            loc.label,
                            fmt_bytes(loc.total_bytes, lang),
                            loc.file_count,
                            l.col_files
                        ),
                        rtl_mode,
                    );
                    rtl::path_label(ui, &loc.path.display().to_string(), palette.path);
                    ui.add_space(4.0);
                }
            });
        });
    }

    fn render_repair_tab(&mut self, ui: &mut Ui, palette: Palette) {
        let lang = self.language;
        let rtl_mode = lang.is_rtl();
        let l = Labels::for_lang(lang);

        rtl::heading(ui, l.repair_heading, rtl_mode);
        ui.add_space(6.0);

        card_frame(palette).show(ui, |ui| {
            ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                rtl::colored(ui, l.safe_copy_notice, rtl_mode, 13.0, palette.ok);
                ui.add_space(8.0);

                rtl::muted(ui, l.repair_output_path, rtl_mode);
                ui.add(
                    TextEdit::singleline(&mut self.custom_output_path).desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);

                rtl::muted(ui, l.repair_backup_path, rtl_mode);
                ui.add(
                    TextEdit::singleline(&mut self.custom_backup_dir).desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);

                let actions = self.collect_selected_actions();
                rtl::strong(
                    ui,
                    &format!("{}: {}", l.selected_for_repair, actions.len()),
                    rtl_mode,
                );
                ui.add_space(6.0);

                let can_run = !actions.is_empty() && self.busy.is_none();
                ui.with_layout(rtl::row_layout(rtl_mode), |ui| {
                    if ui
                        .add_enabled(
                            can_run,
                            egui::Button::new(rtl::bidi_layout_job(
                                l.btn_apply_repair,
                                rtl_mode,
                                egui::TextStyle::Button.resolve(ui.style()),
                                Color32::WHITE,
                            ))
                            .fill(palette.ok),
                        )
                        .clicked()
                    {
                        self.trigger_repair(false);
                    }
                    if ui
                        .add_enabled(
                            can_run,
                            egui::Button::new(rtl::bidi_layout_job(
                                l.btn_dry_run_repair,
                                rtl_mode,
                                egui::TextStyle::Button.resolve(ui.style()),
                                ui.visuals().strong_text_color(),
                            )),
                        )
                        .clicked()
                    {
                        self.trigger_repair(true);
                    }
                    if rtl::button(ui, l.btn_export_html, rtl_mode).clicked() {
                        self.export_report_dialog(ExportFormat::Html);
                    }
                    if rtl::button(ui, l.btn_export_md, rtl_mode).clicked() {
                        self.export_report_dialog(ExportFormat::Markdown);
                    }
                });
            });
        });

        if let Some(ref outcome) = self.last_repair {
            ui.add_space(10.0);
            card_frame(palette).show(ui, |ui| {
                ui.with_layout(rtl::column_layout(rtl_mode), |ui| {
                    if outcome.dry_run {
                        rtl::colored(ui, l.repair_dry_run_badge, rtl_mode, 13.5, palette.warn);
                    }
                    let ver_lbl = if outcome.verified_ok {
                        l.status_yes
                    } else {
                        l.status_no
                    };
                    rtl::colored(
                        ui,
                        &format!("{}: {ver_lbl}", l.repair_verified),
                        rtl_mode,
                        14.0,
                        if outcome.verified_ok {
                            palette.ok
                        } else {
                            palette.err
                        },
                    );
                    if let Some(ref bpath) = outcome.backup_path {
                        rtl::muted(ui, l.repair_backup_path, rtl_mode);
                        rtl::path_label(ui, &bpath.display().to_string(), palette.path);
                    }
                    rtl::muted(ui, l.repair_output_path, rtl_mode);
                    rtl::path_label(ui, &outcome.output_path.display().to_string(), palette.ok);
                });
            });
        }
    }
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
            dark_mode: true,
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
}
