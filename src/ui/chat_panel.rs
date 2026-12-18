//! GUI 内蔵 AI チャットパネル

use altair_cam::acp::{discover_acp_agents, fetch_acp_models, AcpModelInfo, DetectedAcpAgent};
use altair_cam::ai::{send_chat_message, AiAction, AiProviderKind, AiResponse, AiSettings, ChatMessage};
use eframe::egui;
use std::sync::mpsc;
use std::thread;

/// チャットパネルの状態
pub struct ChatPanelState {
    pub open: bool,
    pub settings: AiSettings,
    pub show_settings: bool,
    pub messages: Vec<ChatMessage>,
    pub input_text: String,
    pub in_progress: bool,
    pub rx: Option<mpsc::Receiver<Result<AiResponse, String>>>,
    pub last_error: Option<String>,
    pub settings_status: Option<String>,
    pub detected_acp_agents: Vec<DetectedAcpAgent>,
    pub acp_scanned: bool,
    pub acp_models: Vec<AcpModelInfo>,
    pub acp_models_loading: bool,
    pub acp_models_rx: Option<mpsc::Receiver<Result<(Vec<AcpModelInfo>, Option<String>), String>>>,
    pub acp_models_status: Option<String>,
}

impl Default for ChatPanelState {
    fn default() -> Self {
        let settings = AiSettings::default_settings_path()
            .and_then(|p| AiSettings::load_from_file(p).ok())
            .unwrap_or_default();
        Self {
            open: false,
            settings,
            show_settings: false,
            messages: Vec::new(),
            input_text: String::new(),
            in_progress: false,
            rx: None,
            last_error: None,
            settings_status: None,
            detected_acp_agents: Vec::new(),
            acp_scanned: false,
            acp_models: Vec::new(),
            acp_models_loading: false,
            acp_models_rx: None,
            acp_models_status: None,
        }
    }
}

/// 右側の AI チャットパネルを描画し、AI から返された操作アクション一覧を返す
pub fn render_chat_panel(
    ui: &mut egui::Ui,
    state: &mut ChatPanelState,
    project_context_json: &str,
) -> Vec<AiAction> {
    let mut actions = Vec::new();

    // バックグラウンド通信の結果を受信
    if let Some(rx) = &state.rx {
        if let Ok(res) = rx.try_recv() {
            state.in_progress = false;
            state.rx = None;
            match res {
                Ok(ai_resp) => {
                    state.last_error = None;
                    if !ai_resp.reply.is_empty() {
                        state.messages.push(ChatMessage {
                            role: "assistant".to_string(),
                            content: ai_resp.reply,
                        });
                    }
                    actions = ai_resp.actions;
                }
                Err(err) => {
                    state.last_error = Some(err);
                }
            }
        }
    }

    // ACP モデル一覧の非同期取得結果を受信
    if let Some(rx) = &state.acp_models_rx {
        if let Ok(res) = rx.try_recv() {
            state.acp_models_loading = false;
            state.acp_models_rx = None;
            match res {
                Ok((models, current)) => {
                    if models.is_empty() {
                        state.acp_models_status = Some("モデル一覧が空です（デフォルト使用）".to_string());
                    } else {
                        state.acp_models_status = Some(format!("{} 件取得", models.len()));
                    }
                    state.acp_models = models;
                    if state.settings.acp_model.trim().is_empty() {
                        if let Some(cur) = current {
                            state.settings.acp_model = cur;
                        }
                    }
                }
                Err(e) => {
                    state.acp_models_status = Some(format!("取得失敗: {}", e));
                }
            }
        }
    }

    if !state.open {
        return actions;
    }

    egui::Panel::right("ai_chat_panel")
        .resizable(true)
        .default_size(340.0)
        .min_size(260.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("AI アシスタント (プレリリース)");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("×").on_hover_text("閉じる").clicked() {
                        state.open = false;
                    }
                    if ui.button("クリア").on_hover_text("会話履歴を消去").clicked() {
                        state.messages.clear();
                        state.last_error = None;
                    }
                    let cfg_label = if state.show_settings { "設定▲" } else { "設定▼" };
                    if ui.button(cfg_label).clicked() {
                        state.show_settings = !state.show_settings;
                    }
                });
            });
            ui.separator();

            if state.show_settings {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label("プロバイダ設定（ローカル保存）");
                    ui.horizontal_wrapped(|ui| {
                        let prev = state.settings.provider;
                        ui.selectable_value(
                            &mut state.settings.provider,
                            AiProviderKind::OpenAiCompatible,
                            "OpenAI互換 / Ollama",
                        );
                        ui.selectable_value(
                            &mut state.settings.provider,
                            AiProviderKind::Gemini,
                            "Gemini",
                        );
                        ui.selectable_value(
                            &mut state.settings.provider,
                            AiProviderKind::Acp,
                            "ACP (外部CLI / 実験的)",
                        );
                        if prev != state.settings.provider {
                            match state.settings.provider {
                                AiProviderKind::OpenAiCompatible => {
                                    if state.settings.model.starts_with("gemini") {
                                        state.settings.model = "gpt-4o-mini".to_string();
                                    }
                                }
                                AiProviderKind::Gemini => {
                                    if state.settings.model == "gpt-4o-mini" {
                                        state.settings.model = "gemini-2.5-flash".to_string();
                                    }
                                }
                                AiProviderKind::Acp => {}
                            }
                        }
                    });

                    if state.settings.provider == AiProviderKind::OpenAiCompatible {
                        ui.label("Base URL:");
                        ui.horizontal_wrapped(|ui| {
                            let presets = [
                                ("OpenAI", "https://api.openai.com/v1", "gpt-4o-mini"),
                                ("Ollama", "http://localhost:11434/v1", "llama3.2"),
                                ("LM Studio", "http://localhost:1234/v1", "local-model"),
                                ("OpenRouter", "https://openrouter.ai/api/v1", "openai/gpt-4o-mini"),
                            ];
                            for (label, url, default_model) in presets {
                                let selected = state.settings.base_url.trim_end_matches('/') == url;
                                if ui.selectable_label(selected, label).clicked() {
                                    state.settings.base_url = url.to_string();
                                    let is_default_model = state.settings.model.trim().is_empty()
                                        || presets.iter().any(|(_, _, m)| *m == state.settings.model)
                                        || state.settings.model.starts_with("gemini");
                                    if is_default_model {
                                        state.settings.model = default_model.to_string();
                                    }
                                }
                            }
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut state.settings.base_url)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    if state.settings.provider == AiProviderKind::Acp {
                        if !state.acp_scanned {
                            state.detected_acp_agents = discover_acp_agents();
                            state.acp_scanned = true;
                        }
                        ui.horizontal(|ui| {
                            if ui.button("PC内を自動検索").clicked() {
                                state.detected_acp_agents = discover_acp_agents();
                                state.acp_scanned = true;
                            }
                            ui.small(format!("{} 件検出", state.detected_acp_agents.len()));
                        });
                        if !state.detected_acp_agents.is_empty() {
                            ui.label("検出済み (クリックで適用):");
                            ui.horizontal_wrapped(|ui| {
                                for agent in &state.detected_acp_agents {
                                    let selected = state.settings.acp_command == agent.command;
                                    if ui.selectable_label(selected, &agent.name).clicked() {
                                        state.settings.acp_command = agent.command.clone();
                                        state.settings.acp_args = agent.args.clone();
                                        state.acp_models.clear();
                                        state.acp_models_status = None;
                                    }
                                }
                            });
                        } else {
                            ui.small("インストール済みのACPエージェントが見つかりませんでした。下の欄に直接入力できます。");
                        }
                        ui.label("コマンド:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.settings.acp_command)
                                .desired_width(f32::INFINITY),
                        );
                        ui.label("引数:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.settings.acp_args)
                                .desired_width(f32::INFINITY),
                        );
                        ui.horizontal(|ui| {
                            ui.label("モデル:");
                            if ui
                                .add_enabled(!state.acp_models_loading, egui::Button::new("一覧を取得"))
                                .clicked()
                            {
                                state.acp_models_loading = true;
                                state.acp_models_status = Some("取得中...".to_string());
                                let cmd = state.settings.acp_command.clone();
                                let args = state.settings.acp_args.clone();
                                let ctx_clone = ui.ctx().clone();
                                let (tx, rx) = mpsc::channel();
                                state.acp_models_rx = Some(rx);
                                thread::spawn(move || {
                                    let res = fetch_acp_models(&cmd, &args);
                                    let _ = tx.send(res);
                                    ctx_clone.request_repaint();
                                });
                            }
                            if let Some(ref st) = state.acp_models_status {
                                ui.small(st);
                            }
                        });
                        let selected_label = if state.settings.acp_model.trim().is_empty() {
                            "デフォルト (自動)".to_string()
                        } else {
                            state.acp_models
                                .iter()
                                .find(|m| m.id == state.settings.acp_model)
                                .map(|m| m.name.clone())
                                .unwrap_or_else(|| state.settings.acp_model.clone())
                        };
                        egui::ComboBox::from_id_salt("acp_model_combo")
                            .selected_text(selected_label)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut state.settings.acp_model,
                                    String::new(),
                                    "デフォルト (自動)",
                                );
                                for m in &state.acp_models {
                                    ui.selectable_value(
                                        &mut state.settings.acp_model,
                                        m.id.clone(),
                                        &m.name,
                                    );
                                }
                            });
                        ui.small("PC にインストール済みの ACP 対応 CLI エージェントを起動して対話します。");
                    } else {
                        ui.label("Model:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.settings.model)
                                .desired_width(f32::INFINITY),
                        );
                        ui.label("API Key (ローカルLLMは空欄可):");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.settings.api_key)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                    }

                    ui.horizontal(|ui| {
                        if ui.button("設定を保存").clicked() {
                            if let Some(path) = AiSettings::default_settings_path() {
                                match state.settings.save_to_file(&path) {
                                    Ok(()) => {
                                        state.settings_status = Some("保存しました".to_string());
                                    }
                                    Err(e) => {
                                        state.settings_status = Some(e);
                                    }
                                }
                            }
                        }
                        if let Some(ref st) = state.settings_status {
                            ui.label(st);
                        }
                    });
                });
                ui.add_space(4.0);
            }

            // チャット履歴表示領域
            let available_h = (ui.available_height() - 86.0).max(100.0);
            egui::ScrollArea::vertical()
                .max_height(available_h)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if state.messages.is_empty() {
                        ui.label(
                            "現在の基板サイズ・DRC結果・切削設定をもとに質問や設定変更ができます。\n\n\
                             例:\n\
                             ・「B_Cuの工具径を0.2mm、2周に変更して」\n\
                             ・「DRCの未絶縁箇所を減らすにはどうしたらいい？」",
                        );
                    }
                    for msg in &state.messages {
                        let is_user = msg.role == "user";
                        let header = if is_user { "あなた" } else { "AI" };
                        let dark = ui.visuals().dark_mode;
                        let fill = if is_user {
                            if dark {
                                egui::Color32::from_rgb(38, 58, 86)
                            } else {
                                egui::Color32::from_rgb(230, 240, 255)
                            }
                        } else if dark {
                            egui::Color32::from_rgb(44, 47, 54)
                        } else {
                            egui::Color32::from_rgb(242, 242, 242)
                        };
                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(4.0)
                            .inner_margin(6.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.strong(header);
                                ui.label(&msg.content);
                            });
                        ui.add_space(4.0);
                    }
                    if state.in_progress {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("応答を待っています...");
                        });
                    }
                });

            if let Some(ref err) = state.last_error {
                ui.colored_label(egui::Color32::RED, err);
            }

            ui.separator();
            let mut trigger_send = false;
            ui.horizontal(|ui| {
                let resp = ui.add_enabled(
                    !state.in_progress,
                    egui::TextEdit::multiline(&mut state.input_text)
                        .desired_rows(2)
                        .desired_width(ui.available_width() - 60.0)
                        .hint_text("メッセージを入力 (Ctrl+Enter で送信)"),
                );
                if resp.has_focus()
                    && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
                {
                    trigger_send = true;
                }
                if ui
                    .add_enabled(
                        !state.in_progress && !state.input_text.trim().is_empty(),
                        egui::Button::new("送信"),
                    )
                    .clicked()
                {
                    trigger_send = true;
                }
            });

            if trigger_send && !state.in_progress && !state.input_text.trim().is_empty() {
                let user_text = state.input_text.trim().to_string();
                state.input_text.clear();
                state.last_error = None;
                state.messages.push(ChatMessage {
                    role: "user".to_string(),
                    content: user_text,
                });

                let settings = state.settings.clone();
                let history = state.messages.clone();
                let ctx_json = project_context_json.to_string();
                let ctx_clone = ui.ctx().clone();
                let (tx, rx) = mpsc::channel();
                state.rx = Some(rx);
                state.in_progress = true;

                thread::spawn(move || {
                    let res = send_chat_message(&settings, &history, &ctx_json);
                    let _ = tx.send(res);
                    ctx_clone.request_repaint();
                });
            }
        });

    actions
}
