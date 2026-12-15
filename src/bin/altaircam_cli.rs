//! AltairCAM CLI / MCP サーバー エントリーポイント

use altair_cam::config::AppProjectConfig;
use altair_cam::engine::CamEngine;
use altair_cam::mcp;
use std::env;
use std::process;

fn print_help() {
    println!(
        "altaircam-cli {}\n\n\
使い方:\n\
  altaircam-cli mcp\n\
      stdio ベースの MCP サーバーを起動します。\n\n\
  altaircam-cli info [--b-cu <path>] [--edge <path>] [--drill <path>] [--config <path>]\n\
      ファイルを読み込み、プロジェクト状態・DRC・統計をJSONで出力します。\n\n\
  altaircam-cli generate --layer <b_cu|edge_cuts|drill> --output <path> [--b-cu <path>] [--edge <path>] [--drill <path>] [--config <path>]\n\
      指定レイヤーのGコードを生成してファイルに保存します。\n\n\
オプション:\n\
  -h, --help       このヘルプを表示\n\
  -V, --version    バージョンを表示",
        env!("APP_VERSION")
    );
}

fn load_config(path: Option<&str>) -> Result<AppProjectConfig, String> {
    if let Some(p) = path {
        AppProjectConfig::load_from_file(p)
    } else if let Some(default_path) = AppProjectConfig::default_config_path() {
        if default_path.exists() {
            AppProjectConfig::load_from_file(default_path)
        } else {
            Ok(AppProjectConfig::default())
        }
    } else {
        Ok(AppProjectConfig::default())
    }
}

fn parse_common_flags(
    args: &[String],
) -> Result<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>), String> {
    let mut b_cu = None;
    let mut edge = None;
    let mut drill = None;
    let mut config = None;
    let mut layer = None;
    let mut output = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--b-cu" => {
                i += 1;
                b_cu = Some(args.get(i).ok_or("--b-cu に値が必要です")?.clone());
            }
            "--edge" | "--edge-cuts" => {
                i += 1;
                edge = Some(args.get(i).ok_or("--edge に値が必要です")?.clone());
            }
            "--drill" => {
                i += 1;
                drill = Some(args.get(i).ok_or("--drill に値が必要です")?.clone());
            }
            "--config" => {
                i += 1;
                config = Some(args.get(i).ok_or("--config に値が必要です")?.clone());
            }
            "--layer" => {
                i += 1;
                layer = Some(args.get(i).ok_or("--layer に値が必要です")?.clone());
            }
            "--output" | "-o" => {
                i += 1;
                output = Some(args.get(i).ok_or("--output に値が必要です")?.clone());
            }
            "-h" | "--help" => {
                print_help();
                process::exit(0);
            }
            other => {
                return Err(format!("不明な引数です: {}", other));
            }
        }
        i += 1;
    }

    Ok((b_cu, edge, drill, config, layer, output))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return Ok(());
    }

    match args[0].as_str() {
        "-h" | "--help" => {
            print_help();
            Ok(())
        }
        "-V" | "--version" => {
            println!("altaircam-cli {}", env!("APP_VERSION"));
            Ok(())
        }
        "mcp" => {
            let cfg = load_config(None).unwrap_or_default();
            let engine = CamEngine::new(cfg);
            mcp::run_stdio_server(engine)
        }
        "info" => {
            let (b_cu, edge, drill, config_path, _, _) = parse_common_flags(&args[1..])?;
            let cfg = load_config(config_path.as_deref())?;
            let mut engine = CamEngine::new(cfg);
            if b_cu.is_some() || edge.is_some() || drill.is_some() {
                engine.load_files(b_cu, edge, drill)?;
            }
            let state = engine.get_state();
            let json = serde_json::to_string_pretty(&state)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))?;
            println!("{}", json);
            Ok(())
        }
        "generate" => {
            let (b_cu, edge, drill, config_path, layer, output) = parse_common_flags(&args[1..])?;
            let layer_name = layer.ok_or("--layer <b_cu|edge_cuts|drill> が必要です")?;
            let output_path = output.ok_or("--output <path> が必要です")?;
            let cfg = load_config(config_path.as_deref())?;
            let mut engine = CamEngine::new(cfg);
            engine.load_files(b_cu, edge, drill)?;
            let summary = engine.generate_gcode(&layer_name, Some(&output_path))?;
            let json = serde_json::to_string_pretty(&summary)
                .map_err(|e| format!("JSONシリアライズエラー: {}", e))?;
            println!("{}", json);
            Ok(())
        }
        sub => Err(format!("不明なサブコマンドです: {} (--help で使い方を確認できます)", sub)),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("エラー: {}", e);
        process::exit(1);
    }
}
