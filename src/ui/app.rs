//! メインアプリケーション UI

use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui;

use altair_cam::ai::AiAction;
use altair_cam::engine::{detect_files_from_paths, detect_files_in_folder, CamEngine};
use altair_cam::i18n::{is_en, set_language, t};
use crate::config::{
    AppIconMode, AppProjectConfig, EdgeCutMode, EdgeGapMode, Language, LayerConfig, ThemeMode,
    ToolPreset,
};
use crate::core::geometry::Point2;
use crate::core::mirror::MirrorAxis;
use crate::gcode::generator::GCodeGenerator;
use crate::ui::chat_panel::{render_chat_panel, ChatPanelState};
use crate::ui::dialogs::{self, DialogsState, HelpTab};
use crate::ui::preview_2d::{Preview2DParams, Preview2DState};
use crate::ui::preview_3d::Preview3DState;
use crate::ui::simulator::SimulatorState;
use crate::ui::splash::SplashState;
use crate::updater::{self, format_bytes, UpdateInfo, UpdateProgress, UpdateStage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerTab {
    BCu,
    EdgeCuts,
    Drill,
}

impl LayerTab {
    fn as_engine_layer(self) -> &'static str {
        match self {
            LayerTab::BCu => "b_cu",
            LayerTab::EdgeCuts => "edge_cuts",
            LayerTab::Drill => "drill",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewTab {
    Preview2D,
    Preview3D,
    Simulation,
}

enum UpdateMessage {
    Checked(Result<Option<UpdateInfo>, String>, bool), // (結果, 手動チェックか)
    InstallProgress(UpdateProgress),
    InstallFailed(String),
}

pub struct AltairCamApp {
    engine: CamEngine,
    active_layer_tab: LayerTab,
    active_view_tab: ViewTab,

    selected_preset_idx: usize,
    new_preset_name: String,

    // 表示コンポーネント
    preview_2d: Preview2DState,
    preview_3d: Preview3DState,
    simulator: SimulatorState,

    // ログとダイアログ
    logs: Vec<String>,
    dialogs: DialogsState,
    chat_panel: ChatPanelState,
    update_dialog: Option<UpdateInfo>,
    update_status_text: Option<String>,
    update_progress: Option<UpdateProgress>,
    update_rx: Option<Receiver<UpdateMessage>>,
    updating_in_progress: bool,
    splash: SplashState,
}

impl AltairCamApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppProjectConfig::default_config_path()
            .and_then(|p| AppProjectConfig::load_from_file(p).ok())
            .unwrap_or_default();

        set_language(config.language);

        let mut app = Self {
            engine: CamEngine::new(config),
            active_layer_tab: LayerTab::BCu,
            active_view_tab: ViewTab::Preview2D,
            selected_preset_idx: 0,
            new_preset_name: String::new(),
            preview_2d: Preview2DState::default(),
            preview_3d: Preview3DState::default(),
            simulator: SimulatorState::default(),
            logs: vec![if is_en() {
                format!("Started AltairCAM v{}.", env!("APP_VERSION"))
            } else {
                format!("AltairCAM v{} を起動しました。", env!("APP_VERSION"))
            }],
            dialogs: DialogsState::default(),
            chat_panel: ChatPanelState::default(),
            update_dialog: None,
            update_status_text: None,
            update_progress: None,
            update_rx: None,
            updating_in_progress: false,
            splash: SplashState::new(),
        };

        crate::ui::apply_theme(&cc.egui_ctx, app.engine.config.theme);
        altair_cam::http_client::set_global_proxy_config(app.engine.config.proxy.clone());

        if app.engine.config.auto_check_updates {
            app.start_update_check(false, cc.egui_ctx.clone());
        }

        app
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 200 {
            self.logs.remove(0);
        }
    }

    fn save_default_config(&self) {
        if let Some(path) = AppProjectConfig::default_config_path() {
            let _ = self.engine.config.save_to_file(path);
        }
    }

    fn build_ai_context_json(&self) -> String {
        serde_json::to_string_pretty(&self.engine.get_state()).unwrap_or_else(|_| "{}".to_string())
    }

    fn apply_ai_actions(&mut self, actions: Vec<AiAction>) {
        let (changed, logs) = self.engine.apply_ai_actions(actions);
        for msg in logs {
            self.log(msg);
        }
        if changed {
            self.save_default_config();
        }
    }

    fn start_update_check(&mut self, manual: bool, ctx: egui::Context) {
        if self.updating_in_progress {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        if manual {
            self.update_status_text = Some(
                t("アップデートを確認しています...", "Checking for updates...").to_string(),
            );
        }
        thread::spawn(move || {
            let res = updater::check_for_updates();
            let _ = tx.send(UpdateMessage::Checked(res, manual));
            ctx.request_repaint();
        });
    }

    fn start_update_install(&mut self, url: String, expected_size: u64, ctx: egui::Context) {
        if self.updating_in_progress {
            return;
        }
        self.updating_in_progress = true;
        self.update_progress = Some(UpdateProgress {
            stage: UpdateStage::Connecting,
            downloaded_bytes: 0,
            total_bytes: if expected_size > 0 {
                Some(expected_size)
            } else {
                None
            },
            speed_bytes_per_sec: 0.0,
        });
        self.update_status_text = Some(
            t("サーバーへ接続中...", "Connecting to server...").to_string(),
        );
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let tx_err = tx.clone();
        let ctx_err = ctx.clone();
        thread::spawn(move || {
            let res = updater::download_and_install_update_with_progress(
                &url,
                expected_size,
                move |progress| {
                    let _ = tx.send(UpdateMessage::InstallProgress(progress));
                    ctx.request_repaint();
                },
            );
            if let Err(e) = res {
                let _ = tx_err.send(UpdateMessage::InstallFailed(e));
                ctx_err.request_repaint();
            }
        });
    }

    fn poll_update_messages(&mut self) {
        let mut msgs = Vec::new();
        if let Some(rx) = &self.update_rx {
            while let Ok(msg) = rx.try_recv() {
                msgs.push(msg);
            }
        }
        if msgs.is_empty() {
            return;
        }
        for msg in msgs {
            match msg {
                UpdateMessage::Checked(Ok(Some(info)), _) => {
                    self.update_status_text = Some(if is_en() {
                        format!("New version v{} is available", info.latest_version)
                    } else {
                        format!("新しいバージョン v{} が利用可能です", info.latest_version)
                    });
                    self.log(if is_en() {
                        format!("Update found: v{}", info.latest_version)
                    } else {
                        format!("アップデート検出: v{}", info.latest_version)
                    });
                    self.update_dialog = Some(info);
                }
                UpdateMessage::Checked(Ok(None), manual) => {
                    if manual {
                        self.update_status_text = Some(
                            t("最新バージョンです。", "You are up to date.").to_string(),
                        );
                        self.log(t(
                            "アップデート確認: 最新バージョンです。",
                            "Update check: up to date.",
                        ));
                    } else {
                        self.update_status_text = None;
                    }
                }
                UpdateMessage::Checked(Err(e), manual) => {
                    if manual {
                        self.update_status_text = Some(if is_en() {
                            format!("Check failed: {}", e)
                        } else {
                            format!("確認失敗: {}", e)
                        });
                        self.log(if is_en() {
                            format!("Update check failed: {}", e)
                        } else {
                            format!("アップデート確認失敗: {}", e)
                        });
                    } else {
                        self.update_status_text = None;
                    }
                }
                UpdateMessage::InstallProgress(progress) => {
                    self.update_status_text = Some(match progress.stage {
                        UpdateStage::Connecting => {
                            t("サーバーへ接続中...", "Connecting to server...").to_string()
                        }
                        UpdateStage::Downloading => match progress.total_bytes {
                            Some(total) if total > 0 => {
                                let pct = (progress.downloaded_bytes as f64 / total as f64 * 100.0)
                                    .clamp(0.0, 100.0);
                                if is_en() {
                                    format!(
                                        "Downloading update... {:.0}% ({} / {})",
                                        pct,
                                        format_bytes(progress.downloaded_bytes),
                                        format_bytes(total)
                                    )
                                } else {
                                    format!(
                                        "ダウンロード中... {:.0}% ({} / {})",
                                        pct,
                                        format_bytes(progress.downloaded_bytes),
                                        format_bytes(total)
                                    )
                                }
                            }
                            _ => {
                                if is_en() {
                                    format!(
                                        "Downloading update... ({})",
                                        format_bytes(progress.downloaded_bytes)
                                    )
                                } else {
                                    format!(
                                        "ダウンロード中... ({})",
                                        format_bytes(progress.downloaded_bytes)
                                    )
                                }
                            }
                        },
                        UpdateStage::Verifying => {
                            t("ファイルを検証中...", "Verifying file...").to_string()
                        }
                        UpdateStage::Replacing => {
                            t("実行ファイルを差し替え中...", "Replacing executable...").to_string()
                        }
                        UpdateStage::InstallingCli => {
                            t("CLI ツールを更新中...", "Updating CLI companion...").to_string()
                        }
                        UpdateStage::Restarting => {
                            t("再起動しています...", "Restarting...").to_string()
                        }
                    });
                    self.update_progress = Some(progress);
                }
                UpdateMessage::InstallFailed(e) => {
                    self.updating_in_progress = false;
                    self.update_progress = None;
                    self.update_status_text = Some(if is_en() {
                        format!("Update error: {}", e)
                    } else {
                        format!("更新エラー: {}", e)
                    });
                    self.log(if is_en() {
                        format!("Update error: {}", e)
                    } else {
                        format!("更新エラー: {}", e)
                    });
                }
            }
        }
        if !self.updating_in_progress {
            self.update_rx = None;
        }
    }

    fn load_all_files(&mut self) {
        let logs = self.engine.load_files_best_effort();
        for msg in logs {
            self.log(msg);
        }
        self.preview_2d.needs_fit = true;
        self.save_default_config();
    }

    fn load_from_folder(&mut self) {
        let Some(folder) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        match detect_files_in_folder(&folder) {
            Ok(detected) => {
                if detected.is_empty() {
                    self.log(if is_en() {
                        format!(
                            "No Gerber/Drill files detected in {}",
                            folder.display()
                        )
                    } else {
                        format!(
                            "フォルダ内にガーバー / ドリルファイルが見つかりませんでした: {}",
                            folder.display()
                        )
                    });
                    return;
                }
                let assign_logs = self.engine.apply_detected_files(&detected);
                for msg in assign_logs {
                    self.log(msg);
                }
                self.load_all_files();
            }
            Err(e) => self.log(e),
        }
    }

    fn load_from_dropped_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let detected = detect_files_from_paths(&paths);
        if detected.is_empty() {
            self.log(t(
                "ドロップされた項目からガーバー / ドリルファイルを判別できませんでした",
                "Could not detect Gerber/Drill files from dropped items",
            ));
            return;
        }
        let assign_logs = self.engine.apply_detected_files(&detected);
        for msg in assign_logs {
            self.log(msg);
        }
        self.load_all_files();
    }

    fn shift_origin_to_zero(&mut self) {
        if let Some(msg) = self.engine.shift_origin_to_zero() {
            self.log(msg);
        }
    }

    fn run_b_cu_drc(&mut self) {
        if let Some(msg) = self.engine.refresh_drc() {
            self.log(msg);
        }
    }

    fn update_gcode_stats(&mut self) {
        self.engine.update_stats();
    }

    fn regenerate_all_toolpaths(&mut self) {
        let logs = self.engine.regenerate_all();
        for msg in logs {
            self.log(msg);
        }
    }

    fn build_gcode_for_tab(&self, tab: LayerTab) -> Result<Vec<String>, String> {
        self.engine.build_gcode_lines(tab.as_engine_layer())
    }

    fn export_gcode_for_tab(&mut self, tab: LayerTab) {
        let default_name = match tab {
            LayerTab::BCu => "b_cu.nc",
            LayerTab::EdgeCuts => "edge_cuts.nc",
            LayerTab::Drill => "drill.nc",
        };
        match self.build_gcode_for_tab(tab) {
            Ok(lines) => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(default_name)
                    .add_filter("G-Code", &["nc", "gcode"])
                    .save_file()
                {
                    match GCodeGenerator::save_to_file(&lines, &path) {
                        Ok(()) => {
                            self.log(if is_en() {
                                format!("Saved ({} lines): {}", lines.len(), path.display())
                            } else {
                                format!("保存完了 ({} 行): {}", lines.len(), path.display())
                            });
                        }
                        Err(e) => self.log(e),
                    }
                }
            }
            Err(e) => self.log(e),
        }
    }

    fn export_all_gcodes_to_folder(&mut self) {
        self.regenerate_all_toolpaths();
        let Some(folder) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let targets = [
            (LayerTab::BCu, "b_cu.nc", self.engine.config.b_cu.enabled),
            (LayerTab::EdgeCuts, "edge_cuts.nc", self.engine.config.edge_cuts.enabled),
            (LayerTab::Drill, "drill.nc", self.engine.config.drill.enabled),
        ];
        for (tab, filename, enabled) in targets {
            if !enabled {
                continue;
            }
            if let Ok(lines) = self.build_gcode_for_tab(tab) {
                let out_path = folder.join(filename);
                match GCodeGenerator::save_to_file(&lines, &out_path) {
                    Ok(()) => self.log(if is_en() {
                        format!("Batch export: {}", out_path.display())
                    } else {
                        format!("一括出力: {}", out_path.display())
                    }),
                    Err(e) => self.log(e),
                }
            }
        }
    }

    fn export_combined_gcode(&mut self) {
        self.regenerate_all_toolpaths();
        let pause = self.engine.config.combined_pause_between_layers;
        match self.engine.build_combined_gcode_lines(pause) {
            Ok((lines, layers)) => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("AltairCAM_combined.nc")
                    .add_filter("G-Code", &["nc", "gcode"])
                    .save_file()
                {
                    match GCodeGenerator::save_to_file(&lines, &path) {
                        Ok(()) => self.log(if is_en() {
                            format!(
                                "Exported combined G-Code ({}): {}",
                                layers.join(" -> "),
                                path.display()
                            )
                        } else {
                            format!(
                                "結合Gコード出力 ({}): {}",
                                layers.join(" -> "),
                                path.display()
                            )
                        }),
                        Err(e) => self.log(e),
                    }
                }
            }
            Err(e) => self.log(e),
        }
    }

    fn simulate_combined_gcode(&mut self) {
        self.regenerate_all_toolpaths();
        let pause = self.engine.config.combined_pause_between_layers;
        match self.engine.build_combined_gcode_lines(pause) {
            Ok((lines, layers)) => {
                let label = format!("Combined ({})", layers.join(" -> "));
                self.simulator.load_gcode_lines_with_tool(
                    &label,
                    &lines,
                    self.engine.config.b_cu.tool_diameter,
                );
                self.active_view_tab = ViewTab::Simulation;
            }
            Err(e) => self.log(e),
        }
    }
}

impl eframe::App for AltairCamApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_update_messages();
        let ctx = ui.ctx().clone();

        // 上部メニューバー
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(t("ファイル", "File"), |ui| {
                    if ui.button(t("すべて読み込み", "Load All")).clicked() {
                        self.load_all_files();
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(t("プロジェクト設定を保存...", "Save Project Config..."))
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("altaircam_project.json")
                            .add_filter("JSON", &["json"])
                            .save_file()
                        {
                            match self.engine.config.save_to_file(&path) {
                                Ok(()) => self.log(if is_en() {
                                    format!("Saved config: {}", path.display())
                                } else {
                                    format!("設定保存: {}", path.display())
                                }),
                                Err(e) => self.log(e),
                            }
                        }
                        ui.close();
                    }
                    if ui
                        .button(t("プロジェクト設定を読込...", "Load Project Config..."))
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("JSON", &["json"])
                            .pick_file()
                        {
                            match AppProjectConfig::load_from_file(&path) {
                                Ok(cfg) => {
                                    self.engine.config = cfg;
                                    set_language(self.engine.config.language);
                                    crate::ui::apply_theme(&ctx, self.engine.config.theme);
                                    crate::ui::apply_window_icon(&ctx, self.engine.config.icon_mode);
                                    altair_cam::http_client::set_global_proxy_config(
                                        self.engine.config.proxy.clone(),
                                    );
                                    self.log(if is_en() {
                                        format!("Loaded config: {}", path.display())
                                    } else {
                                        format!("設定読込: {}", path.display())
                                    });
                                    self.load_all_files();
                                }
                                Err(e) => self.log(e),
                            }
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(t("終了", "Exit")).clicked() {
                        self.save_default_config();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });

                ui.menu_button(t("ツール", "Tools"), |ui| {
                    if ui
                        .button(t("原点を左下に合わせる (0,0)", "Align Origin to Bottom-Left (0,0)"))
                        .clicked()
                    {
                        self.shift_origin_to_zero();
                        self.regenerate_all_toolpaths();
                        self.preview_2d.needs_fit = true;
                        ui.close();
                    }
                    if ui
                        .button(t("Gコードをフォルダへ一括出力...", "Batch Export G-Code to Folder..."))
                        .clicked()
                    {
                        self.export_all_gcodes_to_folder();
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(t(
                            "結合Gコードを1ファイルで出力...",
                            "Export Combined G-Code (Single File)...",
                        ))
                        .clicked()
                    {
                        self.export_combined_gcode();
                        ui.close();
                    }
                    if ui
                        .button(t(
                            "結合Gコードをシミュレーション",
                            "Simulate Combined G-Code",
                        ))
                        .clicked()
                    {
                        self.simulate_combined_gcode();
                        ui.close();
                    }
                    if ui
                        .checkbox(
                            &mut self.engine.config.combined_pause_between_layers,
                            t(
                                "結合時に工程間で一時停止 (M0) を入れる",
                                "Pause (M0) Between Layers in Combined G-Code",
                            ),
                        )
                        .changed()
                    {
                        self.save_default_config();
                    }
                });

                ui.menu_button(t("設定", "Settings"), |ui| {
                    let mut is_dark = self.engine.config.theme == ThemeMode::Dark;
                    if ui
                        .checkbox(&mut is_dark, t("ダークモード", "Dark Mode"))
                        .changed()
                    {
                        self.engine.config.theme = if is_dark {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        };
                        crate::ui::apply_theme(&ctx, self.engine.config.theme);
                        self.save_default_config();
                    }
                    ui.menu_button(t("言語 / Language", "Language"), |ui| {
                        let mut lang = self.engine.config.language;
                        let mut lang_changed = false;
                        lang_changed |= ui
                            .radio_value(&mut lang, Language::Ja, "日本語")
                            .changed();
                        lang_changed |= ui
                            .radio_value(&mut lang, Language::En, "English")
                            .changed();
                        if lang_changed {
                            self.engine.config.language = lang;
                            set_language(lang);
                            self.save_default_config();
                            ui.close();
                        }
                    });
                    ui.menu_button(t("アイコン", "App Icon"), |ui| {
                        let mut icon_mode = self.engine.config.icon_mode;
                        let mut icon_changed = false;
                        icon_changed |= ui
                            .radio_value(
                                &mut icon_mode,
                                AppIconMode::Standard,
                                t("標準", "Standard"),
                            )
                            .changed();
                        icon_changed |= ui
                            .radio_value(
                                &mut icon_mode,
                                AppIconMode::Character,
                                t("キャラクター", "Character"),
                            )
                            .changed();
                        if icon_changed {
                            self.engine.config.icon_mode = icon_mode;
                            crate::ui::apply_window_icon(&ctx, icon_mode);
                            self.save_default_config();
                            ui.close();
                        }
                    });
                    if ui
                        .button(t("デスクトップにショートカットを作成", "Create Desktop Shortcut"))
                        .clicked()
                    {
                        match crate::ui::create_desktop_shortcut() {
                            Ok(path) => {
                                let msg = if is_en() {
                                    format!("Created desktop shortcut: {}", path.display())
                                } else {
                                    format!("デスクトップにショートカットを作成しました: {}", path.display())
                                };
                                self.update_status_text = Some(msg.clone());
                                self.log(msg);
                            }
                            Err(e) => {
                                self.update_status_text = Some(e.clone());
                                self.log(e);
                            }
                        }
                        ui.close();
                    }
                    if ui
                        .button(t("プロキシ設定...", "Proxy Settings..."))
                        .clicked()
                    {
                        self.dialogs.show_proxy_settings = true;
                        ui.close();
                    }
                });

                ui.menu_button(t("ヘルプ", "Help"), |ui| {
                    if ui
                        .button(t("使い方・基本操作", "Usage / Basic Operations"))
                        .clicked()
                    {
                        self.dialogs.show_help = true;
                        self.dialogs.help_tab = HelpTab::BasicUsage;
                        ui.close();
                    }
                    if ui
                        .button(t("パラメーター解説", "Parameter Guide"))
                        .clicked()
                    {
                        self.dialogs.show_help = true;
                        self.dialogs.help_tab = HelpTab::Parameters;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(t("公式サイトを開く", "Open Website"))
                        .clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(dialogs::homepage_url()));
                        ui.close();
                    }
                    if ui
                        .button(t("問題を報告 (GitHub Issues)...", "Report Issue (GitHub Issues)..."))
                        .clicked()
                    {
                        self.dialogs.issue_report.open_with_capture(&ctx);
                        ui.close();
                    }
                    if ui
                        .button(t("アップデートを確認", "Check for Updates"))
                        .clicked()
                    {
                        self.start_update_check(true, ctx.clone());
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(t("ライセンス・権利情報", "License & Attribution"))
                        .clicked()
                    {
                        self.dialogs.show_license = true;
                        ui.close();
                    }
                    if ui
                        .button(t("バージョン情報", "About"))
                        .clicked()
                    {
                        self.dialogs.show_about = true;
                        ui.close();
                    }
                });

                if let Some(ref status) = self.update_status_text {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(status);
                    });
                }
            });
        });

        // 左パネル（設定・操作）
        egui::Panel::left("control_panel")
            .default_size(350.0)
            .size_range(310.0..=480.0)
            .show(ui, |ui| {
                // グローバル操作バー
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button(t("フォルダ一括読込...", "Load Folder...")).clicked() {
                        self.load_from_folder();
                    }
                    if ui.button(t("すべて読み込み", "Load All")).clicked() {
                        self.load_all_files();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(t("パス再生成", "Regenerate")).clicked() {
                        self.regenerate_all_toolpaths();
                    }
                    if ui.button(t("原点(0,0)合わせ", "Zero Origin")).clicked() {
                        self.shift_origin_to_zero();
                        self.regenerate_all_toolpaths();
                        self.preview_2d.needs_fit = true;
                    }
                });
                ui.checkbox(
                    &mut self.engine.config.zero_origin_on_load,
                    t("読込時に自動で原点を(0,0)に合わせる", "Auto-align origin to (0,0) on load"),
                );
                ui.separator();

                // レイヤー切替タブ
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.active_layer_tab,
                        LayerTab::BCu,
                        t("B_Cu (銅箔)", "B_Cu (Copper)"),
                    );
                    ui.selectable_value(
                        &mut self.active_layer_tab,
                        LayerTab::EdgeCuts,
                        t("Edge_Cuts (外形)", "Edge_Cuts (Outline)"),
                    );
                    ui.selectable_value(
                        &mut self.active_layer_tab,
                        LayerTab::Drill,
                        t("Drill (ドリル)", "Drill (Holes)"),
                    );
                });
                ui.horizontal(|ui| {
                    if ui
                        .small_button(t("? パラメーターの意味", "? Parameter Guide"))
                        .on_hover_text(t(
                            "各パラメーターの意味・推奨値・注意点の一覧を開きます",
                            "Open parameter descriptions, recommended values, and notes",
                        ))
                        .clicked()
                    {
                        self.dialogs.show_help = true;
                        self.dialogs.help_tab = HelpTab::Parameters;
                    }
                });
                ui.separator();

                // ログ領域を先に下部に確保し、設定エリアとレイアウトが干渉しないようにする
                egui::Panel::bottom("control_log_panel")
                    .resizable(true)
                    .default_size(130.0)
                    .size_range(70.0..=280.0)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.label(t("ログ", "Logs"));
                        egui::ScrollArea::vertical()
                            .id_salt("log_scroll_area")
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for line in &self.logs {
                                    ui.label(line);
                                }
                            });
                    });

                egui::ScrollArea::vertical()
                    .id_salt("layer_settings_scroll_area")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let tab = self.active_layer_tab;
                        self.preset_selector_ui(ui, tab);
                        ui.separator();

                        let changed = match tab {
                            LayerTab::BCu => Self::layer_settings_ui(
                                ui,
                                &mut self.engine.config.b_cu,
                                LayerTab::BCu,
                                &["gbr", "gtl", "gbl"],
                            ),
                            LayerTab::EdgeCuts => Self::layer_settings_ui(
                                ui,
                                &mut self.engine.config.edge_cuts,
                                LayerTab::EdgeCuts,
                                &["gbr", "gm1", "gko"],
                            ),
                            LayerTab::Drill => Self::layer_settings_ui(
                                ui,
                                &mut self.engine.config.drill,
                                LayerTab::Drill,
                                &["drl", "txt", "xln"],
                            ),
                        };

                        if changed {
                            self.save_default_config();
                            self.update_gcode_stats();
                        }

                        if tab == LayerTab::BCu {
                            self.drc_summary_ui(ui);
                        }

                        self.stats_summary_ui(ui, tab);

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(t("Gコード出力...", "Export G-Code...")).clicked() {
                                self.regenerate_all_toolpaths();
                                self.export_gcode_for_tab(tab);
                            }
                            if ui.button(t("シミュレーションで確認", "Simulate")).clicked() {
                                self.regenerate_all_toolpaths();
                                match self.build_gcode_for_tab(tab) {
                                    Ok(lines) => {
                                        let (label, tool_dia) = match tab {
                                            LayerTab::BCu => (
                                                "B_Cu",
                                                self.engine.config.b_cu.tool_diameter,
                                            ),
                                            LayerTab::EdgeCuts => (
                                                "Edge_Cuts",
                                                self.engine.config.edge_cuts.tool_diameter,
                                            ),
                                            LayerTab::Drill => (
                                                "Drill",
                                                self.engine.config.drill.tool_diameter,
                                            ),
                                        };
                                        self.simulator
                                            .load_gcode_lines_with_tool(label, &lines, tool_dia);
                                        self.active_view_tab = ViewTab::Simulation;
                                    }
                                    Err(e) => self.log(e),
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .button(t("全工程を1ファイル出力...", "Export Combined..."))
                                .on_hover_text(t(
                                    "有効な全レイヤーを B_Cu -> Drill -> Edge_Cuts の順で1つのGコードに結合して出力します。",
                                    "Combines all enabled layers into one G-code file in order: B_Cu -> Drill -> Edge_Cuts.",
                                ))
                                .clicked()
                            {
                                self.export_combined_gcode();
                            }
                            if ui
                                .button(t("全工程シミュレート", "Simulate All"))
                                .clicked()
                            {
                                self.simulate_combined_gcode();
                            }
                        });
                    });
            });

        // 右側 AI チャットパネル
        if self.chat_panel.open {
            let ctx_json = self.build_ai_context_json();
            let actions = render_chat_panel(ui, &mut self.chat_panel, &ctx_json);
            self.apply_ai_actions(actions);
        }

        // 右パネル（プレビュー・シミュレーター）
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.active_view_tab,
                    ViewTab::Preview2D,
                    t("2D プレビュー", "2D Preview"),
                );
                ui.selectable_value(
                    &mut self.active_view_tab,
                    ViewTab::Preview3D,
                    t("3D ビュー", "3D View"),
                );
                ui.selectable_value(
                    &mut self.active_view_tab,
                    ViewTab::Simulation,
                    t("切削シミュレーション", "Simulation"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.toggle_value(
                        &mut self.chat_panel.open,
                        t("AI チャット (プレリリース)", "AI Chat (Pre-release)"),
                    );
                    let theme_label = match self.engine.config.theme {
                        ThemeMode::Dark => t("ライト表示", "Light"),
                        ThemeMode::Light => t("ダーク表示", "Dark"),
                    };
                    if ui.button(theme_label).clicked() {
                        self.engine.config.theme = match self.engine.config.theme {
                            ThemeMode::Dark => ThemeMode::Light,
                            ThemeMode::Light => ThemeMode::Dark,
                        };
                        crate::ui::apply_theme(&ctx, self.engine.config.theme);
                        self.save_default_config();
                    }
                    let lang_btn = match self.engine.config.language {
                        Language::Ja => "EN",
                        Language::En => "日本語",
                    };
                    if ui
                        .button(lang_btn)
                        .on_hover_text(t("Switch UI language to English", "UI言語を日本語に切り替え"))
                        .clicked()
                    {
                        let next = match self.engine.config.language {
                            Language::Ja => Language::En,
                            Language::En => Language::Ja,
                        };
                        self.engine.config.language = next;
                        set_language(next);
                        self.save_default_config();
                    }
                });
            });
            ui.separator();

            let bounds = self.engine.total_bounds();
            let b_cu = if self.engine.config.b_cu.enabled {
                self.engine.b_cu_data.as_ref()
            } else {
                None
            };
            let edge = if self.engine.config.edge_cuts.enabled {
                self.engine.edge_cuts_data.as_ref()
            } else {
                None
            };
            let drill = if self.engine.config.drill.enabled {
                self.engine.drill_data.as_ref()
            } else {
                None
            };

            match self.active_view_tab {
                ViewTab::Preview2D => {
                    let drill_pts: Vec<Point2> = self
                        .engine
                        .drill_plunge_holes
                        .iter()
                        .map(|h| h.position)
                        .collect();
                    let drc_violations = self
                        .engine
                        .drc_report
                        .as_ref()
                        .map(|r| r.all_violations())
                        .unwrap_or_default();
                    let params = Preview2DParams {
                        b_cu,
                        edge_cuts: edge,
                        drill,
                        b_cu_paths: &self.engine.b_cu_toolpaths,
                        edge_paths: &self.engine.edge_toolpaths,
                        drill_order: &drill_pts,
                        drill_mill_paths: &self.engine.drill_mill_toolpaths,
                        b_cu_tool_dia: self.engine.config.b_cu.tool_diameter,
                        edge_tool_dia: self.engine.config.edge_cuts.tool_diameter,
                        drill_tool_dia: self.engine.config.drill.tool_diameter,
                        drc_violations: &drc_violations,
                        total_bounds: bounds,
                    };
                    self.preview_2d.ui(ui, params);
                }
                ViewTab::Preview3D => {
                    self.preview_3d.ui(
                        ui,
                        b_cu,
                        edge,
                        drill,
                        &self.engine.b_cu_toolpaths,
                        &self.engine.edge_toolpaths,
                        self.engine.config.b_cu.cut_depth,
                        self.engine.config.edge_cuts.cut_depth,
                        self.engine.config.drill.cut_depth,
                        bounds,
                    );
                }
                ViewTab::Simulation => {
                    self.simulator.ui(ui, &ctx);
                }
            }
        });

        // ダイアログ群
        self.render_dialogs(&ctx);

        // ファイル / フォルダのドラッグ＆ドロップ読み込み
        let dropped_paths: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped_paths.is_empty() {
            self.load_from_dropped_paths(dropped_paths);
        }

        // ドラッグホバー中の案内オーバーレイ
        let is_hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if is_hovering_files {
            let rect = ctx.content_rect();
            egui::Area::new(egui::Id::unique("altaircam_drop_overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .interactable(false)
                .show(&ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.set_max_size(rect.size());
                    ui.painter().rect_filled(
                        rect,
                        0.0,
                        egui::Color32::from_rgba_unmultiplied(2, 132, 199, 70),
                    );
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "フォルダまたはガーバー / ドリルファイルをドロップして読み込み",
                                "Drop folder or Gerber / Drill files to load",
                            ))
                            .size(22.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                        );
                    });
                });
        }

        // 起動画面オーバーレイ
        self.splash.show(&ctx, self.engine.config.icon_mode);
    }

    fn on_exit(&mut self) {
        self.save_default_config();
    }
}

impl AltairCamApp {
    fn layer_name(tab: LayerTab) -> &'static str {
        match tab {
            LayerTab::BCu => "B_Cu",
            LayerTab::EdgeCuts => "Edge_Cuts",
            LayerTab::Drill => "Drill",
        }
    }

    fn preset_selector_ui(&mut self, ui: &mut egui::Ui, tab: LayerTab) {
        let target_layer = Self::layer_name(tab);
        let matching_indices: Vec<usize> = self
            .engine
            .config
            .presets
            .iter()
            .enumerate()
            .filter(|(_, p)| p.target_layer == target_layer)
            .map(|(i, _)| i)
            .collect();

        egui::CollapsingHeader::new(t("切削条件プリセット", "Cutting Presets"))
            .id_salt("cutting_presets_header")
            .default_open(false)
            .show(ui, |ui| {
                if !matching_indices.is_empty() {
                    if !matching_indices.contains(&self.selected_preset_idx) {
                        self.selected_preset_idx = matching_indices[0];
                    }
                    let selected_name =
                        self.engine.config.presets[self.selected_preset_idx].name.clone();
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(format!("preset_combo_{:?}", tab))
                            .selected_text(&selected_name)
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                for &idx in &matching_indices {
                                    let name = &self.engine.config.presets[idx].name;
                                    ui.selectable_value(&mut self.selected_preset_idx, idx, name);
                                }
                            });
                        if ui
                            .button(t("適用", "Apply"))
                            .on_hover_text(t(
                                "選択中のプリセット条件をこのレイヤーに反映します",
                                "Apply the selected preset to this layer",
                            ))
                            .clicked()
                        {
                            match self.engine.apply_preset_for_layer(target_layer, &selected_name) {
                                Ok(_) => {
                                    self.save_default_config();
                                    self.log(if is_en() {
                                        format!("Applied preset: {}", selected_name)
                                    } else {
                                        format!("プリセット適用: {}", selected_name)
                                    });
                                }
                                Err(e) => self.log(e),
                            }
                        }
                        if ui
                            .button(t("削除", "Delete"))
                            .on_hover_text(t(
                                "選択中のプリセットを削除します",
                                "Delete the selected preset",
                            ))
                            .clicked()
                        {
                            let removed = self.engine.config.presets.remove(self.selected_preset_idx);
                            self.selected_preset_idx = 0;
                            self.save_default_config();
                            self.log(if is_en() {
                                format!("Deleted preset: {}", removed.name)
                            } else {
                                format!("プリセット削除: {}", removed.name)
                            });
                        }
                    });
                } else {
                    ui.label(t(
                        "このレイヤー用のプリセットはありません。",
                        "No presets for this layer.",
                    ));
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_preset_name)
                            .desired_width(170.0)
                            .hint_text(t("新しいプリセット名", "New preset name")),
                    );
                    if ui
                        .button(t("保存", "Save"))
                        .on_hover_text(t(
                            "現在の切削条件を新しいプリセットとして保存します",
                            "Save current cutting parameters as a new preset",
                        ))
                        .clicked()
                    {
                        let trimmed = self.new_preset_name.trim().to_string();
                        if !trimmed.is_empty() {
                            let cfg = match tab {
                                LayerTab::BCu => &self.engine.config.b_cu,
                                LayerTab::EdgeCuts => &self.engine.config.edge_cuts,
                                LayerTab::Drill => &self.engine.config.drill,
                            };
                            let preset =
                                ToolPreset::from_layer(trimmed.clone(), target_layer, cfg);
                            self.engine.config.presets.push(preset);
                            self.selected_preset_idx = self.engine.config.presets.len() - 1;
                            self.new_preset_name.clear();
                            self.save_default_config();
                            self.log(if is_en() {
                                format!("Saved preset: {}", trimmed)
                            } else {
                                format!("プリセット保存: {}", trimmed)
                            });
                        }
                    }
                });
            });
    }

    fn drc_summary_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(t("DRC チェック結果 (B_Cu)", "DRC Check Result (B_Cu)"));
                if ui
                    .checkbox(&mut self.engine.config.b_cu.drc_enabled, t("有効", "Enabled"))
                    .on_hover_text(t(
                        "チェックを外すと DRC 検査と警告表示をオフにできます",
                        "Uncheck to disable DRC inspection and warning display",
                    ))
                    .changed()
                {
                    self.save_default_config();
                    self.run_b_cu_drc();
                }
                if self.engine.config.b_cu.drc_enabled
                    && ui
                        .small_button(t("再チェック", "Re-check"))
                        .on_hover_text(t(
                            "現在のツール径と基準値でクリアランス・細線を再検査します",
                            "Re-check clearance and narrow traces with current tool diameter and threshold",
                        ))
                        .clicked()
                {
                    self.run_b_cu_drc();
                }
            });

            if !self.engine.config.b_cu.drc_enabled {
                ui.label(t("DRC チェックは無効になっています。", "DRC check is disabled."));
                return;
            }

            if let Some(ref rep) = self.engine.drc_report {
                let width_str = rep
                    .min_trace_width_mm
                    .map(|v| format!("{:.3} mm", v))
                    .unwrap_or_else(|| "---".to_string());
                let clear_str = rep
                    .min_clearance_mm
                    .map(|v| format!("{:.3} mm", v))
                    .unwrap_or_else(|| "---".to_string());
                ui.label(if is_en() {
                    format!("Min trace width: {} / Min clearance: {}", width_str, clear_str)
                } else {
                    format!("最小パターン幅: {} / 最小クリアランス: {}", width_str, clear_str)
                });

                let dark = ui.visuals().dark_mode;
                if rep.uncut_bridges.is_empty() && rep.narrow_traces.is_empty() {
                    let ok_color = if dark {
                        egui::Color32::from_rgb(90, 200, 120)
                    } else {
                        egui::Color32::from_rgb(20, 130, 60)
                    };
                    ui.colored_label(
                        ok_color,
                        t(
                            "問題なし（現在のツール径で加工可能です）",
                            "OK (machinable with current tool diameter)",
                        ),
                    );
                } else {
                    if !rep.uncut_bridges.is_empty() {
                        let err_color = if dark {
                            egui::Color32::from_rgb(245, 95, 95)
                        } else {
                            egui::Color32::from_rgb(200, 40, 40)
                        };
                        ui.colored_label(
                            err_color,
                            if is_en() {
                                format!(
                                    "Unmachinable areas (tool too large): {}",
                                    rep.uncut_bridges.len()
                                )
                            } else {
                                format!(
                                    "加工不能箇所 (ツール径不足): {} 箇所",
                                    rep.uncut_bridges.len()
                                )
                            },
                        );
                    }
                    if !rep.narrow_traces.is_empty() {
                        let warn_color = if dark {
                            egui::Color32::from_rgb(245, 165, 65)
                        } else {
                            egui::Color32::from_rgb(200, 110, 20)
                        };
                        ui.colored_label(
                            warn_color,
                            if is_en() {
                                format!("Traces below min width: {}", rep.narrow_traces.len())
                            } else {
                                format!("基準幅未満の細線: {} 箇所", rep.narrow_traces.len())
                            },
                        );
                    }
                }
            } else {
                ui.label(t(
                    "B_Cu 読み込み後に自動チェックされます。",
                    "Automatically checked after loading B_Cu.",
                ));
            }
        });
    }

    fn stats_summary_ui(&self, ui: &mut egui::Ui, tab: LayerTab) {
        let cur = match tab {
            LayerTab::BCu => &self.engine.b_cu_stats,
            LayerTab::EdgeCuts => &self.engine.edge_stats,
            LayerTab::Drill => &self.engine.drill_stats,
        };
        let total_min = self.engine.b_cu_stats.estimated_minutes
            + self.engine.edge_stats.estimated_minutes
            + self.engine.drill_stats.estimated_minutes;

        ui.add_space(4.0);
        ui.group(|ui| {
            ui.label(if is_en() {
                format!(
                    "{} estimate: Cut {:.1}mm / Rapid {:.1}mm / ~{:.1} min",
                    Self::layer_name(tab),
                    cur.cut_distance_mm,
                    cur.rapid_distance_mm,
                    cur.estimated_minutes
                )
            } else {
                format!(
                    "{} 見積もり: 切削 {:.1}mm / 早送り {:.1}mm / 約 {:.1} 分",
                    Self::layer_name(tab),
                    cur.cut_distance_mm,
                    cur.rapid_distance_mm,
                    cur.estimated_minutes
                )
            });
            ui.label(if is_en() {
                format!("Total estimated time (all enabled layers): ~{:.1} min", total_min)
            } else {
                format!("全有効レイヤー合計の推定加工時間: 約 {:.1} 分", total_min)
            });
        });
    }

    fn layer_settings_ui(
        ui: &mut egui::Ui,
        cfg: &mut LayerConfig,
        tab: LayerTab,
        extensions: &[&str],
    ) -> bool {
        let mut changed = false;

        changed |= ui
            .checkbox(&mut cfg.enabled, t("このレイヤーを有効にする", "Enable this layer"))
            .on_hover_text(t(
                "オフにするとプレビュー表示や一括Gコード出力の対象から外れます。",
                "When disabled, this layer is excluded from preview and batch G-code export.",
            ))
            .changed();

        if tab == LayerTab::Drill {
            ui.horizontal(|ui| {
                ui.label(t("ファイル:", "Files:"))
                    .on_hover_text(t(
                        "PTH / NPTH など複数の Excellon ドリルファイル (.drl 等) をまとめて選択できます。",
                        "You can select multiple Excellon drill files (.drl, etc.) such as PTH and NPTH.",
                    ));
                if ui.button(t("選択 (複数可)...", "Select Files...")).clicked() {
                    if let Some(paths) = rfd::FileDialog::new()
                        .add_filter("Drill File", extensions)
                        .pick_files()
                    {
                        let list = paths
                            .into_iter()
                            .map(|p| p.display().to_string())
                            .collect();
                        cfg.set_filepaths(list);
                        changed = true;
                    }
                }
                if ui.button(t("追加...", "Add...")).clicked() {
                    if let Some(paths) = rfd::FileDialog::new()
                        .add_filter("Drill File", extensions)
                        .pick_files()
                    {
                        let list = paths
                            .into_iter()
                            .map(|p| p.display().to_string())
                            .collect();
                        cfg.add_filepaths(list);
                        changed = true;
                    }
                }
            });
            let all_paths = cfg.all_filepaths();
            if all_paths.is_empty() {
                ui.small(t(
                    "未選択（PTH / NPTH を複数選択可能）",
                    "None selected (multiple PTH / NPTH files supported)",
                ));
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, p) in all_paths.iter().enumerate() {
                    let display_name = std::path::Path::new(p)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(p.as_str());
                    ui.horizontal(|ui| {
                        ui.small(display_name).on_hover_text(p.as_str());
                        if ui.small_button("x").clicked() {
                            remove_idx = Some(idx);
                        }
                    });
                }
                if let Some(idx) = remove_idx {
                    cfg.remove_filepath_at(idx);
                    changed = true;
                }
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(t("ファイル:", "File:"))
                    .on_hover_text(t(
                        "読み込むガーバー (.gbr 等) またはドリル (.drl 等) ファイルのパスです。",
                        "Path to the Gerber (.gbr, etc.) or Drill (.drl, etc.) file to load.",
                    ));
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut cfg.filepath).desired_width(180.0))
                    .changed();
                if ui.button(t("参照...", "Browse...")).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("PCB File", extensions)
                        .pick_file()
                    {
                        cfg.filepath = path.display().to_string();
                        changed = true;
                    }
                }
            });
        }

        ui.horizontal(|ui| {
            ui.label(t("反転:", "Mirror:"))
                .on_hover_text(t(
                    "基準点を中心に図形を反転します。裏面加工時はY軸またはX軸反転を使用します。",
                    "Mirrors geometry around the reference point. Use X or Y axis for bottom-side milling.",
                ));
            changed |= ui
                .radio_value(&mut cfg.mirror_axis, MirrorAxis::None, t("なし", "None"))
                .changed();
            changed |= ui
                .radio_value(&mut cfg.mirror_axis, MirrorAxis::X, t("X軸", "X Axis"))
                .on_hover_text(t(
                    "上下反転します（水平線を軸に反転）。",
                    "Flips vertically (around the horizontal axis).",
                ))
                .changed();
            changed |= ui
                .radio_value(&mut cfg.mirror_axis, MirrorAxis::Y, t("Y軸", "Y Axis"))
                .on_hover_text(t(
                    "左右反転します（垂直線を軸に反転）。裏面(B_Cu)加工でよく使われます。",
                    "Flips horizontally (around the vertical axis). Commonly used for bottom (B_Cu) milling.",
                ))
                .changed();
        });

        ui.separator();

        egui::Grid::new(format!("grid_{:?}", tab))
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(t("ツール直径 (mm):", "Tool Diameter (mm):"))
                    .on_hover_text(t(
                        "使用するエンドミルやドリルビットの刃径です。B_Cuは0.1〜0.2mm、Edge_Cutsは0.8〜2.0mm、Drillは穴径に合わせます。",
                        "Diameter of the end mill or drill bit. Typical: B_Cu 0.1-0.2mm, Edge_Cuts 0.8-2.0mm, Drill matched to hole size.",
                    ));
                changed |= ui
                    .add(egui::DragValue::new(&mut cfg.tool_diameter).speed(0.02).range(0.01..=10.0))
                    .on_hover_text(t("使用するエンドミルやドリルビットの刃径 (mm)", "End mill or drill bit diameter (mm)"))
                    .changed();
                ui.end_row();

                ui.label(t("切削深さ (mm):", "Cut Depth (mm):"))
                    .on_hover_text(t(
                        "最終的なZ軸の切り込み深さです（マイナス値）。B_Cuは -0.05〜-0.1mm、Edge_Cuts/Drillは基板厚+余裕 (-1.6〜-1.8mm)。",
                        "Target Z cut depth (negative). Typical: B_Cu -0.05 to -0.1mm, Edge_Cuts/Drill board thickness + margin (-1.6 to -1.8mm).",
                    ));
                changed |= ui
                    .add(egui::DragValue::new(&mut cfg.cut_depth).speed(0.02).range(-10.0..=0.0))
                    .on_hover_text(t("目標のZ切削深さ (mm, 0以下)", "Target Z cut depth (mm, <= 0)"))
                    .changed();
                ui.end_row();

                ui.label(t("1回切り込み深さ (mm):", "Step-down Depth (mm):"))
                    .on_hover_text(t(
                        "多段切り込み時の1パスあたりの深さです。0にすると1回で目標深さまで削ります。外形カット時は0.3〜0.5mm推奨。",
                        "Depth per pass for multi-pass cutting. 0 cuts to target depth in a single pass. 0.3-0.5mm recommended for Edge_Cuts.",
                    ));
                changed |= ui
                    .add(egui::DragValue::new(&mut cfg.pass_depth).speed(0.02).range(0.0..=5.0))
                    .on_hover_text(t(
                        "0にすると1回で目標深さまで削ります。外形カット時は0.3〜0.5mm推奨。",
                        "0 cuts to target depth in one pass. 0.3-0.5mm recommended for Edge_Cuts.",
                    ))
                    .changed();
                ui.end_row();

                ui.label(t("送り速度 (mm/min):", "Feed Rate (mm/min):"))
                    .on_hover_text(t(
                        "XY平面で切削しながら移動する速度です。目安: 50〜150 mm/min。速すぎると工具が折れる原因になります。",
                        "XY feed rate while cutting. Typical: 50-150 mm/min. Too fast may break the tool.",
                    ));
                changed |= ui
                    .add(egui::DragValue::new(&mut cfg.feed_rate).speed(2.0).range(1.0..=3000.0))
                    .on_hover_text(t("切削時のXY送り速度 (mm/min)", "XY cutting feed rate (mm/min)"))
                    .changed();
                ui.end_row();

                ui.label(t("スピンドル (rpm):", "Spindle (rpm):"))
                    .on_hover_text(t(
                        "主軸の回転数 (Sコマンド) です。使用するCNCマシンと刃物に合わせて設定します。",
                        "Spindle speed (S command). Set according to your CNC machine and tool.",
                    ));
                changed |= ui
                    .add(egui::DragValue::new(&mut cfg.spindle_speed).speed(100.0).range(0..=30000))
                    .on_hover_text(t("スピンドル回転数 (rpm)", "Spindle speed (rpm)"))
                    .changed();
                ui.end_row();
            });

        ui.add_space(4.0);

        match tab {
            LayerTab::BCu => {
                egui::Grid::new("b_cu_specific")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(t("アイソレーション周回数:", "Isolation Passes:"))
                            .on_hover_text(t(
                                "銅箔パターンの周囲を何周削って絶縁溝を広げるかを指定します（1〜10周）。",
                                "Number of isolation passes around copper traces to widen the gap (1-10).",
                            ));
                        changed |= ui
                            .add(egui::DragValue::new(&mut cfg.isolation_passes).range(1..=10))
                            .on_hover_text(t("銅箔パターン周囲の周回数 (1〜10)", "Passes around copper traces (1-10)"))
                            .changed();
                        ui.end_row();

                        ui.label(t("パス重なり率:", "Pass Overlap:"))
                            .on_hover_text(t(
                                "複数周回削る際の隣接パス同士の重なり割合 (0.0〜0.8) です。0.2〜0.3程度で削り残しを防ぎます。",
                                "Overlap ratio between adjacent passes (0.0-0.8). 0.2-0.3 helps prevent uncut islands.",
                            ));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut cfg.isolation_overlap)
                                    .speed(0.05)
                                    .range(0.0..=0.8),
                            )
                            .on_hover_text(t("隣接パスの重なり率 (0.0〜0.8)", "Adjacent pass overlap (0.0-0.8)"))
                            .changed();
                        ui.end_row();

                        ui.label(t("最小許容パターン幅 (mm):", "Min Trace Width (mm):"))
                            .on_hover_text(t(
                                "DRCチェックで警告を出す最小配線幅のしきい値です。",
                                "Minimum trace width threshold for DRC warnings.",
                            ));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut cfg.drc_min_trace_width)
                                    .speed(0.01)
                                    .range(0.01..=2.0),
                            )
                            .on_hover_text(t(
                                "この幅未満の配線をDRCで警告表示します (mm)",
                                "Traces narrower than this width trigger a DRC warning (mm)",
                            ))
                            .changed();
                        ui.end_row();
                    });
                changed |= ui
                    .checkbox(&mut cfg.optimize_toolpath, t("パス順序を最適化する", "Optimize Toolpath Order"))
                    .on_hover_text(t(
                        "切削パス間の空走移動距離が短くなるように順序を並べ替えます。",
                        "Reorders cutting paths to minimize rapid travel distance.",
                    ))
                    .changed();
            }
            LayerTab::EdgeCuts => {
                ui.horizontal(|ui| {
                    ui.label(t("カット位置:", "Cut Side:"))
                        .on_hover_text(t(
                            "外形線に対してツール中心を通す位置を選びます。外側カットで基板寸法が設計通りになります。",
                            "Choose where the tool center runs relative to the outline. Outside preserves designed board dimensions.",
                        ));
                    changed |= ui
                        .radio_value(&mut cfg.edge_cut_mode, EdgeCutMode::Outside, t("外側", "Outside"))
                        .on_hover_text(t(
                            "ツール半径分だけ外側を削り、完成基板の寸法を維持します。",
                            "Offsets outward by tool radius to preserve finished board size.",
                        ))
                        .changed();
                    changed |= ui
                        .radio_value(&mut cfg.edge_cut_mode, EdgeCutMode::Inside, t("内側", "Inside"))
                        .on_hover_text(t(
                            "ツール半径分だけ内側を削ります（窓抜き加工向け）。",
                            "Offsets inward by tool radius (for internal cutouts).",
                        ))
                        .changed();
                    changed |= ui
                        .radio_value(&mut cfg.edge_cut_mode, EdgeCutMode::OnPath, t("線上", "On Line"))
                        .on_hover_text(t(
                            "外形線の中心上をそのまま削ります。",
                            "Cuts directly along the outline center.",
                        ))
                        .changed();
                });

                egui::Grid::new("edge_cuts_gap_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(t("外周マージン (mm):", "Edge Margin (mm):"))
                            .on_hover_text(t(
                                "外形カット位置に追加する余白距離です。基板外周を少し大きめに切りたい場合に使います。",
                                "Extra margin added to the outline cut. Useful if you want the board slightly larger.",
                            ));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut cfg.edge_margin)
                                    .speed(0.05)
                                    .range(0.0..=10.0),
                            )
                            .on_hover_text(t("外形からの追加余白 (mm)", "Extra margin from outline (mm)"))
                            .changed();
                        ui.end_row();

                        ui.label(t("保持タブ (Gaps):", "Holding Tabs (Gaps):"))
                            .on_hover_text(t(
                                "加工中に基板が外れて飛ぶのを防ぐため、一部を切り残すブリッジ配置を選択します。",
                                "Leaves small bridges uncut to prevent the board from detaching during milling.",
                            ));
                        ui.horizontal(|ui| {
                            changed |= ui
                                .radio_value(&mut cfg.edge_gap_mode, EdgeGapMode::None, t("なし", "None"))
                                .changed();
                            changed |= ui
                                .radio_value(
                                    &mut cfg.edge_gap_mode,
                                    EdgeGapMode::TopBottom,
                                    t("上下2", "Top/Btm"),
                                )
                                .changed();
                            changed |= ui
                                .radio_value(
                                    &mut cfg.edge_gap_mode,
                                    EdgeGapMode::LeftRight,
                                    t("左右2", "L/R"),
                                )
                                .changed();
                            changed |= ui
                                .radio_value(
                                    &mut cfg.edge_gap_mode,
                                    EdgeGapMode::FourSides,
                                    t("4方", "4-Side"),
                                )
                                .changed();
                        });
                        ui.end_row();

                        ui.label(t("タブ幅 (mm):", "Tab Width (mm):"))
                            .on_hover_text(t(
                                "保持タブ（切り残し部分）の幅です。ツール直径分も自動的に考慮されます。",
                                "Width of holding tabs. Tool diameter is automatically accounted for.",
                            ));
                        changed |= ui
                            .add_enabled(
                                cfg.edge_gap_mode != EdgeGapMode::None,
                                egui::DragValue::new(&mut cfg.edge_gap_size)
                                    .speed(0.1)
                                    .range(0.2..=20.0),
                            )
                            .on_hover_text(t("切り残す保持タブの幅 (mm)", "Width of uncut holding tabs (mm)"))
                            .changed();
                        ui.end_row();
                    });

                changed |= ui
                    .checkbox(&mut cfg.optimize_toolpath, t("パス順序を最適化する", "Optimize Toolpath Order"))
                    .on_hover_text(t(
                        "複数の外形パスがある場合に移動距離が短くなる順で加工します。",
                        "Orders multiple outline paths to minimize rapid travel.",
                    ))
                    .changed();
            }
            LayerTab::Drill => {
                changed |= ui
                    .checkbox(
                        &mut cfg.mill_holes,
                        t("大きい穴をエンドミルでくり抜く (Mill Holes)", "Mill larger holes with end mill (Mill Holes)"),
                    )
                    .on_hover_text(t(
                        "ツール直径より大きい穴を、同心円ポケット加工でくり抜きます。刃物交換を減らせます。",
                        "Mills holes larger than the tool diameter using concentric pockets to reduce tool changes.",
                    ))
                    .changed();
                changed |= ui
                    .checkbox(&mut cfg.optimize_toolpath, t("穴あけ順序を最適化する", "Optimize Drill Order"))
                    .on_hover_text(t(
                        "穴あけの移動順序を最適化し、移動距離と加工時間を短縮します。",
                        "Optimizes drill order to reduce travel distance and machining time.",
                    ))
                    .changed();
            }
        }

        ui.add_space(4.0);
        egui::CollapsingHeader::new(t("詳細設定 (Z高さ / 移動速度)", "Advanced (Z Heights / Speeds)"))
            .id_salt(format!("detail_header_{:?}", tab))
            .default_open(false)
            .show(ui, |ui| {
                egui::Grid::new(format!("detail_{:?}", tab))
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Safe Z (mm):")
                            .on_hover_text(t(
                                "加工開始・終了時や安全退避時のZ高さです。クランプに干渉しない高さ（例: 5.0mm）を設定します。",
                                "Safe Z height at start/end and clearance moves. Set high enough to clear clamps (e.g. 5.0mm).",
                            ));
                        changed |= ui
                            .add(egui::DragValue::new(&mut cfg.safe_z).speed(0.5).range(0.5..=50.0))
                            .on_hover_text(t("安全退避高さ Safe Z (mm)", "Safe Z clearance height (mm)"))
                            .changed();
                        ui.end_row();

                        ui.label("Travel Z (mm):")
                            .on_hover_text(t(
                                "切削箇所から次の切削箇所へXY移動する際のZ退避高さです（例: 2.0mm）。",
                                "Z retract height during XY rapid moves between cuts (e.g. 2.0mm).",
                            ));
                        changed |= ui
                            .add(egui::DragValue::new(&mut cfg.travel_z).speed(0.5).range(0.2..=30.0))
                            .on_hover_text(t("移動時のZ退避高さ Travel Z (mm)", "Travel Z retract height (mm)"))
                            .changed();
                        ui.end_row();

                        ui.label(t("早送り速度 (mm/min):", "Rapid Feed (mm/min):"))
                            .on_hover_text(t("空中移動時の速度です。", "Speed for non-cutting rapid moves."));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut cfg.rapid_feed_rate)
                                    .speed(10.0)
                                    .range(10.0..=5000.0),
                            )
                            .on_hover_text(t("非切削移動時の早送り速度 (mm/min)", "Rapid non-cutting feed rate (mm/min)"))
                            .changed();
                        ui.end_row();

                        ui.label(t("Z軸下降速度 (mm/min):", "Plunge Feed (mm/min):"))
                            .on_hover_text(t(
                                "Z軸を材料へ切り込む際（プランジ）の下降速度です。刃先保護のため送り速度より遅めを推奨します。",
                                "Z-axis plunge speed into material. Slower than XY feed rate is recommended to protect the tool.",
                            ));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut cfg.plunge_feed_rate)
                                    .speed(2.0)
                                    .range(5.0..=1000.0),
                            )
                            .on_hover_text(t("Z軸切り込み時の下降速度 (mm/min)", "Z plunge feed rate (mm/min)"))
                            .changed();
                        ui.end_row();
                    });
            });

        changed
    }

    fn render_dialogs(&mut self, ctx: &egui::Context) {
        let mut install_req: Option<(String, u64)> = None;
        dialogs::render_all_dialogs(
            ctx,
            &mut self.dialogs,
            &mut self.engine.config,
            &self.logs,
            &mut self.update_dialog,
            &self.update_status_text,
            self.update_progress.as_ref(),
            self.updating_in_progress,
            &mut |url, asset_size| {
                install_req = Some((url, asset_size));
            },
        );
        if let Some((url, asset_size)) = install_req {
            self.start_update_install(url, asset_size, ctx.clone());
        }
    }
}
