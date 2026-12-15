//! ACP (Agent Client Protocol) stdio JSON-RPC 2.0 クライアント

use crate::ai::{AiResponse, ChatMessage};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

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

fn read_response_for_id(
    reader: &mut BufReader<std::process::ChildStdout>,
    stdin: &mut impl Write,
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
            return Err("ACPプロセスが応答前に終了しました".to_string());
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

/// 外部の ACP 対応 CLI エージェントを起動してプロンプトを送信する
pub fn send_acp_prompt(
    command: &str,
    args_str: &str,
    history: &[ChatMessage],
    project_context_json: &str,
) -> Result<AiResponse, String> {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return Err("ACP コマンドが設定されていません".to_string());
    }

    let args = split_command_args(args_str);
    let mut cmd = Command::new(cmd_trimmed);
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("ACPプロセス '{}' の起動に失敗しました: {}", cmd_trimmed, e))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ACPプロセスの標準入力を取得できませんでした".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ACPプロセスの標準出力を取得できませんでした".to_string())?;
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
    let _ = read_response_for_id(&mut reader, &mut stdin, 1, &mut collected_text)?;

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
    let session_res = read_response_for_id(&mut reader, &mut stdin, 2, &mut collected_text)?;
    let session_id = session_res
        .get("sessionId")
        .and_then(|s| s.as_str())
        .ok_or_else(|| "ACP session/new の応答に sessionId がありません".to_string())?
        .to_string();

    // 3. session/prompt
    let prompt_text = build_acp_prompt_text(history, project_context_json);
    send_json_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [
                    { "type": "text", "text": prompt_text }
                ]
            }
        }),
    )?;
    let _prompt_res = read_response_for_id(&mut reader, &mut stdin, 3, &mut collected_text)?;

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
}
