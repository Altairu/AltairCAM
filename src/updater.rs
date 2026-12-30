//! GitHub Releases を使った自動更新機能

use semver::Version;
use serde::Deserialize;
use std::env;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const GITHUB_API_LATEST: &str = "https://api.github.com/repos/Altairu/AltairCAM/releases/latest";
const GITHUB_RELEASES_ATOM: &str = "https://github.com/Altairu/AltairCAM/releases.atom";
const GITHUB_RELEASES_BASE: &str = "https://github.com/Altairu/AltairCAM/releases";
const WINDOWS_ASSET_NAME: &str = "AltairCAM-windows-x86_64.exe";
const WINDOWS_CLI_ZIP_NAME: &str = "altaircam-cli-windows-x86_64.zip";
#[allow(dead_code)]
const LINUX_APPIMAGE_ASSET_NAME: &str = "AltairCAM-linux-x86_64.AppImage";
#[allow(dead_code)]
const LINUX_DEB_ASSET_NAME: &str = "AltairCAM-linux-x86_64.deb";

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq)]
enum LinuxInstallKind {
    AppImage(PathBuf),
    Deb,
    Standalone,
}

#[cfg(target_os = "linux")]
fn detect_linux_install_kind() -> LinuxInstallKind {
    if let Ok(appimage) = env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() {
            return LinuxInstallKind::AppImage(PathBuf::from(trimmed));
        }
    }
    if let Ok(exe) = env::current_exe() {
        if exe.starts_with("/usr/bin") || exe.starts_with("/usr/local/bin") {
            return LinuxInstallKind::Deb;
        }
        if let Ok(status) = Command::new("dpkg").args(["-S", &exe.to_string_lossy()]).output() {
            if status.status.success() {
                return LinuxInstallKind::Deb;
            }
        }
    }
    LinuxInstallKind::Standalone
}

/// 現在の OS と実行形態に対応するダウンロードアセット名を返す
fn target_asset_name() -> Option<&'static str> {
    #[cfg(target_os = "windows")]
    {
        Some(WINDOWS_ASSET_NAME)
    }
    #[cfg(target_os = "linux")]
    {
        match detect_linux_install_kind() {
            LinuxInstallKind::AppImage(_) => Some(LINUX_APPIMAGE_ASSET_NAME),
            LinuxInstallKind::Deb => Some(LINUX_DEB_ASSET_NAME),
            LinuxInstallKind::Standalone => None,
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub html_url: String,
    pub exe_download_url: Option<String>,
    pub asset_size: u64,
}

/// アップデート処理の現在の工程
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStage {
    Connecting,
    Downloading,
    Verifying,
    Replacing,
    InstallingCli,
    Restarting,
}

/// アップデート進行状況
#[derive(Debug, Clone)]
pub struct UpdateProgress {
    pub stage: UpdateStage,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: f64,
}

impl UpdateProgress {
    /// 全体の進捗率 (0.0 - 1.0) を返す。不定のときは None
    pub fn fraction(&self) -> Option<f32> {
        match self.stage {
            UpdateStage::Connecting => None,
            UpdateStage::Downloading => {
                let total = self.total_bytes?;
                if total == 0 {
                    return None;
                }
                let ratio = (self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0);
                Some((ratio * 0.90) as f32)
            }
            UpdateStage::Verifying => Some(0.92),
            UpdateStage::Replacing => Some(0.95),
            UpdateStage::InstallingCli => Some(0.98),
            UpdateStage::Restarting => Some(1.0),
        }
    }
}

/// バイト数を B / KB / MB 単位の文字列に整形する
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{} B", bytes)
    }
}

/// 起動時に前回のアップデートで残った .old ファイルを削除する
pub fn cleanup_old_executable() {
    #[cfg(target_os = "linux")]
    if let Ok(appimage) = env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() {
            let old_path = PathBuf::from(format!("{}.old", trimmed));
            if old_path.exists() {
                let _ = fs::remove_file(&old_path);
            }
            return;
        }
    }
    if let Ok(exe_path) = env::current_exe() {
        let mut old_path = exe_path.clone();
        if let Some(name) = exe_path.file_name().and_then(|n| n.to_str()) {
            old_path.set_file_name(format!("{}.old", name));
            if old_path.exists() {
                let _ = fs::remove_file(&old_path);
            }
        }
    }
}

/// 最新バージョンを確認する
pub fn check_for_updates() -> Result<Option<UpdateInfo>, String> {
    let current_str = env!("APP_VERSION");
    let current_ver = Version::parse(current_str)
        .map_err(|e| format!("現在のバージョン解析エラー: {}", e))?;

    match fetch_latest_from_api(current_str, &current_ver) {
        Ok(info) => Ok(info),
        Err(api_err) => match fetch_latest_from_atom(current_str, &current_ver) {
            Ok(info) => Ok(info),
            Err(atom_err) => Err(format!(
                "最新バージョンの確認に失敗しました（GitHub API: {} / Atomフィード: {}）",
                api_err, atom_err
            )),
        },
    }
}

/// GitHub API から最新リリース情報を取得する
fn fetch_latest_from_api(current_str: &str, current_ver: &Version) -> Result<Option<UpdateInfo>, String> {
    let agent = altair_cam::http_client::agent()?;
    let mut response = agent
        .get(GITHUB_API_LATEST)
        .header("User-Agent", &format!("AltairCAM/{}", current_str))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHubへの接続に失敗しました: {}", e))?;

    let release: GitHubRelease = response
        .body_mut()
        .read_json()
        .map_err(|e| format!("リリース情報の解析に失敗しました: {}", e))?;

    let latest_ver = parse_app_tag_version(&release.tag_name)
        .ok_or_else(|| format!("最新バージョン番号({})の解析に失敗しました", release.tag_name))?;

    if latest_ver <= *current_ver {
        return Ok(None);
    }

    // 実行環境に対応するアセットを探す
    let target_name = target_asset_name();
    let matched_asset = target_name.and_then(|name| {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
    });
    let matched_asset = matched_asset.or_else(|| {
        if cfg!(target_os = "windows") {
            release.assets.iter().find(|a| {
                let lower = a.name.to_lowercase();
                lower.ends_with(".exe") && !lower.contains("cli")
            })
        } else {
            None
        }
    });

    Ok(Some(UpdateInfo {
        current_version: current_str.to_string(),
        latest_version: latest_ver.to_string(),
        release_notes: release.body.unwrap_or_default(),
        html_url: release.html_url,
        exe_download_url: matched_asset.map(|a| a.browser_download_url.clone()),
        asset_size: matched_asset.map(|a| a.size).unwrap_or(0),
    }))
}

/// GitHub Releases の Atom フィードから最新リリース情報を取得する（レート制限回避用フォールバック）
fn fetch_latest_from_atom(current_str: &str, current_ver: &Version) -> Result<Option<UpdateInfo>, String> {
    let agent = altair_cam::http_client::agent()?;
    let mut response = agent
        .get(GITHUB_RELEASES_ATOM)
        .header("User-Agent", &format!("AltairCAM/{}", current_str))
        .header("Accept", "application/atom+xml, application/xml, text/xml")
        .call()
        .map_err(|e| format!("Atomフィードへの接続に失敗しました: {}", e))?;

    let xml = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Atomフィードの読み取りに失敗しました: {}", e))?;

    let (tag_name, latest_ver) = parse_latest_tag_from_atom(&xml)
        .ok_or_else(|| "Atomフィードから有効なバージョンタグが見つかりませんでした".to_string())?;

    Ok(build_update_info_from_tag(
        current_str,
        current_ver,
        &tag_name,
        &latest_ver,
    ))
}

/// タグ名が対象アプリ（AltairCAM）のバージョン形式かを判定し、Version を返す
fn parse_app_tag_version(tag: &str) -> Option<Version> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ver_str = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
    if !ver_str.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Version::parse(ver_str).ok()
}

/// releases.atom の XML から対象アプリの最新タグ名とバージョンを抽出する
fn parse_latest_tag_from_atom(xml: &str) -> Option<(String, Version)> {
    let mut best: Option<(String, Version)> = None;

    for entry in xml.split("<entry>").skip(1) {
        let entry_end = entry.find("</entry>").unwrap_or(entry.len());
        let entry_body = &entry[..entry_end];

        let tag_opt = extract_tag_from_release_link(entry_body)
            .or_else(|| extract_tag_from_id(entry_body));

        if let Some(tag) = tag_opt {
            if let Some(ver) = parse_app_tag_version(&tag) {
                if best.as_ref().is_none_or(|(_, best_ver)| ver > *best_ver) {
                    best = Some((tag, ver));
                }
            }
        }
    }

    best
}

/// エントリ内の releases/tag/<TAG> リンクからタグ名を抽出する
fn extract_tag_from_release_link(entry: &str) -> Option<String> {
    let marker = "releases/tag/";
    let start = entry.find(marker)? + marker.len();
    let rest = &entry[start..];
    let end = rest
        .find(['"', '\'', '<', '>', '&', ' ', '\r', '\n'])
        .unwrap_or(rest.len());
    let tag = rest[..end].trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

/// エントリ内の <id>...</id> から末尾のタグ名を抽出する
fn extract_tag_from_id(entry: &str) -> Option<String> {
    let start = entry.find("<id>")? + "<id>".len();
    let rest = &entry[start..];
    let end = rest.find("</id>")?;
    let id_text = rest[..end].trim();
    let tag = id_text.rsplit('/').next()?.trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

/// タグ名とバージョンからフォールバック用の UpdateInfo を組み立てる
fn build_update_info_from_tag(
    current_str: &str,
    current_ver: &Version,
    tag_name: &str,
    latest_ver: &Version,
) -> Option<UpdateInfo> {
    if *latest_ver <= *current_ver {
        return None;
    }

    Some(UpdateInfo {
        current_version: current_str.to_string(),
        latest_version: latest_ver.to_string(),
        release_notes: "GitHub APIの制限によりリリースノートを取得できませんでした。詳細はリリースページをご確認ください。".to_string(),
        html_url: format!("{}/tag/{}", GITHUB_RELEASES_BASE, tag_name),
        exe_download_url: target_asset_name().map(|asset| {
            format!(
                "{}/download/{}/{}",
                GITHUB_RELEASES_BASE, tag_name, asset
            )
        }),
        asset_size: 0,
    })
}

/// 更新をダウンロードして実行ファイルを差し替え、再起動する
#[allow(dead_code)]
pub fn download_and_install_update(download_url: &str) -> Result<(), String> {
    download_and_install_update_with_progress(download_url, 0, |_| {})
}

/// 進捗コールバック付きで更新をダウンロードして実行ファイルを差し替え、再起動する
pub fn download_and_install_update_with_progress<F>(
    download_url: &str,
    expected_size: u64,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(UpdateProgress),
{
    let current_exe = env::current_exe()
        .map_err(|e| format!("実行ファイルパスの取得に失敗しました: {}", e))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "実行ディレクトリの取得に失敗しました".to_string())?;
    let exe_name = current_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "実行ファイル名の取得に失敗しました".to_string())?;

    let temp_new_path: PathBuf = env::temp_dir().join(format!("altaircam_update_{}.exe", std::process::id()));
    let backup_old_path: PathBuf = exe_dir.join(format!("{}.old", exe_name));

    on_progress(UpdateProgress {
        stage: UpdateStage::Connecting,
        downloaded_bytes: 0,
        total_bytes: if expected_size > 0 { Some(expected_size) } else { None },
        speed_bytes_per_sec: 0.0,
    });

    // 新しいバイナリをダウンロード
    let agent = altair_cam::http_client::agent()?;
    let mut response = agent
        .get(download_url)
        .header("User-Agent", &format!("AltairCAM/{}", env!("APP_VERSION")))
        .call()
        .map_err(|e| format!("更新ファイルのダウンロードに失敗しました: {}", e))?;

    let content_length = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0);
    let total_bytes = content_length.or(if expected_size > 0 {
        Some(expected_size)
    } else {
        None
    });

    const MAX_BYTES: usize = 200 * 1024 * 1024; // 上限200MB
    let mut bytes = match total_bytes {
        Some(total) => Vec::with_capacity((total as usize).min(MAX_BYTES)),
        None => Vec::new(),
    };
    let mut buf = [0u8; 64 * 1024];
    let mut reader = response.body_mut().as_reader().take(MAX_BYTES as u64);
    let started = Instant::now();
    let mut last_notify = Instant::now();

    on_progress(UpdateProgress {
        stage: UpdateStage::Downloading,
        downloaded_bytes: 0,
        total_bytes,
        speed_bytes_per_sec: 0.0,
    });

    loop {
        let read_len = reader
            .read(&mut buf)
            .map_err(|e| format!("ダウンロードデータの読み取りに失敗しました: {}", e))?;
        if read_len == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..read_len]);
        let downloaded = bytes.len() as u64;
        if last_notify.elapsed() >= Duration::from_millis(50) {
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            on_progress(UpdateProgress {
                stage: UpdateStage::Downloading,
                downloaded_bytes: downloaded,
                total_bytes,
                speed_bytes_per_sec: downloaded as f64 / elapsed,
            });
            last_notify = Instant::now();
        }
    }

    let final_downloaded = bytes.len() as u64;
    let total_elapsed = started.elapsed().as_secs_f64().max(0.001);
    on_progress(UpdateProgress {
        stage: UpdateStage::Downloading,
        downloaded_bytes: final_downloaded,
        total_bytes: total_bytes.or(Some(final_downloaded)),
        speed_bytes_per_sec: final_downloaded as f64 / total_elapsed,
    });

    on_progress(UpdateProgress {
        stage: UpdateStage::Verifying,
        downloaded_bytes: final_downloaded,
        total_bytes: total_bytes.or(Some(final_downloaded)),
        speed_bytes_per_sec: 0.0,
    });

    if bytes.is_empty() {
        return Err("ダウンロードされたファイルが空です".to_string());
    }
    #[cfg(target_os = "windows")]
    if !bytes.starts_with(b"MZ") {
        return Err("ダウンロードされたファイルが有効なWindows実行ファイルではありません".to_string());
    }

    #[cfg(target_os = "linux")]
    {
        return install_update_linux(
            &bytes,
            final_downloaded,
            total_bytes,
            &current_exe,
            &mut on_progress,
        );
    }

    #[cfg(not(target_os = "linux"))]
    {
        fs::write(&temp_new_path, &bytes)
            .map_err(|e| format!("一時ファイルの書き込みに失敗しました: {}", e))?;

        if backup_old_path.exists() {
            let _ = fs::remove_file(&backup_old_path);
        }

        on_progress(UpdateProgress {
            stage: UpdateStage::Replacing,
            downloaded_bytes: final_downloaded,
            total_bytes: total_bytes.or(Some(final_downloaded)),
            speed_bytes_per_sec: 0.0,
        });

        // 実行中のexeをリネームし、新しいexeを配置
        match fs::rename(&current_exe, &backup_old_path) {
            Ok(()) => {
                // temp_dir と exe_dir が別ドライブの場合に備えて copy + remove を使用
                if let Err(e) = fs::copy(&temp_new_path, &current_exe) {
                    let _ = fs::rename(&backup_old_path, &current_exe);
                    let _ = fs::remove_file(&temp_new_path);
                    return Err(format!("新しい実行ファイルの配置に失敗しました: {}", e));
                }
                let _ = fs::remove_file(&temp_new_path);

                // 同梱 CLI (altaircam-cli.exe) もベストエフォートで配置する
                #[cfg(target_os = "windows")]
                {
                    on_progress(UpdateProgress {
                        stage: UpdateStage::InstallingCli,
                        downloaded_bytes: final_downloaded,
                        total_bytes: total_bytes.or(Some(final_downloaded)),
                        speed_bytes_per_sec: 0.0,
                    });
                    try_install_cli_companion(download_url, exe_dir);
                }

                on_progress(UpdateProgress {
                    stage: UpdateStage::Restarting,
                    downloaded_bytes: final_downloaded,
                    total_bytes: total_bytes.or(Some(final_downloaded)),
                    speed_bytes_per_sec: 0.0,
                });

                // 新しいプロセスを起動して現在プロセスを終了
                Command::new(&current_exe)
                    .spawn()
                    .map_err(|e| format!("再起動に失敗しました: {}", e))?;

                std::process::exit(0);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && cfg!(target_os = "windows") => {
                // Program Files 等で権限が必要な場合は管理者権限昇格で差し替える
                install_elevated_windows(&temp_new_path, &current_exe)?;
                std::process::exit(0);
            }
            Err(e) => {
                let _ = fs::remove_file(&temp_new_path);
                return Err(format!("既存ファイルの退避に失敗しました（権限を確認してください）: {}", e));
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn install_update_linux<F>(
    bytes: &[u8],
    final_downloaded: u64,
    total_bytes: Option<u64>,
    current_exe: &std::path::Path,
    on_progress: &mut F,
) -> Result<(), String>
where
    F: FnMut(UpdateProgress),
{
    use std::os::unix::fs::PermissionsExt;

    match detect_linux_install_kind() {
        LinuxInstallKind::AppImage(appimage_path) => {
            if !bytes.starts_with(b"\x7fELF") {
                return Err("ダウンロードされたファイルが有効な AppImage (ELF) ではありません".to_string());
            }
            let temp_new = env::temp_dir().join(format!("altaircam_update_{}.AppImage", std::process::id()));
            fs::write(&temp_new, bytes)
                .map_err(|e| format!("一時ファイルの書き込みに失敗しました: {}", e))?;
            let mut perms = fs::metadata(&temp_new)
                .map_err(|e| format!("一時ファイルの権限取得に失敗しました: {}", e))?
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&temp_new, perms)
                .map_err(|e| format!("実行権限の付与に失敗しました: {}", e))?;

            on_progress(UpdateProgress {
                stage: UpdateStage::Replacing,
                downloaded_bytes: final_downloaded,
                total_bytes: total_bytes.or(Some(final_downloaded)),
                speed_bytes_per_sec: 0.0,
            });

            let backup_old = PathBuf::from(format!("{}.old", appimage_path.display()));
            if backup_old.exists() {
                let _ = fs::remove_file(&backup_old);
            }
            fs::rename(&appimage_path, &backup_old)
                .map_err(|e| format!("既存 AppImage の退避に失敗しました: {}", e))?;
            if let Err(e) = fs::copy(&temp_new, &appimage_path) {
                let _ = fs::rename(&backup_old, &appimage_path);
                let _ = fs::remove_file(&temp_new);
                return Err(format!("新しい AppImage の配置に失敗しました: {}", e));
            }
            let _ = fs::remove_file(&temp_new);

            let mut dst_perms = fs::metadata(&appimage_path)
                .map_err(|e| format!("AppImage の権限取得に失敗しました: {}", e))?
                .permissions();
            dst_perms.set_mode(0o755);
            let _ = fs::set_permissions(&appimage_path, dst_perms);

            on_progress(UpdateProgress {
                stage: UpdateStage::Restarting,
                downloaded_bytes: final_downloaded,
                total_bytes: total_bytes.or(Some(final_downloaded)),
                speed_bytes_per_sec: 0.0,
            });

            Command::new(&appimage_path)
                .spawn()
                .map_err(|e| format!("再起動に失敗しました: {}", e))?;
            std::process::exit(0);
        }
        LinuxInstallKind::Deb => {
            if !bytes.starts_with(b"!<arch>\n") {
                return Err("ダウンロードされたファイルが有効な .deb パッケージではありません".to_string());
            }
            let temp_deb = env::temp_dir().join(format!("altaircam_update_{}.deb", std::process::id()));
            fs::write(&temp_deb, bytes)
                .map_err(|e| format!("一時 .deb ファイルの書き込みに失敗しました: {}", e))?;

            on_progress(UpdateProgress {
                stage: UpdateStage::Replacing,
                downloaded_bytes: final_downloaded,
                total_bytes: total_bytes.or(Some(final_downloaded)),
                speed_bytes_per_sec: 0.0,
            });

            let status = Command::new("pkexec")
                .args(["apt-get", "install", "-y", &temp_deb.to_string_lossy()])
                .status()
                .map_err(|e| {
                    format!(
                        "pkexec の起動に失敗しました ({})。手動で実行してください: sudo apt install {}",
                        e,
                        temp_deb.display()
                    )
                })?;

            if !status.success() {
                return Err(format!(
                    ".deb パッケージの更新がキャンセルまたは失敗しました。手動で実行してください: sudo apt install {}",
                    temp_deb.display()
                ));
            }
            let _ = fs::remove_file(&temp_deb);

            on_progress(UpdateProgress {
                stage: UpdateStage::Restarting,
                downloaded_bytes: final_downloaded,
                total_bytes: total_bytes.or(Some(final_downloaded)),
                speed_bytes_per_sec: 0.0,
            });

            Command::new(current_exe)
                .spawn()
                .map_err(|e| format!("再起動に失敗しました: {}", e))?;
            std::process::exit(0);
        }
        LinuxInstallKind::Standalone => {
            Err("この実行形態では自動更新に対応していません。リリースページから最新版をダウンロードしてください。".to_string())
        }
    }
}

#[cfg(target_os = "windows")]
fn install_elevated_windows(temp_new_path: &std::path::Path, current_exe: &std::path::Path) -> Result<(), String> {
    let pid = std::process::id();
    let src = temp_new_path.to_string_lossy().replace('\'', "''");
    let dst = current_exe.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         Start-Sleep -Milliseconds 300; \
         Copy-Item -LiteralPath '{src}' -Destination '{dst}' -Force; \
         Remove-Item -LiteralPath '{src}' -Force -ErrorAction SilentlyContinue; \
         Start-Process -FilePath '{dst}'"
    );
    let escaped_script = ps_script.replace('"', "\\\"");
    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &format!(
                "Start-Process powershell -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile -ExecutionPolicy Bypass -Command \"{escaped_script}\"'"
            ),
        ])
        .status()
        .map_err(|e| format!("管理者権限での更新起動に失敗しました: {}", e))?;

    if !status.success() {
        let _ = fs::remove_file(temp_new_path);
        return Err("管理者権限の昇格がキャンセルされたか失敗しました".to_string());
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn install_elevated_windows(_temp_new_path: &std::path::Path, _current_exe: &std::path::Path) -> Result<(), String> {
    Err("権限が不足しています".to_string())
}

/// 同じリリースの altaircam-cli-windows-x86_64.zip を取得して実行フォルダへ展開する（失敗しても本体更新は止めない）
pub fn derive_cli_zip_url(exe_download_url: &str) -> Option<String> {
    let idx = exe_download_url.rfind('/')?;
    Some(format!("{}/{}", &exe_download_url[..idx], WINDOWS_CLI_ZIP_NAME))
}

#[cfg(target_os = "windows")]
fn try_install_cli_companion(exe_download_url: &str, exe_dir: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let Some(zip_url) = derive_cli_zip_url(exe_download_url) else {
        return;
    };
    let Ok(agent) = altair_cam::http_client::agent() else {
        return;
    };
    let Ok(mut resp) = agent
        .get(&zip_url)
        .header("User-Agent", &format!("AltairCAM/{}", env!("APP_VERSION")))
        .call()
    else {
        return;
    };
    let mut bytes = Vec::new();
    if resp.body_mut().as_reader().take(50 * 1024 * 1024).read_to_end(&mut bytes).is_err() || bytes.is_empty() {
        return;
    }
    let temp_zip = env::temp_dir().join(format!("altaircam_cli_{}.zip", std::process::id()));
    if fs::write(&temp_zip, &bytes).is_err() {
        return;
    }
    let src = temp_zip.to_string_lossy().replace('\'', "''");
    let dst = exe_dir.to_string_lossy().replace('\'', "''");
    let ps_cmd = format!(
        "Expand-Archive -LiteralPath '{src}' -DestinationPath '{dst}' -Force"
    );
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = fs::remove_file(&temp_zip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_github_api_fetch() {
        // 実際にGitHub APIへ接続してパースがエラーにならないか確認
        let res = check_for_updates();
        println!("check_for_updates result: {:?}", res);
        assert!(res.is_ok(), "GitHub API チェックがエラーになりました: {:?}", res);
    }

    #[test]
    fn test_derive_cli_zip_url() {
        let exe = "https://github.com/Altairu/AltairCAM/releases/download/v2.2.2/AltairCAM-windows-x86_64.exe";
        assert_eq!(
            derive_cli_zip_url(exe),
            Some("https://github.com/Altairu/AltairCAM/releases/download/v2.2.2/altaircam-cli-windows-x86_64.zip".to_string())
        );
    }

    #[test]
    fn test_github_asset_download_header() {
        let url = "https://github.com/Altairu/AltairCAM/releases/download/v2.0.2/AltairCAM-windows-x86_64.exe";
        let mut response = ureq::get(url)
            .header("User-Agent", &format!("AltairCAM/{}", env!("APP_VERSION")))
            .call()
            .expect("v2.0.2 アセットへの接続に失敗");
        let mut buf = [0u8; 64];
        let n = response
            .body_mut()
            .as_reader()
            .read(&mut buf)
            .expect("ヘッダー読み取りに失敗");
        assert!(n >= 2, "読み取りサイズが不足: {}", n);
        assert_eq!(&buf[0..2], b"MZ", "PEヘッダー(MZ)ではありません: {:?}", &buf[0..n]);
    }

    #[test]
    fn test_parse_latest_tag_from_atom_basic() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/12345/v2.0.10</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/v2.0.10"/>
    <title>v2.0.10</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v2.0.12</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/v2.0.12"/>
    <title>v2.0.12</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v2.0.11</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/v2.0.11"/>
    <title>v2.0.11</title>
  </entry>
</feed>"#;

        let parsed = parse_latest_tag_from_atom(xml);
        assert_eq!(parsed, Some(("v2.0.12".to_string(), Version::new(2, 0, 12))));
    }

    #[test]
    fn test_parse_latest_tag_from_atom_ignores_other_app_tags() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/12345/mobile-v9.9.9</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/mobile-v9.9.9"/>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/android-v3.0.0</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/android-v3.0.0"/>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v2.0.11</id>
    <link rel="alternate" type="text/html" href="https://github.com/Altairu/AltairCAM/releases/tag/v2.0.11"/>
  </entry>
</feed>"#;

        let parsed = parse_latest_tag_from_atom(xml);
        assert_eq!(parsed, Some(("v2.0.11".to_string(), Version::new(2, 0, 11))));
    }

    #[test]
    fn test_parse_latest_tag_from_atom_id_fallback() {
        let xml = r#"<feed><entry><id>tag:github.com,2008:Repository/12345/v2.1.0</id></entry></feed>"#;
        let parsed = parse_latest_tag_from_atom(xml);
        assert_eq!(parsed, Some(("v2.1.0".to_string(), Version::new(2, 1, 0))));
    }

    #[test]
    fn test_build_update_info_from_tag_version_comparison() {
        let current = Version::new(2, 0, 11);

        // 新しいバージョンの場合は UpdateInfo が組み立てられる
        let newer = build_update_info_from_tag("2.0.11", &current, "v2.0.12", &Version::new(2, 0, 12))
            .expect("新しいバージョンは Some を返すはず");
        assert_eq!(newer.current_version, "2.0.11");
        assert_eq!(newer.latest_version, "2.0.12");
        assert_eq!(
            newer.html_url,
            "https://github.com/Altairu/AltairCAM/releases/tag/v2.0.12"
        );
        assert_eq!(
            newer.exe_download_url.as_deref(),
            Some("https://github.com/Altairu/AltairCAM/releases/download/v2.0.12/AltairCAM-windows-x86_64.exe")
        );

        // 同じバージョンや古いバージョンの場合は None
        assert!(build_update_info_from_tag("2.0.11", &current, "v2.0.11", &Version::new(2, 0, 11)).is_none());
        assert!(build_update_info_from_tag("2.0.11", &current, "v2.0.10", &Version::new(2, 0, 10)).is_none());
    }

    #[test]
    fn test_format_bytes_and_progress_fraction() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10.0 MB");

        let p_conn = UpdateProgress {
            stage: UpdateStage::Connecting,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bytes_per_sec: 0.0,
        };
        assert_eq!(p_conn.fraction(), None);

        let p_dl = UpdateProgress {
            stage: UpdateStage::Downloading,
            downloaded_bytes: 50,
            total_bytes: Some(100),
            speed_bytes_per_sec: 10.0,
        };
        assert!((p_dl.fraction().unwrap() - 0.45).abs() < 1e-4);

        let p_restart = UpdateProgress {
            stage: UpdateStage::Restarting,
            downloaded_bytes: 100,
            total_bytes: Some(100),
            speed_bytes_per_sec: 0.0,
        };
        assert_eq!(p_restart.fraction(), Some(1.0));
    }
}
