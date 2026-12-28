pub mod app;
pub mod rtl;
pub mod theme;
pub mod worker;

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use egui::{FontData, FontDefinitions, FontFamily};

pub use self::app::{GuiLaunchConfig, ProjMedicApp};

/// Static Linux and macOS system font candidates covering crisp Arabic OpenType shaping + Latin
/// (Debian/Ubuntu, Fedora/RHEL, Arch Linux, and macOS).
const UNIX_ARABIC_FONT_CANDIDATES: &[&str] = &[
    // Debian / Ubuntu (Noto Sans Arabic, Cairo, DejaVu Sans, FreeSerif)
    "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansArabic-Regular.ttf",
    // Fedora / RHEL
    "/usr/share/fonts/google-noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/google-noto-vf/NotoSansArabic[wght].ttf",
    "/usr/share/fonts/google-noto-sans-arabic-fonts/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/google-noto-sans-arabic-vf-fonts/NotoSansArabic[wght].ttf",
    // Arch Linux
    "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansArabic-Medium.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    // Other Linux fallbacks
    "/usr/share/fonts/truetype/cairo/Cairo-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/freefont/FreeSerif.ttf",
    // macOS
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/System/Library/Fonts/GeezaPro.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
];

const WINDOWS_ARABIC_FONT_FILES: &[&str] = &["segoeui.ttf", "tahoma.ttf", "arial.ttf"];

/// Resolves the Windows `Fonts` directory from `%SystemRoot%` or `%WINDIR%`, falling back to
/// `C:\Windows\Fonts`.
fn resolve_windows_fonts_dir(system_root: Option<&OsStr>, windir: Option<&OsStr>) -> PathBuf {
    let root = system_root
        .filter(|v| !v.is_empty())
        .or_else(|| windir.filter(|v| !v.is_empty()))
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join("Fonts")
}

fn system_arabic_font_candidates() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = UNIX_ARABIC_FONT_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .collect();

    let sys_root = std::env::var_os("SystemRoot");
    let win_dir = std::env::var_os("WINDIR");
    let win_fonts = resolve_windows_fonts_dir(sys_root.as_deref(), win_dir.as_deref());
    for file_name in WINDOWS_ARABIC_FONT_FILES {
        candidates.push(win_fonts.join(file_name));
    }

    candidates
}

/// Registers an Arabic-capable OpenType font into egui's font fallback chains so Arabic
/// text shapes cleanly via `harfrust` on all desktop platforms.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    for path in system_arabic_font_candidates() {
        if path.is_file()
            && let Ok(bytes) = fs::read(&path)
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

    #[test]
    fn resolves_windows_fonts_dir_from_env_with_fallback_and_includes_linux_distros() {
        assert_eq!(
            resolve_windows_fonts_dir(Some(OsStr::new(r"D:\Win")), Some(OsStr::new(r"E:\Win"))),
            PathBuf::from(r"D:\Win").join("Fonts")
        );
        assert_eq!(
            resolve_windows_fonts_dir(None, Some(OsStr::new(r"E:\Windows"))),
            PathBuf::from(r"E:\Windows").join("Fonts")
        );
        assert_eq!(
            resolve_windows_fonts_dir(Some(OsStr::new("")), None),
            PathBuf::from(r"C:\Windows").join("Fonts")
        );
        assert_eq!(
            resolve_windows_fonts_dir(None, None),
            PathBuf::from(r"C:\Windows").join("Fonts")
        );

        let candidates = system_arabic_font_candidates();
        assert!(candidates.iter().any(|p| {
            p.to_string_lossy()
                .contains("/usr/share/fonts/google-noto/NotoSansArabic-Regular.ttf")
        }));
        assert!(candidates.iter().any(|p| {
            p.to_string_lossy()
                .contains("/usr/share/fonts/noto/NotoSansArabic-Regular.ttf")
        }));
    }
}
