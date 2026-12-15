//! ACP (Agent Client Protocol) stdio JSON-RPC 2.0 クライアント

use crate::ai::{AiResponse, ChatMessage};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Command, Stdio};

/// 既知の ACP エージェントプリセット
#[derive(Debug, Clone, Copy)]
pub struct AcpAgentPreset {
    pub name: &'static str,
    pub command: &'static str,
    pub args: &'static str,
    pub bin_candidates: &'static [&'static str],
}

/// PC 内で自動検出された ACP エージェント
#[derive(Debug, Clone)]
pub struct DetectedAcpAgent {
    pub name: String,
    pub command: String,
    pub args: String,
}

/// ACP エージェントが提供するモデル情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpModelInfo {
    pub id: String,
    pub name: String,
}

/// session/new の応答から利用可能なモデル一覧と現在のモデルIDを抽出する
pub fn extract_acp_models(session_res: &Value) -> (Vec<AcpModelInfo>, Option<String>) {
    let mut models = Vec::new();
    let models_obj = match session_res.get("models") {
        Some(m) => m,
        None => return (models, None),
    };
    let current = models_obj
        .get("currentModelId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    if let Some(arr) = models_obj.get("availableModels").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item
                .get("modelId")
                .or_else(|| item.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if id.is_empty() {
                continue;
            }
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            models.push(AcpModelInfo {
                id: id.to_string(),
                name: name.to_string(),
            });
        }
    }
    (models, current)
}

const KNOWN_ACP_PRESETS: &[AcpAgentPreset] = &[
    AcpAgentPreset {
        name: "Google Antigravity",
        command: "agy",
        args: "--acp",
        bin_candidates: &["agy", "antigravity"],
    },
    AcpAgentPreset {
        name: "Gemini CLI",
        command: "gemini",
        args: "--experimental-acp",
        bin_candidates: &["gemini"],
    },
    AcpAgentPreset {
        name: "GitHub Copilot",
        command: "copilot",
        args: "--acp",
        bin_candidates: &["copilot", "github-copilot-cli"],
    },
    AcpAgentPreset {
        name: "Claude Code",
        command: "claude-code-acp",
        args: "",
        bin_candidates: &["claude-code-acp", "claude"],
    },
    AcpAgentPreset {
        name: "Codex CLI",
        command: "codex",
        args: "--acp",
        bin_candidates: &["codex"],
    },
    AcpAgentPreset {
        name: "OpenCode",
        command: "opencode",
        args: "acp",
        bin_candidates: &["opencode"],
    },
    AcpAgentPreset {
        name: "Goose",
        command: "goose",
        args: "acp",
        bin_candidates: &["goose"],
    },
];

/// 既知の ACP エージェントプリセット一覧を返す
pub fn known_acp_presets() -> &'static [AcpAgentPreset] {
    KNOWN_ACP_PRESETS
}

/// 指定ディレクトリ群から実行ファイルを検索する
pub fn find_executable_in_dirs(dirs: &[PathBuf], bin_name: &str) -> Option<PathBuf> {
    let extensions: &[&str] = if cfg!(target_os = "windows") {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    for dir in dirs {
        for ext in extensions {
            let candidate = dir.join(format!("{}{}", bin_name, ext));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// PC 内にインストールされている ACP 対応エージェントを自動検索する
pub fn discover_acp_agents() -> Vec<DetectedAcpAgent> {
    let mut dirs = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let home = PathBuf::from(profile);
            dirs.push(home.join(".local").join("bin"));
            dirs.push(home.join(".cargo").join("bin"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home_str) = std::env::var("HOME") {
            let home = PathBuf::from(home_str);
            dirs.push(home.join(".local").join("bin"));
            dirs.push(home.join(".cargo").join("bin"));
        }
    }

    let mut found = Vec::new();
    for preset in KNOWN_ACP_PRESETS {
        for bin in preset.bin_candidates {
            if let Some(path) = find_executable_in_dirs(&dirs, bin) {
                found.push(DetectedAcpAgent {
                    name: preset.name.to_string(),
                    command: path.to_string_lossy().to_string(),
                    args: preset.args.to_string(),
                });
                break;
            }
        }
    }
    found
}

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// コマンド引数文字列を空白区切りで分割する（ダブルクォート対応）
pub fn split_command_args(args_str: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in args_str.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// ACP の session/update 通知からエージェントのテキストチャンクを抽出する
pub fn extract_acp_update_text(msg: &Value) -> Option<String> {
    if msg.get("method").and_then(|m| m.as_str()) != Some("session/update") {
        return None;
    }
    let update = msg.get("params")?.get("update")?;
    let kind = update
        .get("sessionUpdate")
        .and_then(|s| s.as_str())
        .unwrap_or("");
    if kind == "agent_message_chunk" || kind.is_empty() {
        if let Some(text) = update
            .get("content")
            .and_then(|c| c.get("text"))
            .and_then(|t| t.as_str())
        {
            return Some(text.to_string());
        }
    }
    None
}

fn find_altaircam_cli_mcp_servers() -> Vec<Value> {
    let mut servers = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            let cli_name = if cfg!(target_os = "windows") {
                "altaircam-cli.exe"
            } else {
                "altaircam-cli"
            };
            let cli_path = dir.join(cli_name);
            if cli_path.exists() {
                servers.push(json!({
                    "name": "altaircam",
                    "command": cli_path.to_string_lossy().to_string(),
                    "args": ["mcp"],
                    "env": []
                }));
            }
        }
    }
    servers
}

fn build_acp_prompt_text(history: &[ChatMessage], project_context_json: &str) -> String {
    let mut out = String::new();
    out.push_str("あなたは PCB CNC CAM ソフトウェア「AltairCAM」の専属アシスタントです。\n");
    out.push_str("ユーザーの質問に日本語で簡潔・丁寧に答え、切削条件やDRCの改善案を提案してください。\n\n");
    out.push_str("現在のプロジェクト状態(JSON):\n");
    out.push_str(project_context_json);
    out.push_str("\n\n会話履歴:\n");
    for msg in history {
        let role_label = if msg.role == "assistant" { "AI" } else { "ユーザー" };
        out.push_str(&format!("[{}] {}\n", role_label, msg.content));
    }
    out
}

fn send_json_line(stdin: &mut impl Write, val: &Value) -> Result<(), String> {
    let line = serde_json::to_string(val)
        .map_err(|e| format!("ACPリクエストのシリアライズエラー: {}", e))?;
    writeln!(stdin, "{}", line).map_err(|e| format!("ACPプロセスへの書き込みエラー: {}", e))?;
    stdin
        .flush()
        .map_err(|e| format!("ACPプロセスのフラッシュエラー: {}", e))
}

fn spawn_acp_process(command: &str, args: &[String]) -> Result<Child, String> {
    let lower = command.to_ascii_lowercase();
    let mut cmd = if cfg!(target_os = "windows")
        && (lower.ends_with(".cmd") || lower.ends_with(".bat"))
    {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(command).args(args);
        c
    } else {
        let mut c = Command::new(command);
        c.args(args);
        c
    };

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.spawn()
        .map_err(|e| format!("ACPプロセス '{}' の起動に失敗しました: {}", command, e))
}

fn read_stderr_snippet(stderr: &mut Option<ChildStderr>) -> String {
    let Some(mut err) = stderr.take() else {
        return String::new();
    };
    let mut buf = String::new();
    let _ = err.by_ref().take(2048).read_to_string(&mut buf);
    buf.trim().to_string()
}

fn read_response_for_id(
    reader: &mut BufReader<std::process::ChildStdout>,
    stdin: &mut impl Write,
    stderr: &mut Option<ChildStderr>,
    target_id: u64,
    collected_text: &mut String,
) -> Result<Value, String> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("ACPプロセスの読み取りエラー: {}", e))?;
        if n == 0 {
            let err_msg = read_stderr_snippet(stderr);
            if err_msg.is_empty() {
                return Err("ACPプロセスが応答前に終了しました".to_string());
            } else {
                return Err(format!("ACPプロセスが応答前に終了しました: {}", err_msg));
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };

        // session/update 通知からテキストを収集
        if let Some(chunk) = extract_acp_update_text(&msg) {
            collected_text.push_str(&chunk);
            continue;
        }

        // サーバーからのリクエスト（permission 等）にはデッドロック防止のため応答を返す
        if msg.get("method").is_some() && msg.get("id").is_some() {
            let req_id = msg.get("id").cloned().unwrap_or(Value::Null);
            let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
            let reply = if method == "session/request_permission" {
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": { "outcome": { "outcome": "cancelled" } }
                })
            } else {
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": { "code": -32601, "message": "Unsupported client method" }
                })
            };
            let _ = send_json_line(stdin, &reply);
            continue;
        }

        if msg.get("id").and_then(|v| v.as_u64()) == Some(target_id) {
            if let Some(err) = msg.get("error") {
                let err_msg = err
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("不明なACPエラー");
                return Err(format!("ACPエラー: {}", err_msg));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// ACP エージェントから利用可能なモデル一覧を取得する
pub fn fetch_acp_models(
    command: &str,
    args_str: &str,
) -> Result<(Vec<AcpModelInfo>, Option<String>), String> {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return Err("ACP コマンドが設定されていません".to_string());
    }

    let args = split_command_args(args_str);
    let mut child = spawn_acp_process(cmd_trimmed, &args)?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ACPプロセスの標準入力を取得できませんでした".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ACPプロセスの標準出力を取得できませんでした".to_string())?;
    let mut stderr = child.stderr.take();
    let mut reader = BufReader::new(stdout);
    let mut collected_text = String::new();

    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientInfo": {
                    "name": "AltairCAM",
                    "version": env!("APP_VERSION")
                }
            }
        }),
    )?;
    let _ = read_response_for_id(&mut reader, &mut stdin, &mut stderr, 1, &mut collected_text)?;

    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());
    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {
                "cwd": cwd,
                "mcpServers": []
            }
        }),
    )?;
    let session_res =
        read_response_for_id(&mut reader, &mut stdin, &mut stderr, 2, &mut collected_text)?;

    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();

    Ok(extract_acp_models(&session_res))
}

/// 外部の ACP 対応 CLI エージェントを起動してプロンプトを送信する
pub fn send_acp_prompt(
    command: &str,
    args_str: &str,
    model_id: Option<&str>,
    history: &[ChatMessage],
    project_context_json: &str,
) -> Result<AiResponse, String> {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return Err("ACP コマンドが設定されていません".to_string());
    }

    let args = split_command_args(args_str);
    let mut child = spawn_acp_process(cmd_trimmed, &args)?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ACPプロセスの標準入力を取得できませんでした".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ACPプロセスの標準出力を取得できませんでした".to_string())?;
    let mut stderr = child.stderr.take();
    let mut reader = BufReader::new(stdout);
    let mut collected_text = String::new();

    // 1. initialize
    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientInfo": {
                    "name": "AltairCAM",
                    "version": env!("APP_VERSION")
                }
            }
        }),
    )?;
    let _ = read_response_for_id(&mut reader, &mut stdin, &mut stderr, 1, &mut collected_text)?;

    // 2. session/new
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());
    let mcp_servers = find_altaircam_cli_mcp_servers();
    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {
                "cwd": cwd,
                "mcpServers": mcp_servers
            }
        }),
    )?;
    let session_res =
        read_response_for_id(&mut reader, &mut stdin, &mut stderr, 2, &mut collected_text)?;
    let session_id = session_res
        .get("sessionId")
        .and_then(|s| s.as_str())
        .ok_or_else(|| "ACP session/new の応答に sessionId がありません".to_string())?
        .to_string();

    // 2.5 session/set_model (指定がある場合のみ・未対応でも続行)
    if let Some(mid) = model_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if send_json_line(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "session/set_model",
                "params": {
                    "sessionId": session_id,
                    "modelId": mid
                }
            }),
        )
        .is_ok()
        {
            let _ = read_response_for_id(&mut reader, &mut stdin, &mut stderr, 3, &mut collected_text);
        }
    }

    // 3. session/prompt
    let prompt_text = build_acp_prompt_text(history, project_context_json);
    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [
                    { "type": "text", "text": prompt_text }
                ]
            }
        }),
    )?;
    let _prompt_res =
        read_response_for_id(&mut reader, &mut stdin, &mut stderr, 4, &mut collected_text)?;

    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();

    let reply = if collected_text.trim().is_empty() {
        "ACP エージェントからの応答が完了しました。".to_string()
    } else {
        collected_text.trim().to_string()
    };

    Ok(AiResponse {
        reply,
        actions: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_command_args() {
        assert_eq!(
            split_command_args("--experimental-acp --model \"gemini-2.5-pro\""),
            vec!["--experimental-acp", "--model", "gemini-2.5-pro"]
        );
        assert!(split_command_args("   ").is_empty());
    }

    #[test]
    fn test_extract_acp_update_text() {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "sess_1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {
                        "type": "text",
                        "text": "こんにちは"
                    }
                }
            }
        });
        assert_eq!(extract_acp_update_text(&msg), Some("こんにちは".to_string()));

        let non_update = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
        assert_eq!(extract_acp_update_text(&non_update), None);
    }

    #[test]
    fn test_known_acp_presets_and_find_executable() {
        let presets = known_acp_presets();
        assert!(presets.len() >= 7);
        assert!(presets.iter().any(|p| p.name == "Google Antigravity"));
        assert!(presets.iter().any(|p| p.name == "GitHub Copilot"));

        let tmp_dir = std::env::temp_dir().join(format!("altaircam_acp_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let sh_path = tmp_dir.join("dummy_agent");
        std::fs::write(&sh_path, b"").unwrap();
        let dummy_name = if cfg!(target_os = "windows") {
            "dummy_agent.cmd"
        } else {
            "dummy_agent"
        };
        let dummy_path = tmp_dir.join(dummy_name);
        std::fs::write(&dummy_path, b"").unwrap();

        let found = find_executable_in_dirs(&[tmp_dir.clone()], "dummy_agent");
        assert_eq!(found, Some(dummy_path.clone()));

        let _ = std::fs::remove_file(&sh_path);
        let _ = std::fs::remove_file(&dummy_path);
        let _ = std::fs::remove_dir(&tmp_dir);
    }

    #[test]
    fn test_extract_acp_models() {
        let session_res = json!({
            "sessionId": "s1",
            "models": {
                "currentModelId": "gemini-2.5-pro",
                "availableModels": [
                    { "modelId": "gemini-2.5-flash", "name": "Gemini 2.5 Flash" },
                    { "modelId": "gemini-2.5-pro", "name": "Gemini 2.5 Pro" }
                ]
            }
        });
        let (models, current) = extract_acp_models(&session_res);
        assert_eq!(current, Some("gemini-2.5-pro".to_string()));
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-2.5-flash");
        assert_eq!(models[1].name, "Gemini 2.5 Pro");
    }
}
