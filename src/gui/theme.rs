use egui::{Color32, Context, CornerRadius, Margin, Stroke, Visuals};

use crate::core::model::MatchConfidence;

/// Semantic palette for `ProjMedic`'s Aegis Native Light and Dark themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg_canvas: Color32,
    pub bg_card: Color32,
    pub bg_subtle: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub ink: Color32,
    pub accent: Color32,
    pub accent_button: Color32,
    pub accent_tint: Color32,
    pub ok: Color32,
    pub ok_button: Color32,
    pub ok_tint: Color32,
    pub warn: Color32,
    pub warn_tint: Color32,
    pub err: Color32,
    pub err_tint: Color32,
    pub muted: Color32,
    pub path: Color32,
    pub on_accent: Color32,
}

impl Palette {
    /// Neutral Graphite Dark palette (`#111318` / `#181B22` / `#2A303C` / `#F1F5F9` / `#3B82F6`).
    pub const fn dark() -> Self {
        Self {
            bg_canvas: Color32::from_rgb(17, 19, 24),
            bg_card: Color32::from_rgb(24, 27, 34),
            bg_subtle: Color32::from_rgb(31, 36, 46),
            border: Color32::from_rgb(42, 48, 60),
            border_strong: Color32::from_rgb(58, 67, 84),
            ink: Color32::from_rgb(241, 245, 249),
            accent: Color32::from_rgb(59, 130, 246),
            accent_button: Color32::from_rgb(37, 99, 235),
            accent_tint: Color32::from_rgb(24, 38, 62),
            ok: Color32::from_rgb(52, 211, 153),
            ok_button: Color32::from_rgb(15, 118, 64),
            ok_tint: Color32::from_rgb(19, 44, 36),
            warn: Color32::from_rgb(251, 191, 36),
            warn_tint: Color32::from_rgb(47, 38, 19),
            err: Color32::from_rgb(248, 113, 113),
            err_tint: Color32::from_rgb(52, 25, 28),
            muted: Color32::from_rgb(148, 163, 184),
            path: Color32::from_rgb(147, 197, 253),
            on_accent: Color32::from_rgb(255, 255, 255),
        }
    }

    /// Windows 11 Fluent Light palette (`#F6F8FB` / `#FFFFFF` / `#DCE3EC` / `#0B1220` / `#0067C0`).
    pub const fn light() -> Self {
        Self {
            bg_canvas: Color32::from_rgb(246, 248, 251),
            bg_card: Color32::from_rgb(255, 255, 255),
            bg_subtle: Color32::from_rgb(238, 242, 246),
            border: Color32::from_rgb(220, 227, 236),
            border_strong: Color32::from_rgb(197, 208, 223),
            ink: Color32::from_rgb(11, 18, 32),
            accent: Color32::from_rgb(0, 103, 192),
            accent_button: Color32::from_rgb(0, 103, 192),
            accent_tint: Color32::from_rgb(235, 244, 252),
            ok: Color32::from_rgb(16, 124, 65),
            ok_button: Color32::from_rgb(16, 124, 65),
            ok_tint: Color32::from_rgb(236, 247, 241),
            warn: Color32::from_rgb(154, 103, 0),
            warn_tint: Color32::from_rgb(253, 246, 231),
            err: Color32::from_rgb(196, 43, 28),
            err_tint: Color32::from_rgb(253, 239, 237),
            muted: Color32::from_rgb(74, 85, 104),
            path: Color32::from_rgb(15, 76, 129),
            on_accent: Color32::from_rgb(255, 255, 255),
        }
    }

    pub const fn for_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub const fn confidence_color(self, conf: MatchConfidence) -> Color32 {
        match conf {
            MatchConfidence::Exact => self.ok,
            MatchConfidence::High => self.accent,
            MatchConfidence::Medium => self.warn,
            MatchConfidence::Low => self.err,
        }
    }

    pub const fn confidence_tint(self, conf: MatchConfidence) -> Color32 {
        match conf {
            MatchConfidence::Exact => self.ok_tint,
            MatchConfidence::High => self.accent_tint,
            MatchConfidence::Medium => self.warn_tint,
            MatchConfidence::Low => self.err_tint,
        }
    }

    pub const fn health_color(self, score: u8) -> Color32 {
        if score >= 85 {
            self.ok
        } else if score >= 60 {
            self.warn
        } else {
            self.err
        }
    }
}

/// Applies `ProjMedic`'s Aegis Native Fluent Light or Neutral Graphite Dark theme to `ctx`.
pub fn apply_theme(ctx: &Context, dark_mode: bool) {
    let p = Palette::for_mode(dark_mode);
    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.override_text_color = Some(p.ink);
    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.faint_bg_color = p.bg_subtle;
    visuals.extreme_bg_color = if dark_mode {
        Color32::from_rgb(13, 15, 20)
    } else {
        p.bg_card
    };
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warn;
    visuals.error_fg_color = p.err;

    visuals.selection.bg_fill = p.accent_tint;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    // Non-interactive surfaces & hairline dividers
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_subtle;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    // Inactive controls (buttons, inputs, checkboxes)
    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    // Hovered controls
    visuals.widgets.hovered.bg_fill = p.bg_subtle;
    visuals.widgets.hovered.weak_bg_fill = p.bg_subtle;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    // Active / pressed controls
    visuals.widgets.active.bg_fill = p.accent_tint;
    visuals.widgets.active.weak_bg_fill = p.accent_tint;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    // Open popups / menus
    visuals.widgets.open.bg_fill = p.bg_subtle;
    visuals.widgets.open.weak_bg_fill = p.bg_subtle;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.open.corner_radius = CornerRadius::same(4);

    let theme = if dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |style| {
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size = egui::vec2(36.0, 26.0);
    });
}

/// Builds a restrained Aegis Native card [`egui::Frame`] with hairline 1px border.
pub fn card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(14))
}

/// Builds a subtle inset card [`egui::Frame`] for secondary controls and callouts.
pub fn subtle_frame(palette: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.bg_subtle)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(12, 8))
}

/// Builds a compact status/alert banner frame using restrained semantic tinting.
pub fn banner_frame(fill: Color32, border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(12, 8))
}

/// Computes the WCAG 2.1 relative contrast ratio between two opaque [`Color32`] colors.
pub fn wcag_contrast_ratio(a: Color32, b: Color32) -> f64 {
    fn channel(v: u8) -> f64 {
        let s = f64::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    fn rel_lum(c: Color32) -> f64 {
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }
    let l1 = rel_lum(a);
    let l2 = rel_lum(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_palettes_meet_wcag_aa_and_primary_ink_aaa_contrast() {
        for (name, p) in [("light", Palette::light()), ("dark", Palette::dark())] {
            // Primary ink on canvas & card >= 7:1 (AAA)
            assert!(
                wcag_contrast_ratio(p.ink, p.bg_canvas) >= 7.0,
                "{name} primary ink vs canvas contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.ink, p.bg_card) >= 7.0,
                "{name} primary ink vs card contrast too low"
            );
            // Muted text >= 4.5:1 (AA)
            assert!(
                wcag_contrast_ratio(p.muted, p.bg_card) >= 4.5,
                "{name} muted vs card contrast too low"
            );
            // Semantic tones & path ink >= 4.5:1 (AA) on card surface
            assert!(
                wcag_contrast_ratio(p.accent, p.bg_card) >= 4.5,
                "{name} accent vs card contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.path, p.bg_card) >= 4.5,
                "{name} path vs card contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.ok, p.bg_card) >= 4.5,
                "{name} ok vs card contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.warn, p.bg_card) >= 4.5,
                "{name} warn vs card contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.err, p.bg_card) >= 4.5,
                "{name} err vs card contrast too low"
            );
            // Primary & safe filled buttons >= 4.5:1 with white ink
            assert!(
                wcag_contrast_ratio(p.on_accent, p.accent_button) >= 4.5,
                "{name} on_accent vs accent_button contrast too low"
            );
            assert!(
                wcag_contrast_ratio(p.on_accent, p.ok_button) >= 4.5,
                "{name} on_accent vs ok_button contrast too low"
            );
        }
    }
}
