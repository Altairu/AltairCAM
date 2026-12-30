pub mod app;
pub mod chat_panel;
pub mod dialogs;
pub mod preview_2d;
pub mod preview_3d;
pub mod simulator;
pub mod splash;

use std::sync::Arc;

use eframe::egui;

use crate::config::{AppIconMode, ThemeMode};

/// テーマに応じた Visuals と角丸スタイルを適用する
pub fn apply_theme(ctx: &egui::Context, theme: ThemeMode) {
    let mut visuals = match theme {
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::Dark => egui::Visuals::dark(),
    };
    visuals.window_corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(3);
    ctx.set_visuals(visuals);
}

/// 指定された表示スタイルのウィンドウアイコンを読み込む
pub fn load_window_icon(mode: AppIconMode) -> Option<egui::IconData> {
    let bytes: &[u8] = match mode {
        AppIconMode::Standard => include_bytes!("../../AltairCAM.ico"),
        AppIconMode::Character => include_bytes!("../../docs/assets/media/mascot.png"),
    };
    let mut img = image::load_from_memory(bytes).ok()?;
    if mode == AppIconMode::Character && (img.width() > 256 || img.height() > 256) {
        img = img.resize(256, 256, image::imageops::FilterType::Lanczos3);
    }
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

/// 実行中のウィンドウおよびタスクバーアイコンを切り替える
pub fn apply_window_icon(ctx: &egui::Context, mode: AppIconMode) {
    if let Some(icon) = load_window_icon(mode) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(icon))));
    }
}

/// デスクトップに AltairCAM のショートカットを作成する
pub fn create_desktop_shortcut() -> Result<std::path::PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let exe_path = std::env::current_exe()
            .map_err(|e| format!("実行ファイルパスの取得に失敗しました: {}", e))?;
        let work_dir = exe_path
            .parent()
            .ok_or_else(|| "実行ディレクトリの取得に失敗しました".to_string())?;

        let target_escaped = exe_path.to_string_lossy().replace('\'', "''");
        let work_dir_escaped = work_dir.to_string_lossy().replace('\'', "''");
        let ps_script = format!(
            "$desktop = [Environment]::GetFolderPath('Desktop'); \
             $lnk = Join-Path $desktop 'AltairCAM.lnk'; \
             $shell = New-Object -ComObject WScript.Shell; \
             $sc = $shell.CreateShortcut($lnk); \
             $sc.TargetPath = '{target}'; \
             $sc.WorkingDirectory = '{work_dir}'; \
             $sc.IconLocation = '{target},0'; \
             $sc.Description = 'AltairCAM - PCB CNC CAM Software'; \
             $sc.Save(); \
             Write-Output $lnk",
            target = target_escaped,
            work_dir = work_dir_escaped
        );

        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &ps_script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("PowerShell の起動に失敗しました: {}", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!("ショートカットの作成に失敗しました: {}", stderr));
        }

        let created = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if created.is_empty() {
            return Err("ショートカットの保存先を取得できませんでした".to_string());
        }
        Ok(std::path::PathBuf::from(created))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("デスクトップショートカットの作成は Windows のみ対応しています".to_string())
    }
}
