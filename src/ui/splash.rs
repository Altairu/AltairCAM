//! 起動時のスプラッシュスクリーン表示

use std::time::Instant;

use eframe::egui;

use crate::config::AppIconMode;

/// 表示時間（秒）
const DISPLAY_DURATION_SECS: f32 = 1.5;
/// フェードアウト時間（秒）
const FADE_DURATION_SECS: f32 = 0.3;

/// 起動画面の状態管理
pub struct SplashState {
    area_id: egui::Id,
    started_at: Option<Instant>,
    dismissed: bool,
    icon_texture: Option<egui::TextureHandle>,
}

impl SplashState {
    /// 初期状態を生成する
    pub fn new() -> Self {
        Self {
            area_id: egui::Id::unique("altaircam_splash_overlay"),
            started_at: None,
            dismissed: false,
            icon_texture: None,
        }
    }

    /// 埋め込みアイコン画像をテクスチャとして読み込む
    fn ensure_icon_texture(
        &mut self,
        ctx: &egui::Context,
        icon_mode: AppIconMode,
    ) -> Option<&egui::TextureHandle> {
        if self.icon_texture.is_none() {
            let bytes: &[u8] = match icon_mode {
                AppIconMode::Standard => include_bytes!("../../AltairCAM.png"),
                AppIconMode::Character => include_bytes!("../../docs/assets/media/mascot.png"),
            };
            if let Ok(img) = image::load_from_memory(bytes) {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                let texture = ctx.load_texture(
                    "splash_app_icon",
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.icon_texture = Some(texture);
            }
        }
        self.icon_texture.as_ref()
    }

    /// メインウィンドウ上に起動画面を重ねて描画する
    pub fn show(&mut self, ctx: &egui::Context, icon_mode: AppIconMode) {
        if self.dismissed {
            return;
        }

        // クリックまたはキー押下で即座に閉じる
        let skip_requested = ctx.input(|i| {
            i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        });
        if skip_requested {
            self.dismissed = true;
            return;
        }

        let started = *self.started_at.get_or_insert_with(Instant::now);
        let elapsed = started.elapsed().as_secs_f32();
        let total = DISPLAY_DURATION_SECS + FADE_DURATION_SECS;

        if elapsed >= total {
            self.dismissed = true;
            return;
        }

        let alpha = if elapsed <= DISPLAY_DURATION_SECS {
            1.0
        } else {
            1.0 - ((elapsed - DISPLAY_DURATION_SECS) / FADE_DURATION_SECS).clamp(0.0, 1.0)
        };

        // アニメーション中は継続的に再描画を要求する
        ctx.request_repaint();

        self.ensure_icon_texture(ctx, icon_mode);
        let screen_rect = ctx.content_rect();

        egui::Area::new(self.area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(screen_rect.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(screen_rect.size());
                ui.set_max_size(screen_rect.size());

                let dark_mode = ui.visuals().dark_mode;
                let bg_alpha = (alpha * 255.0).round() as u8;
                let bg_color = if dark_mode {
                    egui::Color32::from_rgba_unmultiplied(24, 27, 34, bg_alpha)
                } else {
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, bg_alpha)
                };
                let title_color = if dark_mode {
                    egui::Color32::from_rgb(235, 240, 248)
                } else {
                    egui::Color32::from_rgb(30, 35, 45)
                };
                let subtitle_color = if dark_mode {
                    egui::Color32::from_rgb(160, 170, 185)
                } else {
                    egui::Color32::from_rgb(100, 110, 125)
                };
                let version_color = if dark_mode {
                    egui::Color32::from_rgb(190, 200, 215)
                } else {
                    egui::Color32::from_rgb(60, 70, 85)
                };
                let author_color = if dark_mode {
                    egui::Color32::from_rgb(155, 165, 180)
                } else {
                    egui::Color32::from_rgb(90, 100, 115)
                };
                let copy_color = if dark_mode {
                    egui::Color32::from_rgb(125, 135, 150)
                } else {
                    egui::Color32::from_rgb(130, 140, 155)
                };

                // ウィンドウ全体を背景色で覆う
                ui.painter().rect_filled(screen_rect, 0.0, bg_color);

                ui.multiply_opacity(alpha);

                ui.allocate_ui(screen_rect.size(), |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            // 縦方向の中央寄せのための余白調整
                            let content_height = 240.0;
                            let top_space = ((screen_rect.height() - content_height) * 0.5).max(0.0);
                            ui.add_space(top_space);

                            if let Some(tex) = &self.icon_texture {
                                ui.add(
                                    egui::Image::new(tex)
                                        .fit_to_exact_size(egui::vec2(96.0, 96.0)),
                                );
                                ui.add_space(16.0);
                            }

                            ui.label(
                                egui::RichText::new("AltairCAM")
                                    .size(30.0)
                                    .strong()
                                    .color(title_color),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("PCB CNC CAM Software")
                                    .size(14.0)
                                    .color(subtitle_color),
                            );
                            ui.add_space(14.0);
                            ui.label(
                                egui::RichText::new(format!("Version {}", env!("APP_VERSION")))
                                    .size(13.0)
                                    .color(version_color),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new("Author: Altairu")
                                    .size(12.0)
                                    .color(author_color),
                            );
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new("Copyright (c) 2026 Altairu / GPL-3.0-or-later")
                                    .size(11.0)
                                    .color(copy_color),
                            );
                        });
                    });
                });
            });
    }
}
