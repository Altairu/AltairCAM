//! アプリケーションおよびレイヤー設定の永続化

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::core::mirror::MirrorAxis;
pub use crate::i18n::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Light
    }
}

/// アプリ内アイコンの表示スタイル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppIconMode {
    /// 標準（幾何学シンボルロゴ）
    Standard,
    /// キャラクター（カエルマスコット）
    Character,
}

impl Default for AppIconMode {
    fn default() -> Self {
        Self::Standard
    }
}

/// HTTP 通信時のプロキシ設定モード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyMode {
    /// 環境変数 (ALL_PROXY / HTTPS_PROXY / HTTP_PROXY / NO_PROXY) を参照する
    Environment,
    /// OS のプロキシ設定を参照する（Windows インターネット設定等）
    System,
    /// 手動でプロキシ URL を指定する
    Manual,
    /// プロキシを使用せず直接接続する
    Direct,
}

impl Default for ProxyMode {
    fn default() -> Self {
        Self::Environment
    }
}

/// プロキシ設定
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    #[serde(default)]
    pub mode: ProxyMode,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub no_proxy: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Environment,
            url: String::new(),
            no_proxy: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeCutMode {
    Outside, // 外側カット（基板寸法を維持）
    Inside,  // 内側カット
    OnPath,  // 線上カット（ツール中心が外形線上を通る）
}

impl Default for EdgeCutMode {
    fn default() -> Self {
        Self::Outside
    }
}

/// 基板外形カット時に残す保持タブ (Gaps) の配置モード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeGapMode {
    None,      // タブなし
    TopBottom, // 上下 2箇所
    LeftRight, // 左右 2箇所
    FourSides, // 上下左右 4箇所
}

impl Default for EdgeGapMode {
    fn default() -> Self {
        Self::None
    }
}

fn default_edge_gap_size() -> f64 {
    2.0
}

fn default_min_trace_width() -> f64 {
    0.15
}

fn default_true() -> bool {
    true
}

/// 工具および切削条件のプリセット
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolPreset {
    pub name: String,
    pub target_layer: String, // "B_Cu", "Edge_Cuts", "Drill"
    pub tool_diameter: f64,
    pub cut_depth: f64,
    pub pass_depth: f64,
    pub feed_rate: f64,
    pub plunge_feed_rate: f64,
    pub rapid_feed_rate: f64,
    pub spindle_speed: u32,
    pub isolation_passes: usize,
    pub isolation_overlap: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror_axis: Option<MirrorAxis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_cut_mode: Option<EdgeCutMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_gap_mode: Option<EdgeGapMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_gap_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mill_holes: Option<bool>,
}

impl ToolPreset {
    /// レイヤー設定からプリセットを作成する
    pub fn from_layer(name: String, target_layer: &str, cfg: &LayerConfig) -> Self {
        Self {
            name,
            target_layer: target_layer.to_string(),
            tool_diameter: cfg.tool_diameter,
            cut_depth: cfg.cut_depth,
            pass_depth: cfg.pass_depth,
            feed_rate: cfg.feed_rate,
            plunge_feed_rate: cfg.plunge_feed_rate,
            rapid_feed_rate: cfg.rapid_feed_rate,
            spindle_speed: cfg.spindle_speed,
            isolation_passes: cfg.isolation_passes,
            isolation_overlap: cfg.isolation_overlap,
            mirror_axis: Some(cfg.mirror_axis),
            edge_cut_mode: Some(cfg.edge_cut_mode),
            edge_gap_mode: Some(cfg.edge_gap_mode),
            edge_gap_size: Some(cfg.edge_gap_size),
            mill_holes: Some(cfg.mill_holes),
        }
    }
}

/// 初期テンプレートプリセット名
pub const TOSA_VC_PRESET_NAME: &str = "土佐昌典VC";

/// 各レイヤー用の土佐昌典VCプリセットを生成する
fn tosa_vc_preset_for_layer(target_layer: &str) -> Option<ToolPreset> {
    let cfg = match target_layer {
        "B_Cu" => LayerConfig::default_b_cu(),
        "Edge_Cuts" => LayerConfig::default_edge_cuts(),
        "Drill" => LayerConfig::default_drill(),
        _ => return None,
    };
    Some(ToolPreset::from_layer(
        TOSA_VC_PRESET_NAME.to_string(),
        target_layer,
        &cfg,
    ))
}

/// デフォルトの切削条件プリセット群を生成する
pub fn default_tool_presets() -> Vec<ToolPreset> {
    vec![
        ToolPreset::from_layer(
            TOSA_VC_PRESET_NAME.to_string(),
            "B_Cu",
            &LayerConfig::default_b_cu(),
        ),
        ToolPreset {
            name: "B_Cu 標準 Vカッター (0.1mm)".to_string(),
            target_layer: "B_Cu".to_string(),
            tool_diameter: 0.1,
            cut_depth: -0.05,
            pass_depth: 0.0,
            feed_rate: 100.0,
            plunge_feed_rate: 50.0,
            rapid_feed_rate: 500.0,
            spindle_speed: 10000,
            isolation_passes: 1,
            isolation_overlap: 0.25,
            mirror_axis: None,
            edge_cut_mode: None,
            edge_gap_mode: None,
            edge_gap_size: None,
            mill_holes: None,
        },
        ToolPreset {
            name: "B_Cu エンドミル (0.2mm / 2周)".to_string(),
            target_layer: "B_Cu".to_string(),
            tool_diameter: 0.2,
            cut_depth: -0.08,
            pass_depth: 0.0,
            feed_rate: 120.0,
            plunge_feed_rate: 50.0,
            rapid_feed_rate: 500.0,
            spindle_speed: 12000,
            isolation_passes: 2,
            isolation_overlap: 0.25,
            mirror_axis: None,
            edge_cut_mode: None,
            edge_gap_mode: None,
            edge_gap_size: None,
            mill_holes: None,
        },
        ToolPreset::from_layer(
            TOSA_VC_PRESET_NAME.to_string(),
            "Edge_Cuts",
            &LayerConfig::default_edge_cuts(),
        ),
        ToolPreset {
            name: "Edge_Cuts FR-4 1.6mm用 (1.0mm)".to_string(),
            target_layer: "Edge_Cuts".to_string(),
            tool_diameter: 1.0,
            cut_depth: -1.7,
            pass_depth: 0.4,
            feed_rate: 80.0,
            plunge_feed_rate: 40.0,
            rapid_feed_rate: 500.0,
            spindle_speed: 10000,
            isolation_passes: 1,
            isolation_overlap: 0.0,
            mirror_axis: None,
            edge_cut_mode: None,
            edge_gap_mode: None,
            edge_gap_size: None,
            mill_holes: None,
        },
        ToolPreset {
            name: "Edge_Cuts 細径エンドミル (0.8mm)".to_string(),
            target_layer: "Edge_Cuts".to_string(),
            tool_diameter: 0.8,
            cut_depth: -1.7,
            pass_depth: 0.3,
            feed_rate: 60.0,
            plunge_feed_rate: 30.0,
            rapid_feed_rate: 500.0,
            spindle_speed: 12000,
            isolation_passes: 1,
            isolation_overlap: 0.0,
            mirror_axis: None,
            edge_cut_mode: None,
            edge_gap_mode: None,
            edge_gap_size: None,
            mill_holes: None,
        },
        ToolPreset::from_layer(
            TOSA_VC_PRESET_NAME.to_string(),
            "Drill",
            &LayerConfig::default_drill(),
        ),
        ToolPreset {
            name: "Drill 標準 (0.8mm)".to_string(),
            target_layer: "Drill".to_string(),
            tool_diameter: 0.8,
            cut_depth: -1.7,
            pass_depth: 0.0,
            feed_rate: 50.0,
            plunge_feed_rate: 50.0,
            rapid_feed_rate: 500.0,
            spindle_speed: 10000,
            isolation_passes: 1,
            isolation_overlap: 0.0,
            mirror_axis: None,
            edge_cut_mode: None,
            edge_gap_mode: None,
            edge_gap_size: None,
            mill_holes: None,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerConfig {
    pub name: String,
    pub filepath: String,
    #[serde(default)]
    pub extra_filepaths: Vec<String>,
    pub enabled: bool,
    pub mirror_axis: MirrorAxis,
    pub tool_diameter: f64,
    pub cut_depth: f64,
    pub pass_depth: f64,      // Zステップダウン (0以下で1回切り込み)
    pub feed_rate: f64,
    pub safe_z: f64,
    pub travel_z: f64,
    pub rapid_feed_rate: f64,
    pub plunge_feed_rate: f64,
    pub spindle_speed: u32,
    pub optimize_toolpath: bool,
    pub isolation_passes: usize, // B_Cu用: アイソレーション周回数
    pub isolation_overlap: f64,  // 重なり率 (0.0 - 0.8)
    pub edge_cut_mode: EdgeCutMode,
    #[serde(default)]
    pub edge_margin: f64,        // Edge_Cuts用: 追加余白 (mm)
    #[serde(default)]
    pub edge_gap_mode: EdgeGapMode, // Edge_Cuts用: 保持タブ配置
    #[serde(default = "default_edge_gap_size")]
    pub edge_gap_size: f64,      // Edge_Cuts用: 保持タブ幅 (mm)
    #[serde(default)]
    pub mill_holes: bool,        // Drill用: ツール径より大きい穴をエンドミルでくり抜く
    #[serde(default = "default_min_trace_width")]
    pub drc_min_trace_width: f64, // B_Cu用: DRC最小許容パターン幅 (mm)
    #[serde(default = "default_true")]
    pub drc_enabled: bool,       // B_Cu用: DRCチェックを有効にする
}

impl LayerConfig {
    /// 空文字や重複を除いた全ファイルパス一覧を返す
    pub fn all_filepaths(&self) -> Vec<String> {
        let mut out = Vec::new();
        for p in std::iter::once(&self.filepath).chain(self.extra_filepaths.iter()) {
            let trimmed = p.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        out
    }

    /// ファイルパス一覧を正規化して設定する（1件目を filepath、2件目以降を extra_filepaths に格納）
    pub fn set_filepaths(&mut self, paths: Vec<String>) {
        let mut unique = Vec::new();
        for p in paths {
            let trimmed = p.trim();
            if !trimmed.is_empty() && !unique.iter().any(|existing| existing == trimmed) {
                unique.push(trimmed.to_string());
            }
        }
        if unique.is_empty() {
            self.filepath.clear();
            self.extra_filepaths.clear();
        } else {
            self.filepath = unique.remove(0);
            self.extra_filepaths = unique;
        }
    }

    /// 既存リストへ重複を除いてファイルパスを追加する
    pub fn add_filepaths(&mut self, paths: Vec<String>) {
        let mut all = self.all_filepaths();
        all.extend(paths);
        self.set_filepaths(all);
    }

    /// 指定インデックスのファイルパスを削除する
    pub fn remove_filepath_at(&mut self, index: usize) {
        let mut all = self.all_filepaths();
        if index < all.len() {
            all.remove(index);
            self.set_filepaths(all);
        }
    }

    /// プリセットの切削条件をレイヤー設定へ適用する
    pub fn apply_preset(&mut self, preset: &ToolPreset) {
        self.tool_diameter = preset.tool_diameter;
        self.cut_depth = preset.cut_depth;
        self.pass_depth = preset.pass_depth;
        self.feed_rate = preset.feed_rate;
        self.plunge_feed_rate = preset.plunge_feed_rate;
        self.rapid_feed_rate = preset.rapid_feed_rate;
        self.spindle_speed = preset.spindle_speed;
        self.isolation_passes = preset.isolation_passes;
        self.isolation_overlap = preset.isolation_overlap;
        if let Some(mirror_axis) = preset.mirror_axis {
            self.mirror_axis = mirror_axis;
        }
        if let Some(edge_cut_mode) = preset.edge_cut_mode {
            self.edge_cut_mode = edge_cut_mode;
        }
        if let Some(edge_gap_mode) = preset.edge_gap_mode {
            self.edge_gap_mode = edge_gap_mode;
        }
        if let Some(edge_gap_size) = preset.edge_gap_size {
            self.edge_gap_size = edge_gap_size;
        }
        if let Some(mill_holes) = preset.mill_holes {
            self.mill_holes = mill_holes;
        }
    }

    pub fn default_b_cu() -> Self {
        Self {
            name: "B_Cu".to_string(),
            filepath: String::new(),
            extra_filepaths: Vec::new(),
            enabled: true,
            mirror_axis: MirrorAxis::X,
            tool_diameter: 0.1,
            cut_depth: -0.1,
            pass_depth: 0.0,
            feed_rate: 120.0,
            safe_z: 5.0,
            travel_z: 2.0,
            rapid_feed_rate: 500.0,
            plunge_feed_rate: 50.0,
            spindle_speed: 12000,
            optimize_toolpath: true,
            isolation_passes: 1,
            isolation_overlap: 0.25,
            edge_cut_mode: EdgeCutMode::Outside,
            edge_margin: 0.0,
            edge_gap_mode: EdgeGapMode::None,
            edge_gap_size: default_edge_gap_size(),
            mill_holes: false,
            drc_min_trace_width: default_min_trace_width(),
            drc_enabled: true,
        }
    }

    pub fn default_edge_cuts() -> Self {
        Self {
            name: "Edge_Cuts".to_string(),
            filepath: String::new(),
            extra_filepaths: Vec::new(),
            enabled: true,
            mirror_axis: MirrorAxis::X,
            tool_diameter: 0.8,
            cut_depth: -1.6,
            pass_depth: 0.3,
            feed_rate: 80.0,
            safe_z: 5.0,
            travel_z: 2.0,
            rapid_feed_rate: 500.0,
            plunge_feed_rate: 40.0,
            spindle_speed: 10000,
            optimize_toolpath: true,
            isolation_passes: 1,
            isolation_overlap: 0.0,
            edge_cut_mode: EdgeCutMode::Outside,
            edge_margin: 0.0,
            edge_gap_mode: EdgeGapMode::TopBottom,
            edge_gap_size: default_edge_gap_size(),
            mill_holes: false,
            drc_min_trace_width: default_min_trace_width(),
            drc_enabled: true,
        }
    }

    pub fn default_drill() -> Self {
        Self {
            name: "Drill".to_string(),
            filepath: String::new(),
            extra_filepaths: Vec::new(),
            enabled: true,
            mirror_axis: MirrorAxis::X,
            tool_diameter: 0.8,
            cut_depth: -1.7,
            pass_depth: 0.0,
            feed_rate: 50.0,
            safe_z: 5.0,
            travel_z: 2.0,
            rapid_feed_rate: 500.0,
            plunge_feed_rate: 50.0,
            spindle_speed: 10000,
            optimize_toolpath: true,
            isolation_passes: 1,
            isolation_overlap: 0.0,
            edge_cut_mode: EdgeCutMode::OnPath,
            edge_margin: 0.0,
            edge_gap_mode: EdgeGapMode::None,
            edge_gap_size: default_edge_gap_size(),
            mill_holes: true,
            drc_min_trace_width: default_min_trace_width(),
            drc_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppProjectConfig {
    pub b_cu: LayerConfig,
    pub edge_cuts: LayerConfig,
    pub drill: LayerConfig,
    pub zero_origin_on_load: bool,
    pub auto_check_updates: bool,
    #[serde(default = "default_tool_presets")]
    pub presets: Vec<ToolPreset>,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub proxy: ProxyConfig,
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub icon_mode: AppIconMode,
    #[serde(default)]
    pub combined_pause_between_layers: bool,
}

impl Default for AppProjectConfig {
    fn default() -> Self {
        Self {
            b_cu: LayerConfig::default_b_cu(),
            edge_cuts: LayerConfig::default_edge_cuts(),
            drill: LayerConfig::default_drill(),
            zero_origin_on_load: true,
            auto_check_updates: true,
            presets: default_tool_presets(),
            theme: ThemeMode::default(),
            proxy: ProxyConfig::default(),
            language: Language::default(),
            icon_mode: AppIconMode::default(),
            combined_pause_between_layers: false,
        }
    }
}

impl AppProjectConfig {
    pub fn default_config_path() -> Option<PathBuf> {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("AltairCAM");
            let _ = fs::create_dir_all(&dir);
            return Some(dir.join("config.json"));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                let dir = PathBuf::from(xdg).join("AltairCAM");
                let _ = fs::create_dir_all(&dir);
                return Some(dir.join("config.json"));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                let dir = PathBuf::from(home).join(".config").join("AltairCAM");
                let _ = fs::create_dir_all(&dir);
                return Some(dir.join("config.json"));
            }
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("altaircam_config.json")))
    }

    /// 各レイヤーの先頭に土佐昌典VCプリセットが無ければ補完する
    pub fn ensure_tosa_vc_presets(&mut self) {
        for layer in ["B_Cu", "Edge_Cuts", "Drill"] {
            let exists = self
                .presets
                .iter()
                .any(|p| p.target_layer == layer && p.name == TOSA_VC_PRESET_NAME);
            if !exists {
                if let Some(preset) = tosa_vc_preset_for_layer(layer) {
                    let insert_idx = self
                        .presets
                        .iter()
                        .position(|p| p.target_layer == layer)
                        .unwrap_or(self.presets.len());
                    self.presets.insert(insert_idx, preset);
                }
            }
        }
    }

    pub fn load_from_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let data = fs::read_to_string(path.as_ref())
            .map_err(|e| format!("設定の読み込みに失敗しました: {}", e))?;
        let mut cfg: Self = serde_json::from_str(&data)
            .map_err(|e| format!("設定の解析に失敗しました: {}", e))?;
        cfg.ensure_tosa_vc_presets();
        Ok(cfg)
    }

    pub fn save_to_file<P: AsRef<Path>>(&self, path: P) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("設定のシリアライズに失敗しました: {}", e))?;
        fs::write(path.as_ref(), json)
            .map_err(|e| format!("設定の保存に失敗しました: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legacy_config_backward_compatibility_and_presets() {
        // 旧バージョンのフィールドのみを持つJSONでもエラーなく読み込めること
        let legacy_json = r#"{
            "b_cu": {
                "name": "B_Cu",
                "filepath": "",
                "enabled": true,
                "mirror_axis": "None",
                "tool_diameter": 0.15,
                "cut_depth": -0.05,
                "pass_depth": 0.0,
                "feed_rate": 100.0,
                "safe_z": 5.0,
                "travel_z": 2.0,
                "rapid_feed_rate": 500.0,
                "plunge_feed_rate": 50.0,
                "spindle_speed": 10000,
                "optimize_toolpath": true,
                "isolation_passes": 1,
                "isolation_overlap": 0.25,
                "edge_cut_mode": "Outside"
            },
            "edge_cuts": {
                "name": "Edge_Cuts",
                "filepath": "",
                "enabled": true,
                "mirror_axis": "None",
                "tool_diameter": 1.0,
                "cut_depth": -1.6,
                "pass_depth": 0.4,
                "feed_rate": 80.0,
                "safe_z": 5.0,
                "travel_z": 2.0,
                "rapid_feed_rate": 500.0,
                "plunge_feed_rate": 40.0,
                "spindle_speed": 10000,
                "optimize_toolpath": true,
                "isolation_passes": 1,
                "isolation_overlap": 0.0,
                "edge_cut_mode": "Outside"
            },
            "drill": {
                "name": "Drill",
                "filepath": "",
                "enabled": true,
                "mirror_axis": "None",
                "tool_diameter": 0.8,
                "cut_depth": -1.7,
                "pass_depth": 0.0,
                "feed_rate": 50.0,
                "safe_z": 5.0,
                "travel_z": 2.0,
                "rapid_feed_rate": 500.0,
                "plunge_feed_rate": 50.0,
                "spindle_speed": 10000,
                "optimize_toolpath": true,
                "isolation_passes": 1,
                "isolation_overlap": 0.0,
                "edge_cut_mode": "OnPath"
            },
            "zero_origin_on_load": true,
            "auto_check_updates": true
        }"#;

        let mut cfg: AppProjectConfig =
            serde_json::from_str(legacy_json).expect("旧設定JSONのデシリアライズに失敗");
        assert!(!cfg.presets.is_empty(), "初期プリセットが補完されること");
        assert_eq!(cfg.edge_cuts.edge_gap_mode, EdgeGapMode::None);
        assert!((cfg.edge_cuts.edge_gap_size - 2.0).abs() < 1e-6);
        assert!(!cfg.drill.mill_holes);
        assert!(cfg.b_cu.drc_enabled);
        assert_eq!(cfg.language, Language::Ja);

        let preset = cfg
            .presets
            .iter()
            .find(|p| p.target_layer == "B_Cu" && (p.tool_diameter - 0.2).abs() < 1e-6)
            .cloned()
            .expect("B_Cu 0.2mmプリセットが存在すること");
        cfg.b_cu.apply_preset(&preset);
        assert!((cfg.b_cu.tool_diameter - 0.2).abs() < 1e-6);
        assert_eq!(cfg.b_cu.isolation_passes, 2);
    }

    #[test]
    fn test_default_layer_template_values() {
        let cfg = AppProjectConfig::default();

        assert_eq!(cfg.b_cu.mirror_axis, MirrorAxis::X);
        assert!((cfg.b_cu.tool_diameter - 0.1).abs() < 1e-6);
        assert!((cfg.b_cu.cut_depth - (-0.1)).abs() < 1e-6);
        assert!((cfg.b_cu.feed_rate - 120.0).abs() < 1e-6);
        assert_eq!(cfg.b_cu.spindle_speed, 12000);
        assert_eq!(cfg.b_cu.isolation_passes, 1);
        assert!((cfg.b_cu.isolation_overlap - 0.25).abs() < 1e-6);
        assert!((cfg.b_cu.drc_min_trace_width - 0.15).abs() < 1e-6);

        assert_eq!(cfg.edge_cuts.mirror_axis, MirrorAxis::X);
        assert!((cfg.edge_cuts.tool_diameter - 0.8).abs() < 1e-6);
        assert!((cfg.edge_cuts.cut_depth - (-1.6)).abs() < 1e-6);
        assert!((cfg.edge_cuts.pass_depth - 0.3).abs() < 1e-6);
        assert!((cfg.edge_cuts.feed_rate - 80.0).abs() < 1e-6);
        assert_eq!(cfg.edge_cuts.spindle_speed, 10000);
        assert_eq!(cfg.edge_cuts.edge_cut_mode, EdgeCutMode::Outside);
        assert_eq!(cfg.edge_cuts.edge_gap_mode, EdgeGapMode::TopBottom);
        assert!((cfg.edge_cuts.edge_gap_size - 2.0).abs() < 1e-6);

        assert_eq!(cfg.drill.mirror_axis, MirrorAxis::X);
        assert!((cfg.drill.tool_diameter - 0.8).abs() < 1e-6);
        assert!((cfg.drill.cut_depth - (-1.7)).abs() < 1e-6);
        assert!((cfg.drill.feed_rate - 50.0).abs() < 1e-6);
        assert_eq!(cfg.drill.spindle_speed, 10000);
        assert!(cfg.drill.mill_holes);
        assert_eq!(cfg.theme, ThemeMode::Light);
        assert_eq!(cfg.proxy.mode, ProxyMode::Environment);
    }

    #[test]
    fn test_tosa_vc_presets_at_top_and_backfill() {
        let cfg = AppProjectConfig::default();

        for layer in ["B_Cu", "Edge_Cuts", "Drill"] {
            let first = cfg
                .presets
                .iter()
                .find(|p| p.target_layer == layer)
                .expect("各レイヤーにプリセットが存在すること");
            assert_eq!(first.name, TOSA_VC_PRESET_NAME);
        }

        // 既存プリセットのみのJSONから補完した場合も各レイヤー先頭に挿入されること
        let mut old_cfg = AppProjectConfig::default();
        old_cfg.presets.retain(|p| p.name != TOSA_VC_PRESET_NAME);
        old_cfg.ensure_tosa_vc_presets();

        for layer in ["B_Cu", "Edge_Cuts", "Drill"] {
            let first = old_cfg
                .presets
                .iter()
                .find(|p| p.target_layer == layer)
                .expect("補完後に各レイヤーの先頭プリセットが存在すること");
            assert_eq!(first.name, TOSA_VC_PRESET_NAME);
        }

        // 任意フィールド（反転・保持タブ・Mill Holes）もプリセットから適用されること
        let mut b_cu = LayerConfig::default_b_cu();
        b_cu.mirror_axis = MirrorAxis::None;
        let b_cu_preset = old_cfg
            .presets
            .iter()
            .find(|p| p.target_layer == "B_Cu" && p.name == TOSA_VC_PRESET_NAME)
            .unwrap();
        b_cu.apply_preset(b_cu_preset);
        assert_eq!(b_cu.mirror_axis, MirrorAxis::X);
        assert!((b_cu.cut_depth - (-0.1)).abs() < 1e-6);
        assert!((b_cu.feed_rate - 120.0).abs() < 1e-6);
        assert_eq!(b_cu.spindle_speed, 12000);

        let mut edge = LayerConfig::default_edge_cuts();
        edge.edge_gap_mode = EdgeGapMode::None;
        let edge_preset = old_cfg
            .presets
            .iter()
            .find(|p| p.target_layer == "Edge_Cuts" && p.name == TOSA_VC_PRESET_NAME)
            .unwrap();
        edge.apply_preset(edge_preset);
        assert_eq!(edge.mirror_axis, MirrorAxis::X);
        assert!((edge.tool_diameter - 0.8).abs() < 1e-6);
        assert!((edge.pass_depth - 0.3).abs() < 1e-6);
        assert_eq!(edge.edge_gap_mode, EdgeGapMode::TopBottom);

        let mut drill = LayerConfig::default_drill();
        drill.mill_holes = false;
        let drill_preset = old_cfg
            .presets
            .iter()
            .find(|p| p.target_layer == "Drill" && p.name == TOSA_VC_PRESET_NAME)
            .unwrap();
        drill.apply_preset(drill_preset);
        assert_eq!(drill.mirror_axis, MirrorAxis::X);
        assert!(drill.mill_holes);
    }
}
