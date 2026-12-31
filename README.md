# AltairCAM

[![Release](https://img.shields.io/github/v/release/Altairu/AltairCAM)](https://github.com/Altairu/AltairCAM/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Altairu/AltairCAM/total)](https://github.com/Altairu/AltairCAM/releases)

日本語 | [English](README_EN.md)

KiCadなどで設計したプリント基板をCNCフライス盤で加工するためのCAMソフトウェアです。ガーバーファイルとExcellonドリルファイルを読み込み、切削用のGコードを出力します。

Rustで実装されており、依存ファイルなしの単体exeとして動作します。GitHub Releasesを使った自動アップデートにも対応しています。

## ダウンロード

GitHubの [Releasesページ](https://github.com/Altairu/AltairCAM/releases) から `AltairCAM-windows-x86_64.exe` をダウンロードしてください。インストール作業は不要で、任意のフォルダに置いてそのまま起動できます。

新しいバージョンが公開されている場合は起動時に通知が出るため、そのままアプリ内から更新できます。

## ビルド方法

手元でビルドする場合はRust環境を用意し、以下を実行します。

```bash
git clone https://github.com/Altairu/AltairCAM.git
cd AltairCAM
cargo build --release
```

完了すると `target/release/AltairCAM.exe` が生成されます。

## 主な機能

* RS-274Xガーバーの読み込みとアパーチャマクロや極性切り替えへの対応
* Excellonドリルの読み込みと長穴スロット・エンドミル穴くり抜き (Mill Holes) への対応
* 銅箔パターンの結合と複数周回指定可能なアイソレーションパス生成
* 最小パターン幅 / クリアランス計測と加工不能箇所をハイライトする DRC チェック機能
* 基板外形の外側 / 内側 / 線上のカット位置切り替え、マージンおよび保持タブ (Gaps) 設定
* Z軸の多段切り込みとスピンドル回転数の指定
* ワーク原点合わせと基準点での反転処理
* 2Dプレビュー（切削後イメージ表示対応） / 3D表示 / 実寸ツール幅対応Gコードシミュレーター
* 推定加工時間の常時見積もり、工具・切削条件プリセット、設定の自動保存とプロジェクト単位での書き出し
* GUI 内蔵 AI チャット（OpenAI 互換 / Ollama / Gemini 対応、対話による切削条件の自動設定）
* CLI / stdio MCP サーバー (`altaircam-cli`) による外部 AI エージェント連携

## 使い方

[KiCadで設計した回路をCNCで加工する - G-code生成編](https://qiita.com/_Altair_/items/89e248083b810d89da5b)


* KiCadから裏面銅箔、外形、ドリルの各ファイルを出力します。
* 左側パネルの各タブからファイルを指定し、すべて読み込みを押します。
* 必要に応じて原点合わせやツール径、切り込み深さを設定します。
* 2Dプレビューとシミュレーションでパスを確認します。
* Gコード出力からNCファイルを保存します。

## AI チャット / CLI・MCP サーバー

### GUI 内蔵 AI チャット

画面右上の「AI チャット」ボタンからパネルを開き、OpenAI 互換 API (OpenAI / Ollama / LM Studio)、Gemini API、または ACP (Gemini CLI などの外部 CLI エージェント) を設定して利用できます。現在の基板サイズや DRC 結果を参照しながら切削条件を相談でき、API モードでは AI からのツール呼び出しで設定変更やプリセット適用がリアルタイムにプレビューへ反映されます。

### CLI / MCP サーバー (`altaircam-cli`)

Releases に同梱されている `altaircam-cli` を使うと、コマンドライン操作および外部 AI エージェントとの MCP (Model Context Protocol) 連携が可能です。

```bash
# プロジェクト状態やDRC結果をJSONで取得
altaircam-cli info --b-cu board-B_Cu.gbr --edge board-Edge_Cuts.gbr --drill board.drl

# Gコードを生成して出力
altaircam-cli generate --layer b_cu --output b_cu.nc --b-cu board-B_Cu.gbr
```

MCP クライアント（Claude Desktop 等）に登録する場合の設定例：

```json
{
  "mcpServers": {
    "altaircam": {
      "command": "C:\\path\\to\\altaircam-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

## リリース作成手順

`v` から始まるバージョンタグをプッシュすると、GitHub ActionsがWindows用の実行ファイルをビルドして自動でReleasesに公開します。

```bash
git tag v2.0.1
git push origin v2.0.1
```

## ライセンス

[GNU GPL v3 (GPL-3.0-or-later)](LICENSE) のもとで公開しています。アルゴリズムの参考元については [ATTRIBUTION.md](ATTRIBUTION.md) を参照してください。

## コントリビューション

バグ報告や機能要望、プルリクエストについては [CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。
