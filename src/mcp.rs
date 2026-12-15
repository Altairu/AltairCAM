//! stdio JSON-RPC 2.0 ベースの MCP サーバー実装

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

use crate::engine::CamEngine;

/// MCP サーバーを標準入出力で起動する
pub fn run_stdio_server(mut engine: CamEngine) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("標準入力の読み取りエラー: {}", e))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_json_rpc_line(&mut engine, trimmed) {
            writeln!(out, "{}", resp).map_err(|e| format!("標準出力の書き込みエラー: {}", e))?;
            out.flush()
                .map_err(|e| format!("標準出力のフラッシュエラー: {}", e))?;
        }
    }
    Ok(())
}

/// 1行の JSON-RPC 2.0 リクエストを処理し、レスポンスJSON文字列を返す（通知の場合は None）
pub fn handle_json_rpc_line(engine: &mut CamEngine, line: &str) -> Option<String> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {}", e)
                    }
                })
                .to_string(),
            );
        }
    };

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // notifications/initialized などの通知にはレスポンスを返さない
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }

    let id_val = id.unwrap_or(Value::Null);
    let resp = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "altaircam",
                    "version": env!("APP_VERSION")
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "tools": tool_definitions()
            }
        }),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(engine, tool_name, &args) {
                Ok(text) => json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "content": [
                            { "type": "text", "text": text }
                        ],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "content": [
                            { "type": "text", "text": err }
                        ],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {}", method)
            }
        }),
    };

    Some(resp.to_string())
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "load_files",
            "description": "ガーバーファイル(B_Cu, Edge_Cuts)やExcellonドリルファイルを読み込み、ツールパスとDRCを再計算します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "b_cu": { "type": "string", "description": "裏面銅箔ガーバーファイルのパス" },
                    "edge_cuts": { "type": "string", "description": "基板外形ガーバーファイルのパス" },
                    "drill": { "type": "string", "description": "Excellonドリルファイルのパス" }
                }
            }
        },
        {
            "name": "get_project_state",
            "description": "現在の設定、基板サイズ、ツールパス数、DRC結果、推定加工時間、プリセット一覧をJSONで取得します。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "run_drc",
            "description": "B_Cuデータに対してDRC（加工不能箇所や細線チェック）を実行します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool_diameter": { "type": "number", "description": "チェックに使う工具径(mm)。省略時は現在のB_Cu設定値" },
                    "min_trace_width": { "type": "number", "description": "最小パターン幅(mm)。省略時は現在のB_Cu設定値" }
                }
            }
        },
        {
            "name": "update_layer_config",
            "description": "指定レイヤー(b_cu, edge_cuts, drill)の設定を部分更新し、ツールパスを再生成します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "layer": { "type": "string", "enum": ["b_cu", "edge_cuts", "drill"], "description": "対象レイヤー" },
                    "patch": { "type": "object", "description": "変更したいフィールドを含むJSONオブジェクト (例: {\"tool_diameter\": 0.2, \"cut_depth\": -0.08})" }
                },
                "required": ["layer", "patch"]
            }
        },
        {
            "name": "apply_preset",
            "description": "登録済みの工具・切削条件プリセットを名前指定で適用し、ツールパスを再生成します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "preset_name": { "type": "string", "description": "適用するプリセット名" }
                },
                "required": ["preset_name"]
            }
        },
        {
            "name": "generate_gcode",
            "description": "指定レイヤーのGコードを生成し、output_pathが指定されていればファイルへ保存します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "layer": { "type": "string", "enum": ["b_cu", "edge_cuts", "drill"], "description": "対象レイヤー" },
                    "output_path": { "type": "string", "description": "保存先NCファイルパス（省略時は統計のみ返す）" }
                },
                "required": ["layer"]
            }
        }
    ])
}

fn call_tool(engine: &mut CamEngine, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "load_files" => {
            let b_cu = args.get("b_cu").and_then(|v| v.as_str()).map(|s| s.to_string());
            let edge_cuts = args
                .get("edge_cuts")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let drill = args.get("drill").and_then(|v| v.as_str()).map(|s| s.to_string());
            let logs = engine.load_files(b_cu, edge_cuts, drill)?;
            serde_json::to_string_pretty(&json!({ "logs": logs }))
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        "get_project_state" => {
            let state = engine.get_state();
            serde_json::to_string_pretty(&state)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        "run_drc" => {
            let td = args.get("tool_diameter").and_then(|v| v.as_f64());
            let min_w = args.get("min_trace_width").and_then(|v| v.as_f64());
            let summary = engine.run_drc(td, min_w)?;
            serde_json::to_string_pretty(&summary)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        "update_layer_config" => {
            let layer = args
                .get("layer")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "layer パラメータが必要です".to_string())?;
            let patch = args
                .get("patch")
                .cloned()
                .ok_or_else(|| "patch パラメータが必要です".to_string())?;
            let updated = engine.update_layer_config(layer, patch)?;
            serde_json::to_string_pretty(&updated)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        "apply_preset" => {
            let preset_name = args
                .get("preset_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "preset_name パラメータが必要です".to_string())?;
            let applied = engine.apply_preset(preset_name)?;
            serde_json::to_string_pretty(&applied)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        "generate_gcode" => {
            let layer = args
                .get("layer")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "layer パラメータが必要です".to_string())?;
            let output_path = args.get("output_path").and_then(|v| v.as_str());
            let summary = engine.generate_gcode(layer, output_path)?;
            serde_json::to_string_pretty(&summary)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))
        }
        _ => Err(format!("未知のツールです: {}", name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppProjectConfig;

    #[test]
    fn test_mcp_initialize_and_tools_list() {
        let mut engine = CamEngine::new(AppProjectConfig::default());

        let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let init_resp: Value = serde_json::from_str(
            &handle_json_rpc_line(&mut engine, init_req).expect("initializeレスポンスがあること"),
        )
        .unwrap();
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "altaircam");

        let list_req = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
        let list_resp: Value = serde_json::from_str(
            &handle_json_rpc_line(&mut engine, list_req).expect("tools/listレスポンスがあること"),
        )
        .unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 6);
    }

    #[test]
    fn test_mcp_tools_call_update_and_state() {
        let mut engine = CamEngine::new(AppProjectConfig::default());

        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "update_layer_config",
                "arguments": {
                    "layer": "b_cu",
                    "patch": { "tool_diameter": 0.3 }
                }
            }
        })
        .to_string();

        let call_resp: Value = serde_json::from_str(
            &handle_json_rpc_line(&mut engine, &call_req).expect("tools/callレスポンスがあること"),
        )
        .unwrap();
        assert_eq!(call_resp["result"]["isError"], false);

        let state_req = json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "get_project_state",
                "arguments": {}
            }
        })
        .to_string();
        let state_resp: Value = serde_json::from_str(
            &handle_json_rpc_line(&mut engine, &state_req).expect("get_project_stateレスポンスがあること"),
        )
        .unwrap();
        assert_eq!(state_resp["result"]["isError"], false);
        let text = state_resp["result"]["content"][0]["text"].as_str().unwrap();
        let state_json: Value = serde_json::from_str(text).unwrap();
        assert!((state_json["config"]["b_cu"]["tool_diameter"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    }
}
