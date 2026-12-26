pub mod app;
pub mod rtl;
pub mod theme;
pub mod worker;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use egui::{FontData, FontDefinitions, FontFamily};

pub use self::app::{GuiLaunchConfig, ProjMedicApp};

/// Candidate system font paths covering crisp Arabic OpenType shaping + Latin across
/// Linux, Windows, and macOS.
const ARABIC_SYSTEM_FONT_CANDIDATES: &[&str] = &[
    // Linux (Noto Sans Arabic, Cairo, DejaVu Sans, FreeSerif)
    "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/truetype/cairo/Cairo-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/freefont/FreeSerif.ttf",
    // Windows
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\tahoma.ttf",
    r"C:\Windows\Fonts\arial.ttf",
    // macOS
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/System/Library/Fonts/GeezaPro.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
];

/// Registers an Arabic-capable OpenType font into egui's font fallback chains so Arabic
/// text shapes cleanly via `harfrust` on all desktop platforms.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    for candidate in ARABIC_SYSTEM_FONT_CANDIDATES {
        let path = Path::new(candidate);
        if path.is_file()
            && let Ok(bytes) = fs::read(path)
        {
            fonts.font_data.insert(
                "projmedic_arabic".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );

            if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
                prop.insert(0, "projmedic_arabic".to_owned());
            }
            if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
                mono.push("projmedic_arabic".to_owned());
            }
            break;
        }
    }

    ctx.set_fonts(fonts);
}

/// Launches the native `eframe` desktop GUI window.
pub fn launch(config: GuiLaunchConfig) -> Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ProjMedic — Premiere Pro Project Inspector & Repair")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([880.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "ProjMedic",
        native_options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            Ok(Box::new(ProjMedicApp::new(cc, config)))
        }),
    )
    .map_err(|err| anyhow::anyhow!("Failed to launch ProjMedic GUI: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_egui_shapes_arabic_rtl_and_ltr_paths_without_panics() {
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        theme::apply_theme(&ctx, true);

        let mut arabic_width = 0.0f32;
        let mut path_width = 0.0f32;

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let r1 = rtl::heading(ui, "فحص مشروع أدوبي بريمير برو (12)", true);
                arabic_width = r1.rect.width();
                let r2 = rtl::path_label(
                    ui,
                    r"C:\Projects\Shoot\CamA\A001.mp4",
                    theme::Palette::dark().path,
                );
                path_width = r2.rect.width();
            });
        });
        output.textures_delta.clear();

        assert!(
            arabic_width > 20.0,
            "expected shaped Arabic text width > 20px, got {arabic_width}"
        );
        assert!(
            path_width > 20.0,
            "expected shaped LTR path width > 20px, got {path_width}"
        );

        // Verify light mode theme switches cleanly too.
        theme::apply_theme(&ctx, false);
        let mut light_out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                rtl::label(ui, "ProjMedic Ready", false);
            });
        });
        light_out.textures_delta.clear();
    }
}
