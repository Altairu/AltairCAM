pub mod app;
pub mod chat_panel;
pub mod dialogs;
pub mod preview_2d;
pub mod preview_3d;
pub mod simulator;
pub mod splash;

use std::sync::Arc;

use eframe::egui;

use crate::config::{AppIconMode, ThemeMode};

/// テーマに応じた Visuals と角丸スタイルを適用する
pub fn apply_theme(ctx: &egui::Context, theme: ThemeMode) {
    let mut visuals = match theme {
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::Dark => egui::Visuals::dark(),
    };
    visuals.window_corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(3);
    ctx.set_visuals(visuals);
}

/// 指定された表示スタイルのウィンドウアイコンを読み込む
pub fn load_window_icon(mode: AppIconMode) -> Option<egui::IconData> {
    let bytes: &[u8] = match mode {
        AppIconMode::Standard => include_bytes!("../../AltairCAM.ico"),
        AppIconMode::Character => include_bytes!("../../docs/assets/media/mascot.png"),
    };
    let mut img = image::load_from_memory(bytes).ok()?;
    if mode == AppIconMode::Character && (img.width() > 256 || img.height() > 256) {
        img = img.resize(256, 256, image::imageops::FilterType::Lanczos3);
    }
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

/// 実行中のウィンドウおよびタスクバーアイコンを切り替える
pub fn apply_window_icon(ctx: &egui::Context, mode: AppIconMode) {
    if let Some(icon) = load_window_icon(mode) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(icon))));
    }
}
