use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{Align, Color32, FontFamily, FontId, Layout, Response, Ui};
use unicode_bidi::{BidiInfo, Level};

/// A single unidirectional text run ordered visually from left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualRun {
    pub text: String,
    pub is_rtl: bool,
}

/// Splits `text` into visual left-to-right runs using Unicode Bidirectional Algorithm (UAX #9).
///
/// Pure Arabic runs remain in logical order inside each [`VisualRun`] because `epaint` 0.38+
/// shapes runs natively with `harfrust` (OpenType GSUB/GPOS contextual shaping + RTL glyph layout).
/// Neutral-only RTL punctuation runs (e.g., mirrored parentheses around numbers) are mirrored
/// explicitly since `harfrust::Buffer::guess_segment_properties` defaults neutral-only segments to LTR.
pub fn compute_visual_runs(text: &str, rtl_base: bool) -> Vec<VisualRun> {
    if text.is_empty() {
        return Vec::new();
    }
    if !rtl_base && !contains_rtl_script(text) {
        return vec![VisualRun {
            text: text.to_owned(),
            is_rtl: false,
        }];
    }

    let base_level = if rtl_base {
        Some(Level::rtl())
    } else {
        Some(Level::ltr())
    };
    let bidi = BidiInfo::new(text, base_level);
    let mut out = Vec::new();

    for (p_idx, para) in bidi.paragraphs.iter().enumerate() {
        if p_idx > 0 {
            out.push(VisualRun {
                text: "\n".to_owned(),
                is_rtl: rtl_base,
            });
        }
        let line_range = para.range.clone();
        // Exclude trailing line break from paragraph range before visual reordering.
        let trimmed_end = text[line_range.clone()]
            .trim_end_matches(['\n', '\r'])
            .len()
            + line_range.start;
        let active_range = line_range.start..trimmed_end;
        if active_range.is_empty() {
            continue;
        }

        let (levels, runs) = bidi.visual_runs(para, active_range);
        for run in runs {
            let slice = &text[run.clone()];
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

/// Builds a strictly LTR monospace [`LayoutJob`] for filesystem paths so Windows/POSIX paths
/// never scramble inside Arabic RTL views.
pub fn ltr_path_job(path: &str, size: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob {
        halign: Align::Min,
        ..Default::default()
    };
    job.append(
        path,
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

/// Vertical column layout aligned to the reading start edge (right for RTL, left for LTR).
pub fn column_layout(rtl: bool) -> Layout {
    if rtl {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    }
}

/// Renders a standard body label with proper bidi run ordering.
pub fn label(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders a slightly larger emphasized label with proper bidi run ordering.
pub fn strong(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let mut font_id = egui::TextStyle::Body.resolve(ui.style());
    font_id.size += 1.0;
    let color = ui.visuals().strong_text_color();
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders a section heading with proper bidi run ordering.
pub fn heading(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Heading.resolve(ui.style());
    let color = ui.visuals().strong_text_color();
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders muted secondary text with proper bidi run ordering.
pub fn muted(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Small.resolve(ui.style());
    let color = ui.visuals().weak_text_color();
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders colored text at a custom size with proper bidi run ordering.
pub fn colored(ui: &mut Ui, text: &str, rtl: bool, size: f32, color: Color32) -> Response {
    let font_id = FontId::new(size, FontFamily::Proportional);
    ui.label(bidi_layout_job(text, rtl, font_id, color))
}

/// Renders a clickable button whose label respects Arabic RTL bidi ordering.
pub fn button(ui: &mut Ui, text: &str, rtl: bool) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let color = ui.visuals().strong_text_color();
    ui.button(bidi_layout_job(text, rtl, font_id, color))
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

/// Renders a filesystem path strictly LTR in monospace so drive letters and slashes stay intact.
pub fn path_label(ui: &mut Ui, path: &str, color: Color32) -> Response {
    ui.label(ltr_path_job(path, 12.5, color))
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
