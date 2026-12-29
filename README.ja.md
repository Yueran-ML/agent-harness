<p align="center">
  <img src="docs/assets/clavilux-icon.svg" width="112" height="112"
       alt="Clavilux のアイコン：黒い地に置かれたガラスのプリズム。白い光が入り、扇形の色の光が出ていきます。">
</p>

<h1 align="center">Clavilux</h1>

<p align="center">
  <strong>Python でゼロから構築した、プラグインベースのエージェントハーネス＆マルチモーダルデスクトップ環境</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <b>日本語</b>
</p>

<p align="center">
  <a href="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Python 3.11 と 3.12" src="https://img.shields.io/badge/python-3.11%20%7C%203.12-8b7fd6?labelColor=1b1b2f&logo=python&logoColor=white">
  <img alt="CI カバレッジ下限 90%" src="https://img.shields.io/badge/coverage%20threshold-90%25-8b7fd6?labelColor=1b1b2f">
  <img alt="型チェック pyright strict モード" src="https://img.shields.io/badge/types-pyright%20strict-8b7fd6?labelColor=1b1b2f">
  <img alt="リント ruff" src="https://img.shields.io/badge/lint-ruff-8b7fd6?labelColor=1b1b2f">
  <img alt="ライセンス MIT" src="https://img.shields.io/badge/license-MIT-8b7fd6?labelColor=1b1b2f">
</p>

<p align="center">
  <a href="#主な特徴">主な特徴</a> ·
  <a href="#ベンチマーク結果">ベンチマーク</a> ·
  <a href="#クイックスタート">クイックスタート</a> ·
  <a href="#エージェント機能">機能一覧</a> ·
  <a href="#マルチエージェントワークフロー">ワークフロー</a> ·
  <a href="#編集スタジオ">編集スタジオ</a> ·
  <a href="#チャットアシスタント">チャットアシスタント</a>
</p>

> 1920 年代に Thomas Wilfred が考案した光の楽器に由来します。旧称は **Columbina** です。移行手順は「[Columbina からの移行](#columbina-からの移行)」をご覧ください。

## 主な特徴

Clavilux は言語モデルをローカルの作業フォルダーにつなぎ、ファイルの読み取り・検索・編集・コマンド実行を事前の権限判定付きで行います。モデルアダプター、ツールレジストリ、セッションログ、エージェントループのすべてが軽量な `asyncio` カーネル上のプラグインとして構成され、ターミナル CLI とクロスプラットフォームのデスクトップアプリの両方で利用できます。

<p align="center">
  <img src="docs/assets/demo.gif" width="100%"
       alt="ターミナルの Clavilux：エージェントが check.py と calc.py を読み、calc.py を直し、python check.py を実行する前に確認を求め、何が誤っていたかを説明します。">
</p>
<p align="center">
  <sub>記録した DeepSeek の実行をターミナルで再生（ツールはローカルで実実行）。<a href="docs/assets/README.md#the-demo">作り方</a></sub>
</p>

| 構成要素 | 主な機能 |
| --- | --- |
| **プラグイン式コア** | OpenAI Chat Completions（既定は DeepSeek）と Anthropic Messages API（キャッシュ・思考表示対応）、自動圧縮、中断後の再開、Docker サンドボックス、スキル、フック、MCP サーバーに対応。 |
| **マルチエージェント・ワークフロー** | 複雑なタスクを複数のサブエージェントに並列分割し、エージェントツリーや費用をリアルタイム監視。実行中の介入や Markdown ワークフローとしての保存も可能。 |
| **編集スタジオ** | Windows・macOS 向けの GPU ネイティブ動画・音声・カラー・コンポジット・フォトスタジオ。人とエージェントが同じタイムラインと取り消し履歴を共有。 |
| **チャットアシスタント** | 独自の Feishu/Lark・WeCom・QQ ボットを接続し、個別チャットや分離されたグループ会話に対応。アシスタントごとにモデルと思考の深さを設定可能。 |

## ベンチマーク結果

Clavilux は AgenticVBench v1.0 のショット並べ替え課題 27 問のうち **21 問で満点**を獲得しました。元の映像で隣り合うショット 340 組のうち、**318 組**が正しい順序で隣り合っていました（93.5%）。「レストランでの会計」では、順序を入れ替えた 19 ショットをすべて元の位置に戻し、4K で書き出しました。

| ベンチマーク | Clavilux で使用したモデル | 評価対象 | ローカルでの結果 |
| --- | --- | ---: | --- |
| [AgenticVBench v1.0](https://agenticvbench.com/leaderboard/v1.0) · 動画編集 | GPT-6.2 Sol | 自動採点対象の 62/64 問 | 平均 **73.18/100** 点、36 問で満点 |
| [FrontierHarness](https://frontierharness.org/) · ターミナル操作 | DeepSeek V4.1 Flash 1214 | 56/62 問 | **37/56** 問に合格（66.1%） |
| [CameraLogBench](https://github.com/MediaStorm-Tech/MediaStormBench) · 実写カラーチャート | GPT-6.1 Sol | 30/30 枚 | 12 種類のエンコーディング別平均正解率 **83.33%** |
| CameraLogBench · 実写映像 | GPT-6.1 Sol | 120/330 本を無作為抽出 | 第 1 候補の正解率 **15.83%**（19/120） |

<details>
<summary><strong>Codex、Claude Code、OpenCode の公開結果との比較</strong></summary>

Clavilux はローカルの Docker コンテナで課題を実行しました。他のエージェントの数値は 2026-12-29 時点の公開記録です。下表ではモデルとエージェントの組み合わせを比較しています。Clavilux の今回の結果は公式ランキングには登録していません。

| 指標 | Clavilux | Codex | Claude Code | OpenCode |
| --- | ---: | ---: | ---: | ---: |
| 動画編集 · 64 問換算の平均点（100 点満点） | **70.89–74.01** | ≈38.91 | ≈31.72 | ≈26.75 |
| ターミナル操作 · 共通の 56 問での合格数 | 37 | 35 | 34 | 39 |
| 実写カラーチャート · エンコーディング別の平均正解率 | 83.33% | 91.67% | 100% | — |
| 実写映像 · 第 1 候補の正解率 | 15.83% | 21.52% | 27.58% | — |

**動画編集。** Clavilux の平均点は、絵コンテに沿った編集 18 問で 72.22 点、ショットの並べ替え 27 問で 87.85 点、映像・音声の修復 17 問で 50.88 点でした。元の音声を入手できなかった二問は、両方を 0 点として下限を、両方を 100 点として上限を計算しました。公開スコアは各分野の全問題数（18、28、18）で加重平均し、各エージェントで換算後の平均が最も高い組み合わせを採用しました。Codex は GPT-5.6-sol、Claude Code は Claude Fable 5、OpenCode は GPT-5.5 を使用しています。各問の実行回数はローカルで一度、公開評価では 3 回です。

**ターミナル操作。** いずれも DeepSeek V4.1 Flash 1214 を最大の推論強度で使用しました。ローカルでは DeepSeek 公式 API、公開評価では MiniMax のホスティングを利用しています。Clavilux は各問で最初に有効な採点が得られた結果を使い、その後の改良は反映していません。比較対象は Codex CLI、Claude Code、OpenCode 2.2.7 です。

**カメラの Log エンコーディング識別。** Clavilux は 27/30 枚のカラーチャートでエンコーディングを正しく識別しました。各エンコーディングの重みは同じです。[MediaStorm のツール使用時のランキング](https://tech.ysjf.com/mediastormbench/#leaderboard)では、Codex と GPT-6.1 Sol、Claude Code と Claude Opus 5.5 の組み合わせが実写映像 330 本すべてを評価しています。OpenCode の掲載はありません。この研究結果には [CC BY-NC 4.0 のデータセット](https://huggingface.co/datasets/mediatech-tech/MediaStormBench)を使用しました。

</details>

## クイックスタート

### デスクトップアプリ

[Releases](https://github.com/Yueran-ML/agent-harness/releases) から Python とバックグラウンドサービスを内蔵したパッケージをダウンロードできます。ウィンドウの詳細は [desktop/README.md](desktop/README.md) をご覧ください。

Windows のスタジオには Direct3D 12 対応の GPU と新しいドライバーが必要です。AI モデルには Microsoft Visual C++ 再頒布可能パッケージ（x64）も必要です。Windows の初回起動時に DirectX Shader Compiler の使用条件を確認します。更新時はトレイまたはメニューバーから終了し、新版を別のフォルダーに展開してください。データはアプリの外に保存されます。

- **Windows 10/11（x64）：** `Clavilux-…-windows-x64.zip` を展開して `Clavilux.exe` を開きます。未署名のため、初回のみ SmartScreen で「詳細情報」→「実行」を選びます。
- **macOS 12+（Apple シリコン）：** `Clavilux-…-macos-arm64.zip` を展開し、`Clavilux.app` を「アプリケーション」フォルダーに移したあと、ターミナルで次のコマンドを一度実行します。

```bash
xattr -dr com.apple.quarantine /Applications/Clavilux.app
```

初回起動時はモデルサービス、API キー、任意の GitHub サインイン、プロジェクトフォルダーの設定を案内します。プロジェクトを開かずに話せる読み取り専用の「チャットだけ」モードもあります。

### コマンドライン

Python 3.11+ が必要です。[PyPI](https://pypi.org/project/clavilux/) からインストールできます（[uv](https://docs.astral.sh/uv/) による独立インストールにも対応）。

```bash
pip install clavilux          # or: uv tool install clavilux
clavilux setup                # choose provider, model, and API key
clavilux                      # interactive session in current directory
clavilux run "What does this project do? Answer in three sentences."
```

| 主なコマンド | 用途 |
| --- | --- |
| `clavilux doctor` | モデルサービスへの接続、シェル、サンドボックス構成を一括診断。 |
| `clavilux balance` | アカウント残高を確認（現時点では DeepSeek のみ対応）。 |
| `clavilux login github` | GitHub にサインインし、issue・PR・チェックの参照、クローン、プッシュ、PR 作成、コメントを実行（書き込み系操作の前に毎回確認）。 |
| `clavilux reasoning-language zh` | 次のターン以降の推論言語を全体設定（`zh`・`en`・`ja`・`none`）。 成功時に出力はありません。 |
| `clavilux --cwd DIR` | 指定したディレクトリでエージェントを実行。 |
| `pip install "clavilux[mcp]"` | Model Context Protocol（MCP）サーバー用の追加パッケージをインストール。 |

<details>
<summary><strong>対応プロバイダー・キー保存・環境変数</strong></summary>

**DeepSeek**、**OpenAI**、**Anthropic（Claude）**、**Google（Gemini）**、**OpenRouter**、**Moonshot**、**Zhipu**、**SiliconFlow**、さらにローカルの **Ollama** と **LM Studio** を名前で選択でき、OpenAI Chat Completions 互換の他サービスも URL で追加できます。API キーはシステムのキーリング（Windows 資格情報マネージャー / macOS キーチェーン、未搭載時は `~/.clavilux`）に保存され、プロファイルやセッションには書き込まれず、エラーメッセージからも自動的に除去されます。

環境変数は保存済みのキーより優先されます。既定では DeepSeek に接続し、`DEEPSEEK_API_KEY` を参照します。

```powershell
# PowerShell (Windows)
$env:DEEPSEEK_API_KEY = "your-key"
```

```bash
# Bash / Zsh (Linux & macOS)
export DEEPSEEK_API_KEY="your-key"
```

</details>

## エージェント機能

| 機能 | コマンド / ツール | 概要 |
| --- | --- | --- |
| **ウェブ参照** | `web_fetch`、`web_search` | 公開ページをテキスト取得し、キーなしで DuckDuckGo を検索（`clavilux search-key tavily` / `clavilux search-key brave` で Tavily / Brave に切替可）。ローカル・内部ネットワークは遮断。 |
| **画像入力** | `read` / スクショ貼付 | 画像対応モデルへローカル画像を渡し、デスクトップ入力欄へペーストしたスクリーンショットも送信可能。 |
| **言語サーバー** | `lsp` | ファイル変更後に診断結果を自動付与し、定義・参照・シンボル検索に対応。 |
| **巻き戻し** | `/rewind`、`/rewind N` | PATH に Git が必要です。保存済みのスナップショットが残るターンの開始時点に戻せます。Git の無視対象、メディア、キャッシュは対象外です。 |
| **計画モード** | `/plan` | ファイルを変更せず、読み取りと設計検討のみを実行。 |
| **コンテキストと統計** | `/context`、`/compact`、`/verdict` | `/context` で使用量を確認し、`/compact [残す内容]` で会話を要約します。`/verdict right` または `/verdict wrong` で直前のターンを評価し、`clavilux sessions stats` で正答率、費用、無駄な支出を集計します。 |
| **会話の書き出し** | `/export`、`/export md` | 会話を単一の HTML ページまたは Markdown ファイルへ書き出し。 |
| **構造化出力** | `clavilux run --output-schema FILE` | 指定した JSON Schema に準拠した JSON のみを出力。 |
| **Docker サンドボックス** | `clavilux --sandbox docker` / `CLAVILUX_SANDBOX=docker` | 作業ディレクトリのみをマウントしたコンテナ内でコマンドを実行（既定はネットワークなし、許可ホスト指定可）。 パッチで `sandbox.docker.network: allowed` と `allowed_hosts` を指定すると接続先を制限できます。 |
| **定期タスク** | `clavilux schedules add` | デスクトップでプロジェクトを開いた状態で数分ごと・毎時・毎日・毎週に自動実行します。ホームやチャットだけでは動作せず、承認が必要な操作は許可ルールがない限り拒否されます。 |
| **ワークツリー** | `clavilux worktrees add NAME` | タスク専用のブランチ写しを作成し、完了後にマージまたは破棄。 |
| **エディター連携** | `clavilux acp` | Agent Client Protocol（ACP）を通じて Zed などのエディターと連携。 |
| **動画ツール** | `CLAVILUX_VIDEO=1` | 文字起こしからのカット編集、字幕生成、カラーページのノード調整、ショットマッチ、書き出しをスタジオと同じタイムラインで実行（デスクトップ設定の「動画ツール」からも切替可）。 pip 版にエンジンは含まれません。`CLAVILUX_ENGINE` にデスクトップ版の `resources/engine/clavilux-engine.exe`（Windows）または `Clavilux.app/Contents/Resources/engine/clavilux-engine`（macOS）を指定してください。Linux は未対応です。 |

## MCP サーバーへの接続

`clavilux[mcp]` をインストールし、`~/.clavilux/config.yml` または `CLAVILUX_HOME` の `config.yml` を編集します。既存の `patch` リストにサーバーを追加するか、次の例からファイルを作成してください。アドレスは信頼できるサーバーのものに変更します。

```yaml
patch:
  - insert:
      - id: docs-server
        plugin: clavilux.mcp.server
        config:
          server: docs
          url: https://example.org/mcp
```

ローカルサーバーなら `url` を `command`（実行ファイルの絶対パス）と引数リスト `args` に置き換えます。プロジェクトのサービスまたは端末を再起動し、`/mcp` で接続を確認します。MCP を無効にした構成ではこれらのサーバーを読み込みません。

## マルチエージェント・ワークフロー

ワークフローは、スクリプトによってタスクを複数エージェントへ分散し、`workflow` ツールで結果を統合する仕組みです。

- **組み込み＆保存済みワークフロー：** `review`・`research`・`judge`・`migrate` を同梱し、プロジェクトの `.clavilux/workflows` や全プロジェクト共通の Markdown ワークフローも実行できます。
- **リアルタイム監視：** デスクトップの「ワークフロー」（`Ctrl+Shift+J`、macOS は `⇧⌘J`）で、タスク別の進捗・費用・スクリプト・ログ・エージェントツリーを一望できます。
- **実行中の操作：** 稼働中のエージェントへの追加指示、待機中エージェントのプロンプト変更、ステップのスキップ、実行結果のワークフロー保存に対応します。

## 編集スタジオ

プロジェクトでスタジオを開き、メディアページから素材を読み込みます。エディットでタイムラインにドラッグし、分割やトリミングを行います。デリバーで保存先を選び、レンダーを開始します。

デスクトップアプリには、DaVinci Resolve にならった操作体系とショートカットを持つ GPU ネイティブの編集スタジオ（Windows・macOS 対応）を統合しています。人とエージェントが同一タイムラインと一つの取り消し履歴を共有し、エージェントが編集済みの動画もスタジオでそのままタイムラインとして開けます。

<p align="center">
  <img src="docs/assets/studio-tour.gif" width="100%"
       alt="Clavilux の編集スタジオ：メディアページ、四つのクリップのタイムラインを再生するエディットページ、Offset と Gain のホイールで映像を暖かくするカラーページ、メーターが動く Fairlight ページ、デリバーページ。">
</p>
<p align="center">
  <sub>編集スタジオ各ページの画面録画。<a href="docs/assets/README.md#the-studio">作り方</a></sub>
</p>

| ページ | 主な機能 |
| --- | --- |
| **メディア（Media）** | メディアプール、マルチカム同期（タイムコード・イン/アウト・音声）、クリップごとの入力カラースペース・LUT・逆 DRT 設定。 |
| **カット＆エディット（Cut & Edit）** | ソース／タイムラインのデュアルビューア、ビデオ・オーディオ・字幕トラック編集、マルチカムグリッド（最大 3 × 3 / 4 × 4）、トランジション、タイトル、速度変更、Resolve 形式のショートカット。 |
| **コンポジット（Fusion）** | ノードグラフ合成（`MediaIn`/`MediaOut`、Merge、Transform、Background、各種マスク、Blur、Mosaic、Delta Keyer、Text+、Tracker、Planar Tracker）、インスペクタ、スプラインエディター。 |
| **カラー（Color）** | シリアル／パラレル／レイヤーのノードツリー、クリップ・グループ・タイムライン別のグレード、プライマリー／Log、カスタム＆6 種の HSL カーブ、HSL/RGB/LUM クオリファイアー、追跡対応パワーウィンドウ、ライブプレビュー付き LUT ブラウザー＆LUT 生成、ギャラリー／PowerGrade、5 種のスコープ、ショットマッチ、オートカラー。 |
| **カラー管理＆HDR** | OpenColorIO による DaVinci YRGB、Color Managed、ACEScct、ACEScc に対応。Windows HDR・macOS EDR 表示と 10 bit HLG/PQ HDR 書き出しをサポート。 |
| **フォト（Photo）** | Resolve 21 準拠のアルバム・ビューア／ライトボックス・RAW 設定／フォト／美顔／エフェクト／ファイルのインスペクタ、Lightroom 互換のレーティング・フラグ・カラーラベル操作、切り抜き・傾き補正、バージョン比較、設定同期、フォルダー書き出し。 |
| **オーディオ（Fairlight）** | エディットページと音声トラック・音量／パンのキーフレームを共有。トラック＆バスミキサー、センド、サラウンドパン、EQ、Dynamics、挿入エフェクト、オートメーション、リアルタイムメーター、ラウドネス解析（`video_loudness`・`video_duck`）、YouTube／Spotify 向け作業目標プリセットを搭載。 |
| **デリバー（Deliver）** | レンダーキューと再利用可能なプリセット。H.264・HEVC・AV1・ProRes・DNxHR（MP4/MOV/MXF）および WAV/M4A/FLAC/MP3/Opus 出力、フレームレート変更、ラウドネス規格、SRT／内蔵／焼き込み字幕、透かし、データ焼き込みに対応。 |

エンジンは Windows（`resources/engine`）および macOS（`Clavilux.app/Contents/Resources/engine`）のパッケージに同梱され、開発時は `engine/` または `CLAVILUX_ENGINE` から検出されます。Linux では編集スタジオの入口のみ無効化され、その他の機能は通常どおり利用できます。

## チャットアシスタント

自身のボット認証情報を使って、普段のチャットアプリから Clavilux と対話できます。

| プラットフォーム | 導入と CLI 設定 | 個別チャット | グループチャット | 作業フォルダー |
| --- | --- | --- | --- | --- |
| **[Feishu](https://www.feishu.cn) / Lark** | `pip install "clavilux[feishu]"` · `clavilux feishu --setup` | カスタムアプリ（本人のみ）。共有ドキュメントとテキストを読み取り、`SKILL.md` 送信でスキル追加可。コマンド実行なし。 | — | `~/Clavilux/feishu`（書き込み許可は任意） |
| **[WeCom](https://work.weixin.qq.com)** | `pip install "clavilux[wecom]"` · `clavilux wecom --setup` | スマートボット（API 長時間接続）。テキスト、音声文字起こし、テキストファイルに対応。 | `@メンション` でグループごとに応答。各グループの `groups/` 内のみ読み取り専用。 | `~/Clavilux/wecom` (個別チャットは書き込み許可を設定可能) |
| **[QQ](https://q.qq.com)** | `pip install "clavilux[qq]"` · `clavilux qq --setup` | WebSocket ボット（既定でサービスの推論設定を継承）。ファイル変更・コマンド実行・個人指示の参照なし。 | `@メンション` でグループごとに応答。`remember` ツールで 4000 文字のグループ記憶を管理。 | `~/Clavilux/qq` (`groups/<name>/memory.md`) |

いずれもデスクトップアプリの「設定」から構成でき、トレイ（macOS ではメニューバー）常駐やログイン時起動、アシスタントごとの `--model`・`--effort` 指定に対応しています。

## Columbina からの移行

移行前にトレイまたはメニューバーから Columbina を終了し、データをバックアップしてください。初回起動時に `%APPDATA%\Columbina` または `~/Library/Application Support/Columbina` が同じ場所の `Clavilux` に変わります。旧版に戻す際は、起動する前に[リリースノート](https://github.com/Yueran-ML/agent-harness/releases)に従ってフォルダー名を戻してください。macOS ではログイン時の起動を再設定してください。

PyPI パッケージとコマンドは `clavilux` に変更されました（uv の場合は `uv tool uninstall columbina` のあとに `uv tool install clavilux` を実行します）。

```bash
pip uninstall columbina
pip install clavilux
```

初回起動時に `~/.columbina` → `~/.clavilux`、プロジェクト内の `.columbina` → `.clavilux`、アシスタント用の `~/Columbina` → `~/Clavilux`、Windows の AI モデル格納先 `%LOCALAPPDATA%\Columbina` → `%LOCALAPPDATA%\Clavilux` が自動移行されます。対応する `CLAVILUX_…` 環境変数が未設定であれば、従来の `COLUMBINA_…` 変数も引き続き有効です。

フックのコマンドに `.columbina` と直接書いたパスは `.clavilux` に更新してください。フックでは `COLUMBINA_PROJECT_DIR` と `CLAVILUX_PROJECT_DIR` の両方が使えます。

## ドキュメント

[サンプル集](examples/)には[カーネルのデモ](examples/kernel_demo.py)、[時計](examples/clock.py)、[Git プッシュの保護](examples/no_push.py)、[プラグイン設定手順付きの単語カウンター](examples/word_count.py)があります。

- [デスクトップアプリ技術資料（英語）](desktop/README.md) — ショートカット一覧、トレース画面、ワークフロー UI、編集スタジオの仕組み。
- [ベンチマーク表](docs/bench/README.md) — DeepSeek の二つのモデルでの測定結果、構成要素ごとの比較、費用内訳。
- [アセットと録画について](docs/assets/README.md) — アイコン、ターミナルデモ、編集スタジオ録画の制作方法。

## ライセンス

コードとドキュメントには MIT ライセンスを適用します。詳細は [LICENSE](LICENSE) をご覧ください。

デモ内の第三者の素材には個別のライセンスが適用されます。[素材一覧](docs/assets/README.md)をご覧ください。DaVinci Resolve、Fusion、Fairlight は各権利者の商標です。Clavilux は独立したプロジェクトであり、権利者との提携や推奨はありません。
