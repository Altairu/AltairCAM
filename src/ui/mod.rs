pub mod app;
pub mod chat_panel;
pub mod dialogs;
pub mod preview_2d;
pub mod preview_3d;
pub mod simulator;
pub mod splash;

use eframe::egui;

use crate::config::ThemeMode;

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
