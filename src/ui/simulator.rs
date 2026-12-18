//! Gコード 切削シミュレーター

use eframe::egui;
use std::fs;

use altair_cam::i18n::{is_en, t};
use crate::core::geometry::{Bounds, Point2};
use crate::gcode::generator::{parse_gcode_for_sim, GCodeStats, MoveKind, SimSegment};

/// シミュレーターの表示モード
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimViewMode {
    View2D,
    View3D,
}

pub struct SimulatorState {
    pub view_mode: SimViewMode,
    pub segments: Vec<SimSegment>,
    pub stats: GCodeStats,
    pub source_label: String,
    pub tool_diameter: f64,
    pub show_true_width: bool,
    pub playing: bool,
    pub current_step: usize,
    pub speed_steps_per_sec: f32,
    pub step_accumulator: f32,
    pub show_rapid: bool,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom_3d: f32,
    pub pan_3d: egui::Vec2,
    pub z_scale: f32,
    pub needs_fit_3d: bool,
    pub min_z: f64,
    pub bounds: Bounds,
    pub needs_fit: bool,
}

impl Default for SimulatorState {
    fn default() -> Self {
        Self {
            view_mode: SimViewMode::View2D,
            segments: Vec::new(),
            stats: GCodeStats::default(),
            source_label: "未読込".to_string(),
            tool_diameter: 0.2,
            show_true_width: true,
            playing: false,
            current_step: 0,
            speed_steps_per_sec: 40.0,
            step_accumulator: 0.0,
            show_rapid: true,
            zoom: 5.0,
            pan: egui::Vec2::ZERO,
            yaw: -0.55,
            pitch: 0.75,
            zoom_3d: 5.0,
            pan_3d: egui::Vec2::ZERO,
            z_scale: 3.0,
            needs_fit_3d: false,
            min_z: -1.6,
            bounds: Bounds::empty(),
            needs_fit: false,
        }
    }
}

impl SimulatorState {
    pub fn load_gcode_lines_with_tool(
        &mut self,
        label: &str,
        lines: &[String],
        tool_diameter: f64,
    ) {
        self.tool_diameter = tool_diameter.max(0.05);
        self.load_gcode_lines(label, lines);
    }

    pub fn load_gcode_lines(&mut self, label: &str, lines: &[String]) {
        let (segs, stats) = parse_gcode_for_sim(lines);
        let mut b = Bounds::empty();
        let mut min_z = -1.6_f64;
        for s in &segs {
            b.expand_point(Point2::new(s.start[0], s.start[1]));
            b.expand_point(Point2::new(s.end[0], s.end[1]));
            min_z = min_z.min(s.start[2]).min(s.end[2]);
        }
        self.segments = segs;
        self.stats = stats;
        self.source_label = label.to_string();
        self.playing = false;
        self.current_step = self.segments.len();
        self.step_accumulator = 0.0;
        self.min_z = min_z;
        self.bounds = b;
        self.needs_fit = true;
        self.needs_fit_3d = true;
    }

    pub fn load_from_file(&mut self) -> Result<(), String> {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("G-Code", &["nc", "gcode", "tap", "txt"])
            .pick_file()
        {
            let content = fs::read_to_string(&path).map_err(|e| {
                if is_en() {
                    format!("Failed to read G-code: {}", e)
                } else {
                    format!("Gコードの読み込みに失敗しました: {}", e)
                }
            })?;
            let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(t("ファイル", "File"));
            self.load_gcode_lines(name, &lines);
        }
        Ok(())
    }

    fn fit(&mut self, rect: egui::Rect) {
        if !self.bounds.is_valid() || rect.width() <= 10.0 || rect.height() <= 10.0 {
            return;
        }
        let bw = self.bounds.width().max(1.0) as f32;
        let bh = self.bounds.height().max(1.0) as f32;
        let zx = (rect.width() * 0.85) / bw;
        let zy = (rect.height() * 0.85) / bh;
        self.zoom = zx.min(zy).clamp(0.5, 500.0);
        let c = self.bounds.center();
        self.pan = egui::vec2(-(c.x as f32) * self.zoom, (c.y as f32) * self.zoom);
        self.needs_fit = false;
    }

    fn world_to_screen(&self, x: f64, y: f64, center: egui::Pos2) -> egui::Pos2 {
        egui::pos2(
            center.x + self.pan.x + (x as f32) * self.zoom,
            center.y + self.pan.y - (y as f32) * self.zoom,
        )
    }

    fn fit_3d(&mut self, rect: egui::Rect) {
        if !self.bounds.is_valid() || rect.width() <= 10.0 || rect.height() <= 10.0 {
            return;
        }
        let max_dim = self.bounds.width().max(self.bounds.height()).max(1.0) as f32;
        self.zoom_3d = (rect.width().min(rect.height()) * 0.65 / max_dim).clamp(0.5, 200.0);
        self.pan_3d = egui::Vec2::ZERO;
        self.needs_fit_3d = false;
    }

    fn project_3d(
        &self,
        x: f64,
        y: f64,
        z: f64,
        center_world: Point2,
        screen_center: egui::Pos2,
    ) -> egui::Pos2 {
        let px = (x - center_world.x) as f32;
        let py = (y - center_world.y) as f32;
        let pz = (z as f32) * self.z_scale;

        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();

        let rx = px * cy - py * sy;
        let ry = px * sy + py * cy;
        let ry2 = ry * cp + pz * sp;

        egui::pos2(
            screen_center.x + self.pan_3d.x + rx * self.zoom_3d,
            screen_center.y + self.pan_3d.y - ry2 * self.zoom_3d,
        )
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // コントロールバー
        ui.horizontal(|ui| {
            let src = if self.source_label == "未読込" || self.source_label.is_empty() {
                t("未読込", "Not loaded")
            } else {
                self.source_label.as_str()
            };
            ui.label(if is_en() {
                format!("Target: {}", src)
            } else {
                format!("対象: {}", src)
            });
            ui.separator();

            if self.playing {
                if ui.button(t("一時停止", "Pause")).clicked() {
                    self.playing = false;
                }
            } else if ui.button(t("再生", "Play")).clicked() {
                if self.current_step >= self.segments.len() {
                    self.current_step = 0;
                }
                self.playing = true;
            }

            if ui.button(t("最初へ", "Start")).clicked() {
                self.playing = false;
                self.current_step = 0;
            }
            if ui.button(t("最後へ", "End")).clicked() {
                self.playing = false;
                self.current_step = self.segments.len();
            }

            ui.separator();
            ui.label(t("速度:", "Speed:"));
            ui.add(egui::Slider::new(&mut self.speed_steps_per_sec, 5.0..=500.0).logarithmic(true));
            ui.checkbox(&mut self.show_rapid, t("早送り線を表示", "Show Rapid Moves"));
            ui.checkbox(&mut self.show_true_width, t("実寸ツール幅で表示", "True Tool Width"))
                .on_hover_text(t(
                    "ツール直径に応じた実際の切削幅で軌跡を表示します",
                    "Displays toolpaths with the actual cutting width based on tool diameter",
                ));

            ui.separator();
            ui.selectable_value(&mut self.view_mode, SimViewMode::View2D, "2D");
            ui.selectable_value(&mut self.view_mode, SimViewMode::View3D, "3D");

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("Gコードファイルを開く...", "Open G-Code File...")).clicked() {
                    let _ = self.load_from_file();
                }
            });
        });

        if self.view_mode == SimViewMode::View3D {
            ui.horizontal(|ui| {
                ui.label(t("Z強調:", "Z Scale:"));
                ui.add(egui::Slider::new(&mut self.z_scale, 1.0..=15.0).fixed_decimals(1));
                ui.separator();
                if ui.button(t("視点リセット", "Reset View")).clicked() {
                    self.yaw = -0.55;
                    self.pitch = 0.75;
                    self.pan_3d = egui::Vec2::ZERO;
                    self.needs_fit_3d = true;
                }
                ui.separator();
                ui.label(t(
                    "左ドラッグ: 回転 / 右ドラッグ: 移動 / ホイール: ズーム",
                    "Left drag: Rotate / Right drag: Pan / Wheel: Zoom",
                ));
            });
        }

        // 進捗バーと統計
        let max_step = self.segments.len();
        ui.horizontal(|ui| {
            ui.label(t("進捗:", "Progress:"));
            let mut step_val = self.current_step;
            if ui
                .add(egui::Slider::new(&mut step_val, 0..=max_step))
                .changed()
            {
                self.current_step = step_val;
                self.playing = false;
            }
            ui.separator();
            ui.label(if is_en() {
                format!(
                    "Cut: {:.1} mm | Rapid: {:.1} mm | Est. Time: {:.1} min",
                    self.stats.cut_distance_mm,
                    self.stats.rapid_distance_mm,
                    self.stats.estimated_minutes
                )
            } else {
                format!(
                    "切削: {:.1} mm | 早送り: {:.1} mm | 推定時間: {:.1} 分",
                    self.stats.cut_distance_mm,
                    self.stats.rapid_distance_mm,
                    self.stats.estimated_minutes
                )
            });
        });

        // ツール現在座標表示
        if self.current_step > 0 && self.current_step <= self.segments.len() {
            let p = self.segments[self.current_step - 1].end;
            ui.label(if is_en() {
                format!(
                    "Tool Pos: X={:.3} mm  Y={:.3} mm  Z={:.3} mm",
                    p[0], p[1], p[2]
                )
            } else {
                format!(
                    "ツール位置: X={:.3} mm  Y={:.3} mm  Z={:.3} mm",
                    p[0], p[1], p[2]
                )
            });
        } else {
            ui.label(t(
                "ツール位置: X=0.000 mm  Y=0.000 mm  Z=0.000 mm",
                "Tool Pos: X=0.000 mm  Y=0.000 mm  Z=0.000 mm",
            ));
        }

        ui.separator();

        // アニメーション更新
        if self.playing && !self.segments.is_empty() {
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            self.step_accumulator += dt * self.speed_steps_per_sec;
            let advance = self.step_accumulator.floor() as usize;
            if advance > 0 {
                self.step_accumulator -= advance as f32;
                self.current_step = (self.current_step + advance).min(self.segments.len());
                if self.current_step >= self.segments.len() {
                    self.playing = false;
                }
            }
            ctx.request_repaint();
        }

        // キャンバス描画
        match self.view_mode {
            SimViewMode::View2D => self.render_2d_canvas(ui),
            SimViewMode::View3D => self.render_3d_canvas(ui),
        }
    }

    fn render_2d_canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(available, egui::Sense::click_and_drag());
        if self.needs_fit {
            self.fit(rect);
        }

        if response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            self.pan += response.drag_delta();
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let factor = (scroll * 0.0025).clamp(-0.3, 0.3).exp();
                self.zoom = (self.zoom * factor).clamp(0.2, 1000.0);
            }
        }

        let dark = ui.visuals().dark_mode;
        let bg_color = if dark {
            egui::Color32::from_rgb(24, 27, 32)
        } else {
            egui::Color32::from_rgb(248, 249, 250)
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, bg_color);

        let center = rect.center();
        let rapid_stroke = egui::Stroke::new(
            1.0,
            egui::Color32::from_rgba_unmultiplied(210, 80, 80, 110),
        );
        let cut_width = if self.show_true_width {
            (self.tool_diameter as f32 * self.zoom).max(1.5)
        } else {
            1.5
        };
        let cut_color = if self.show_true_width {
            egui::Color32::from_rgba_unmultiplied(30, 100, 200, 180)
        } else {
            egui::Color32::from_rgb(30, 100, 200)
        };
        let cut_stroke = egui::Stroke::new(cut_width, cut_color);
        let cut_radius = cut_width * 0.5;
        let plunge_radius = if self.show_true_width {
            cut_radius.max(2.0)
        } else {
            2.0
        };
        let future_color = if dark {
            egui::Color32::from_rgb(65, 72, 84)
        } else {
            egui::Color32::from_rgb(215, 218, 222)
        };
        let future_stroke = egui::Stroke::new(1.0, future_color);

        // 未実行の切削パスを薄く背景描画
        for seg in self.segments.iter().skip(self.current_step) {
            if seg.kind == MoveKind::Cut {
                let p0 = self.world_to_screen(seg.start[0], seg.start[1], center);
                let p1 = self.world_to_screen(seg.end[0], seg.end[1], center);
                painter.line_segment([p0, p1], future_stroke);
            }
        }

        // 実行済みパス描画
        for seg in self.segments.iter().take(self.current_step) {
            let p0 = self.world_to_screen(seg.start[0], seg.start[1], center);
            let p1 = self.world_to_screen(seg.end[0], seg.end[1], center);
            match seg.kind {
                MoveKind::Rapid => {
                    if self.show_rapid {
                        painter.line_segment([p0, p1], rapid_stroke);
                    }
                }
                MoveKind::Cut => {
                    painter.line_segment([p0, p1], cut_stroke);
                    if self.show_true_width && cut_radius > 1.2 {
                        painter.circle_filled(p0, cut_radius, cut_color);
                        painter.circle_filled(p1, cut_radius, cut_color);
                    }
                }
                MoveKind::Plunge => {
                    painter.circle_filled(p1, plunge_radius, egui::Color32::from_rgb(180, 60, 20));
                }
            }
        }

        // 現在ツールヘッド位置
        if self.current_step > 0 && self.current_step <= self.segments.len() {
            let seg = &self.segments[self.current_step - 1];
            let pos = self.world_to_screen(seg.end[0], seg.end[1], center);
            let color = if seg.end[2] < 0.0 {
                egui::Color32::from_rgb(220, 40, 40)
            } else {
                egui::Color32::from_rgb(40, 160, 60)
            };
            painter.circle_stroke(pos, 5.0, egui::Stroke::new(2.0, color));
        }
    }

    fn render_3d_canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(available, egui::Sense::click_and_drag());
        if self.needs_fit_3d {
            self.fit_3d(rect);
        }

        if response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta();
            self.yaw += d.x * 0.005;
            self.pitch = (self.pitch + d.y * 0.005).clamp(-1.55, 1.55);
        }
        if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            self.pan_3d += response.drag_delta();
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let factor = (scroll * 0.0025).clamp(-0.3, 0.3).exp();
                self.zoom_3d = (self.zoom_3d * factor).clamp(0.3, 400.0);
            }
        }

        let dark = ui.visuals().dark_mode;
        let bg_color = if dark {
            egui::Color32::from_rgb(24, 27, 32)
        } else {
            egui::Color32::from_rgb(245, 246, 248)
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, bg_color);

        let cw = if self.bounds.is_valid() {
            self.bounds.center()
        } else {
            Point2::new(0.0, 0.0)
        };
        let sc = rect.center();

        // 基板ワークブロック (上面 Z=0, 底面 Z=min_z.min(-1.6))
        if self.bounds.is_valid() {
            let thickness = self.min_z.min(-1.6);
            let top = [
                self.project_3d(self.bounds.min_x, self.bounds.min_y, 0.0, cw, sc),
                self.project_3d(self.bounds.max_x, self.bounds.min_y, 0.0, cw, sc),
                self.project_3d(self.bounds.max_x, self.bounds.max_y, 0.0, cw, sc),
                self.project_3d(self.bounds.min_x, self.bounds.max_y, 0.0, cw, sc),
            ];
            let bot = [
                self.project_3d(self.bounds.min_x, self.bounds.min_y, thickness, cw, sc),
                self.project_3d(self.bounds.max_x, self.bounds.min_y, thickness, cw, sc),
                self.project_3d(self.bounds.max_x, self.bounds.max_y, thickness, cw, sc),
                self.project_3d(self.bounds.min_x, self.bounds.max_y, thickness, cw, sc),
            ];
            let top_fill = if dark {
                egui::Color32::from_rgba_unmultiplied(40, 62, 48, 70)
            } else {
                egui::Color32::from_rgba_unmultiplied(195, 220, 198, 95)
            };
            painter.add(egui::Shape::convex_polygon(
                top.to_vec(),
                top_fill,
                egui::Stroke::NONE,
            ));

            let board_stroke_color = if dark {
                egui::Color32::from_rgb(110, 130, 115)
            } else {
                egui::Color32::from_rgb(150, 165, 150)
            };
            let board_stroke = egui::Stroke::new(1.0, board_stroke_color);
            for i in 0..4 {
                let next = (i + 1) % 4;
                painter.line_segment([top[i], top[next]], board_stroke);
                painter.line_segment([bot[i], bot[next]], board_stroke);
                painter.line_segment([top[i], bot[i]], board_stroke);
            }
        }

        // 原点 (0, 0, 0) の XYZ 軸ガイド
        let origin = self.project_3d(0.0, 0.0, 0.0, cw, sc);
        let ax_x = self.project_3d(5.0, 0.0, 0.0, cw, sc);
        let ax_y = self.project_3d(0.0, 5.0, 0.0, cw, sc);
        let ax_z = self.project_3d(0.0, 0.0, 3.0, cw, sc);
        painter.line_segment([origin, ax_x], egui::Stroke::new(1.4, egui::Color32::from_rgb(220, 70, 70)));
        painter.line_segment([origin, ax_y], egui::Stroke::new(1.4, egui::Color32::from_rgb(60, 180, 90)));
        painter.line_segment([origin, ax_z], egui::Stroke::new(1.4, egui::Color32::from_rgb(70, 130, 230)));

        let rapid_stroke = egui::Stroke::new(
            1.0,
            egui::Color32::from_rgba_unmultiplied(210, 80, 80, 110),
        );
        let plunge_stroke = egui::Stroke::new(
            1.8,
            egui::Color32::from_rgb(200, 95, 30),
        );
        let cut_width = if self.show_true_width {
            (self.tool_diameter as f32 * self.zoom_3d).clamp(1.5, 18.0)
        } else {
            1.6
        };
        let cut_color = if self.show_true_width {
            egui::Color32::from_rgba_unmultiplied(35, 120, 225, 190)
        } else {
            egui::Color32::from_rgb(35, 120, 225)
        };
        let cut_stroke = egui::Stroke::new(cut_width, cut_color);
        let future_color = if dark {
            egui::Color32::from_rgb(65, 72, 84)
        } else {
            egui::Color32::from_rgb(210, 214, 220)
        };
        let future_stroke = egui::Stroke::new(1.0, future_color);

        // 未実行の切削パス
        for seg in self.segments.iter().skip(self.current_step) {
            if seg.kind == MoveKind::Cut {
                let p0 = self.project_3d(seg.start[0], seg.start[1], seg.start[2], cw, sc);
                let p1 = self.project_3d(seg.end[0], seg.end[1], seg.end[2], cw, sc);
                painter.line_segment([p0, p1], future_stroke);
            }
        }

        // 実行済みパス
        for seg in self.segments.iter().take(self.current_step) {
            let p0 = self.project_3d(seg.start[0], seg.start[1], seg.start[2], cw, sc);
            let p1 = self.project_3d(seg.end[0], seg.end[1], seg.end[2], cw, sc);
            match seg.kind {
                MoveKind::Rapid => {
                    if self.show_rapid {
                        painter.line_segment([p0, p1], rapid_stroke);
                    }
                }
                MoveKind::Cut => {
                    painter.line_segment([p0, p1], cut_stroke);
                }
                MoveKind::Plunge => {
                    painter.line_segment([p0, p1], plunge_stroke);
                }
            }
        }

        // 3D ツールヘッド表示
        if self.current_step > 0 && self.current_step <= self.segments.len() {
            let seg = &self.segments[self.current_step - 1];
            let tip = self.project_3d(seg.end[0], seg.end[1], seg.end[2], cw, sc);
            let top = self.project_3d(seg.end[0], seg.end[1], seg.end[2] + 6.0, cw, sc);
            let surface = self.project_3d(seg.end[0], seg.end[1], 0.0, cw, sc);
            let color = if seg.end[2] < 0.0 {
                egui::Color32::from_rgb(225, 50, 50)
            } else {
                egui::Color32::from_rgb(45, 175, 75)
            };

            // 基板表面への投影ガイドとツール軸
            painter.line_segment(
                [surface, tip],
                egui::Stroke::new(1.0, color.gamma_multiply(0.55)),
            );
            painter.circle_filled(surface, 2.5, color.gamma_multiply(0.7));
            painter.line_segment([tip, top], egui::Stroke::new(3.0, color));
            painter.circle_filled(tip, 4.0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_simulator_load_updates_min_z_and_project_3d() {
        let mut sim = SimulatorState::default();
        let gcode = vec![
            "G0 Z5.0".to_string(),
            "G0 X0.0 Y0.0".to_string(),
            "G1 Z-1.8 F50".to_string(),
            "G1 X10.0 Y5.0 F120".to_string(),
        ];
        sim.load_gcode_lines("test.nc", &gcode);

        assert!(!sim.segments.is_empty());
        assert!((sim.min_z - (-1.8)).abs() < 1e-6);
        assert!(sim.bounds.is_valid());
        assert!(sim.needs_fit_3d);

        let cw = sim.bounds.center();
        let sc = egui::pos2(400.0, 300.0);
        let p_above = sim.project_3d(cw.x, cw.y, 5.0, cw, sc);
        let p_top = sim.project_3d(cw.x, cw.y, 0.0, cw, sc);
        let p_bot = sim.project_3d(cw.x, cw.y, -1.8, cw, sc);
        // 初期 pitch=0.75 では Z+ が画面上方向（y小）、Z- が画面下方向（y大）へ投影される
        assert!(p_above.y < p_top.y && p_top.y < p_bot.y);
    }
}
