<div align="center">
  <img src="src-tauri/icons/order.png" alt="Order ロゴ" width="80" height="80" />
  <h1>Order</h1>
  <p>
    <strong><code>Alt + Space</code> ひとつで呼び出せる、Windows 11 向けの高速ランチャー＆AIアシスタント。</strong><br />
    メモ・タスク記録、ファイル検索、計算、AI への質問までを、今開いている作業を止めずに完結できます。
  </p>

  <p>
    <a href="https://github.com/shimizu-takahiro/order/actions/workflows/windows.yml"><img src="https://github.com/shimizu-takahiro/order/actions/workflows/windows.yml/badge.svg" alt="Windows CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-3B82F6?style=flat-square" alt="MIT License" /></a>
    <img src="https://img.shields.io/badge/Windows_11-x64-0078D4?style=flat-square" alt="Windows 11 x64" />
    <img src="https://img.shields.io/badge/Version-0.2.0-111827?style=flat-square" alt="Version 0.2.0" />
  </p>

  <p>
    <a href="https://github.com/shimizu-takahiro/order/releases">
      <img src="https://img.shields.io/badge/Download_for_Windows_11_(x64)-Order_0.2.0-E85D4A?style=for-the-badge" alt="Download Order 0.2.0 for Windows 11 x64" />
    </a>
  </p>

  <p>
    <a href="#features">できること</a> ·
    <a href="#install">インストール</a> ·
    <a href="#usage">使い方</a> ·
    <a href="#settings">設定・AI連携</a> ·
    <a href="#faq">FAQ</a> ·
    <a href="#development">開発者向け</a>
  </p>

  <br />
  <table>
    <tr>
      <td align="center" width="57%">
        <img src="docs/assets/launcher-rainbow.png" alt="半透明ガラスの Order ランチャーバー（虹色背景）" width="100%" /><br />
        <sub><strong>ランチャーバー</strong>（<kbd>Alt</kbd> + <kbd>Space</kbd>）— 背景が透ける半透明ガラス UI</sub>
      </td>
      <td align="center" width="43%">
        <img src="docs/assets/popup-rainbow.png" alt="半透明ガラスの Order AI 応答ポップアップ（虹色背景）" width="100%" /><br />
        <sub><strong>AI 応答ポップアップ</strong> — 作業を止めずに返答をリアルタイム表示</sub>
      </td>
    </tr>
  </table>
  <sub>透過度（Tint）は設定画面のスライダーで <code>0%</code>（完全クリア透過）〜 <code>100%</code>（不透明）まで自由に調整できます。</sub>
</div>

---

<a id="features"></a>

## Order でできること

Order は Windows 11 のタスクトレイに常駐する、軽量・高速なコマンドバーです。

- ⚡ **一瞬で開いて、作業の邪魔をしない**  
  <kbd>Alt</kbd> + <kbd>Space</kbd>（またはトレイアイコンのクリック）で画面中央に即座に表示。AI からの返答は画面端のポップアップに少しずつ表示されるため、今使っているウィンドウのフォーカスを奪いません。
- 🖼️ **画像・ファイル・画面の切り取りをそのまま添付**  
  コピーした画像やファイルの貼り付け（<kbd>Ctrl</kbd> + <kbd>V</kbd>）、ブラウザやエクスプローラーからのドラッグ＆ドロップ、画面の一部分を切り取るキャプチャ（<kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>S</kbd>）に対応しています。
- 📝 **手元のノートやフォルダにすぐ記録**  
  **Obsidian / Logseq / Zettlr / Foam** に対応。特別なノートアプリを使っていない場合でも、普通の Markdown フォルダ（初期設定は `ドキュメント\Order Notes`）にタスクやメモをすぐ残せます。
- 🪟 **背景が透けるガラス UI と自在なカスタマイズ**  
  すりガラス（Acrylic）、背景の文字がそのまま読める **Clear glass（クリア透過）**、不透明まで、`0%〜100%` のスライダーで見た目を調整可能。定型 AI プロンプトやよく使うアプリの起動も画面から追加できます。

---

<a id="install"></a>

## インストール（Windows 11 x64）

1. **[GitHub Releases](https://github.com/shimizu-takahiro/order/releases)** から、お好みのファイルを選びます。
   - **通常インストール（おすすめ）:** `Order_0.2.0_x64-setup.exe` をダウンロードして実行し、スタートメニューから **Order** を開きます。
   - **インストール不要（ポータブル版）:** `Order_0.2.0_x64-portable.zip` を任意のフォルダに展開し、`order.exe` を起動します（同梱の `release` フォルダはそのまま残してください）。
2. タスクトレイに Order のアイコンが表示されたら準備完了です。<kbd>Alt</kbd> + <kbd>Space</kbd> を押して呼び出せます。
3. パソコン起動時に自動で立ち上げたい場合は、トレイアイコンを右クリックして **Start at sign-in** をオンにしてください。

> [!NOTE]
> **初回起動時に「Windows によって PC が保護されました」と表示された場合**  
> 現状は、コード署名証明書を付けていないため Windows SmartScreen の警告が出ることがあります。ファイルを確認したうえで、**「詳細情報」→「実行」** を選んで起動してください。

<details>
<summary>必要なランタイム（ほとんどの Windows 11 環境には導入済みです）</summary>

Order は Windows 標準のシステムランタイムを利用します。もしセットアップ時に不足の案内が出た場合は、以下を Microsoft 公式ページからインストールしてください。

- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download-section)
- [Microsoft Visual C++ 再頒布可能パッケージ（x64）](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170)

</details>

<a id="uninstall"></a>

### アンインストール

事前にタスクトレイの Order アイコンを右クリック → **Quit** で終了してください。

- **通常インストール版:** Windows の **設定 → アプリ → インストールされているアプリ** から **Order** を選び、**アンインストール** を実行します（サインイン時自動起動の登録も自動で解除されます）。
- **ポータブル版:** **Start at sign-in** をオンにしていた場合は終了前にオフにしてから、展開したフォルダごと削除してください。

> ノート・設定・会話履歴はアンインストール後もそのまま残ります。設定や履歴まですべて削除したい場合は、エクスプローラーで `%APPDATA%\Order` と `%LOCALAPPDATA%\Order` を手動で削除してください（ノート本体は保存先フォルダに残ります）。

---

<a id="usage"></a>

## よく使う操作早見表

バーを開いたら、先頭に短いキーワードを入れて <kbd>Enter</kbd> を押すだけです。マウスで一覧から選ぶこともできます。

| 入力の例 | できること |
| --- | --- |
| `a このスクショの内容を教えて` | AI に質問する（`chat` でも可）。返答はポップアップに表示され、そのまま会話できます |
| `t 牛乳を買う` | 今日のノートに未完了タスク（`- [ ]` または Logseq の `- TODO`）を追加 |
| `d` | 直近 7 日間の未完了タスクを絞り込んで完了にする（コメント付き完了にも対応） |
| `note 会議メモ...` | 今日のノートにメモ・添付ファイル・Web ページ本文の抜粋を保存（`n` でも可） |
| `calc (1200 + 350) * 1.1` | 入力しながら即座に計算し、<kbd>Enter</kbd> で答えをコピー |
| `find 請求書` / `grep 納期` | 作業フォルダ内のファイル名検索（`find`）／ファイル本文の検索（`grep`） |
| `open https://...` | Web ページやフォルダ内の書類（PDF・画像・Office 等）をプレビューして開く |
| `show` / `code` | 現在の作業フォルダをエクスプローラー（`show`）または VS Code（`code`）で開く |
| `switch` / `exec` / `History` | 作業フォルダの切替／登録アプリの起動／過去の AI 会話をオフライン閲覧・再開 |

### 覚えておくと便利なショートカット

| キー | 動作 |
| --- | --- |
| <kbd>Alt</kbd> + <kbd>Space</kbd> | Order ランチャーを開く |
| <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd> | 進行中の AI 会話をバーで開く |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | 選択中の項目に対するアクションメニューを開く |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>S</kbd> | 画面の矩形エリアを切り取って添付する |
| <kbd>Ctrl</kbd> + <kbd>V</kbd> / <kbd>Ctrl</kbd> + <kbd>O</kbd> | クリップボードから貼り付け／ファイルを選択して添付 |
| <kbd>Shift</kbd> + <kbd>Enter</kbd> | 入力欄で改行する |
| <kbd>Ctrl</kbd> + <kbd>Enter</kbd> | ノート保存後にすぐ開く／直前の AI 会話を続ける |
| <kbd>Ctrl</kbd> + <kbd>W</kbd> / <kbd>Ctrl</kbd> + <kbd>,</kbd> | 作業フォルダを切り替える／設定画面を開く |

> [!TIP]
> **キーボードなしでも操作できます。** タスクトレイアイコンをクリックしてバーを開き、右下の **Actions** ボタンから貼り付け・画面キャプチャ・フォルダ切替・履歴・設定へアクセスできます。

---

<a id="settings"></a>

## 設定とカスタマイズ

設定はすべて、トレイアイコン右クリック → **Settings**（またはバー内で <kbd>Ctrl</kbd> + <kbd>,</kbd>）からグラフィカルに変更できます。

### ノート＆保管先（Notes & Vault）

- **対応アプリ:** **Obsidian**、**Logseq**、**Zettlr**、**Foam（VS Code）**、または **普通の Markdown フォルダ**（アプリ不要）。
- **出力のカスタマイズ:** デイリーノートの保存先・日付形式・テンプレート、リンク形式（Wikilink `![[image.png]]` / 相対 Markdown リンク `![image.png](../assets/image.png)`）、画像の **Base64 直接埋め込み**、タスク記法、ノートを開くアプリを、**リアルタイムのプレビューを見ながら**設定できます。

<a id="agent-setup"></a>

### AI エージェントの連携

Order は、お手元の PC に導入されたサインイン済みの AI CLI ツールを呼び出して会話します。Order 自体がログイン情報や API キーを保存することはありません。デフォルトでは **GitHub Copilot** が利用されます。

| エージェント | 事前の準備（インストールとログイン） |
| --- | --- |
| **Copilot** | GitHub Copilot CLI（WinGet または `npm install -g @github/copilot`）を導入し、`copilot login` |
| **Claude** | [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp)（または `npm install -g @agentclientprotocol/claude-agent-acp`）を導入し、`claude auth login` |
| **Codex** | [codex-acp](https://github.com/agentclientprotocol/codex-acp)（または `npm install -g @agentclientprotocol/codex-acp`）を導入し、`codex login` |
| **Gemini** | `@google/gemini-cli` を導入し、一度 `gemini` を起動して認証（[ACP モード案内](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/acp-mode.md)） |

- フォルダ（ワークスペース）ごとに使う AI やモデル、承認ポリシー（都度確認 `ask` / 自動拒否 `deny-requests` / すべて許可 `allow-all`）を **Settings → Workspaces** で切り替えられます。

<a id="add-an-acp-agent"></a>
<details>
<summary>カスタム ACP エージェントを追加する（上級者向け）</summary>

**Settings → Agents → Add custom agent** から任意の ACP 対応実行ファイルや JavaScript エントリを登録できます。`%APPDATA%\Order\config.toml` に直接書く場合の例：

```toml
[agents.local]
title = "Local assistant"
command = 'C:\Tools\LocalAgent\agent.exe'
args = ["--acp"]
permission = "ask"
permission_mode_key = "mode"
ask_modes = ["review"]
allow_all_modes = []
```

</details>

<a id="commands"></a>

### 独自コマンド（プロンプト・アプリ・スクリプト・URL）

**Settings → Commands** から、よく使う定型 AI プロンプト、アプリ起動、URL 検索、ローカルスクリプトを自分専用コマンドとして追加できます。外部プログラムやスクリプトの実行、選択テキスト（`{selection}`）・クリップボード（`{clipboard}`）・添付ファイル（`{files}`）の受け渡し前には確認画面が表示されるため安心です。

<details>
<summary>設定ファイル（config.toml）とスクリプトフォルダの記述例</summary>

`%APPDATA%\Order\config.toml` での定義例（設定画面からの編集と同等です）：

```toml
[commands.brief]
title = "Brief"
enabled = true
aliases = ["brief", "b"]
target = { kind = "prompt", template = "次の内容を3点に要約してください。\n\n{text}" }

[commands.lookup]
title = "Lookup"
enabled = true
fields = [{ name = "query", label = "検索語", kind = "text" }]
target = { kind = "url", url = "https://example.org/search?q={query}" }
```

**スクリプトフォルダ:** **Settings → Commands → Script folders** で信頼するローカルフォルダとインタプリタ（`pwsh.exe` / `powershell.exe` / `python.exe` / `node.exe` / `bun.exe` / `deno.exe`）を紐付けると、先頭コメント（`@order.*` や [Raycast Script Commands メタデータ](https://github.com/raycast/script-commands#metadata) のサブセット）からコマンドを自動登録できます。

```powershell
# @order.title 文字数カウント
# @order.alias words
# @order.argument1 {"type":"text","placeholder":"文章"}
# @order.output panel
param([string]$Passage)
[regex]::Matches($Passage, '\S+').Count
```

</details>

---

<a id="faq"></a>

## よくある質問

- **Q. 無料ですか？データが勝手に外部へ送られることはありますか？**  
  はい、MIT ライセンスの完全無料オープンソースです。設定は `%APPDATA%\Order`、会話履歴やログは `%LOCALAPPDATA%\Order` にすべてローカル保存されます。AI に質問したときのみ、ご自身で設定した AI ツールへ入力内容が渡されます。
- **Q. Obsidian などのノートアプリを入れていなくても使えますか？**  
  はい。初期設定のまま `ドキュメント\Order Notes` に普通の Markdown ファイルとして保存されます。
- **Q. <kbd>Alt</kbd> + <kbd>Space</kbd> が他のアプリと重なって開きません。**  
  タスクトレイの Order アイコンを右クリック → **Settings → Launcher** から別のショートカットキーに変更できます。
- **Q. アンインストールしたらノートや設定・履歴は消えますか？**  
  いいえ。アプリ本体のみが削除され、保存済みのノート・設定・会話履歴はそのまま残ります。設定や履歴まですべて消したい場合は [アンインストール手順](#uninstall) をご覧ください。
- **Q. 不具合の報告や機能の要望はどこから送れますか？**  
  [GitHub Issues](https://github.com/shimizu-takahiro/order/issues) からお気軽にご連絡ください。セキュリティ上の問題については [SECURITY.md](SECURITY.md) をご確認ください。

---

<a id="development"></a>

## 開発者・コントリビューター向け

Order は **Rust + Tauri v2 + Svelte 5 + TypeScript** で構築されています。

<details>
<summary>ソースからのビルド手順（Windows 11 x64 / Rust stable / Visual Studio C++ Build Tools / Node 22.18+）</summary>

```powershell
git clone https://github.com/shimizu-takahiro/order.git
cd order
npm.cmd ci
npm.cmd run dev          # 開発モードで起動
npm.cmd run build        # リリース用バイナリをビルド (target\release\order.exe)
```

リリース用インストーラー・ポータブル ZIP・SBOM の生成は `npm.cmd run release:prepare`、検証は `npm.cmd run release:verify` を使用します。

</details>

- **開発環境・テスト・PR ガイド:** [CONTRIBUTING.md](CONTRIBUTING.md) · [行動規範](CODE_OF_CONDUCT.md)
- **詳細ドキュメント一覧:** [docs/README.md](docs/README.md)（[製品仕様](docs/spec.md) / [デザインシステム](docs/DESIGN.md) / [アーキテクチャ](docs/architecture.md) / [外部プレゼンタープロトコル](docs/presenter-protocol.md)）
- **リリース・ライセンス・変更履歴:** [0.2.0 リリースノート](docs/releases/0.2.0.md) · [CHANGELOG.md](CHANGELOG.md) · [リリース検証手順](docs/release-qualification.md) · [依存ライセンス方針](docs/dependency-licenses.md)

## ライセンス

[MIT License](LICENSE) のもとで公開されています。許容型ライセンス（Permissive License）のみを許可し、CI 上で `npm run check:licenses` による自動監査を行っています。
