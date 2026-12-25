use egui::{Color32, Context, CornerRadius, Margin, Stroke, Visuals};

use crate::core::model::MatchConfidence;

/// Semantic palette for `ProjMedic`'s studio dark and light modes.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_card: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub muted: Color32,
    pub path: Color32,
}

impl Palette {
    pub const fn dark() -> Self {
        Self {
            bg_card: Color32::from_rgb(27, 34, 48),
            border: Color32::from_rgb(51, 65, 85),
            accent: Color32::from_rgb(56, 189, 248),
            ok: Color32::from_rgb(34, 197, 94),
            warn: Color32::from_rgb(245, 158, 11),
            err: Color32::from_rgb(239, 68, 68),
            muted: Color32::from_rgb(148, 163, 184),
            path: Color32::from_rgb(125, 211, 252),
        }
    }

    pub const fn light() -> Self {
        Self {
            bg_card: Color32::from_rgb(255, 255, 255),
            border: Color32::from_rgb(203, 213, 225),
            accent: Color32::from_rgb(2, 132, 199),
            ok: Color32::from_rgb(22, 163, 74),
            warn: Color32::from_rgb(217, 119, 6),
            err: Color32::from_rgb(220, 38, 38),
            muted: Color32::from_rgb(71, 85, 105),
            path: Color32::from_rgb(3, 105, 161),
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

/// Applies `ProjMedic`'s clean studio theme to the egui [`Context`].
pub fn apply_theme(ctx: &Context, dark_mode: bool) {
    let mut visuals = if dark_mode {
        let mut v = Visuals::dark();
        v.panel_fill = Color32::from_rgb(15, 23, 42);
        v.window_fill = Color32::from_rgb(20, 29, 46);
        v.faint_bg_color = Color32::from_rgb(30, 41, 59);
        v.extreme_bg_color = Color32::from_rgb(11, 17, 32);
        v.selection.bg_fill = Color32::from_rgb(14, 116, 144);
        v.widgets.inactive.bg_fill = Color32::from_rgb(30, 41, 59);
        v.widgets.hovered.bg_fill = Color32::from_rgb(51, 65, 85);
        v
    } else {
        let mut v = Visuals::light();
        v.panel_fill = Color32::from_rgb(241, 245, 249);
        v.window_fill = Color32::from_rgb(248, 250, 252);
        v.faint_bg_color = Color32::from_rgb(226, 232, 240);
        v.selection.bg_fill = Color32::from_rgb(14, 165, 233);
        v
    };

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);
}

/// Builds a rounded card [`egui::Frame`] matching the active palette.
pub fn card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}
