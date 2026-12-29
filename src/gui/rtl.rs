use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, InnerResponse, Layout, Response, Stroke, Ui,
    vec2,
};
use unicode_bidi::{BidiInfo, Level};

use crate::core::sanitize::{sanitize_display_text, truncate_display_middle};
use crate::gui::theme::Palette;

/// A single unidirectional text run ordered visually from left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualRun {
    pub text: String,
    pub is_rtl: bool,
}

/// Splits `text` into sanitized visual left-to-right runs using Unicode Bidirectional Algorithm (UAX #9).
///
/// All `BiDi` Trojan-Source overrides/isolates (`U+202A..=U+202E`, `U+2066..=U+2069`,
/// `U+200E..=U+200F`, `U+061C`), ANSI escapes, and C0/C1 control chars are stripped prior to
/// UAX #9 ordering so untrusted `.prproj` strings can never spoof filenames or scramble layout.
///
/// Pure Arabic runs remain in logical order inside each [`VisualRun`] because `epaint` 0.38+
/// shapes runs natively with `harfrust` (OpenType GSUB/GPOS contextual shaping + RTL glyph layout).
/// Neutral-only RTL punctuation runs (e.g., mirrored parentheses around numbers) are mirrored
/// explicitly since `harfrust::Buffer::guess_segment_properties` defaults neutral-only segments to LTR.
pub fn compute_visual_runs(text: &str, rtl_base: bool) -> Vec<VisualRun> {
    let clean = sanitize_display_text(text);
    if clean.is_empty() {
        return Vec::new();
    }
    if !rtl_base && !contains_rtl_script(&clean) {
        return vec![VisualRun {
            text: clean,
            is_rtl: false,
        }];
    }

    let base_level = if rtl_base {
        Some(Level::rtl())
    } else {
        Some(Level::ltr())
    };
    let bidi = BidiInfo::new(&clean, base_level);
    let mut out = Vec::new();

    for (p_idx, para) in bidi.paragraphs.iter().enumerate() {
        if p_idx > 0 {
            out.push(VisualRun {
                text: "\n".to_owned(),
                is_rtl: rtl_base,
            });
        }
        let line_range = para.range.clone();
        let Some(para_slice) = clean.get(line_range.clone()) else {
            continue;
        };
        let trimmed_end = para_slice.trim_end_matches(['\n', '\r']).len() + line_range.start;
        let active_range = line_range.start..trimmed_end;
        if active_range.is_empty() {
            continue;
        }

        let (levels, runs) = bidi.visual_runs(para, active_range);
        for run in runs {
            let Some(slice) = clean.get(run.clone()) else {
                continue;
            };
            if slice.is_empty() {
                continue;
            }
            let is_rtl = levels.get(run.start).is_some_and(Level::is_rtl);
            let run_text = if is_rtl && !contains_rtl_script(slice) {
                mirror_neutral_rtl_run(slice)
            } else {
                slice.to_owned()
            };
            out.push(VisualRun {
                text: run_text,
                is_rtl,
            });
        }
    }

    out
}

/// Returns `true` if `s` contains Arabic or Hebrew script codepoints.
pub fn contains_rtl_script(s: &str) -> bool {
    s.chars().any(|ch| {
        matches!(
            ch as u32,
            0x0590..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
        )
    })
}

fn mirror_neutral_rtl_run(s: &str) -> String {
    s.chars()
        .rev()
        .map(|c| match c {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            '{' => '}',
            '}' => '{',
            '<' => '>',
            '>' => '<',
            other => other,
        })
        .collect()
}

/// Pushes a single unmerged [`LayoutSection`] into `job`, avoiding `LayoutJob::append`'s
/// automatic merging of adjacent sections with identical [`TextFormat`] (which would collapse
/// UAX #9 visual runs back into a single string in `epaint` 0.38+).
fn push_unmerged_section(job: &mut LayoutJob, text: &str, format: TextFormat) {
    let start = job.text.len();
    job.text.push_str(text);
    let end = job.text.len();
    job.sections.push(LayoutSection {
        leading_space: 0.0,
        wrap_indent: 0.0,
        byte_range: ByteIndex(start)..ByteIndex(end),
        format,
    });
}

/// Builds an egui [`LayoutJob`] with exact UAX #9 visual run order and `HarfRust` shaping.
pub fn bidi_layout_job(text: &str, rtl: bool, font_id: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob {
        halign: if rtl { Align::Max } else { Align::Min },
        ..Default::default()
    };

    let runs = compute_visual_runs(text, rtl);
    let format = TextFormat::simple(font_id, color);
    if runs.is_empty() {
        push_unmerged_section(&mut job, "", format);
        return job;
    }

    for run in runs {
        push_unmerged_section(&mut job, &run.text, format.clone());
    }
    job
}

/// Builds a sanitized, strictly LTR monospace [`LayoutJob`] for filesystem paths so Windows/POSIX
/// paths never scramble inside Arabic RTL views and can never inject BiDi/control characters.
pub fn ltr_path_job(path: &str, size: f32, color: Color32) -> LayoutJob {
    let clean = sanitize_display_text(path);
    let mut job = LayoutJob {
        halign: Align::Min,
        ..Default::default()
    };
    job.append(
        &clean,
        0.0,
        TextFormat::simple(FontId::new(size, FontFamily::Monospace), color),
    );
    job
}

/// Horizontal row layout flipped automatically for Arabic RTL mode.
pub fn row_layout(rtl: bool) -> Layout {
    if rtl {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    }
}

/// Wrapping horizontal row layout flipped automatically for Arabic RTL mode.
pub fn row_wrap_layout(rtl: bool) -> Layout {
    if rtl {
        Layout::right_to_left(Align::Center).with_main_wrap(true)
    } else {
        Layout::left_to_right(Align::Center).with_main_wrap(true)
    }
}

/// Vertical column layout aligned to the reading start edge (right for RTL, left for LTR).
pub fn column_layout(rtl: bool) -> Layout {
    if rtl {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    }
}

/// Renders a compact single-row horizontal container (LTR or RTL) WITHOUT expanding vertically
/// to fill the parent panel's remaining height.
pub fn row<R>(ui: &mut Ui, rtl: bool, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let width = ui.available_width().max(0.0);
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(vec2(width, height), row_layout(rtl), add_contents)
}

/// Renders a wrapping horizontal container (LTR or RTL) with compact height so toolbars
/// and action strips wrap gracefully on narrower windows without clipping.
pub fn row_wrapped<R>(
    ui: &mut Ui,
    rtl: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let width = ui.available_width().max(0.0);
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(vec2(width, height), row_wrap_layout(rtl), add_contents)
}

/// Renders a standard body label with proper bidi run ordering and wrapping.
pub fn label(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders a slightly larger emphasized label with proper bidi run ordering.
pub fn strong(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let mut font_id = egui::TextStyle::Body.resolve(ui.style());
    font_id.size += 1.0;
    let color = ui.visuals().strong_text_color();
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders a section heading with proper bidi run ordering.
pub fn heading(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Heading.resolve(ui.style());
    let color = ui.visuals().strong_text_color();
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders muted secondary text with proper bidi run ordering and high legibility.
pub fn muted(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = FontId::new(12.0, FontFamily::Proportional);
    let color = ui.visuals().weak_text_color();
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders muted secondary text in an explicit palette muted color for guaranteed contrast.
pub fn muted_with_color(ui: &mut Ui, text: &str, rtl: bool, color: Color32) -> Response {
    let font_id = FontId::new(12.0, FontFamily::Proportional);
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders colored text at a custom size with proper bidi run ordering.
pub fn colored(ui: &mut Ui, text: &str, rtl: bool, size: f32, color: Color32) -> Response {
    let font_id = FontId::new(size, FontFamily::Proportional);
    ui.add(egui::Label::new(bidi_layout_job(text, rtl, font_id, color)).wrap())
}

/// Renders a single-line non-wrapping colored label (for headers and compact strips).
pub fn colored_inline(ui: &mut Ui, text: &str, rtl: bool, size: f32, color: Color32) -> Response {
    let font_id = FontId::new(size, FontFamily::Proportional);
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders a tabular numeric value cleanly. Pure Latin/numeric values render strictly LTR
/// in monospace so scores (`69 / 100`) and sizes (`2.43 MB`) align crisply; values with
/// Arabic units (`1.13 م.ب`) use UAX #9 `BiDi` shaping so Arabic units never invert.
pub fn tabular_value(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let clean = sanitize_display_text(text);
    if contains_rtl_script(&clean) {
        let font_id = FontId::new(size, FontFamily::Proportional);
        return ui.label(bidi_layout_job(&clean, true, font_id, color));
    }
    let mut job = LayoutJob {
        halign: Align::Min,
        ..Default::default()
    };
    job.append(
        &clean,
        0.0,
        TextFormat::simple(FontId::new(size, FontFamily::Monospace), color),
    );
    ui.label(job)
}

/// Renders a clickable neutral button whose label respects Arabic RTL bidi ordering.
pub fn button(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let color = ui.visuals().strong_text_color();
    ui.button(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders a clickable filled primary/semantic action button with crisp contrast.
pub fn filled_button(
    ui: &mut Ui,
    enabled: bool,
    text: &str,
    rtl: bool,
    fill: Color32,
    fg: Color32,
) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    ui.add_enabled(
        enabled,
        egui::Button::new(bidi_layout_job(text, rtl, font_id, fg))
            .fill(fill)
            .stroke(Stroke::NONE),
    )
}

/// Renders a selectable tab/item label with proper bidi run ordering.
pub fn selectable_label(ui: &mut Ui, selected: bool, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let color = if selected {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    ui.selectable_label(selected, bidi_layout_job(text, rtl, font_id, color))
}

/// Renders an inline checkbox paired with a clickable BiDi-aware label.
pub fn checkbox(
    ui: &mut Ui,
    checked: &mut bool,
    text: &str,
    rtl: bool,
    muted_color: Color32,
) -> bool {
    let mut changed = false;
    row(ui, rtl, |ui| {
        if ui.checkbox(checked, "").changed() {
            changed = true;
        }
        let resp = ui.add(
            egui::Label::new(bidi_layout_job(
                text,
                rtl,
                FontId::new(12.0, FontFamily::Proportional),
                muted_color,
            ))
            .wrap()
            .sense(egui::Sense::click()),
        );
        if resp.clicked() {
            *checked = !*checked;
            changed = true;
        }
    });
    changed
}

/// Renders a restrained rectangular Aegis Native status badge (zero neon pill soup).
pub fn badge(ui: &mut Ui, text: &str, rtl: bool, fg: Color32, bg: Color32, border: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            let font_id = FontId::new(11.5, FontFamily::Proportional);
            ui.label(bidi_layout_job(text, rtl, font_id, fg));
        });
}

/// Renders a true Windows 11 Fluent `NavigationView` sidebar item: full-width clickable row,
/// 3px vertical accent indicator bar on the reading-start edge when selected, label anchored
/// cleanly to the reading-start edge, and optional tabular count badge on the opposite edge.
pub fn nav_item(
    ui: &mut Ui,
    selected: bool,
    enabled: bool,
    label_text: &str,
    count: Option<usize>,
    rtl: bool,
    palette: Palette,
) -> Response {
    let width = ui.available_width().max(120.0);
    let height = 32.0;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bg = if selected {
            palette.accent_tint
        } else if enabled && response.hovered() {
            palette.bg_subtle
        } else {
            Color32::TRANSPARENT
        };
        let border = if selected {
            Stroke::new(1.0, palette.border)
        } else {
            Stroke::NONE
        };
        painter.rect(
            rect,
            CornerRadius::same(5),
            bg,
            border,
            egui::StrokeKind::Inside,
        );

        // Windows 11 Fluent 3px vertical reading-start accent pill on active item
        if selected {
            let bar_h = 16.0;
            let bar_y = rect.center().y - bar_h * 0.5;
            let bar_x = if rtl {
                rect.right() - 4.0
            } else {
                rect.left() + 1.0
            };
            let bar_rect = egui::Rect::from_min_size(egui::pos2(bar_x, bar_y), vec2(3.0, bar_h));
            painter.rect_filled(bar_rect, CornerRadius::same(2), palette.accent);
        }

        let fg = if !enabled {
            palette.muted
        } else if selected {
            palette.accent
        } else {
            palette.ink
        };

        // Paint label cleanly anchored to reading start (left in LTR, right in RTL)
        let mut job = bidi_layout_job(
            label_text,
            rtl,
            FontId::new(13.0, FontFamily::Proportional),
            fg,
        );
        // Use Align::Min on the galley so galley.rect starts at x=0 for predictable positioning.
        job.halign = Align::Min;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let label_y = rect.center().y - galley.size().y * 0.5;
        let label_x = if rtl {
            rect.right() - 12.0 - galley.size().x
        } else {
            rect.left() + 12.0
        };
        painter.galley(egui::pos2(label_x, label_y), galley, fg);

        // Optional tabular count anchored cleanly to opposite edge
        if let Some(n) = count
            && n > 0
        {
            let count_str = n.to_string();
            let count_galley = ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    count_str,
                    FontId::new(11.5, FontFamily::Monospace),
                    if selected {
                        palette.accent
                    } else {
                        palette.muted
                    },
                )
            });
            let pill_w = (count_galley.size().x + 10.0).max(22.0);
            let pill_h = 18.0;
            let pill_x = if rtl {
                rect.left() + 8.0
            } else {
                rect.right() - 8.0 - pill_w
            };
            let pill_rect = egui::Rect::from_min_size(
                egui::pos2(pill_x, rect.center().y - pill_h * 0.5),
                vec2(pill_w, pill_h),
            );
            painter.rect(
                pill_rect,
                CornerRadius::same(3),
                if selected {
                    palette.bg_card
                } else {
                    palette.bg_subtle
                },
                Stroke::new(1.0, palette.border),
                egui::StrokeKind::Inside,
            );
            let text_pos = egui::pos2(
                pill_rect.center().x - count_galley.size().x * 0.5,
                pill_rect.center().y - count_galley.size().y * 0.5,
            );
            painter.galley(
                text_pos,
                count_galley,
                if selected {
                    palette.accent
                } else {
                    palette.muted
                },
            );
        }
    }

    response
}

/// Renders a filesystem path strictly LTR in monospace with wrapping so drive letters and
/// slashes stay intact without blowing out panel widths.
pub fn path_label(ui: &mut Ui, path: &str, color: Color32) -> Response {
    ui.add(egui::Label::new(ltr_path_job(path, 12.0, color)).wrap())
}

/// Renders a middle-truncated LTR monospace path (for compact sidebar rows) with a full-path tooltip.
pub fn path_label_truncated(ui: &mut Ui, path: &str, max_chars: usize, color: Color32) -> Response {
    let full = sanitize_display_text(path);
    let short = truncate_display_middle(&full, max_chars);
    let resp = ui.label(ltr_path_job(&short, 11.5, color));
    if short == full {
        resp
    } else {
        resp.on_hover_text(full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_mixed_arabic_and_numbers_visually() {
        let runs = compute_visual_runs("وسائط مفقودة (12)", true);
        // Visual LTR run order for UAX #9 + HarfRust:
        // 1) neutral RTL ")" mirrored to "("
        // 2) LTR number "12"
        // 3) RTL Arabic run "وسائط مفقودة (" (HarfRust shapes RTL and mirrors trailing '(' to leading ')')
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].text, "(");
        assert!(runs[0].is_rtl);
        assert_eq!(runs[1].text, "12");
        assert!(!runs[1].is_rtl);
        assert_eq!(runs[2].text, "وسائط مفقودة (");
        assert!(runs[2].is_rtl);
    }

    #[test]
    fn reorders_mixed_arabic_and_english_identifiers() {
        let runs = compute_visual_runs("مشروع ProjMedic جاهز", true);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].text.trim(), "جاهز");
        assert!(runs[0].is_rtl);
        assert_eq!(runs[1].text, "ProjMedic");
        assert!(!runs[1].is_rtl);
        assert_eq!(runs[2].text.trim(), "مشروع");
        assert!(runs[2].is_rtl);
    }

    #[test]
    fn keeps_pure_english_ltr_untouched() {
        let runs = compute_visual_runs("Missing Media (12)", false);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "Missing Media (12)");
        assert!(!runs[0].is_rtl);
    }

    #[test]
    fn detects_arabic_script() {
        assert!(contains_rtl_script("فحص المشروع"));
        assert!(!contains_rtl_script(r"C:\Footage\A001.mp4"));
    }

    #[test]
    fn neutralizes_bidi_trojan_source_and_ansi_in_visual_runs_and_paths() {
        let spoofed = "clip\u{202E}4pm.exe\x1b[31m\0";
        let runs = compute_visual_runs(spoofed, false);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "clip4pm.exe");

        let spoofed_path = "C:\\Media\\clip\u{202E}4pm.exe\x1b]52;c;abc\x07";
        let clean_job = ltr_path_job(spoofed_path, 12.0, Color32::WHITE);
        assert_eq!(clean_job.text, r"C:\Media\clip4pm.exe");
    }

    #[test]
    fn bidi_layout_job_preserves_unmerged_sections_for_mixed_arabic_and_ltr() {
        for text in [
            "وسائط مفقودة (12)",
            "مشروع ProjMedic جاهز",
            "صحة المشروع: 95 / 100",
        ] {
            let runs = compute_visual_runs(text, true);
            assert!(
                runs.len() > 1,
                "expected multiple visual runs for '{text}', got {}",
                runs.len()
            );

            let job = bidi_layout_job(text, true, FontId::proportional(14.0), Color32::WHITE);
            assert_eq!(
                job.sections.len(),
                runs.len(),
                "epaint must receive one unmerged LayoutSection per visual run for '{text}'"
            );
            for (section, run) in job.sections.iter().zip(&runs) {
                assert_eq!(
                    &job.text[section.byte_range.start.0..section.byte_range.end.0],
                    run.text
                );
            }
        }
    }
}
