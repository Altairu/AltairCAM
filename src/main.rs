#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub use altair_cam::{config, core, gcode};
mod ui;
mod updater;

use eframe::egui;
use std::path::Path;
use std::sync::Arc;

use crate::ui::app::AltairCamApp;

/// OS 環境で日本語フォントを読み込み、eguiに設定する
fn setup_japanese_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    #[cfg(target_os = "windows")]
    let candidates = [
        r"C:\Windows\Fonts\BIZ-UDGothicR.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\YuGothR.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansJP-Regular.otf",
        "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
        "/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf",
        "/usr/share/fonts/truetype/takao-gothic/TakaoPGothic.ttf",
        "/usr/share/fonts/truetype/vlgothic/VL-PGothic-Regular.ttf",
    ];

    for path in &candidates {
        if Path::new(path).exists() {
            if let Ok(data) = std::fs::read(path) {
                fonts.font_data.insert(
                    "jp_font".to_owned(),
                    Arc::new(egui::FontData::from_owned(data)),
                );
                // 英数字と日本語で別フォントが混在してベースラインがずれるのを防ぐため先頭に挿入する
                if let Some(vec) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    vec.insert(0, "jp_font".to_owned());
                }
                if let Some(vec) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                    vec.insert(0, "jp_font".to_owned());
                }
                break;
            }
        }
    }

    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    // 前回の自動更新で残った古いバイナリを削除
    updater::cleanup_old_executable();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([960.0, 600.0])
        .with_title("AltairCAM");

    let initial_icon_mode = config::AppProjectConfig::default_config_path()
        .and_then(|p| config::AppProjectConfig::load_from_file(p).ok())
        .map(|c| c.icon_mode)
        .unwrap_or_default();
    if let Some(icon) = ui::load_window_icon(initial_icon_mode) {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "AltairCAM",
        options,
        Box::new(|cc| {
            setup_japanese_fonts(&cc.egui_ctx);
            ui::apply_theme(&cc.egui_ctx, config::ThemeMode::Light);
            Ok(Box::new(AltairCamApp::new(cc)))
        }),
    )
}
