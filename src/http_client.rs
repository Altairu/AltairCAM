//! プロキシ設定に対応した共通 HTTP クライアント

use std::sync::{OnceLock, RwLock};

use crate::config::{ProxyConfig, ProxyMode};
use crate::i18n::{is_en, t};

static GLOBAL_PROXY_CONFIG: OnceLock<RwLock<ProxyConfig>> = OnceLock::new();

fn proxy_lock() -> &'static RwLock<ProxyConfig> {
    GLOBAL_PROXY_CONFIG.get_or_init(|| RwLock::new(ProxyConfig::default()))
}

/// アプリ全体で使用するプロキシ設定を更新する
pub fn set_global_proxy_config(cfg: ProxyConfig) {
    if let Ok(mut guard) = proxy_lock().write() {
        *guard = cfg;
    }
}

/// 現在設定されているプロキシ設定を取得する
pub fn get_global_proxy_config() -> ProxyConfig {
    proxy_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// 環境変数から最初に見つかったプロキシ URL を取得する
fn detect_env_proxy() -> Option<(&'static str, String)> {
    const ENV_KEYS: &[&str] = &[
        "ALL_PROXY",
        "all_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ];
    for &key in ENV_KEYS {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some((key, trimmed.to_string()));
            }
        }
    }
    None
}

/// 指定されたプロキシ設定から ureq::Agent を構築する
pub fn build_agent(cfg: &ProxyConfig) -> Result<ureq::Agent, String> {
    let proxy = match cfg.mode {
        ProxyMode::Direct => None,
        ProxyMode::Environment => match detect_env_proxy() {
            Some((key, val)) => Some(ureq::Proxy::new(&val).map_err(|e| {
                if is_en() {
                    format!("Invalid proxy setting in environment variable {}: {}", key, e)
                } else {
                    format!("環境変数 {} のプロキシ設定が不正です: {}", key, e)
                }
            })?),
            None => None,
        },
        ProxyMode::System => ureq::Proxy::try_from_env(),
        ProxyMode::Manual => {
            let url = cfg.url.trim();
            if url.is_empty() {
                return Err(t(
                    "手動プロキシの URL が入力されていません",
                    "Manual proxy URL is not entered",
                )
                .to_string());
            }
            Some(ureq::Proxy::new(url).map_err(|e| {
                if is_en() {
                    format!("Invalid proxy URL format: {}", e)
                } else {
                    format!("プロキシ URL の形式が不正です: {}", e)
                }
            })?)
        }
    };

    let config = ureq::Agent::config_builder().proxy(proxy).build();
    Ok(config.into())
}

/// 現在のグローバルプロキシ設定で ureq::Agent を構築する
pub fn agent() -> Result<ureq::Agent, String> {
    let cfg = get_global_proxy_config();
    build_agent(&cfg)
}

/// UI 表示用に現在適用されるプロキシ状態を要約する
pub fn describe_effective_proxy(cfg: &ProxyConfig) -> String {
    match cfg.mode {
        ProxyMode::Direct => t(
            "直接接続（プロキシなし）",
            "Direct connection (no proxy)",
        )
        .to_string(),
        ProxyMode::Environment => match detect_env_proxy() {
            Some((key, val)) => {
                if is_en() {
                    format!("Using environment variable {}: {}", key, val)
                } else {
                    format!("環境変数 {} を使用: {}", key, val)
                }
            }
            None => t(
                "環境変数未設定のため直接接続",
                "Direct connection (no proxy env vars set)",
            )
            .to_string(),
        },
        ProxyMode::System => match ureq::Proxy::try_from_env() {
            Some(p) => {
                if is_en() {
                    format!("Detected from OS / env settings: {}", p.uri())
                } else {
                    format!("OS / 環境設定から検出: {}", p.uri())
                }
            }
            None => t(
                "OS / 環境設定にプロキシなし（直接接続）",
                "No OS / env proxy found (direct connection)",
            )
            .to_string(),
        },
        ProxyMode::Manual => {
            let url = cfg.url.trim();
            if url.is_empty() {
                t("プロキシ URL が未入力です", "Proxy URL is empty").to_string()
            } else {
                match ureq::Proxy::new(url) {
                    Ok(_) => {
                        if is_en() {
                            format!("Using manual proxy: {}", url)
                        } else {
                            format!("手動プロキシを使用: {}", url)
                        }
                    }
                    Err(e) => {
                        if is_en() {
                            format!("Invalid proxy URL: {}", e)
                        } else {
                            format!("プロキシ URL が不正です: {}", e)
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_agent_direct_and_manual() {
        let direct = ProxyConfig {
            mode: ProxyMode::Direct,
            url: String::new(),
            no_proxy: String::new(),
        };
        assert!(build_agent(&direct).is_ok());

        let manual_empty = ProxyConfig {
            mode: ProxyMode::Manual,
            url: String::new(),
            no_proxy: String::new(),
        };
        assert!(build_agent(&manual_empty).is_err());

        let manual_invalid = ProxyConfig {
            mode: ProxyMode::Manual,
            url: "not a valid url".to_string(),
            no_proxy: String::new(),
        };
        assert!(build_agent(&manual_invalid).is_err());

        let manual_valid = ProxyConfig {
            mode: ProxyMode::Manual,
            url: "http://127.0.0.1:8080".to_string(),
            no_proxy: String::new(),
        };
        assert!(build_agent(&manual_valid).is_ok());

        let env_cfg = ProxyConfig::default();
        assert_eq!(env_cfg.mode, ProxyMode::Environment);
        assert!(build_agent(&env_cfg).is_ok());
    }
}
