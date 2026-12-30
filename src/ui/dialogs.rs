//! ヘルプ、ライセンス・権利情報、問題報告、バージョン情報ダイアログ

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use eframe::egui;

use altair_cam::i18n::{is_en, t};
use crate::config::{AppProjectConfig, ProxyMode};
use crate::updater::{format_bytes, UpdateInfo, UpdateProgress, UpdateStage};

/// 公式ホームページの URL
pub const HOMEPAGE_URL: &str = "https://altairu.github.io/AltairCAM/";
pub const HOMEPAGE_EN_URL: &str = "https://altairu.github.io/AltairCAM/en/";

/// 現在の表示言語に応じた公式ホームページ URL を返す
pub fn homepage_url() -> &'static str {
    if is_en() {
        HOMEPAGE_EN_URL
    } else {
        HOMEPAGE_URL
    }
}

/// GitHub リポジトリおよび Issues の URL
pub const GITHUB_REPO_URL: &str = "https://github.com/Altairu/AltairCAM";
pub const GITHUB_ISSUES_URL: &str = "https://github.com/Altairu/AltairCAM/issues";
const GITHUB_NEW_ISSUE_URL: &str = "https://github.com/Altairu/AltairCAM/issues/new";

/// ビルド時に埋め込むライセンスと帰属表示ドキュメント
const LICENSE_TEXT: &str = include_str!("../../LICENSE");
const ATTRIBUTION_TEXT: &str = include_str!("../../ATTRIBUTION.md");

/// ヘルプダイアログのタブ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTab {
    BasicUsage,
    Parameters,
    FileFormat,
    AiAndMcp,
}

/// ライセンス・権利情報ダイアログのタブ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseTab {
    AltairCam,
    Attribution,
    ThirdParty,
}

/// 問題報告の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    Bug,
    Feature,
    Question,
}

impl IssueKind {
    fn label(self) -> &'static str {
        match self {
            Self::Bug => t("バグ報告", "Bug Report"),
            Self::Feature => t("機能要望", "Feature Request"),
            Self::Question => t("質問・その他", "Question / Other"),
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Bug => "[Bug] ",
            Self::Feature => "[Feature] ",
            Self::Question => "[Question] ",
        }
    }
}

/// 問題報告ダイアログの状態
pub struct IssueReportState {
    pub open: bool,
    pub kind: IssueKind,
    pub title: String,
    pub description: String,
    pub include_env_and_logs: bool,
    pub include_screenshot: bool,
    pub screenshot_image: Option<Arc<egui::ColorImage>>,
    pub screenshot_texture: Option<egui::TextureHandle>,
    pub screenshot_slot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    pub pending_capture: bool,
    pub waiting_capture_frames: u8,
    pub status_message: Option<String>,
}

impl Default for IssueReportState {
    fn default() -> Self {
        Self {
            open: false,
            kind: IssueKind::Bug,
            title: String::new(),
            description: String::new(),
            include_env_and_logs: true,
            include_screenshot: true,
            screenshot_image: None,
            screenshot_texture: None,
            screenshot_slot: Arc::new(Mutex::new(None)),
            pending_capture: false,
            waiting_capture_frames: 0,
            status_message: None,
        }
    }
}

impl IssueReportState {
    /// ダイアログを開くと同時に現在の画面のスクリーンショットを撮影予約する
    pub fn open_with_capture(&mut self, ctx: &egui::Context) {
        self.open = true;
        self.pending_capture = true;
        self.status_message = None;
        ctx.request_repaint();
    }

    /// 現在の画面のスクリーンショットを再撮影する
    pub fn request_recapture(&mut self, ctx: &egui::Context) {
        self.pending_capture = true;
        ctx.request_repaint();
    }
}

/// ダイアログ群の表示状態
pub struct DialogsState {
    pub show_help: bool,
    pub help_tab: HelpTab,
    pub show_license: bool,
    pub license_tab: LicenseTab,
    pub show_about: bool,
    pub show_proxy_settings: bool,
    pub issue_report: IssueReportState,
}

impl Default for DialogsState {
    fn default() -> Self {
        Self {
            show_help: false,
            help_tab: HelpTab::BasicUsage,
            show_license: false,
            license_tab: LicenseTab::AltairCam,
            show_about: false,
            show_proxy_settings: false,
            issue_report: IssueReportState::default(),
        }
    }
}

/// RFC 3986 に基づく URL クエリ用パーセントエンコード
fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push_str("%20"),
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", byte));
            }
        }
    }
    out
}

/// egui::ColorImage を非乗算 RGBA バイト列へ変換する
fn color_image_to_rgba_bytes(img: &egui::ColorImage) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
    for c in &img.pixels {
        bytes.extend_from_slice(&c.to_srgba_unmultiplied());
    }
    bytes
}

/// スクリーンショット画像を OS クリップボードへコピーする
fn copy_image_to_clipboard(img: &egui::ColorImage) -> Result<(), String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("クリップボードの初期化に失敗: {}", e))?;
    let rgba = color_image_to_rgba_bytes(img);
    let data = arboard::ImageData {
        width: img.width(),
        height: img.height(),
        bytes: Cow::Owned(rgba),
    };
    clipboard
        .set_image(data)
        .map_err(|e| format!("画像のクリップボードコピーに失敗: {}", e))
}

/// 画像ファイルを読み込んで egui::ColorImage に変換する
fn load_color_image_from_path(path: &std::path::Path) -> Result<egui::ColorImage, String> {
    let dyn_img =
        image::open(path).map_err(|e| format!("画像ファイルの読み込みに失敗しました: {}", e))?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// egui::ColorImage を PNG ファイルとして保存する
fn save_color_image_to_png(
    img: &egui::ColorImage,
    path: &std::path::Path,
) -> Result<(), String> {
    let rgba = color_image_to_rgba_bytes(img);
    image::save_buffer(
        path,
        &rgba,
        img.width() as u32,
        img.height() as u32,
        image::ColorType::Rgba8,
    )
    .map_err(|e| format!("PNG ファイルの保存に失敗しました: {}", e))
}

/// 問題報告用の Markdown 本文を組み立てる
fn build_issue_body(
    state: &IssueReportState,
    config: &AppProjectConfig,
    logs: &[String],
    max_log_lines: usize,
) -> String {
    let mut body = String::new();

    body.push_str(&format!("### 種類\n{}\n\n", state.kind.label()));
    body.push_str("### 詳細・再現手順\n");
    if state.description.trim().is_empty() {
        body.push_str("（ここに問題の内容や再現手順を記入してください）\n\n");
    } else {
        body.push_str(state.description.trim());
        body.push_str("\n\n");
    }

    if state.include_screenshot && state.screenshot_image.is_some() {
        body.push_str("### スクリーンショット\n");
        body.push_str("（クリップボードにスクリーンショット画像をコピー済みです。この下に `Ctrl + V` で貼り付けてください）\n\n");
    }

    if state.include_env_and_logs {
        body.push_str("### 環境情報\n");
        body.push_str(&format!("- AltairCAM: v{}\n", env!("APP_VERSION")));
        body.push_str(&format!(
            "- OS / Arch: {} / {}\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        body.push_str(&format!(
            "- 原点自動合わせ: {}\n",
            config.zero_origin_on_load
        ));
        body.push_str(&format!(
            "- B_Cu: enabled={}, tool={}mm, depth={}mm, passes={}, overlap={}\n",
            config.b_cu.enabled,
            config.b_cu.tool_diameter,
            config.b_cu.cut_depth,
            config.b_cu.isolation_passes,
            config.b_cu.isolation_overlap
        ));
        body.push_str(&format!(
            "- Edge_Cuts: enabled={}, tool={}mm, depth={}mm, pass_depth={}mm, mode={:?}\n",
            config.edge_cuts.enabled,
            config.edge_cuts.tool_diameter,
            config.edge_cuts.cut_depth,
            config.edge_cuts.pass_depth,
            config.edge_cuts.edge_cut_mode
        ));
        body.push_str(&format!(
            "- Drill: enabled={}, tool={}mm, depth={}mm, optimize={}\n\n",
            config.drill.enabled,
            config.drill.tool_diameter,
            config.drill.cut_depth,
            config.drill.optimize_toolpath
        ));

        if !logs.is_empty() && max_log_lines > 0 {
            body.push_str("### 直近のログ\n```\n");
            let start = logs.len().saturating_sub(max_log_lines);
            for line in &logs[start..] {
                body.push_str(line);
                body.push('\n');
            }
            body.push_str("```\n");
        }
    }

    body
}

/// ヘルプ・ライセンス・問題報告・バージョン情報・アップデートダイアログを描画する
pub fn render_all_dialogs(
    ctx: &egui::Context,
    dialogs: &mut DialogsState,
    config: &mut AppProjectConfig,
    logs: &[String],
    update_dialog: &mut Option<UpdateInfo>,
    update_status_text: &Option<String>,
    update_progress: Option<&UpdateProgress>,
    updating_in_progress: bool,
    on_start_update_install: &mut dyn FnMut(String, u64),
) {
    render_help_dialog(ctx, dialogs);
    render_license_dialog(ctx, dialogs);
    render_issue_report_dialog(ctx, dialogs, config, logs);
    render_about_dialog(ctx, dialogs, config);
    render_proxy_settings_dialog(ctx, dialogs, config);
    render_update_dialog(
        ctx,
        update_dialog,
        update_status_text,
        update_progress,
        updating_in_progress,
        on_start_update_install,
    );
}

fn render_proxy_settings_dialog(
    ctx: &egui::Context,
    dialogs: &mut DialogsState,
    config: &mut AppProjectConfig,
) {
    if !dialogs.show_proxy_settings {
        return;
    }

    let mut open = true;
    let mut changed = false;

    egui::Window::new(t("プロキシ設定", "Proxy Settings"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(440.0)
        .show(ctx, |ui| {
            ui.label(t(
                "自動アップデート確認や AI チャットの HTTP 通信で使用するプロキシを設定します。",
                "Configure the proxy used for update checks and AI chat HTTP requests.",
            ));
            ui.add_space(6.0);

            changed |= ui
                .radio_value(
                    &mut config.proxy.mode,
                    ProxyMode::Environment,
                    t(
                        "環境変数を参照（初期設定: ALL_PROXY / HTTPS_PROXY / HTTP_PROXY）",
                        "Use environment variables (Default: ALL_PROXY / HTTPS_PROXY / HTTP_PROXY)",
                    ),
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut config.proxy.mode,
                    ProxyMode::System,
                    t(
                        "OS のプロキシ設定を参照（Windows インターネット設定 / 環境変数）",
                        "Use OS proxy settings (Windows Internet Settings / env vars)",
                    ),
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut config.proxy.mode,
                    ProxyMode::Manual,
                    t("手動で指定", "Manual"),
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut config.proxy.mode,
                    ProxyMode::Direct,
                    t("プロキシを使用しない（直接接続）", "No proxy (Direct connection)"),
                )
                .changed();

            ui.add_space(6.0);
            ui.separator();

            let is_manual = config.proxy.mode == ProxyMode::Manual;
            ui.add_enabled_ui(is_manual, |ui| {
                egui::Grid::new("proxy_manual_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(t("プロキシ URL:", "Proxy URL:"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut config.proxy.url)
                                    .desired_width(290.0)
                                    .hint_text(t(
                                        "http://proxy.example.com:8080 または socks5://127.0.0.1:1080",
                                        "http://proxy.example.com:8080 or socks5://127.0.0.1:1080",
                                    )),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(t("除外ホスト (NO_PROXY):", "Bypass (NO_PROXY):"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut config.proxy.no_proxy)
                                    .desired_width(290.0)
                                    .hint_text("localhost,127.0.0.1,.local"),
                            )
                            .changed();
                        ui.end_row();
                    });
            });

            ui.add_space(6.0);
            let status = altair_cam::http_client::describe_effective_proxy(&config.proxy);
            ui.group(|ui| {
                ui.label(if is_en() {
                    format!("Effective status: {}", status)
                } else {
                    format!("現在の適用状態: {}", status)
                });
            });

            if is_manual && !config.proxy.url.trim().is_empty() {
                if let Err(err) = altair_cam::http_client::build_agent(&config.proxy) {
                    ui.colored_label(egui::Color32::from_rgb(220, 70, 70), err);
                }
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(t("閉じる", "Close")).clicked() {
                    dialogs.show_proxy_settings = false;
                }
            });
        });

    if changed {
        altair_cam::http_client::set_global_proxy_config(config.proxy.clone());
        if let Some(path) = AppProjectConfig::default_config_path() {
            let _ = config.save_to_file(path);
        }
    }

    if !open {
        dialogs.show_proxy_settings = false;
    }
}

/// ヘルプダイアログ（使い方・パラメーター解説）
fn render_help_dialog(ctx: &egui::Context, dialogs: &mut DialogsState) {
    if !dialogs.show_help {
        return;
    }

    let mut open = true;
    egui::Window::new(t("ヘルプ / パラメーター解説", "Help / Parameter Guide"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([640.0, 520.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut dialogs.help_tab,
                    HelpTab::BasicUsage,
                    t("基本操作", "Basic Usage"),
                );
                ui.selectable_value(
                    &mut dialogs.help_tab,
                    HelpTab::Parameters,
                    t("パラメーター解説", "Parameters"),
                );
                ui.selectable_value(
                    &mut dialogs.help_tab,
                    HelpTab::FileFormat,
                    t("対応ファイル / KiCad出力", "File Formats / KiCad"),
                );
                ui.selectable_value(
                    &mut dialogs.help_tab,
                    HelpTab::AiAndMcp,
                    t("AIチャット / CLI・MCP", "AI Chat / CLI & MCP"),
                );
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match dialogs.help_tab {
                    HelpTab::BasicUsage => render_help_basic_tab(ui),
                    HelpTab::Parameters => render_help_parameters_tab(ui),
                    HelpTab::FileFormat => render_help_file_tab(ui),
                    HelpTab::AiAndMcp => render_help_ai_mcp_tab(ui),
                });
        });

    if !open {
        dialogs.show_help = false;
    }
}

fn render_help_basic_tab(ui: &mut egui::Ui) {
    ui.heading("加工までの流れ");
    ui.add_space(4.0);
    ui.label("• 各レイヤータブ (B_Cu / Edge_Cuts / Drill) でガーバーまたはドリルファイルを選択します。");
    ui.label("• 「すべて読み込み」を押すと、2D / 3Dプレビューとツールパスが生成されます。");
    ui.label("• 必要に応じて「原点(0,0)合わせ」やツール直径、切削深さなどのパラメーターを調整します。");
    ui.label("• 「シミュレーションで確認」でツール移動と切削動作を確認します。");
    ui.label("• 「Gコード出力...」またはメニューの「Gコードをフォルダへ一括出力...」でNCファイルを保存します。");

    ui.add_space(10.0);
    ui.heading("推奨される加工順序");
    ui.add_space(4.0);
    ui.label("B_Cu (銅箔パターン切削) -> Drill (穴あけ) -> Edge_Cuts (基板外形切り出し)");
    ui.label("先に外形を切り抜くと基板が固定されなくなるため、外形カットは最後に行うことを推奨します。");

    ui.add_space(10.0);
    ui.heading("プレビュー操作");
    ui.add_space(4.0);
    ui.label("• 2D プレビュー: 左ドラッグまたは中ドラッグで移動、マウスホイールで拡大縮小、「全体表示」で自動フィット。");
    ui.label("• 3D ビュー: 左ドラッグで視点回転、右ドラッグまたは中ドラッグで移動、マウスホイールで拡大縮小、「視点リセット」で初期視点に戻ります。");
    ui.label("• 読込時に自動で原点を(0,0)に合わせる: 読み込んだ全レイヤーの左下が座標 (0, 0) になるよう平行移動します。");
}

fn render_help_parameters_tab(ui: &mut egui::Ui) {
    ui.label("各パラメーターの意味と設定の目安です。設定画面で項目にマウスカーソルを合わせても説明が表示されます。");
    ui.add_space(8.0);

    let sections: &[(&str, &[(&str, &str)])] = &[
        (
            "基本設定 (全レイヤー共通)",
            &[
                (
                    "切削条件プリセット",
                    "工具直径や深さ・送り速度などの条件を名前付きで保存・適用できます。刃物の交換時にワンクリックで設定を切り替えられます。",
                ),
                (
                    "このレイヤーを有効にする",
                    "オフにするとプレビュー表示や一括Gコード出力の対象から外れます。",
                ),
                (
                    "反転 (なし / X軸 / Y軸)",
                    "基板の基準点を中心に反転します。裏面(B_Cu)を加工する際や、図面と加工面の向きを合わせる場合に使用します。",
                ),
                (
                    "ツール直径 (mm)",
                    "使用するエンドミルやドリルビットの刃径です。B_CuはVカッター先端径や0.1〜0.2mm、Edge_Cutsは0.8〜2.0mm、Drillは穴径に合わせます。",
                ),
                (
                    "切削深さ (mm)",
                    "最終的なZ軸の切り込み深さです（0以下のマイナス値で指定）。目安: B_Cuは -0.05〜-0.1mm、Edge_Cuts/Drillは基板厚+余裕 (-1.6〜-1.8mm)。",
                ),
                (
                    "1回切り込み深さ (mm)",
                    "多段切り込みの1パスあたりの深さ（正の値）。0にすると目標深さまで1回で削ります。基板外形カット時はツール折損防止のため 0.3〜0.5mm を推奨します。",
                ),
                (
                    "送り速度 (mm/min)",
                    "XY平面で切削しながら移動する速度です。目安: 50〜150 mm/min。速すぎると工具が折れる原因になります。",
                ),
                (
                    "スピンドル (rpm)",
                    "主軸の回転数 (Sコマンド) です。使用するCNCマシンと刃物に合わせて設定します。",
                ),
            ],
        ),
        (
            "B_Cu (銅箔) 固有設定 / DRC",
            &[
                (
                    "アイソレーション周回数",
                    "銅箔パターンの周囲を何周削って絶縁溝を広げるかを指定します（1〜10周）。周回数を増やすとパターン間のショートを防ぎやすくなります。",
                ),
                (
                    "パス重なり率",
                    "複数周回削る際の隣接パス同士の重なり割合 (0.0〜0.8) です。0.2〜0.3程度にすると削り残しを防げます。",
                ),
                (
                    "最小許容パターン幅 (mm) / DRC",
                    "最小パターン幅・最小クリアランスを計測し、指定幅未満の細線や現在のツール径で削りきれない狭い隙間（加工不能箇所）を2Dプレビュー上に赤色で警告表示します。",
                ),
                (
                    "パス順序を最適化する",
                    "切削パス間の空走移動距離が短くなるように順序を並べ替え、加工時間を短縮します。",
                ),
            ],
        ),
        (
            "Edge_Cuts (外形) 固有設定",
            &[
                (
                    "カット位置 (外側 / 内側 / 線上)",
                    "ツール中心を通す位置を選びます。「外側」はツール半径分だけ外を削るため、完成基板の寸法が設計通りになります。「内側」は窓抜き用、「線上」は中心線上をそのまま削ります。",
                ),
                (
                    "外周マージン (mm)",
                    "外形カットのオフセット距離にさらに追加する余白です。基板サイズを少し大きめに切り出したい場合に使用します。",
                ),
                (
                    "保持タブ (Gaps) / タブ幅 (mm)",
                    "基板を切り抜く際に、加工中に基板が外れて動かないよう上下・左右・4方に切り残し（ブリッジ）を作ります。ツール直径分も考慮してパスを自動分割します。",
                ),
                (
                    "パス順序を最適化する",
                    "複数の外形パスがある場合に移動距離が短くなる順で加工します。",
                ),
            ],
        ),
        (
            "Drill (ドリル) 固有設定",
            &[
                (
                    "大きい穴をエンドミルでくり抜く (Mill Holes)",
                    "ツール直径より大きい穴を、同心円状のポケット加工パスに変換してエンドミルでくり抜きます。ツール直径以下の穴は通常通り垂直ドリルで加工します。",
                ),
                (
                    "穴あけ順序を最適化する",
                    "最近傍探索などにより穴あけの移動順序を最適化し、移動距離と加工時間を大幅に削減します。",
                ),
            ],
        ),
        (
            "プレビュー / シミュレーション機能",
            &[
                (
                    "切削後イメージ (2D プレビュー)",
                    "ツール直径の実寸幅で切削溝をマスク表示し、加工後に残る銅箔や外形の保持タブ状態を視覚的に確認できます。",
                ),
                (
                    "加工時間見積もり / 実寸ツール幅",
                    "各レイヤーの切削距離・早送り距離・推定加工時間および全レイヤー合計の推定時間を常時表示します。シミュレーターでは実際の刃径幅で軌跡を再生できます。",
                ),
            ],
        ),
        (
            "詳細設定 (Z高さ / 移動速度)",
            &[
                (
                    "Safe Z (mm)",
                    "加工開始時・終了時やツール退避時に移動する安全なZ高さです。クランプやネジに干渉しない高さ（例: 5.0mm）を設定します。",
                ),
                (
                    "Travel Z (mm)",
                    "切削箇所から次の切削箇所へXY移動する際のZ退避高さです。基板表面から少し浮かせた高さ（例: 2.0mm）を設定します。",
                ),
                (
                    "早送り速度 (mm/min)",
                    "空中移動時（G0相当または非切削移動）の移動速度です。",
                ),
                (
                    "Z軸下降速度 (mm/min)",
                    "Z軸を材料へ切り込む際（プランジ）の下降速度です。刃先への負荷を抑えるため送り速度より遅め（例: 30〜50 mm/min）にします。",
                ),
            ],
        ),
    ];

    for (section_title, items) in sections {
        ui.heading(*section_title);
        ui.add_space(4.0);
        egui::Grid::new(format!("help_param_grid_{}", section_title))
            .num_columns(2)
            .spacing([12.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for (name, desc) in *items {
                    ui.strong(*name);
                    ui.add(egui::Label::new(*desc).wrap());
                    ui.end_row();
                }
            });
        ui.add_space(10.0);
    }
}

fn render_help_file_tab(ui: &mut egui::Ui) {
    ui.heading("対応ファイル形式");
    ui.add_space(4.0);
    ui.label("• ガーバーファイル (RS-274X): .gbr, .gtl, .gbl, .gm1, .gko");
    ui.label("• ドリルファイル (Excellon): .drl, .txt, .xln（長穴スロット対応）");

    ui.add_space(10.0);
    ui.heading("KiCad からの出力手順");
    ui.add_space(4.0);
    ui.label("1. KiCad PCBエディタで「ファイル」->「プロット」を開きます。");
    ui.label("2. 出力フォーマットを「Gerber」にし、含めるレイヤーで「B.Cu」と「Edge.Cuts」にチェックを入れてプロットします。");
    ui.label("3. 同じダイアログ内の「ドリルファイルの生成」を開き、フォーマット「Excellon」、単位「ミリメートル」で生成します。");
    ui.label("4. 出力された各ファイルを AltairCAM の対応するタブから読み込みます。");
}

fn render_help_ai_mcp_tab(ui: &mut egui::Ui) {
    ui.heading("GUI 内蔵 AI チャット");
    ui.label("画面右上の「AI チャット」ボタンからアシスタントパネルを開けます。");
    ui.label("現在の基板サイズ、DRC 結果、切削設定を共有した状態で会話でき、AI に「工具径を 0.2mm にして」などと頼むと設定とプレビューへ直接反映されます。");
    ui.add_space(4.0);
    ui.label("・OpenAI互換 / Ollama: OpenAI API やローカルの Ollama / LM Studio に接続できます。");
    ui.label("・Gemini: Google AI Studio の API キーで接続できます。");
    ui.label("・ACP (外部CLI): PC にインストール済みの Gemini CLI などの ACP 対応エージェントを起動して対話できます。");
    ui.label("・API キーはプロジェクト設定とは別のローカル専用ファイル (ai_settings.json) に保存されます。");

    ui.add_space(10.0);
    ui.heading("CLI / MCP サーバー (altaircam-cli)");
    ui.label("同梱の altaircam-cli を使うと、コマンドライン実行や外部 AI エージェントからの MCP 連携が可能です。");
    ui.add_space(4.0);
    ui.label("・MCP サーバー起動: altaircam-cli mcp (stdio JSON-RPC 2.0)");
    ui.label("・状態確認: altaircam-cli info --b-cu <path> --edge <path> --drill <path>");
    ui.label("・Gコード出力: altaircam-cli generate --layer b_cu --output out.nc --b-cu <path>");
    ui.add_space(4.0);
    ui.label("公開 MCP ツール: load_files / get_project_state / run_drc / update_layer_config / apply_preset / generate_gcode");
}

/// ライセンス・権利情報ダイアログ
fn render_license_dialog(ctx: &egui::Context, dialogs: &mut DialogsState) {
    if !dialogs.show_license {
        return;
    }

    let mut open = true;
    egui::Window::new(t("ライセンス・権利情報", "License & Attribution"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([600.0, 460.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut dialogs.license_tab,
                    LicenseTab::AltairCam,
                    "AltairCAM (GPL-3.0-or-later)",
                );
                ui.selectable_value(
                    &mut dialogs.license_tab,
                    LicenseTab::Attribution,
                    t("帰属表示 (FlatCAM)", "Attribution (FlatCAM)"),
                );
                ui.selectable_value(
                    &mut dialogs.license_tab,
                    LicenseTab::ThirdParty,
                    t("使用ライブラリ (OSS)", "Third-Party OSS"),
                );
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match dialogs.license_tab {
                    LicenseTab::AltairCam => {
                        ui.label(t(
                            "AltairCAM は GNU GPL v3 (GPL-3.0-or-later) のもとで公開されています。",
                            "AltairCAM is released under the GNU GPL v3 (GPL-3.0-or-later).",
                        ));
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut LICENSE_TEXT.to_string())
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    }
                    LicenseTab::Attribution => {
                        ui.label(t(
                            "アルゴリズムの参考元および帰属表示です。",
                            "Algorithm references and attribution.",
                        ));
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut ATTRIBUTION_TEXT.to_string())
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    }
                    LicenseTab::ThirdParty => {
                        ui.label(t(
                            "AltairCAM は以下のオープンソースライブラリを使用しています。",
                            "AltairCAM uses the following open-source libraries.",
                        ));
                        ui.add_space(6.0);
                        let libs: &[(&str, &str, &str)] = &[
                            ("eframe / egui", "GUIフレームワーク", "MIT / Apache-2.0"),
                            ("i_overlay", "2Dポリゴン・ブール演算 / オフセット", "MIT"),
                            ("rfd", "ネイティブファイルダイアログ", "MIT / Apache-2.0"),
                            ("ureq", "HTTPクライアント (自動更新)", "MIT / Apache-2.0"),
                            ("serde / serde_json", "設定ファイルのシリアライズ", "MIT / Apache-2.0"),
                            ("semver", "バージョン比較", "MIT / Apache-2.0"),
                            ("image", "アイコン・スクリーンショット画像処理", "MIT / Apache-2.0"),
                            ("arboard", "クリップボードへの画像コピー", "MIT / Apache-2.0"),
                            ("earcutr", "ポリゴン三角形分割 (3D表示)", "ISC"),
                        ];
                        egui::Grid::new("third_party_libs_grid")
                            .num_columns(3)
                            .spacing([14.0, 6.0])
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("クレート名");
                                ui.strong("用途");
                                ui.strong("ライセンス");
                                ui.end_row();
                                for (name, role, lic) in libs {
                                    ui.label(*name);
                                    ui.label(*role);
                                    ui.label(*lic);
                                    ui.end_row();
                                }
                            });
                    }
                });
        });

    if !open {
        dialogs.show_license = false;
    }
}

/// 問題報告ダイアログ (GitHub Issues へ送信)
fn render_issue_report_dialog(
    ctx: &egui::Context,
    dialogs: &mut DialogsState,
    config: &AppProjectConfig,
    logs: &[String],
) {
    let state = &mut dialogs.issue_report;
    if !state.open {
        return;
    }

    // バックグラウンドのスクリーンショット撮影完了結果を受け取る
    let received_img = state
        .screenshot_slot
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(img) = received_img {
        let tex = ctx.load_texture(
            "issue_screenshot_thumb",
            (*img).clone(),
            egui::TextureOptions::LINEAR,
        );
        state.screenshot_texture = Some(tex);
        state.screenshot_image = Some(img);
        state.waiting_capture_frames = 0;
    }

    // ダイアログ自身が映り込まないよう、ダイアログ非表示状態で1フレーム描画してキャプチャする
    if state.pending_capture {
        state.pending_capture = false;
        state.waiting_capture_frames = 4;
        let slot = state.screenshot_slot.clone();
        let ctx_cb = ctx.clone();
        ctx.request_screenshot(move |img| {
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(img);
            }
            ctx_cb.request_repaint();
        });
        return;
    }

    if state.waiting_capture_frames > 0 {
        state.waiting_capture_frames -= 1;
        ctx.request_repaint();
        return;
    }

    let mut open = true;
    egui::Window::new("問題を報告 (GitHub Issues)")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([560.0, 560.0])
        .show(ctx, |ui| {
            ui.label("問題や要望を GitHub Issues に送信できます。");
            ui.label("「GitHub Issues で開く」を押すと、入力内容が入った状態でブラウザが開きます。");
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("種類:");
                ui.radio_value(&mut state.kind, IssueKind::Bug, IssueKind::Bug.label());
                ui.radio_value(
                    &mut state.kind,
                    IssueKind::Feature,
                    IssueKind::Feature.label(),
                );
                ui.radio_value(
                    &mut state.kind,
                    IssueKind::Question,
                    IssueKind::Question.label(),
                );
            });

            ui.add_space(4.0);
            ui.label("タイトル:");
            ui.add(
                egui::TextEdit::singleline(&mut state.title)
                    .desired_width(f32::INFINITY)
                    .hint_text("例: ガーバー読み込み時に外形のパスが欠ける"),
            );

            ui.add_space(4.0);
            ui.label("詳細 / 再現手順:");
            ui.add(
                egui::TextEdit::multiline(&mut state.description)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text("発生した現象、再現手順、期待する動作などを記入してください。"),
            );

            ui.add_space(4.0);
            ui.checkbox(
                &mut state.include_env_and_logs,
                "バージョン情報・レイヤー設定概要・直近のログを自動添付する",
            );

            ui.add_space(6.0);
            ui.group(|ui| {
                ui.checkbox(
                    &mut state.include_screenshot,
                    "スクリーンショット画像を添付する（GitHub を開く際にクリップボードへ自動コピー）",
                );

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("現在の画面を再キャプチャ")
                        .on_hover_text("このダイアログを一時的に隠して現在のアプリ画面を撮影します")
                        .clicked()
                    {
                        state.request_recapture(ctx);
                    }
                    if ui
                        .button("画像ファイルを選択...")
                        .on_hover_text("保存済みの PNG 画像ファイルを読み込みます")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("PNG 画像", &["png"])
                            .pick_file()
                        {
                            match load_color_image_from_path(&path) {
                                Ok(img) => {
                                    let arc_img = Arc::new(img);
                                    let tex = ctx.load_texture(
                                        "issue_screenshot_thumb",
                                        (*arc_img).clone(),
                                        egui::TextureOptions::LINEAR,
                                    );
                                    state.screenshot_texture = Some(tex);
                                    state.screenshot_image = Some(arc_img);
                                    state.include_screenshot = true;
                                    state.status_message = Some(format!(
                                        "画像を読み込みました: {}",
                                        path.display()
                                    ));
                                }
                                Err(e) => state.status_message = Some(e),
                            }
                        }
                    }
                    if let Some(ref img) = state.screenshot_image {
                        if ui.button("画像をクリップボードにコピー").clicked() {
                            match copy_image_to_clipboard(img) {
                                Ok(()) => {
                                    state.status_message = Some(
                                        "スクリーンショット画像をクリップボードにコピーしました。"
                                            .to_string(),
                                    );
                                }
                                Err(e) => state.status_message = Some(e),
                            }
                        }
                        if ui.button("PNGとして保存...").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_file_name("altaircam_screenshot.png")
                                .add_filter("PNG 画像", &["png"])
                                .save_file()
                            {
                                match save_color_image_to_png(img, &path) {
                                    Ok(()) => {
                                        state.status_message = Some(format!(
                                            "PNG を保存しました: {}",
                                            path.display()
                                        ));
                                    }
                                    Err(e) => state.status_message = Some(e),
                                }
                            }
                        }
                    }
                });

                if let (Some(ref tex), Some(ref img)) =
                    (&state.screenshot_texture, &state.screenshot_image)
                {
                    ui.add_space(4.0);
                    let max_w = 240.0_f32;
                    let max_h = 125.0_f32;
                    let raw = tex.size_vec2();
                    let scale = (max_w / raw.x.max(1.0)).min(max_h / raw.y.max(1.0)).min(1.0);
                    let disp = raw * scale;
                    ui.horizontal(|ui| {
                        ui.image(egui::load::SizedTexture::new(tex.id(), disp));
                        ui.vertical(|ui| {
                            ui.label(format!("解像度: {} x {} px", img.width(), img.height()));
                            ui.label(
                                "GitHub の本文欄で Ctrl + V を押すと画像をそのまま貼り付けられます。",
                            );
                        });
                    });
                } else {
                    ui.label("スクリーンショットが未取得です。再キャプチャまたは画像ファイルを選択できます。");
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("GitHub Issues で開く").clicked() {
                    let full_title = if state.title.trim().is_empty() {
                        format!("{}問題報告", state.kind.prefix())
                    } else {
                        format!("{}{}", state.kind.prefix(), state.title.trim())
                    };
                    // URL長制限を避けるため、まず30行で生成し、長すぎる場合はログ行数を絞る
                    let mut body = build_issue_body(state, config, logs, 30);
                    let mut url = format!(
                        "{}?title={}&body={}",
                        GITHUB_NEW_ISSUE_URL,
                        url_encode(&full_title),
                        url_encode(&body)
                    );
                    if url.len() > 7000 {
                        body = build_issue_body(state, config, logs, 10);
                        url = format!(
                            "{}?title={}&body={}",
                            GITHUB_NEW_ISSUE_URL,
                            url_encode(&full_title),
                            url_encode(&body)
                        );
                    }
                    if url.len() > 7500 {
                        body = build_issue_body(state, config, logs, 0);
                        url = format!(
                            "{}?title={}&body={}",
                            GITHUB_NEW_ISSUE_URL,
                            url_encode(&full_title),
                            url_encode(&body)
                        );
                    }

                    let mut copied_img = false;
                    let mut copy_err: Option<String> = None;
                    if state.include_screenshot {
                        if let Some(ref img) = state.screenshot_image {
                            match copy_image_to_clipboard(img) {
                                Ok(()) => copied_img = true,
                                Err(e) => copy_err = Some(e),
                            }
                        }
                    }

                    ctx.open_url(egui::OpenUrl::new_tab(url));
                    state.status_message = Some(if copied_img {
                        "ブラウザを開き、スクリーンショット画像をクリップボードにコピーしました。GitHub の本文欄で Ctrl + V を押して画像を貼り付けてください。"
                            .to_string()
                    } else if let Some(err) = copy_err {
                        format!(
                            "ブラウザを開きましたが、画像のコピーに失敗しました ({})。「PNGとして保存...」から手動添付できます。",
                            err
                        )
                    } else {
                        "ブラウザで GitHub Issues の作成ページを開きました。内容を確認して Submit してください。"
                            .to_string()
                    });
                }

                if ui.button("報告内容をコピー").clicked() {
                    let full_title = format!("{}{}", state.kind.prefix(), state.title.trim());
                    let body = build_issue_body(state, config, logs, 50);
                    let text = format!("# {}\n\n{}", full_title, body);
                    ctx.copy_text(text);
                    state.status_message =
                        Some("報告内容（ログ含む）をクリップボードにコピーしました。".to_string());
                }

                ui.hyperlink_to("Issues 一覧を見る", GITHUB_ISSUES_URL);
            });

            if let Some(ref msg) = state.status_message {
                ui.add_space(4.0);
                ui.label(msg);
            }
        });

    if !open {
        dialogs.issue_report.open = false;
    }
}

/// バージョン情報ダイアログ
fn render_about_dialog(
    ctx: &egui::Context,
    dialogs: &mut DialogsState,
    config: &mut AppProjectConfig,
) {
    if !dialogs.show_about {
        return;
    }

    let mut open = true;
    egui::Window::new(t("バージョン情報", "About"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.heading("AltairCAM");
            ui.label(if is_en() {
                format!("Version: {}", env!("APP_VERSION"))
            } else {
                format!("バージョン: {}", env!("APP_VERSION"))
            });
            ui.label(t(
                "Rust製 PCB CNC用 CAMソフトウェア",
                "PCB CNC CAM Software written in Rust",
            ));
            ui.add_space(4.0);
            ui.label("Copyright (c) 2026 Altairu");
            ui.label(t("ライセンス: GNU GPL v3 (GPL-3.0-or-later)", "License: GNU GPL v3 (GPL-3.0-or-later)"));
            ui.add_space(6.0);
            ui.checkbox(
                &mut config.auto_check_updates,
                t("起動時に自動更新を確認する", "Check for updates on startup"),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(t("ライセンス・権利情報...", "License & Attribution...")).clicked() {
                    dialogs.show_license = true;
                }
                if ui.button(t("問題を報告...", "Report Issue...")).clicked() {
                    dialogs.show_about = false;
                    dialogs.issue_report.open_with_capture(ctx);
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.hyperlink_to(t("公式サイト", "Website"), homepage_url());
                ui.hyperlink_to(t("GitHub リポジトリ", "GitHub Repository"), GITHUB_REPO_URL);
                ui.hyperlink_to("Issues", GITHUB_ISSUES_URL);
            });
        });

    if !open {
        dialogs.show_about = false;
    }
}

/// アップデート工程の表示ラベルを返す
fn update_stage_label(stage: UpdateStage) -> &'static str {
    match stage {
        UpdateStage::Connecting => t("サーバーへ接続中...", "Connecting to server..."),
        UpdateStage::Downloading => t("更新ファイルをダウンロード中...", "Downloading update..."),
        UpdateStage::Verifying => t("ファイルを検証中...", "Verifying file..."),
        UpdateStage::Replacing => t("実行ファイルを差し替え中...", "Replacing executable..."),
        UpdateStage::InstallingCli => t("CLI ツールを更新中...", "Updating CLI companion..."),
        UpdateStage::Restarting => t("再起動しています...", "Restarting..."),
    }
}

/// アップデート通知ダイアログ
fn render_update_dialog(
    ctx: &egui::Context,
    update_dialog: &mut Option<UpdateInfo>,
    update_status_text: &Option<String>,
    update_progress: Option<&UpdateProgress>,
    updating_in_progress: bool,
    on_start_update_install: &mut dyn FnMut(String, u64),
) {
    if let Some(info) = update_dialog.clone() {
        let mut open = true;
        egui::Window::new(t("アップデートが利用可能です", "Update Available"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.label(if is_en() {
                    format!(
                        "Current: v{}  ->  Latest: v{}",
                        info.current_version, info.latest_version
                    )
                } else {
                    format!(
                        "現在: v{}  ->  最新: v{}",
                        info.current_version, info.latest_version
                    )
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.label(&info.release_notes);
                    });
                ui.separator();
                if updating_in_progress {
                    if let Some(progress) = update_progress {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(update_stage_label(progress.stage));
                        });
                        ui.add_space(4.0);
                        match progress.fraction() {
                            Some(frac) => {
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .show_percentage()
                                        .animate(true),
                                );
                            }
                            None => {
                                ui.add(egui::ProgressBar::new(0.0).animate(true));
                            }
                        }
                        if progress.stage == UpdateStage::Downloading {
                            let size_text = match progress.total_bytes {
                                Some(total) if total > 0 => format!(
                                    "{} / {}",
                                    format_bytes(progress.downloaded_bytes),
                                    format_bytes(total)
                                ),
                                _ => format_bytes(progress.downloaded_bytes),
                            };
                            let detail = if progress.speed_bytes_per_sec > 0.0 {
                                format!(
                                    "{} ({}/s)",
                                    size_text,
                                    format_bytes(progress.speed_bytes_per_sec as u64)
                                )
                            } else {
                                size_text
                            };
                            ui.small(detail);
                        }
                        ui.add_space(4.0);
                        let steps = [
                            (UpdateStage::Connecting, t("接続", "Connect")),
                            (UpdateStage::Downloading, t("ダウンロード", "Download")),
                            (UpdateStage::Verifying, t("検証", "Verify")),
                            (UpdateStage::Replacing, t("差し替え", "Replace")),
                            (UpdateStage::Restarting, t("再起動", "Restart")),
                        ];
                        let current_rank = match progress.stage {
                            UpdateStage::Connecting => 0,
                            UpdateStage::Downloading => 1,
                            UpdateStage::Verifying => 2,
                            UpdateStage::Replacing | UpdateStage::InstallingCli => 3,
                            UpdateStage::Restarting => 4,
                        };
                        ui.horizontal_wrapped(|ui| {
                            for (idx, (_, label)) in steps.iter().enumerate() {
                                if idx > 0 {
                                    ui.weak("->");
                                }
                                let text = if idx < current_rank {
                                    egui::RichText::new(*label)
                                        .small()
                                        .color(egui::Color32::from_rgb(16, 185, 129))
                                } else if idx == current_rank {
                                    egui::RichText::new(*label).small().strong()
                                } else {
                                    egui::RichText::new(*label).small().weak()
                                };
                                ui.label(text);
                            }
                        });
                        ui.add_space(6.0);
                    }
                } else if let Some(ref status) = update_status_text {
                    ui.label(status);
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    if let Some(ref dl_url) = info.exe_download_url {
                        let btn_text = if updating_in_progress {
                            t("更新中...", "Updating...")
                        } else {
                            t("ダウンロードして更新", "Download and Update")
                        };
                        if ui
                            .add_enabled(!updating_in_progress, egui::Button::new(btn_text))
                            .clicked()
                        {
                            on_start_update_install(dl_url.clone(), info.asset_size);
                        }
                    }
                    ui.hyperlink_to(t("リリースページを開く", "Open Release Page"), &info.html_url);
                });
            });
        if !open && !updating_in_progress {
            *update_dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_url_encode_basic() {
        assert_eq!(url_encode("abc-123_XYZ.~"), "abc-123_XYZ.~");
        assert_eq!(url_encode("a b\nc"), "a%20b%0Ac");
        assert_eq!(url_encode("問題報告"), "%E5%95%8F%E9%A1%8C%E5%A0%B1%E5%91%8A");
    }

    #[test]
    fn test_build_issue_body_includes_env_and_logs() {
        let state = IssueReportState {
            open: true,
            kind: IssueKind::Bug,
            title: "テスト".to_string(),
            description: "再現手順テスト".to_string(),
            include_env_and_logs: true,
            ..Default::default()
        };
        let cfg = AppProjectConfig::default();
        let logs = vec!["log1".to_string(), "log2".to_string()];
        let body = build_issue_body(&state, &cfg, &logs, 10);
        assert!(body.contains("再現手順テスト"));
        assert!(body.contains("AltairCAM: v"));
        assert!(body.contains("log1"));
        assert!(body.contains("log2"));
        assert!(!body.contains("### スクリーンショット"));
    }

    #[test]
    fn test_build_issue_body_with_screenshot_and_rgba_bytes() {
        let img = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            [2, 1],
            &[10, 20, 30, 255, 40, 50, 60, 128],
        ));
        let rgba = color_image_to_rgba_bytes(&img);
        assert_eq!(rgba, vec![10, 20, 30, 255, 40, 50, 60, 128]);

        let state = IssueReportState {
            open: true,
            include_screenshot: true,
            screenshot_image: Some(img),
            ..Default::default()
        };
        let cfg = AppProjectConfig::default();
        let body = build_issue_body(&state, &cfg, &[], 10);
        assert!(body.contains("### スクリーンショット"));
        assert!(body.contains("Ctrl + V"));
    }
}
