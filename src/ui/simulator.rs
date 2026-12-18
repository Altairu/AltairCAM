//! Gコード 切削シミュレーター

use eframe::egui;
use std::fs;

use altair_cam::i18n::{is_en, t};
use crate::core::geometry::{Bounds, Point2};
use crate::gcode::generator::{parse_gcode_for_sim, GCodeStats, MoveKind, SimSegment};

pub struct SimulatorState {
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
    pub bounds: Bounds,
    pub needs_fit: bool,
}

impl Default for SimulatorState {
    fn default() -> Self {
        Self {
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
        for s in &segs {
            b.expand_point(Point2::new(s.start[0], s.start[1]));
            b.expand_point(Point2::new(s.end[0], s.end[1]));
        }
        self.segments = segs;
        self.stats = stats;
        self.source_label = label.to_string();
        self.playing = false;
        self.current_step = self.segments.len();
        self.step_accumulator = 0.0;
        self.bounds = b;
        self.needs_fit = true;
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

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("Gコードファイルを開く...", "Open G-Code File...")).clicked() {
                    let _ = self.load_from_file();
                }
            });
        });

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
}
