//! GUIに依存しないヘッドレスCAM操作エンジン

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::ai::AiAction;
use crate::config::{AppProjectConfig, LayerConfig};
use crate::i18n::is_en;
use crate::core::excellon::ExcellonParser;
use crate::core::geometry::{Bounds, DrillData, DrillHole, Geometry, Toolpath};
use crate::core::gerber::GerberParser;
use crate::core::mirror::{mirror_drill_data, mirror_geometry, MirrorAxis};
use crate::core::toolpath::{DrcReport, ToolpathGenerator};
use crate::gcode::generator::{parse_gcode_for_sim, GCodeGenerator, GCodeSettings, GCodeStats};

/// DRC結果のサマリー（シリアライズ用）
#[derive(Debug, Clone, Serialize)]
pub struct DrcSummary {
    pub min_trace_width_mm: Option<f64>,
    pub min_clearance_mm: Option<f64>,
    pub uncut_bridges_count: usize,
    pub narrow_traces_count: usize,
    pub messages: Vec<String>,
}

impl DrcSummary {
    pub fn from_report(report: &DrcReport) -> Self {
        let mut messages = Vec::new();
        for v in &report.uncut_bridges {
            messages.push(format!("[未絶縁ブリッジ] {}", v.description));
        }
        for v in &report.narrow_traces {
            messages.push(format!("[細線警告] {}", v.description));
        }
        Self {
            min_trace_width_mm: report.min_trace_width_mm,
            min_clearance_mm: report.min_clearance_mm,
            uncut_bridges_count: report.uncut_bridges.len(),
            narrow_traces_count: report.narrow_traces.len(),
            messages,
        }
    }
}

/// バウンディングボックスのサマリー
#[derive(Debug, Clone, Serialize)]
pub struct BoundsSummary {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub width: f64,
    pub height: f64,
}

/// プロジェクト全体の状態サマリー
#[derive(Debug, Clone, Serialize)]
pub struct ProjectStateSummary {
    pub config: AppProjectConfig,
    pub bounds: Option<BoundsSummary>,
    pub b_cu_loaded: bool,
    pub edge_cuts_loaded: bool,
    pub drill_loaded: bool,
    pub b_cu_toolpath_count: usize,
    pub edge_toolpath_count: usize,
    pub drill_hole_count: usize,
    pub drc: Option<DrcSummary>,
    pub b_cu_stats: GCodeStatsSummary,
    pub edge_stats: GCodeStatsSummary,
    pub drill_stats: GCodeStatsSummary,
    pub preset_names: Vec<String>,
}

/// Gコード統計サマリー
#[derive(Debug, Clone, Serialize)]
pub struct GCodeStatsSummary {
    pub cut_distance_mm: f64,
    pub rapid_distance_mm: f64,
    pub estimated_minutes: f64,
}

impl From<&GCodeStats> for GCodeStatsSummary {
    fn from(s: &GCodeStats) -> Self {
        Self {
            cut_distance_mm: s.cut_distance_mm,
            rapid_distance_mm: s.rapid_distance_mm,
            estimated_minutes: s.estimated_minutes,
        }
    }
}

/// Gコード生成結果サマリー
#[derive(Debug, Clone, Serialize)]
pub struct GCodeOutputSummary {
    pub layer: String,
    pub line_count: usize,
    pub output_path: Option<String>,
    pub stats: GCodeStatsSummary,
}

/// フォルダまたはドロップされたパス群から自動判別されたプロジェクトファイル
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DetectedProjectFiles {
    pub b_cu: Option<String>,
    pub edge_cuts: Option<String>,
    pub drills: Vec<String>,
}

impl DetectedProjectFiles {
    /// 1件も見つからなかったかどうかを返す
    pub fn is_empty(&self) -> bool {
        self.b_cu.is_none() && self.edge_cuts.is_none() && self.drills.is_empty()
    }
}

/// ファイル先頭を最大 max_bytes バイトだけ読み取って文字列化する
fn read_head_text(path: &Path, max_bytes: usize) -> String {
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::with_capacity(max_bytes.min(4096));
    let _ = file.take(max_bytes as u64).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).to_lowercase()
}

/// 指定パスの集合（フォルダを含む場合は直下のファイル）から B_Cu / Edge_Cuts / Drill を自動判別する
pub fn detect_files_from_paths(paths: &[PathBuf]) -> DetectedProjectFiles {
    let mut candidates = Vec::new();
    for p in paths {
        if p.is_dir() {
            if let Ok(entries) = fs::read_dir(p) {
                for entry in entries.flatten() {
                    let ep = entry.path();
                    if ep.is_file() {
                        candidates.push(ep);
                    }
                }
            }
        } else if p.is_file() {
            candidates.push(p.clone());
        }
    }
    candidates.sort();

    let mut best_b_cu: Option<(i32, String)> = None;
    let mut best_edge: Option<(i32, String)> = None;
    let mut drills: Vec<String> = Vec::new();

    for path in candidates {
        let name_lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        let ext_lower = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        // 明らかに無関係なファイルやドリル図面を除外
        if name_lower.contains("drl_map")
            || name_lower.contains("-map.")
            || name_lower.contains("_map.")
            || matches!(
                ext_lower.as_str(),
                "gbrjob" | "pos" | "csv" | "nc" | "gcode" | "pdf" | "svg" | "png" | "jpg" | "json" | "md"
            )
        {
            continue;
        }

        let path_str = path.display().to_string();
        let is_gerber_ext = matches!(
            ext_lower.as_str(),
            "gbr" | "ger" | "gbl" | "gtl" | "gko" | "gm1" | "gml"
        );
        let is_drill_ext = matches!(ext_lower.as_str(), "drl" | "xln" | "exc");

        if is_drill_ext {
            if !drills.iter().any(|d| d == &path_str) {
                drills.push(path_str);
            }
            continue;
        }

        let head = if is_gerber_ext || ext_lower == "txt" {
            read_head_text(&path, 4096)
        } else {
            String::new()
        };

        if ext_lower == "txt" {
            if head.contains("m48") && (head.contains("metric") || head.contains("inch")) {
                if !drills.iter().any(|d| d == &path_str) {
                    drills.push(path_str);
                }
            }
            continue;
        }

        if !is_gerber_ext {
            continue;
        }

        // B_Cu スコア判定
        let mut b_score = 0;
        if head.contains("filefunction,copper") && head.contains("bot") {
            b_score += 100;
        }
        if name_lower.contains("b_cu")
            || name_lower.contains("b.cu")
            || name_lower.contains("b-cu")
            || name_lower.contains("bottom")
        {
            b_score += 80;
        }
        if ext_lower == "gbl" {
            b_score += 70;
        }
        // 裏面が見つからない場合のフォールバックとして表面銅箔を低スコアで候補化
        if b_score == 0
            && (name_lower.contains("f_cu")
                || name_lower.contains("f.cu")
                || name_lower.contains("f-cu")
                || ext_lower == "gtl")
        {
            b_score = 20;
        }
        if b_score > 0 && best_b_cu.as_ref().is_none_or(|(s, _)| b_score > *s) {
            best_b_cu = Some((b_score, path_str.clone()));
        }

        // Edge_Cuts スコア判定
        let mut e_score = 0;
        if head.contains("filefunction,profile") {
            e_score += 100;
        }
        if name_lower.contains("edge_cuts")
            || name_lower.contains("edge.cuts")
            || name_lower.contains("edge-cuts")
            || name_lower.contains("outline")
            || name_lower.contains("profile")
            || name_lower.contains("boardoutline")
        {
            e_score += 80;
        }
        if matches!(ext_lower.as_str(), "gko" | "gm1" | "gml") {
            e_score += 70;
        }
        if e_score > 0 && best_edge.as_ref().is_none_or(|(s, _)| e_score > *s) {
            best_edge = Some((e_score, path_str));
        }
    }

    drills.sort();
    DetectedProjectFiles {
        b_cu: best_b_cu.map(|(_, p)| p),
        edge_cuts: best_edge.map(|(_, p)| p),
        drills,
    }
}

/// フォルダ直下のファイルから B_Cu / Edge_Cuts / Drill を自動判別する
pub fn detect_files_in_folder(folder: &Path) -> Result<DetectedProjectFiles, String> {
    if !folder.is_dir() {
        return Err(format!("フォルダが見つかりません: {}", folder.display()));
    }
    Ok(detect_files_from_paths(&[folder.to_path_buf()]))
}

/// ヘッドレスCAMエンジン
pub struct CamEngine {
    pub config: AppProjectConfig,
    pub b_cu_data: Option<Geometry>,
    pub edge_cuts_data: Option<Geometry>,
    pub drill_data: Option<DrillData>,
    pub b_cu_toolpaths: Vec<Toolpath>,
    pub edge_toolpaths: Vec<Toolpath>,
    pub drill_ordered_holes: Vec<DrillHole>,
    pub drill_plunge_holes: Vec<DrillHole>,
    pub drill_mill_toolpaths: Vec<Toolpath>,
    pub drc_report: Option<DrcReport>,
    pub b_cu_stats: GCodeStats,
    pub edge_stats: GCodeStats,
    pub drill_stats: GCodeStats,
}

impl CamEngine {
    pub fn new(config: AppProjectConfig) -> Self {
        Self {
            config,
            b_cu_data: None,
            edge_cuts_data: None,
            drill_data: None,
            b_cu_toolpaths: Vec::new(),
            edge_toolpaths: Vec::new(),
            drill_ordered_holes: Vec::new(),
            drill_plunge_holes: Vec::new(),
            drill_mill_toolpaths: Vec::new(),
            drc_report: None,
            b_cu_stats: GCodeStats::default(),
            edge_stats: GCodeStats::default(),
            drill_stats: GCodeStats::default(),
        }
    }

    fn clear_loaded_data(&mut self) {
        self.b_cu_data = None;
        self.edge_cuts_data = None;
        self.drill_data = None;
        self.b_cu_toolpaths.clear();
        self.edge_toolpaths.clear();
        self.drill_ordered_holes.clear();
        self.drill_plunge_holes.clear();
        self.drill_mill_toolpaths.clear();
        self.drc_report = None;
        self.b_cu_stats = GCodeStats::default();
        self.edge_stats = GCodeStats::default();
        self.drill_stats = GCodeStats::default();
    }

    fn finalize_loaded_data(&mut self, logs: &mut Vec<String>) {
        let bounds = self.total_bounds();
        if bounds.is_valid() {
            let center = bounds.center();
            if let Some(ref mut g) = self.b_cu_data {
                let axis = self.config.b_cu.mirror_axis;
                if axis != MirrorAxis::None {
                    let r = if axis == MirrorAxis::X { center.y } else { center.x };
                    *g = mirror_geometry(g, axis, r);
                }
            }
            if let Some(ref mut g) = self.edge_cuts_data {
                let axis = self.config.edge_cuts.mirror_axis;
                if axis != MirrorAxis::None {
                    let r = if axis == MirrorAxis::X { center.y } else { center.x };
                    *g = mirror_geometry(g, axis, r);
                }
            }
            if let Some(ref mut d) = self.drill_data {
                let axis = self.config.drill.mirror_axis;
                if axis != MirrorAxis::None {
                    let r = if axis == MirrorAxis::X { center.y } else { center.x };
                    *d = mirror_drill_data(d, axis, r);
                }
            }

            if self.config.zero_origin_on_load {
                if let Some(msg) = self.shift_origin_to_zero() {
                    logs.push(msg);
                }
            }
        }

        let regen_logs = self.regenerate_all();
        logs.extend(regen_logs);
    }

    /// ガーバーおよびドリルファイルを読み込む
    pub fn load_files(
        &mut self,
        b_cu: Option<String>,
        edge_cuts: Option<String>,
        drill: Option<String>,
    ) -> Result<Vec<String>, String> {
        if let Some(p) = b_cu {
            self.config.b_cu.filepath = p;
        }
        if let Some(p) = edge_cuts {
            self.config.edge_cuts.filepath = p;
        }
        if let Some(p) = drill {
            self.config.drill.filepath = p;
        }

        let mut logs = Vec::new();
        self.clear_loaded_data();

        if self.config.b_cu.enabled && !self.config.b_cu.filepath.is_empty() {
            let g = GerberParser::parse_file(&self.config.b_cu.filepath)
                .map_err(|e| format!("B_Cu 読込エラー: {}", e))?;
            logs.push(format!("B_Cu 読込: {}", g.summary()));
            self.b_cu_data = Some(g);
        }

        if self.config.edge_cuts.enabled && !self.config.edge_cuts.filepath.is_empty() {
            let g = GerberParser::parse_file(&self.config.edge_cuts.filepath)
                .map_err(|e| format!("Edge_Cuts 読込エラー: {}", e))?;
            logs.push(format!("Edge_Cuts 読込: {}", g.summary()));
            self.edge_cuts_data = Some(g);
        }

        let drill_paths = self.config.drill.all_filepaths();
        if self.config.drill.enabled && !drill_paths.is_empty() {
            let mut merged = DrillData::new();
            for p in &drill_paths {
                let d = ExcellonParser::parse_file(p)
                    .map_err(|e| format!("Drill 読込エラー ({}): {}", p, e))?;
                merged.extend(d);
            }
            logs.push(format!(
                "Drill 読込 ({}ファイル): {}",
                drill_paths.len(),
                merged.summary()
            ));
            self.drill_data = Some(merged);
        }

        self.finalize_loaded_data(&mut logs);
        Ok(logs)
    }

    /// 自動判別されたファイル群をレイヤー設定へ反映する
    pub fn apply_detected_files(&mut self, detected: &DetectedProjectFiles) -> Vec<String> {
        let mut logs = Vec::new();
        if let Some(ref p) = detected.b_cu {
            self.config.b_cu.filepath = p.clone();
            self.config.b_cu.enabled = true;
            logs.push(if is_en() {
                format!("Auto-detected B_Cu: {}", p)
            } else {
                format!("自動判別 B_Cu: {}", p)
            });
        }
        if let Some(ref p) = detected.edge_cuts {
            self.config.edge_cuts.filepath = p.clone();
            self.config.edge_cuts.enabled = true;
            logs.push(if is_en() {
                format!("Auto-detected Edge_Cuts: {}", p)
            } else {
                format!("自動判別 Edge_Cuts: {}", p)
            });
        }
        if !detected.drills.is_empty() {
            self.config.drill.set_filepaths(detected.drills.clone());
            self.config.drill.enabled = true;
            logs.push(if is_en() {
                format!(
                    "Auto-detected Drill ({} files): {}",
                    detected.drills.len(),
                    detected.drills.join(", ")
                )
            } else {
                format!(
                    "自動判別 Drill ({}ファイル): {}",
                    detected.drills.len(),
                    detected.drills.join(", ")
                )
            });
        }
        logs
    }

    /// GUI 向け: 個別ファイルのエラーでも中断せず残りを読み込む
    pub fn load_files_best_effort(&mut self) -> Vec<String> {
        let mut logs = Vec::new();
        self.clear_loaded_data();

        if self.config.b_cu.enabled && !self.config.b_cu.filepath.is_empty() {
            match GerberParser::parse_file(&self.config.b_cu.filepath) {
                Ok(g) => {
                    logs.push(if is_en() {
                        format!("Loaded B_Cu: {}", g.summary())
                    } else {
                        format!("B_Cu 読込: {}", g.summary())
                    });
                    self.b_cu_data = Some(g);
                }
                Err(e) => logs.push(if is_en() {
                    format!("B_Cu error: {}", e)
                } else {
                    format!("B_Cu エラー: {}", e)
                }),
            }
        }

        if self.config.edge_cuts.enabled && !self.config.edge_cuts.filepath.is_empty() {
            match GerberParser::parse_file(&self.config.edge_cuts.filepath) {
                Ok(g) => {
                    logs.push(if is_en() {
                        format!("Loaded Edge_Cuts: {}", g.summary())
                    } else {
                        format!("Edge_Cuts 読込: {}", g.summary())
                    });
                    self.edge_cuts_data = Some(g);
                }
                Err(e) => logs.push(if is_en() {
                    format!("Edge_Cuts error: {}", e)
                } else {
                    format!("Edge_Cuts エラー: {}", e)
                }),
            }
        }

        let drill_paths = self.config.drill.all_filepaths();
        if self.config.drill.enabled && !drill_paths.is_empty() {
            let mut merged = DrillData::new();
            let mut loaded_count = 0usize;
            for p in &drill_paths {
                match ExcellonParser::parse_file(p) {
                    Ok(d) => {
                        merged.extend(d);
                        loaded_count += 1;
                    }
                    Err(e) => logs.push(if is_en() {
                        format!("Drill error ({}): {}", p, e)
                    } else {
                        format!("Drill エラー ({}): {}", p, e)
                    }),
                }
            }
            if loaded_count > 0 {
                logs.push(if is_en() {
                    format!(
                        "Loaded Drill ({} files): {}",
                        loaded_count,
                        merged.summary()
                    )
                } else {
                    format!(
                        "Drill 読込 ({}ファイル): {}",
                        loaded_count,
                        merged.summary()
                    )
                });
                self.drill_data = Some(merged);
            }
        }

        self.finalize_loaded_data(&mut logs);
        logs
    }

    /// 全レイヤーのツールパス・DRC・統計を再計算する
    pub fn regenerate_all(&mut self) -> Vec<String> {
        let mut logs = Vec::new();

        if let Some(ref g) = self.b_cu_data {
            let gen = ToolpathGenerator::new(self.config.b_cu.tool_diameter);
            self.b_cu_toolpaths = gen.generate_isolation_toolpaths(
                g,
                self.config.b_cu.isolation_passes,
                self.config.b_cu.isolation_overlap,
                self.config.b_cu.optimize_toolpath,
            );
            logs.push(if is_en() {
                format!("B_Cu toolpaths: {} loops", self.b_cu_toolpaths.len())
            } else {
                format!("B_Cu パス生成: {} ループ", self.b_cu_toolpaths.len())
            });
            if let Some(msg) = self.refresh_drc() {
                logs.push(msg);
            }
        } else {
            self.b_cu_toolpaths.clear();
            self.drc_report = None;
        }

        if let Some(ref g) = self.edge_cuts_data {
            let gen = ToolpathGenerator::new(self.config.edge_cuts.tool_diameter);
            self.edge_toolpaths = gen.generate_edge_cuts_toolpaths_with_options(
                g,
                self.config.edge_cuts.edge_cut_mode,
                self.config.edge_cuts.edge_margin,
                self.config.edge_cuts.edge_gap_mode,
                self.config.edge_cuts.edge_gap_size,
                self.config.edge_cuts.optimize_toolpath,
            );
            logs.push(if is_en() {
                format!("Edge_Cuts toolpaths: {} paths", self.edge_toolpaths.len())
            } else {
                format!("Edge_Cuts パス生成: {} パス", self.edge_toolpaths.len())
            });
        } else {
            self.edge_toolpaths.clear();
        }

        if let Some(ref d) = self.drill_data {
            if self.config.drill.optimize_toolpath {
                let (ordered, orig, opt) = ToolpathGenerator::optimize_drill_holes(d);
                self.drill_ordered_holes = ordered;
                if orig > 0.0 {
                    let pct = ((orig - opt) / orig) * 100.0;
                    logs.push(if is_en() {
                        format!(
                            "Drill optimized: {:.1}mm -> {:.1}mm ({:.1}% saved)",
                            orig, opt, pct
                        )
                    } else {
                        format!("Drill 最適化: {:.1}mm -> {:.1}mm ({:.1}% 削減)", orig, opt, pct)
                    });
                }
            } else {
                self.drill_ordered_holes = d.holes.clone();
            }

            if self.config.drill.mill_holes {
                let gen = ToolpathGenerator::new(self.config.drill.tool_diameter);
                let (plunge, mill_paths) =
                    gen.split_and_generate_mill_holes(&self.drill_ordered_holes);
                self.drill_plunge_holes = plunge;
                self.drill_mill_toolpaths = mill_paths;
                logs.push(if is_en() {
                    format!(
                        "Drill MillHoles: {} plunge holes, {} pocket loops",
                        self.drill_plunge_holes.len(),
                        self.drill_mill_toolpaths.len()
                    )
                } else {
                    format!(
                        "Drill MillHoles: 通常穴 {} 個, くり抜き円パス {} 周",
                        self.drill_plunge_holes.len(),
                        self.drill_mill_toolpaths.len()
                    )
                });
            } else {
                self.drill_plunge_holes = self.drill_ordered_holes.clone();
                self.drill_mill_toolpaths.clear();
            }
        } else {
            self.drill_ordered_holes.clear();
            self.drill_plunge_holes.clear();
            self.drill_mill_toolpaths.clear();
        }

        self.update_stats();
        logs
    }

    /// B_Cu の DRC 設定に応じて DRC を再実行する
    pub fn refresh_drc(&mut self) -> Option<String> {
        if !self.config.b_cu.drc_enabled {
            self.drc_report = None;
            return None;
        }
        if let Some(ref g) = self.b_cu_data {
            let gen = ToolpathGenerator::new(self.config.b_cu.tool_diameter);
            let report = gen.run_drc(g, self.config.b_cu.drc_min_trace_width);
            let msg = if !report.uncut_bridges.is_empty() || !report.narrow_traces.is_empty() {
                Some(if is_en() {
                    format!(
                        "DRC check: {} unmachinable, {} narrow traces",
                        report.uncut_bridges.len(),
                        report.narrow_traces.len()
                    )
                } else {
                    format!(
                        "DRC チェック: 加工不能 {} 件, 細線 {} 件",
                        report.uncut_bridges.len(),
                        report.narrow_traces.len()
                    )
                })
            } else {
                None
            };
            self.drc_report = Some(report);
            msg
        } else {
            self.drc_report = None;
            None
        }
    }

    /// DRCチェックを実行する
    pub fn run_drc(
        &mut self,
        tool_diameter: Option<f64>,
        min_trace_width: Option<f64>,
    ) -> Result<DrcSummary, String> {
        let g = self
            .b_cu_data
            .as_ref()
            .ok_or_else(|| "B_Cu データが読み込まれていません".to_string())?;
        let td = tool_diameter.unwrap_or(self.config.b_cu.tool_diameter);
        let min_w = min_trace_width.unwrap_or(self.config.b_cu.drc_min_trace_width);
        let gen = ToolpathGenerator::new(td);
        let report = gen.run_drc(g, min_w);
        let summary = DrcSummary::from_report(&report);
        self.drc_report = Some(report);
        Ok(summary)
    }

    fn apply_layer_config_patch(
        &mut self,
        layer: &str,
        patch: Value,
    ) -> Result<LayerConfig, String> {
        let patch_obj = patch
            .as_object()
            .ok_or_else(|| "patch は JSON オブジェクトである必要があります".to_string())?;

        let target = match layer.to_ascii_lowercase().as_str() {
            "b_cu" | "bcu" => &mut self.config.b_cu,
            "edge_cuts" | "edge" => &mut self.config.edge_cuts,
            "drill" => &mut self.config.drill,
            _ => return Err(format!("未知のレイヤー名です: {} (b_cu / edge_cuts / drill)", layer)),
        };

        let mut current_val = serde_json::to_value(&*target)
            .map_err(|e| format!("設定のシリアライズに失敗しました: {}", e))?;
        if let Some(obj) = current_val.as_object_mut() {
            for (k, v) in patch_obj {
                obj.insert(k.clone(), v.clone());
            }
        }
        let updated: LayerConfig = serde_json::from_value(current_val)
            .map_err(|e| format!("設定値の形式が不正です: {}", e))?;
        *target = updated.clone();
        Ok(updated)
    }

    /// レイヤー設定を部分更新し、ツールパスを再生成する
    pub fn update_layer_config(
        &mut self,
        layer: &str,
        patch: Value,
    ) -> Result<LayerConfig, String> {
        let updated = self.apply_layer_config_patch(layer, patch)?;
        self.regenerate_all();
        Ok(updated)
    }

    fn apply_preset_only(&mut self, preset_name: &str) -> Result<LayerConfig, String> {
        let preset = self
            .config
            .presets
            .iter()
            .find(|p| p.name == preset_name)
            .cloned()
            .ok_or_else(|| format!("プリセット '{}' が見つかりません", preset_name))?;

        match preset.target_layer.to_ascii_lowercase().as_str() {
            "b_cu" | "bcu" => {
                self.config.b_cu.apply_preset(&preset);
                Ok(self.config.b_cu.clone())
            }
            "edge_cuts" | "edge" => {
                self.config.edge_cuts.apply_preset(&preset);
                Ok(self.config.edge_cuts.clone())
            }
            "drill" => {
                self.config.drill.apply_preset(&preset);
                Ok(self.config.drill.clone())
            }
            _ => Err(format!("プリセットの target_layer が不正です: {}", preset.target_layer)),
        }
    }

    /// 登録済みプリセットを適用する
    pub fn apply_preset(&mut self, preset_name: &str) -> Result<LayerConfig, String> {
        let updated = self.apply_preset_only(preset_name)?;
        self.regenerate_all();
        Ok(updated)
    }

    /// 対象レイヤーと名前を指定してプリセットを適用する
    pub fn apply_preset_for_layer(
        &mut self,
        target_layer: &str,
        preset_name: &str,
    ) -> Result<LayerConfig, String> {
        let target_norm = target_layer.to_ascii_lowercase();
        let preset = self
            .config
            .presets
            .iter()
            .find(|p| {
                p.name == preset_name && p.target_layer.to_ascii_lowercase() == target_norm
            })
            .cloned()
            .ok_or_else(|| {
                format!(
                    "レイヤー '{}' 用のプリセット '{}' が見つかりません",
                    target_layer, preset_name
                )
            })?;

        let updated = match target_norm.as_str() {
            "b_cu" | "bcu" => {
                self.config.b_cu.apply_preset(&preset);
                self.config.b_cu.clone()
            }
            "edge_cuts" | "edge" => {
                self.config.edge_cuts.apply_preset(&preset);
                self.config.edge_cuts.clone()
            }
            "drill" => {
                self.config.drill.apply_preset(&preset);
                self.config.drill.clone()
            }
            _ => {
                return Err(format!(
                    "プリセットの target_layer が不正です: {}",
                    preset.target_layer
                ))
            }
        };
        self.regenerate_all();
        Ok(updated)
    }

    /// AI からの設定変更アクションをまとめて適用し、変更があればツールパスを再生成する
    pub fn apply_ai_actions(&mut self, actions: Vec<AiAction>) -> (bool, Vec<String>) {
        if actions.is_empty() {
            return (false, Vec::new());
        }
        let mut changed = false;
        let mut logs = Vec::new();
        for action in actions {
            match action {
                AiAction::UpdateLayerConfig { layer, patch } => {
                    if self.apply_layer_config_patch(&layer, patch).is_ok() {
                        logs.push(if is_en() {
                            format!("AI updated {} settings", layer)
                        } else {
                            format!("AI により {} の設定を更新しました", layer)
                        });
                        changed = true;
                    }
                }
                AiAction::ApplyPreset { preset_name } => {
                    if self.apply_preset_only(&preset_name).is_ok() {
                        logs.push(if is_en() {
                            format!("AI applied preset '{}'", preset_name)
                        } else {
                            format!("AI によりプリセット '{}' を適用しました", preset_name)
                        });
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let regen_logs = self.regenerate_all();
            logs.extend(regen_logs);
        }
        (changed, logs)
    }

    /// 現在のプロジェクト状態サマリーを取得する
    pub fn get_state(&self) -> ProjectStateSummary {
        let b = self.total_bounds();
        let bounds = if b.is_valid() {
            Some(BoundsSummary {
                min_x: b.min_x,
                min_y: b.min_y,
                max_x: b.max_x,
                max_y: b.max_y,
                width: b.width(),
                height: b.height(),
            })
        } else {
            None
        };

        ProjectStateSummary {
            config: self.config.clone(),
            bounds,
            b_cu_loaded: self.b_cu_data.is_some(),
            edge_cuts_loaded: self.edge_cuts_data.is_some(),
            drill_loaded: self.drill_data.is_some(),
            b_cu_toolpath_count: self.b_cu_toolpaths.len(),
            edge_toolpath_count: self.edge_toolpaths.len(),
            drill_hole_count: self.drill_ordered_holes.len(),
            drc: self.drc_report.as_ref().map(DrcSummary::from_report),
            b_cu_stats: GCodeStatsSummary::from(&self.b_cu_stats),
            edge_stats: GCodeStatsSummary::from(&self.edge_stats),
            drill_stats: GCodeStatsSummary::from(&self.drill_stats),
            preset_names: self.config.presets.iter().map(|p| p.name.clone()).collect(),
        }
    }

    /// 指定レイヤーのGコードを生成し、必要ならファイルに保存する
    pub fn generate_gcode(
        &self,
        layer: &str,
        output_path: Option<&str>,
    ) -> Result<GCodeOutputSummary, String> {
        let lines = self.build_gcode_lines(layer)?;
        if let Some(path) = output_path {
            GCodeGenerator::save_to_file(&lines, path)?;
        }
        let (_, stats) = parse_gcode_for_sim(&lines);
        Ok(GCodeOutputSummary {
            layer: layer.to_string(),
            line_count: lines.len(),
            output_path: output_path.map(|s| s.to_string()),
            stats: GCodeStatsSummary::from(&stats),
        })
    }

    /// 有効な全レイヤーを B_Cu -> Drill -> Edge_Cuts の順で1つのGコードに結合する
    pub fn build_combined_gcode_lines(
        &self,
        pause_between_layers: bool,
    ) -> Result<(Vec<String>, Vec<&'static str>), String> {
        let mut sections: Vec<(&'static str, &LayerConfig, Vec<String>)> = Vec::new();

        let make_gen = |cfg: &LayerConfig| {
            GCodeGenerator::new(GCodeSettings {
                feed_rate: cfg.feed_rate,
                rapid_feed_rate: cfg.rapid_feed_rate,
                plunge_feed_rate: cfg.plunge_feed_rate,
                travel_z: cfg.travel_z,
                safe_z: cfg.safe_z,
                cut_z: cfg.cut_depth,
                pass_depth: cfg.pass_depth,
                spindle_speed: cfg.spindle_speed,
            })
        };

        // 1. B_Cu（パターン切削）
        if self.config.b_cu.enabled && !self.b_cu_toolpaths.is_empty() {
            let gen = make_gen(&self.config.b_cu);
            let body = gen.generate_paths_body(&self.b_cu_toolpaths, 0.005, "B_Cu isolation");
            if !body.is_empty() {
                sections.push(("B_Cu", &self.config.b_cu, body));
            }
        }

        // 2. Drill（穴あけ・長穴・くり抜き）
        if self.config.drill.enabled {
            if let Some(ref d) = self.drill_data {
                let gen = make_gen(&self.config.drill);
                let body = if self.config.drill.mill_holes {
                    gen.generate_drill_and_mill_body(
                        &self.drill_plunge_holes,
                        &d.slots,
                        &self.drill_mill_toolpaths,
                    )
                } else {
                    gen.generate_drill_and_mill_body(&self.drill_ordered_holes, &d.slots, &[])
                };
                if !body.is_empty() {
                    sections.push(("Drill", &self.config.drill, body));
                }
            }
        }

        // 3. Edge_Cuts（外形カット）
        if self.config.edge_cuts.enabled && !self.edge_toolpaths.is_empty() {
            let gen = make_gen(&self.config.edge_cuts);
            let body = gen.generate_paths_body(&self.edge_toolpaths, 0.005, "Edge_Cuts outline");
            if !body.is_empty() {
                sections.push(("Edge_Cuts", &self.config.edge_cuts, body));
            }
        }

        if sections.is_empty() {
            return Err("結合できる有効なレイヤーのツールパスがありません。先にファイルを読み込んでください。".to_string());
        }

        let layer_names: Vec<&'static str> = sections.iter().map(|(n, _, _)| *n).collect();
        let max_safe_z = sections
            .iter()
            .map(|(_, cfg, _)| cfg.safe_z)
            .fold(f64::NEG_INFINITY, f64::max);
        let first_spindle = sections[0].1.spindle_speed;

        let mut lines = vec![
            format!("(AltairCAM Combined G-Code: {})", layer_names.join(" -> ")),
            "G21 (Metric units)".to_string(),
            "G90 (Absolute positioning)".to_string(),
            format!("M3 S{} (Start spindle)", first_spindle),
            format!("G0 Z{:.3} (Move to safe height)", max_safe_z),
            String::new(),
        ];

        let mut current_spindle = first_spindle;
        for (idx, (name, cfg, body)) in sections.into_iter().enumerate() {
            if idx > 0 {
                lines.push(String::new());
                lines.push(format!("G0 Z{:.3} (Move to safe height)", max_safe_z));
                if pause_between_layers {
                    lines.push("M5 (Stop spindle for pause)".to_string());
                    lines.push(format!("M0 (Pause before {})", name));
                    lines.push(format!("M3 S{} (Restart spindle)", cfg.spindle_speed));
                    current_spindle = cfg.spindle_speed;
                } else if cfg.spindle_speed != current_spindle {
                    lines.push(format!("M3 S{} (Adjust spindle speed)", cfg.spindle_speed));
                    current_spindle = cfg.spindle_speed;
                }
            }
            lines.push(format!("(=== {} ===)", name));
            lines.extend(body);
        }

        lines.push(String::new());
        lines.push(format!("G0 Z{:.3} (Move to safe height)", max_safe_z));
        lines.push("M5 (Stop spindle)".to_string());
        lines.push("M2 (End program)".to_string());
        lines.push(String::new());

        Ok((lines, layer_names))
    }

    pub fn build_gcode_lines(&self, layer: &str) -> Result<Vec<String>, String> {
        let normalized = layer.to_ascii_lowercase();
        if matches!(normalized.as_str(), "combined" | "all") {
            return self
                .build_combined_gcode_lines(self.config.combined_pause_between_layers)
                .map(|(lines, _)| lines);
        }
        let cfg = match normalized.as_str() {
            "b_cu" | "bcu" => &self.config.b_cu,
            "edge_cuts" | "edge" => &self.config.edge_cuts,
            "drill" => &self.config.drill,
            _ => return Err(format!("未知のレイヤー名です: {} (b_cu / edge_cuts / drill / combined)", layer)),
        };

        let settings = GCodeSettings {
            feed_rate: cfg.feed_rate,
            rapid_feed_rate: cfg.rapid_feed_rate,
            plunge_feed_rate: cfg.plunge_feed_rate,
            travel_z: cfg.travel_z,
            safe_z: cfg.safe_z,
            cut_z: cfg.cut_depth,
            pass_depth: cfg.pass_depth,
            spindle_speed: cfg.spindle_speed,
        };
        let gen = GCodeGenerator::new(settings);

        match normalized.as_str() {
            "b_cu" | "bcu" => {
                if self.b_cu_toolpaths.is_empty() {
                    return Err("B_Cu のツールパスがありません。先にファイルを読み込んでください。".to_string());
                }
                Ok(gen.generate_paths_gcode(&self.b_cu_toolpaths, 0.005))
            }
            "edge_cuts" | "edge" => {
                if self.edge_toolpaths.is_empty() {
                    return Err("Edge_Cuts のツールパスがありません。先にファイルを読み込んでください。".to_string());
                }
                Ok(gen.generate_paths_gcode(&self.edge_toolpaths, 0.005))
            }
            "drill" => {
                let d = self
                    .drill_data
                    .as_ref()
                    .ok_or_else(|| "Drill データがありません。先にファイルを読み込んでください。".to_string())?;
                if cfg.mill_holes {
                    Ok(gen.generate_drill_and_mill_gcode(
                        &self.drill_plunge_holes,
                        &d.slots,
                        &self.drill_mill_toolpaths,
                    ))
                } else {
                    Ok(gen.generate_drill_gcode(&self.drill_ordered_holes, &d.slots))
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn update_stats(&mut self) {
        self.b_cu_stats = if self.config.b_cu.enabled {
            self.build_gcode_lines("b_cu")
                .map(|lines| parse_gcode_for_sim(&lines).1)
                .unwrap_or_default()
        } else {
            GCodeStats::default()
        };
        self.edge_stats = if self.config.edge_cuts.enabled {
            self.build_gcode_lines("edge_cuts")
                .map(|lines| parse_gcode_for_sim(&lines).1)
                .unwrap_or_default()
        } else {
            GCodeStats::default()
        };
        self.drill_stats = if self.config.drill.enabled {
            self.build_gcode_lines("drill")
                .map(|lines| parse_gcode_for_sim(&lines).1)
                .unwrap_or_default()
        } else {
            GCodeStats::default()
        };
    }

    pub fn total_bounds(&self) -> Bounds {
        let mut bounds = Bounds::empty();
        if self.config.b_cu.enabled {
            if let Some(ref g) = self.b_cu_data {
                bounds.merge(&g.bounds());
            }
        }
        if self.config.edge_cuts.enabled {
            if let Some(ref g) = self.edge_cuts_data {
                bounds.merge(&g.bounds());
            }
        }
        if self.config.drill.enabled {
            if let Some(ref d) = self.drill_data {
                bounds.merge(&d.bounds());
            }
        }
        bounds
    }

    pub fn shift_origin_to_zero(&mut self) -> Option<String> {
        let bounds = self.total_bounds();
        if !bounds.is_valid() {
            return None;
        }
        let dx = -bounds.min_x;
        let dy = -bounds.min_y;
        if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
            return None;
        }
        if let Some(ref mut g) = self.b_cu_data {
            g.translate(dx, dy);
        }
        if let Some(ref mut g) = self.edge_cuts_data {
            g.translate(dx, dy);
        }
        if let Some(ref mut d) = self.drill_data {
            d.translate(dx, dy);
        }
        Some(format!("原点を左下に移動しました (dx={:.2}, dy={:.2})", dx, dy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_update_layer_config_and_get_state() {
        let mut engine = CamEngine::new(AppProjectConfig::default());
        let updated = engine
            .update_layer_config(
                "b_cu",
                json!({
                    "tool_diameter": 0.25,
                    "isolation_passes": 3
                }),
            )
            .expect("レイヤー設定の部分更新に成功すること");

        assert!((updated.tool_diameter - 0.25).abs() < 1e-6);
        assert_eq!(updated.isolation_passes, 3);

        let state = engine.get_state();
        assert!((state.config.b_cu.tool_diameter - 0.25).abs() < 1e-6);
        assert_eq!(state.config.b_cu.isolation_passes, 3);
        assert!(!state.preset_names.is_empty());
    }

    #[test]
    fn test_apply_preset() {
        let mut engine = CamEngine::new(AppProjectConfig::default());
        let preset_name = engine.config.presets[1].name.clone();
        let expected_td = engine.config.presets[1].tool_diameter;

        let applied = engine
            .apply_preset(&preset_name)
            .expect("プリセット適用に成功すること");
        assert!((applied.tool_diameter - expected_td).abs() < 1e-6);
    }

    #[test]
    fn test_apply_ai_actions() {
        let mut engine = CamEngine::new(AppProjectConfig::default());
        let preset_name = engine.config.presets[1].name.clone();
        let expected_td = engine.config.presets[1].tool_diameter;

        let (changed, logs) = engine.apply_ai_actions(vec![
            AiAction::ApplyPreset {
                preset_name: preset_name.clone(),
            },
            AiAction::UpdateLayerConfig {
                layer: "b_cu".to_string(),
                patch: json!({ "isolation_passes": 4 }),
            },
        ]);

        assert!(changed);
        assert_eq!(logs.len(), 2);
        assert_eq!(engine.config.b_cu.isolation_passes, 4);
        assert!((engine.config.b_cu.tool_diameter - expected_td).abs() < 1e-6);
    }

    #[test]
    fn test_apply_preset_for_layer_tosa_vc() {
        let mut engine = CamEngine::new(AppProjectConfig::default());
        engine.config.edge_cuts.tool_diameter = 2.0;
        engine.config.edge_cuts.edge_gap_mode = crate::config::EdgeGapMode::None;
        engine.config.drill.mill_holes = false;

        let edge = engine
            .apply_preset_for_layer("Edge_Cuts", crate::config::TOSA_VC_PRESET_NAME)
            .expect("Edge_Cuts 用プリセットの適用に成功すること");
        assert!((edge.tool_diameter - 0.8).abs() < 1e-6);
        assert_eq!(edge.edge_gap_mode, crate::config::EdgeGapMode::TopBottom);

        let drill = engine
            .apply_preset_for_layer("Drill", crate::config::TOSA_VC_PRESET_NAME)
            .expect("Drill 用プリセットの適用に成功すること");
        assert!(drill.mill_holes);
        assert_eq!(drill.mirror_axis, crate::core::mirror::MirrorAxis::X);
    }

    #[test]
    fn test_detect_files_and_multi_drill_merge() {
        let dir = std::env::temp_dir().join(format!(
            "altaircam_detect_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let b_cu = dir.join("board-B_Cu.gbr");
        let edge = dir.join("board-Edge_Cuts.gbr");
        let pth = dir.join("board-PTH.drl");
        let npth = dir.join("board-NPTH.drl");
        let drl_map = dir.join("board-drl_map.gbr");

        fs::write(&b_cu, "%TF.FileFunction,Copper,L2,Bot*%\n").unwrap();
        fs::write(&edge, "%TF.FileFunction,Profile,NP*%\n").unwrap();
        fs::write(
            &pth,
            "M48\nMETRIC,TZ\nT1C0.800\n%\nT1\nX001000Y002000\nM30\n",
        )
        .unwrap();
        fs::write(
            &npth,
            "M48\nMETRIC,TZ\nT1C3.200\n%\nT1\nX005000Y006000\nX007000Y008000\nM30\n",
        )
        .unwrap();
        fs::write(&drl_map, "M48\n").unwrap();

        let detected = detect_files_in_folder(&dir).unwrap();
        assert_eq!(detected.b_cu.as_deref(), Some(b_cu.to_string_lossy().as_ref()));
        assert_eq!(
            detected.edge_cuts.as_deref(),
            Some(edge.to_string_lossy().as_ref())
        );
        assert_eq!(detected.drills.len(), 2);

        let mut engine = CamEngine::new(AppProjectConfig::default());
        engine.apply_detected_files(&detected);
        engine.config.b_cu.enabled = false;
        engine.config.edge_cuts.enabled = false;
        let _ = engine.load_files_best_effort();
        let drill = engine.drill_data.as_ref().expect("結合ドリルデータが読み込まれること");
        assert_eq!(drill.holes.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_combined_gcode_order_and_single_footer() {
        let mut engine = CamEngine::new(AppProjectConfig::default());
        engine.b_cu_toolpaths = vec![vec![
            crate::core::geometry::Point2::new(0.0, 0.0),
            crate::core::geometry::Point2::new(10.0, 0.0),
        ]];
        engine.edge_toolpaths = vec![vec![
            crate::core::geometry::Point2::new(0.0, 0.0),
            crate::core::geometry::Point2::new(10.0, 10.0),
        ]];
        let mut drill = DrillData::new();
        drill.holes.push(DrillHole {
            position: crate::core::geometry::Point2::new(5.0, 5.0),
            diameter: 0.8,
        });
        engine.drill_data = Some(drill.clone());
        engine.drill_ordered_holes = drill.holes.clone();
        engine.drill_plunge_holes = drill.holes.clone();

        let (lines, layers) = engine.build_combined_gcode_lines(false).unwrap();
        assert_eq!(layers, vec!["B_Cu", "Drill", "Edge_Cuts"]);
        let text = lines.join("\n");
        let pos_b = text.find("(=== B_Cu ===)").unwrap();
        let pos_d = text.find("(=== Drill ===)").unwrap();
        let pos_e = text.find("(=== Edge_Cuts ===)").unwrap();
        assert!(pos_b < pos_d && pos_d < pos_e);
        assert_eq!(lines.iter().filter(|l| l.starts_with("M2")).count(), 1);
        assert_eq!(lines.iter().filter(|l| l.starts_with("M5")).count(), 1);
        assert_eq!(lines.iter().filter(|l| l.starts_with("M0")).count(), 0);

        let (paused, _) = engine.build_combined_gcode_lines(true).unwrap();
        assert_eq!(paused.iter().filter(|l| l.starts_with("M0")).count(), 2);
    }
}
