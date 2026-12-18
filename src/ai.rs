//! AI チャット基盤（OpenAI互換 API / Gemini API + Tool Calling）

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// 利用する AI プロバイダ種別
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProviderKind {
    OpenAiCompatible,
    Gemini,
    Acp,
}

impl Default for AiProviderKind {
    fn default() -> Self {
        Self::OpenAiCompatible
    }
}

fn default_acp_command() -> String {
    "gemini".to_string()
}

fn default_acp_args() -> String {
    "--experimental-acp".to_string()
}

/// ローカル専用の AI 設定（プロジェクト設定 config.json とは分離して保存する）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSettings {
    pub provider: AiProviderKind,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    #[serde(default = "default_acp_command")]
    pub acp_command: String,
    #[serde(default = "default_acp_args")]
    pub acp_args: String,
    #[serde(default)]
    pub acp_model: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::OpenAiCompatible,
            api_key: String::new(),
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            acp_command: default_acp_command(),
            acp_args: default_acp_args(),
            acp_model: String::new(),
        }
    }
}

impl AiSettings {
    /// ローカル専用の AI 設定ファイルパスを返す
    pub fn default_settings_path() -> Option<PathBuf> {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("AltairCAM");
            let _ = fs::create_dir_all(&dir);
            return Some(dir.join("ai_settings.json"));
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("altaircam_ai_settings.json")))
    }

    pub fn load_from_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let data = fs::read_to_string(path.as_ref())
            .map_err(|e| format!("AI設定の読み込みに失敗しました: {}", e))?;
        serde_json::from_str(&data).map_err(|e| format!("AI設定の解析に失敗しました: {}", e))
    }

    pub fn save_to_file<P: AsRef<Path>>(&self, path: P) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("AI設定のシリアライズに失敗しました: {}", e))?;
        fs::write(path.as_ref(), json)
            .map_err(|e| format!("AI設定の保存に失敗しました: {}", e))
    }
}

/// チャット履歴の1メッセージ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// AI のツール呼び出しによって GUI 側へ反映するアクション
#[derive(Debug, Clone, PartialEq)]
pub enum AiAction {
    UpdateLayerConfig { layer: String, patch: Value },
    ApplyPreset { preset_name: String },
}

/// AI からの応答
#[derive(Debug, Clone)]
pub struct AiResponse {
    pub reply: String,
    pub actions: Vec<AiAction>,
}

fn build_system_prompt(project_context_json: &str) -> String {
    format!(
        "あなたは PCB CNC CAM ソフトウェア「AltairCAM」の専属アシスタントです。\n\
ユーザーの質問に日本語で簡潔・丁寧に答え、切削条件の相談や DRC（加工不能箇所・細線）の改善案を提案してください。\n\
設定を変更したい場合は、必ず用意されたツール（update_layer_config または apply_preset）を呼び出して反映してください。\n\n\
現在のプロジェクト状態(JSON):\n{}",
        project_context_json
    )
}

/// AI プロバイダへチャット履歴と現在のプロジェクト状態を送信する
pub fn send_chat_message(
    settings: &AiSettings,
    history: &[ChatMessage],
    project_context_json: &str,
) -> Result<AiResponse, String> {
    match settings.provider {
        AiProviderKind::OpenAiCompatible => {
            send_openai_compatible(settings, history, project_context_json)
        }
        AiProviderKind::Gemini => send_gemini(settings, history, project_context_json),
        AiProviderKind::Acp => crate::acp::send_acp_prompt(
            &settings.acp_command,
            &settings.acp_args,
            Some(settings.acp_model.as_str()).filter(|s| !s.trim().is_empty()),
            history,
            project_context_json,
        ),
    }
}

fn send_openai_compatible(
    settings: &AiSettings,
    history: &[ChatMessage],
    project_context_json: &str,
) -> Result<AiResponse, String> {
    let base = settings.base_url.trim_end_matches('/');
    if base.is_empty() {
        return Err("Base URL が設定されていません".to_string());
    }
    let url = format!("{}/chat/completions", base);

    let mut messages = Vec::with_capacity(history.len() + 1);
    messages.push(json!({
        "role": "system",
        "content": build_system_prompt(project_context_json),
    }));
    for m in history {
        let role = if m.role == "assistant" { "assistant" } else { "user" };
        messages.push(json!({
            "role": role,
            "content": m.content,
        }));
    }

    let body = json!({
        "model": settings.model,
        "messages": messages,
        "tools": [
            {
                "type": "function",
                "function": {
                    "name": "update_layer_config",
                    "description": "指定レイヤー(b_cu, edge_cuts, drill)の設定を部分更新します。",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "layer": { "type": "string", "enum": ["b_cu", "edge_cuts", "drill"] },
                            "patch": { "type": "object", "description": "変更したいフィールドのJSONオブジェクト" }
                        },
                        "required": ["layer", "patch"]
                    }
                }
            },
            {
                "type": "function",
                "function": {
                    "name": "apply_preset",
                    "description": "登録済みの工具・切削条件プリセットを名前指定で適用します。",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "preset_name": { "type": "string" }
                        },
                        "required": ["preset_name"]
                    }
                }
            }
        ]
    });

    let agent = crate::http_client::agent()?;
    let mut req = agent.post(&url).header("Content-Type", "application/json");
    if !settings.api_key.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", settings.api_key.trim()));
    }

    let mut resp = req
        .send_json(&body)
        .map_err(|e| format!("API通信エラー: {}", e))?;
    let resp_json: Value = resp
        .body_mut()
        .read_json()
        .map_err(|e| format!("レスポンスJSONの解析に失敗しました: {}", e))?;

    parse_openai_response(&resp_json)
}

pub fn parse_openai_response(resp_json: &Value) -> Result<AiResponse, String> {
    if let Some(err) = resp_json.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("不明なAPIエラー");
        return Err(format!("APIエラー: {}", msg));
    }

    let choice = resp_json
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or_else(|| "APIレスポンスに choices が含まれていません".to_string())?;
    let message = choice
        .get("message")
        .ok_or_else(|| "APIレスポンスに message が含まれていません".to_string())?;

    let mut reply = message
        .get("content")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let mut actions = Vec::new();
    if let Some(tool_calls) = message.get("tool_calls").and_then(|t| t.as_array()) {
        for tc in tool_calls {
            let func = match tc.get("function") {
                Some(f) => f,
                None => continue,
            };
            let name = func.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args_val = match func.get("arguments") {
                Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
                Some(v) => v.clone(),
                None => Value::Null,
            };
            if let Some(action) = build_action_from_tool(name, &args_val) {
                actions.push(action);
            }
        }
    }

    if reply.is_empty() && !actions.is_empty() {
        reply = format!("設定を更新しました（{} 件の操作を適用）。", actions.len());
    }

    Ok(AiResponse { reply, actions })
}

fn send_gemini(
    settings: &AiSettings,
    history: &[ChatMessage],
    project_context_json: &str,
) -> Result<AiResponse, String> {
    let api_key = settings.api_key.trim();
    if api_key.is_empty() {
        return Err("Gemini API キーが設定されていません".to_string());
    }
    let model = if settings.model.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        settings.model.trim()
    };
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        model, api_key
    );

    let contents: Vec<Value> = history
        .iter()
        .map(|m| {
            let role = if m.role == "assistant" { "model" } else { "user" };
            json!({
                "role": role,
                "parts": [{ "text": m.content }]
            })
        })
        .collect();

    let body = json!({
        "systemInstruction": {
            "parts": [{ "text": build_system_prompt(project_context_json) }]
        },
        "contents": contents,
        "tools": [{
            "functionDeclarations": [
                {
                    "name": "update_layer_config",
                    "description": "指定レイヤー(b_cu, edge_cuts, drill)の設定を部分更新します。",
                    "parameters": {
                        "type": "OBJECT",
                        "properties": {
                            "layer": { "type": "STRING", "enum": ["b_cu", "edge_cuts", "drill"] },
                            "patch": { "type": "OBJECT", "description": "変更したいフィールドのJSONオブジェクト" }
                        },
                        "required": ["layer", "patch"]
                    }
                },
                {
                    "name": "apply_preset",
                    "description": "登録済みの工具・切削条件プリセットを名前指定で適用します。",
                    "parameters": {
                        "type": "OBJECT",
                        "properties": {
                            "preset_name": { "type": "STRING" }
                        },
                        "required": ["preset_name"]
                    }
                }
            ]
        }]
    });

    let agent = crate::http_client::agent()?;
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send_json(&body)
        .map_err(|e| format!("Gemini API通信エラー: {}", e))?;
    let resp_json: Value = resp
        .body_mut()
        .read_json()
        .map_err(|e| format!("Gemini レスポンスJSONの解析に失敗しました: {}", e))?;

    parse_gemini_response(&resp_json)
}

pub fn parse_gemini_response(resp_json: &Value) -> Result<AiResponse, String> {
    if let Some(err) = resp_json.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("不明なGemini APIエラー");
        return Err(format!("Gemini APIエラー: {}", msg));
    }

    let parts = resp_json
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .ok_or_else(|| "Gemini レスポンスに candidates[0].content.parts が含まれていません".to_string())?;

    let mut texts = Vec::new();
    let mut actions = Vec::new();

    for part in parts {
        if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                texts.push(trimmed.to_string());
            }
        }
        if let Some(fc) = part.get("functionCall") {
            let name = fc.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = fc.get("args").cloned().unwrap_or(Value::Null);
            if let Some(action) = build_action_from_tool(name, &args) {
                actions.push(action);
            }
        }
    }

    let mut reply = texts.join("\n");
    if reply.is_empty() && !actions.is_empty() {
        reply = format!("設定を更新しました（{} 件の操作を適用）。", actions.len());
    }

    Ok(AiResponse { reply, actions })
}

fn build_action_from_tool(name: &str, args: &Value) -> Option<AiAction> {
    match name {
        "update_layer_config" => {
            let layer = args.get("layer")?.as_str()?.to_string();
            let patch = args.get("patch")?.clone();
            Some(AiAction::UpdateLayerConfig { layer, patch })
        }
        "apply_preset" => {
            let preset_name = args.get("preset_name")?.as_str()?.to_string();
            Some(AiAction::ApplyPreset { preset_name })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ai_settings_default_and_roundtrip() {
        let s = AiSettings::default();
        assert_eq!(s.provider, AiProviderKind::OpenAiCompatible);
        assert_eq!(s.model, "gpt-4o-mini");
        let json_str = serde_json::to_string(&s).unwrap();
        let parsed: AiSettings = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed.base_url, s.base_url);
    }

    #[test]
    fn test_parse_openai_response_with_tool_call() {
        let resp = json!({
            "choices": [{
                "message": {
                    "content": "",
                    "tool_calls": [{
                        "function": {
                            "name": "update_layer_config",
                            "arguments": "{\"layer\":\"b_cu\",\"patch\":{\"tool_diameter\":0.2}}"
                        }
                    }]
                }
            }]
        });
        let parsed = parse_openai_response(&resp).unwrap();
        assert_eq!(parsed.actions.len(), 1);
        assert_eq!(
            parsed.actions[0],
            AiAction::UpdateLayerConfig {
                layer: "b_cu".to_string(),
                patch: json!({ "tool_diameter": 0.2 }),
            }
        );
        assert!(!parsed.reply.is_empty());
    }

    #[test]
    fn test_parse_gemini_response_with_function_call() {
        let resp = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "text": "プリセットを適用します。" },
                        {
                            "functionCall": {
                                "name": "apply_preset",
                                "args": { "preset_name": "B_Cu 標準 Vカッター (0.1mm)" }
                            }
                        }
                    ]
                }
            }]
        });
        let parsed = parse_gemini_response(&resp).unwrap();
        assert_eq!(parsed.reply, "プリセットを適用します。");
        assert_eq!(
            parsed.actions,
            vec![AiAction::ApplyPreset {
                preset_name: "B_Cu 標準 Vカッター (0.1mm)".to_string()
            }]
        );
    }
}
