<div align="center">
  <img src="src-tauri/icons/order.png" alt="Order logo" width="72" height="72" />
  <h1>Order</h1>
  <p><strong>A fast, keyboard-driven Windows 11 command launcher, PKM note capture bar, and AI-agent companion.</strong></p>
  <p>
    <a href="https://github.com/shimizu-takahiro/order/actions/workflows/windows.yml"><img src="https://github.com/shimizu-takahiro/order/actions/workflows/windows.yml/badge.svg" alt="Windows CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%2011%20x64-0078D4.svg" alt="Windows 11 x64" />
    <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%C2%B7%20Rust%20%C2%B7%20Svelte%205-ff6b57.svg" alt="Tauri v2, Rust, Svelte 5" />
  </p>
</div>

<p align="center">
  <img src="docs/assets/order-preview.png" alt="Order Launcher and AI Response Popup" width="100%" />
</p>

Order sits quietly in the Windows 11 system tray. Press **Alt+Space** (or click its tray icon) to open the launcher near the center of your active monitor, capture tasks or notes to your PKM vault or plain Markdown folder, search workspaces, attach files/clipboard/screen snips, run custom commands, and talk to local AI agent CLIs whose answers stream into a non-focus-stealing popup.

### Highlights

- **Obsidian Glass UI & Clear Transparency:** Unified Windows 11 Acrylic, Compatibility Acrylic, blur-free **Clear glass (see through)** mode, or Solid fill—with a full `0%–100%` tint slider so background window text can stay completely readable.
- **PKM-Agnostic Notes & Vault:** Built-in adapters for **Obsidian**, **Logseq**, **Zettlr**, **Foam (VS Code)**, and **Plain Markdown folders** (no vault app needed), with **Wikilinks**, portable **relative Markdown links**, and **inline Base64 image embedding** (`data:image/...;base64,...`).
- **AI Agent Popup (ACP):** Streams answers, tool activity, and approval prompts from GitHub Copilot, Claude, Codex, Gemini, or custom ACP agents without stealing keyboard focus—and exposes an opt-in `--presenter-stdout` protocol for external 3D character renderers.
- **100% Permissive Open Source:** MIT-licensed with automated SPDX enforcement (`npm run check:licenses`) across every Rust and npm dependency.

| Action | Current behaviour |
| --- | --- |
| `TODO` | Adds a task (`- [ ]` or Logseq `- TODO`) to today's daily note, with linked or Base64-embedded images and attached files |
| `DONE` | Lists open tasks from today and the preceding seven days. Completes the selected task in its original note or logs new completed work today |
| `NOTE` | Saves customizable timestamped Markdown, page excerpts, and attachments to today's daily note |
| `CHAT` / `ASK` | Sends text and attachments to the workspace’s agent. Responses stream in the popup and conversations continue in the bar |
| `SWITCH` / Workspace | Filters recent workspaces and switches the working directory and defaults for new conversations |
| `History` | Reopens a saved conversation and its attachments |
| `SHOW` | Opens the active workspace in File Explorer |
| `CODE` | Opens the active workspace in Visual Studio Code |
| `OPEN` | Previews and opens a document or an HTTP or HTTPS link |
| `CALC` | Previews arithmetic below the launcher and copies the result with Enter |
| `FIND` | Finds filenames in the active workspace and shows their relative paths |
| `GREP` | Finds matching lines in workspace text files and shows their locations and snippets |
| `EXEC` | Lists registered apps and opens the selected one after review |

**Order 0.2.0 for Windows 11 x64.** Prebuilt binaries are currently unsigned. Read the [release notes](docs/releases/0.2.0.md) and [changelog](CHANGELOG.md) for what is included.

## Install

Before installing or upgrading, ensure [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download-section) and the [Microsoft Visual C++ v14 x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) are installed. Order relies on the system copies.

Quit any running copy of Order and choose one package from [GitHub Releases](https://github.com/shimizu-takahiro/order/releases) (or [build from source](#development)):

- Run `Order_0.2.0_x64-setup.exe` for a per-user installation. Open **Order** from Start.
- Extract all of `Order_0.2.0_x64-portable.zip` to a folder you control and run `order.exe`. Keep its `release` directory beside the executable.

> **Unsigned binary notice (Windows SmartScreen):** Because Order is an independent open-source release without a commercial EV code-signing certificate, Windows SmartScreen may display *"Windows protected your PC"* on first launch. Verify your download against `SHA256SUMS` from the GitHub Release first:
>
> ```powershell
> Get-FileHash .\Order_0.2.0_x64-setup.exe -Algorithm SHA256
> ```
>
> Once the hash matches, choose **More info → Run anyway** (or build directly from source).

Both packages share the same per-user settings and conversation history. Right-click the tray icon and choose **Start at sign-in** to register your copy; choosing it again removes that registration. Uninstalling retains your notes, settings, and history.

## Use

- **With a mouse**, click the Order tray icon to open the launcher. Choose an action or result from the list and use **Actions** for alternate operations, workspaces, history, paste and screen capture. Search and task rows have their own Actions buttons. For text entry, use **On-Screen Keyboard** from the tray menu or paste from the clipboard.
- **With a keyboard**, use **Alt+Space** for the launcher and **Alt+Shift+Space** for the active conversation. Use **Tab**, **Shift+Tab**, the arrow keys and **Enter** to navigate and act. **Ctrl+K** opens the same Actions menu. The launcher's **Move launcher with arrow keys** command opens the Windows move controls. **Win+B** reaches the tray if a launcher shortcut is unavailable.

Type **chat** followed by Space to select ASK. Order adds the `chat`, `switch`, `calc`, `find`, `grep`, `note`, `n`, and `exec` aliases when the names are available. Custom alias lists keep their existing behavior.

Press **Alt+Space**, type **`t buy milk`** and press **Enter** to add `- [ ] buy milk` (or `- TODO buy milk` in Logseq mode) to today's note. **Shift+Enter** adds a continuation line. Use **Ctrl+Enter** to save and open the affected note in your configured app.

Type **`d `** to list open tasks, then type a filter. Use the arrow keys and **Enter** to complete the highlighted task. Each row shows its date and line. For a nonrecurring task, **Ctrl+K** → **Complete with comment…** opens a separate field. Type the comment and press **Enter** to complete the task, or **Ctrl+Enter** to open the note afterward. Choose **Log as done** to append a new checked item. The picker refreshes when notes change. If the selected task becomes ambiguous or disappears, select again.

**Capture a note.** Type **`note `** and enter Markdown. Use **Shift+Enter** for a new line and **Ctrl+O** for files. Paste, drop, and screen capture also work in NOTE. **Enter** saves under **Captured** in today's daily note. **Ctrl+Enter** saves and opens that note. Change the heading under `[actions.note]` in `%APPDATA%\Order\config.toml`.

To capture a web page, start a NOTE with the public HTTPS URL on its own. Press **Ctrl+K** and choose **Include page text…** for a preview. Order fetches UTF-8 HTML or plain text without using your browser session. The fetch has a 10-second timeout and a 1 MiB response limit. **Include excerpt** inserts up to 4,000 characters into your draft for editing. **Keep link only** returns to the link, including when the preview fails. Press **Enter** in the composer to save either draft.

**Attach to a task.** Type **`t Review invoice`** or **`d Reviewed invoice`**. Paste files or a screenshot with **Ctrl+V**, drop files or browser images onto the composer, or choose files with **Ctrl+O**. Press **Shift+Tab** to focus the first chip. Use **Left/Right** to navigate, **Space** to preview, **Delete** to remove and **Tab** to return to the text. Press **Enter** to save. With attachments, DONE logs a new checked entry. An attachment-only entry takes its title from the first filename.

**Snip a rectangle.** Choose **Actions → Capture screen area** or press **Ctrl+Shift+S** in the launcher, then drag across the frozen screen. From the keyboard, use the arrows to position the crosshair, **Space** to start, arrows to size and **Enter** to accept. **Shift+arrow** moves ten pixels. **Esc** cancels. The launcher returns to the same text and selection.

**Ask an agent.** Set up an agent as in [Agent setup](#agent-setup). Copilot is the default. Summon Order, type **`a Explain this screenshot`**, attach the image and press **Enter** to start a thread. **Ctrl+Enter** continues the latest conversation in the active workspace. The answer streams in a popup without taking focus. You can select, scroll and copy its output, or press **Esc** to hide it when focused.

**Continue a conversation.** Press **Alt+Shift+Space** or choose **Open Conversation** from the tray to open the current thread's reply or pending request in the bar. You can change the shortcut with `hotkeys.popup`. Use **Ctrl+K** and choose a conversation or pending request. The bar shows its thread, workspace and provider and keeps a separate draft for each thread. **Esc** returns to the previous mode or draft. **Ctrl+Tab** cycles conversations in the conversation bar. Compose with **Shift+Enter** for new lines. Paste, drop, **Ctrl+O** and **Ctrl+Shift+S** work in the reply field. Press **Enter** to send, or **Ctrl+.** to stop a running turn. Failed and interrupted turns offer **Retry**. Use **Read transcript** in the bar to reach the answer by keyboard.

**Respond in the popup.** Select **Reply here** to type and send a message, or **Respond here** to answer a pending question or decide a tool request. **Done** returns to the transcript. **Return to bar** opens the same conversation in the launcher, where you can add files or capture an area. New messages continue to arrive without taking keyboard focus.

**Answer a request.** The tray and bar flag pending requests while you keep typing. For permission, choose one of the agent's offered options. In the permission view, **Alt+A** selects the one-time allow option when offered and **Alt+D** denies. For structured questions, complete the fields, select **Review answers** or press **Ctrl+Enter**, then edit, send, decline or cancel. Use these forms for non-sensitive information. Requests expire after five minutes and close if you stop the turn or the agent disconnects. Agents can also ask questions in prose, which you can answer in a normal reply.

**Switch workspaces.** Type **switch** followed by Space or press **Ctrl+W** in the launcher. Recent workspaces appear first. Type to filter by name or path, then use the arrow keys and **Enter** to switch. **Add folder…** opens the Windows folder chooser. Your draft and attachments stay in place. The footer and tray menu show the active workspace. Order remembers the selection and recent folders after a restart. TODO, DONE and NOTE use your configured Notes & Vault folder.

**Calculate.** Type **`calc 0.1 + 0.2`** to preview `0.3`, then press **Enter** to copy it. CALC supports decimal and scientific notation, parentheses, unary signs, and the operators `+`, `-`, `*`, `/`, and `^`. Syntax and arithmetic errors appear under the input. Numbers and intermediate results must stay within ±9,007,199,254,740,991. Division and powers use binary floating-point arithmetic. CALC reports a nonzero value that is too small to represent.

**Open the workspace.** Type **show** and press **Enter** for File Explorer. Type **code** and press **Enter** for VS Code. Order looks for `Code.exe` in the registered Windows app paths and standard installation directories. If it cannot find the executable, choose it in the file picker or set its absolute path in `%APPDATA%\Order\config.toml`.

```toml
[editor]
code = 'C:\Program Files\Microsoft VS Code\Code.exe'
```

**Open a document or link.** Type **open** followed by Space, then enter a path inside the current workspace or an HTTP or HTTPS URL. To open a local document elsewhere, attach that file by itself with **Ctrl+O**. Press **Enter** to review the resolved target and **Enter** again to open it with its Windows default app. Supported document types include plain text, Markdown, PDF, common images and standard Office documents.

**Launch a registered command.** Choose **Exec** or type **`exec `** to filter registered apps. You can select any command by its name or alias. Complete the fields in the composer with the mouse or **Tab**, then press **Enter** or choose the primary action. An ordinary saved command can run in one step. Put `confirm = true` on the command to inspect it first. Order also requires a review for file paths passed to external programs, clipboard or selection data, commands found in a script folder, Settings test runs and scripts that send their output elsewhere. Each review authorizes a single run for that draft, workspace and configuration.

**Search the workspace.** Type **`find report`** to find files by name. Use the arrow keys to select a result and press **Enter**. For example, `report.pdf` opens with its default app, `report.rs` opens in VS Code, and `report.exe` is revealed in File Explorer. Type **`grep retention`** to find lines containing that text. **Enter** opens the selected line in VS Code. **Ctrl+K** offers actions for the current result, including reveal, copy location and attach to a draft. Both searches match literal text using Unicode case-insensitive matching.

Searches honor `.gitignore` and `.ignore` files within the workspace. They skip hidden files and folders, links and junctions, and generated subfolders such as `node_modules`, `target`, `build` and `dist`. GREP scans UTF-8 text and skips binary or oversized files and oversized lines. The launcher shows when a search hit a limit or skipped files. Configure the defaults under `[search]` in `%APPDATA%\Order\config.toml`.

```toml
[search]
batch_size = 20
max_hits = 100
time_budget_ms = 2000
max_entries = 100000
max_total_bytes = 33554432
max_file_bytes = 1048576
max_line_bytes = 65536
snippet_chars = 160
```

**Choose a model.** In ASK, press **Ctrl+K**, choose **Choose AI model**, then select from the models your workspace provider offers. Order remembers this choice for new conversations in the workspace. **Use workspace default** clears the override. The popup header shows the model used by that session. For Copilot, Order checks WinGet and PATH and skips the VS Code shim. Each `[agents.<provider>].command` can override discovery.

To set defaults, use **Settings → Workspaces** or add a workspace to `%APPDATA%\Order\config.toml`. For a folder added in the picker, use the same workspace name. An omitted model inherits the agent default. Choose a built-in profile (`copilot`, `gemini`, `claude`, `codex`) or a custom profile from **Settings → Agents**. Each thread keeps its agent when you change settings or reopen it from History.

```toml
[[workspaces]]
name = "research"
path = 'D:\Projects\Research'
agent = "copilot"
permission = "deny-requests"
```

The default policy, `ask`, shows approval cards. `deny-requests` automatically declines requests and records each decision in the transcript. Tools already permitted by the CLI can still run. Explicit `allow-all` requests an advertised native mode. Order surfaces an error if the provider cannot supply that mode.

**Reopen or save an answer.** Type **History** in the launcher and press **Enter**. Select a thread to read its transcript offline and open that thread in the bar. A reply continues in the original workspace. If the agent cannot reopen the session, Order starts a new session with earlier turns from history and shows a note in the popup. Use **Ctrl+C** in the reply field with no text selected to copy the latest completed answer, or **Ctrl+S** to save it as Markdown under **Captured** in today's daily note. Saving the same turn again that day reuses its write receipt. Set `[actions.ask].save_heading` to change the heading.

History lives in `%LOCALAPPDATA%\Order\threads`. It includes questions, raw answers, tool activity, decisions and image copies. Form answer values go to the active agent session. History keeps the question and outcome. Workspace files remain linked by path. Order expires staged non-image copies after seven inactive days. If a conversation's history becomes incomplete after a writer failure, its saved prefix remains available in History and new turns require a new thread.

### Notes & Vault (Obsidian, Logseq, Zettlr, Foam & Plain Markdown)

Configure notes graphically in **Settings → Notes & Vault** (with a live Markdown output preview) or under `[vault]` in `%APPDATA%\Order\config.toml`:

- **Vault adapters (`kind`):** `auto` (detects `.obsidian/`, `logseq/config.edn`, `.vscode/settings.json` / `.foam/`, or falls back to plain Markdown), `obsidian`, `logseq`, `zettlr`, `foam`, or `markdown`. When `path = "auto"` and no Obsidian vault registry exists, Order automatically uses `~/Documents/Order Notes`.
- **Daily notes & templates:** Override `daily_folder`, `daily_format` (Moment and ISO/Java tokens like `YYYY-MM-DD`, `yyyy_MM_dd`, `YYYY/YYYY-MM-DD`), `daily_template` (`{{date}}`, `{{time}}`, `{{title}}`, Foam `$FOAM_TITLE`), and `note_template` (`{timestamp}`, `{date}`, `{time}`, `{text}`).
- **Links & Base64 images:** Choose `link_style = "wikilink"` (`![[image.png]]`, `[[file.pdf]]`) or `link_style = "markdown"` (portable relative links like `![image.png](../assets/image.png)`). Set `image_embed = "base64"` to embed images inline as self-contained `data:image/...;base64,...` URIs (up to 10 MiB) without copying external image files. Non-image files still copy safely into `attachment_folder` with collision numbering.
- **Task syntax & note opener:** Choose `task_style` (`auto`, `checkbox` `- [ ]` / `- [x]`, or `logseq` `- TODO` / `- DONE`) and `open_with` (`auto`, `default-app`, `obsidian`, `logseq`, `code`, or `reveal`).

Set `image_name` under `[attachments]` to rename pasted images and screen captures. Both task headings default to `Tasks`, and `[actions.done].lookback_days` controls how far back `DONE` scans for open tasks.

If a write fails, Order reopens the draft with the error. Retry the same draft after fixing the cause. A notice distinguishes a successful save followed by a failed app launch. Use **Ctrl+K** for available commands. Escape keeps an unfinished draft for 120 seconds by default.

Right-click the Order tray icon for **Open Order**, **Open Conversation**, **Settings**, **On-Screen Keyboard** or **Quit**. A second launch opens the running instance.

## Settings

Open **Settings** from the tray, **Actions → Open settings**, or **Ctrl+,** in the launcher. Ordinary preferences apply automatically once the edit is valid. Use **Apply changes** for a command, trusted folder, agent, workspace or editor change. **Ctrl+S** also applies pending edits. Change a conflicting shortcut from the tray under **Settings → Launcher**. **Reload settings** retries a failed shortcut release.

**Open config.toml** opens `%APPDATA%\Order\config.toml`. Order watches the file. Edits to unrelated settings merge automatically. If a change conflicts with your draft, the editor keeps both versions available for review. Invalid edits and failed saves preserve the last working configuration.

## Agent setup

The installer contains Order. Each agent uses its own CLI, account, and model quota. Set `agent` in a workspace to select a provider. A workspace without `agent` inherits the default provider set under `[actions.ask].agent`. That default is Copilot unless configured differently.

| Agent | Install and sign in | What Order launches |
| --- | --- | --- |
| `copilot` | Install GitHub Copilot CLI (WinGet or `npm install -g @github/copilot`) and run `copilot login`. | Native `copilot.exe --acp`, or the npm package's entry point with Node.js |
| `claude` | Install the standalone Claude ACP release or `npm install -g @agentclientprotocol/claude-agent-acp`. Sign in with `claude auth login`. | `claude-agent-acp` |
| `codex` | Install the Codex ACP release or `npm install -g @agentclientprotocol/codex-acp`. Sign in with `codex login`. | `codex-acp` |
| `gemini` | Install `@google/gemini-cli` and run `gemini` once to configure authentication. | `gemini --acp` |

Order looks for native executables and the published entry points of standard global npm packages. For other layouts, set the provider's `command` to the absolute path of its ACP executable or installed `.js`, `.mjs` or `.cjs` entry. JavaScript entries require `node.exe` on PATH. The Claude and Codex ACP adapters supply the protocol bridge for their respective CLIs. [Claude adapter](https://github.com/agentclientprotocol/claude-agent-acp) · [Codex adapter](https://github.com/agentclientprotocol/codex-acp) · [Gemini ACP mode](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/acp-mode.md)

### Add an ACP agent

In **Settings → Agents**, select **Add custom agent**. Give the profile a stable ID and the absolute path to its ACP executable or JavaScript entry point. Use the agent's documented arguments for stdio transport. Each item is one argument, including paths with spaces. Choose the profile in a workspace or a prompt command.

For example, a local agent that advertises a `mode` setting with a `review` option could use this profile. Replace the path and mode values with the ones your agent supports.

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

## Commands

Open **Settings → Commands** to search by name, alias or type. Select a row to edit it. You can also use the arrow keys to move between rows. Choose **New command** for a prompt, app, script or URL. Use **Preview & test** to see an example before you run anything. **Test in launcher** opens a saved, enabled command as a draft. You decide when to send or run it.

Settings and the launcher follow the system color scheme. Under **Settings → Launcher**, choose Windows Acrylic, Compatibility Acrylic, **Clear glass (see through)**, or Solid, adjust the `0%–100%` tint slider, reorder pins, and record shortcuts. Use **Choose keys** to build the same shortcut with a mouse.

### Custom prompt actions

For direct editing, add a table to `%APPDATA%\Order\config.toml`. A prompt uses the workspace agent by default. To choose another agent for one command, select it in the editor or set `agent` on the prompt target.

```toml
[commands.brief]
title = "Brief"
enabled = true
description = "Summarize text or attachments"
aliases = ["brief", "b"]
keywords = ["summarize"]
target = { kind = "prompt", template = "Write a three-bullet summary.\n\n{text}" }

[commands.translate]
title = "Translate"
enabled = true
fields = [
  { name = "text", label = "Passage", kind = "text" },
  { name = "language", label = "Language", kind = "choice", choices = ["English", "Japanese"] }
]
target = { kind = "prompt", template = "Translate into {language}.\n\n{text}", agent = "gemini" }
```

Type **`b `**, enter text or attach a file, then press **Enter**. In a free-text prompt, `{text}` inserts your text literally. Omitting it appends the input as a separate paragraph. A free-text prompt can be the fallback action. In a prompt with named fields, declare each input and reference it in the template. Use Preview & test to check the expansion, or request confirmation before every send. Order inserts each value once, so a placeholder inside the input stays literal. History keeps the expanded prompt.

Built-in options such as headings belong under `[actions.todo]` or `[actions.note]`. When a command shares a built-in's name, write `{ builtin = "note" }` or `{ custom = "note" }` in `default_action` and `pinned` to pick one; Settings does this for you.

### Launch commands

New and duplicated apps, scripts and URLs start disabled. Enable the command and choose **Apply changes** when it's ready. Choose **Preview command** with sample inputs to inspect the final target and arguments. Reloading settings and previewing samples only read and expand the definition.

Place each fixed argument or `{field}` in its own argument row. Fields accept text, whole numbers or a selection from named choices. `{workspace}` passes the active workspace path. Add `{files}` to pass each attached path as a separate argument. Apps accept original local files, so save a copy of screenshots or pasted images before attaching them to an app command. Scripts also accept staged files, which Order holds for the run. URL templates percent-encode fields within path segments or query values and keep their configured HTTP or HTTPS authority.

Add `{clipboard}` for clipboard text or `{selection}` for selected text in a supported Windows edit or document control. Use them as separate arguments, in a URL path or query, or in a prompt. The launcher reads requested text when you open the review. It uses that snapshot if you confirm. Check it before sending, especially when an agent or a website will receive it. Order can read a single selection from native Edit and RichEdit controls or a matching UI Automation text provider. For applications that do not expose a compatible selection, copy the text and use `{clipboard}`.

Use an absolute local `.exe` for apps. You can open Windows Terminal, Explorer, PowerShell or developer tools such as Git and dotnet with fixed arguments. For a command that takes input and needs an interpreter, choose a script and a matching absolute interpreter path. The script file is fixed, and each argument is passed separately. Apps and scripts run with your account’s access, so register only ones you trust.

| Interpreter | Local script |
| --- | --- |
| `powershell.exe` or `pwsh.exe` | `.ps1` |
| `python.exe` | `.py` |
| `node.exe` | `.js`, `.mjs`, `.cjs` |
| `bun.exe` or `deno.exe` | `.js`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts` |

The working directory defaults to the target folder. You can choose the active workspace or an absolute local directory. Up to three scripts can run at once. Stop an individual run from command activity. Each run has a 30-second timeout and bounded output.

Choose **Send output to** in the script editor. For external destinations, confirm the receiving application, agent or note in the launcher before running the script. Only complete, nonempty standard output from a successful run goes to an external destination. Order keeps errors and truncated output available in command activity.

| `output` | Effect |
| --- | --- |
| `notice` | Show a short result in the launcher. |
| `panel` | Show a scrollable plain-text result. |
| `clipboard` | Replace the Windows clipboard with the result. |
| `paste` | Return to the previously focused window and insert the text into the reviewed control. |
| `prompt` | Start a new ASK conversation with the current workspace agent. The agent receives the script output as the message. |
| `note` | Append the result under the configured heading in today's daily note. |

Paste checks the original window and focused control again before delivery. Some applications ignore text messages. Native edit controls can receive multiline text. For other controls, use single-line output or choose **Copy output** and paste manually.

These definitions are equivalent to editing the same fields in the Settings window. Replace the example paths with your local paths and set `enabled = true` on the commands you want to use.

```toml
[commands.editor]
title = 'Text editor'
enabled = false
target = { kind = 'app', executable = 'C:\Tools\Editor.exe', args = ['{files}'] }

[commands.report]
title = 'Build report'
enabled = false
cwd = '{workspace}'
fields = [{ name = 'format', label = 'Format', kind = 'choice', choices = ['text', 'csv'] }]
target = { kind = 'script', interpreter = 'C:\Python\python.exe', script = 'C:\Tools\report.py', args = ['{format}', '{files}'], output = 'panel' }

[commands.lookup]
title = 'Lookup'
enabled = false
fields = [{ name = 'query', label = 'Query', kind = 'text' }]
target = { kind = 'url', url = 'https://example.org/search?q={query}' }
```

### Script folders

Use **Settings → Commands → Script folders** to associate a trusted local folder with its interpreter. Scripts in the folder appear as read-only entries. Edit the file to change the command. Order reads metadata from the leading comments and watches the directory for changes. Reviewing a script shows the interpreter, file and arguments before the first line runs.

For example, add this file as `word-count.ps1` in a folder associated with `pwsh.exe` or `powershell.exe`.

```powershell
# @order.title Count words
# @order.alias words
# @order.argument1 {"type":"text","placeholder":"Passage"}
# @order.output panel
param([string]$Passage)
[regex]::Matches($Passage, '\S+').Count
```

The filename supplies the ID unless the header includes `@order.id`. Argument numbers start at 1. Each argument can be `text`, `integer` or a `choice` with `choices`. To pass values in a different order, add a JSON string array such as `# @order.args ["{argument1}", "{selection}"]`. Use `//` comments for JavaScript. Headers fit within the first 64 lines and 8 KiB of UTF-8. The scan is nonrecursive and limited to 512 directory entries per folder and 128 script candidates in total.

Order recognizes a subset of [Raycast’s script metadata](https://github.com/raycast/script-commands#metadata), including titles, descriptions, required input fields and compact or silent output. A script must still work with the configured Windows interpreter. Folder commands always require review.

## Known limitations

- **HDR displays.** Screen capture uses GDI, validated on SDR displays. On a display with HDR turned on, captured colours may look washed out. [Screen capture decision](docs/decisions/0006-screen-capture.md)
- **Mixed scale factors.** Capture across physical monitors with different display scaling has not been tested.
- **Gemini.** The ACP connection, images, streaming and session resume were verified with the installed Gemini CLI against a local test endpoint. A turn answered by a Google-hosted model has not been verified.
- **Hotkey conflicts.** Order registers Alt+Space with `RegisterHotKey` and has no low-level keyboard hook. If another app owns the shortcut, open **Settings → Launcher** from the tray and change it. [Hotkey decision](docs/decisions/0002-global-hotkey.md)
- **Copilot needs ACP.** Order talks to Copilot CLI only through `copilot --acp`, a public preview. There is no one-shot fallback adapter. [Agent integration decision](docs/decisions/0003-agent-integration.md)
- **Release performance.** Timed qualification and the ten-minute idle check are deferred for 0.2.0.

## External presenters

A renderer can start Order with `--presenter-stdout` and read expression, attention and activity frames from a dedicated inherited pipe. The stream has no input commands and omits conversation text by default. Adding `--presenter-text` shares a bounded preview of the visible answer with that reader. See the [presenter protocol](docs/presenter-protocol.md) for the connection, payload and privacy details.

## Development

The [product specification](docs/spec.md), [design system](docs/DESIGN.md), and [architecture](docs/architecture.md) describe Order 0.2.0. See [docs/README.md](docs/README.md) for the complete documentation index.

Windows CI checks generated bindings, the Tauri command manifest and per-window permissions, type checking, unit tests, the embedded UI build and package licenses. Run `npm.cmd run check:commands` to check the command boundary locally. After changing Rust request or catalogue types, regenerate and commit `ui/src/types.ts` with `npm.cmd run types`.

Order’s code is available under the [MIT license](LICENSE). `npm.cmd run check:licenses` checks the locked Rust and npm dependency graphs, including build and development packages, on every CI run. Append `-- --list` to see the selected license for each package. Before distributing a binary, review the [dependency patches and release notice checklist](docs/dependency-licenses.md).

Use Windows 11 with WebView2, Rust stable (MSVC), Visual Studio C++ Build Tools and Node 22.18 or newer. Clone the repository and run these commands from the repository root:

```powershell
git clone https://github.com/shimizu-takahiro/order.git
cd order
npm.cmd ci
npm.cmd run build
.\target\release\order.exe
```

Run `npm.cmd run release:prepare` or its alias `npm.cmd run installer` to prepare the unsigned installer, portable archive, notices, CycloneDX inventory, manifest and checksums under `target\order-release\dist`. `npm.cmd run release:verify` checks the staged candidate and its files. Use the [qualification procedure](docs/release-qualification.md) for functional tests and the clean-account installation lifecycle. [Release asset sources](docs/release-assets.md) explain the native and syntax license evidence.

Use `npm.cmd run dev` for a Tauri/Vite development session. Run `npm.cmd test`, `npm.cmd run check` and `cargo test --locked --workspace` for the UI, type and Rust checks.

### Functional checks

The [release runner](tools/release/functional.mjs) exercises the application and isolated test helpers on private Windows desktops. Follow the [fixture build steps](docs/release-qualification.md#functional-checks), then run `node tools/release/functional.mjs target/order-release/cargo/release` from PowerShell. It runs each scenario separately, uses disposable profiles, and skips the timing loops.

### Optional timing and integration runs

The following recipe measures launcher performance and note writes. Reserve it for a quiet reference machine. Build the application and use PowerShell on Windows.

```powershell
cargo build --locked -p order --example shell_fixture
cargo build --locked -p order-agent --example scripted_agent
$env:ORDER_SMOKE_SAMPLES = '200'
node tools/shell-smoke.mjs
```

The integration run uses a disposable profile on a private Win32 desktop. It exercises the release executable, shortcut registration, the tray's native Open command and WebView2 keyboard input. The launcher writes daily JSONL measurements under `%LOCALAPPDATA%\Order\logs`. Submitted text is omitted from these logs.

The same run exercises denied writes, retry, live task-list refresh and submit-to-written latency. To include the installed Obsidian editor, first build `cargo build --locked -p order --example obsidian_desktop` and `cargo build --locked --release -p order --features custom-protocol --example editor_launcher`, then run the smoke script with `ORDER_LIVE_OBSIDIAN=1`. Its note opener directs the generated URI to the disposable Obsidian profile.

### Individual development suites

With `shell_fixture` and `scripted_agent` built, close any running Order instance to run the picker suite. The test uses disposable notes and scripted models. Calc writes to a stub clipboard in the test page.

```powershell
npm.cmd run build:ui
cargo build --locked -p order --bin order --features custom-protocol
$env:ORDER_PICKER_SUITE = '1'
node tools/shell-smoke.mjs target/debug/order.exe
Remove-Item Env:ORDER_PICKER_SUITE
```

Run the functional FIND and GREP suite with the search recording fixture. It checks workspace changes, stale selections, partial results and file actions in a disposable profile. File opens and reveals are recorded, and copy uses a stub clipboard in the test page. The fixture has its own single-instance identity and can run while Order is open.

```powershell
npm.cmd run build:ui
cargo build --locked -p order --example shell_fixture
cargo build --locked -p order --example editor_launcher --features custom-protocol
$env:ORDER_SEARCH_SUITE = '1'
node tools/shell-smoke.mjs
Remove-Item Env:ORDER_SEARCH_SUITE
```

Set `ORDER_SEARCH_FIXTURE` to use a different path to the built `editor_launcher.exe`.

Run the isolated NOTE suite to check Markdown saves, DONE comments, attachment capture, page review and saved answers. It uses a disposable vault, synthetic page text and a local scripted agent. `ORDER_SEARCH_SUITE` takes precedence if both suite flags are set to `1`.

```powershell
npm.cmd run build:ui
cargo build --locked -p order --example shell_fixture
cargo build --locked -p order --example editor_launcher --features custom-protocol
cargo build --locked -p order-agent --example scripted_agent
$env:ORDER_NOTES_SUITE = '1'
node tools/shell-smoke.mjs
Remove-Item Env:ORDER_NOTES_SUITE
```

The attachment checks exercise WebView2 file objects, browser image and link payloads, chip navigation, staged-file cleanup and vault copies. With the `editor_launcher` example built, `ORDER_INPUT_FIXTURE=1` adds native overlay selection, cancellation and paste using known monitor pixels and clipboard contents on the private desktop. `ORDER_LIVE_OBSIDIAN=1` includes those checks and verifies a rendered embed in the installed editor.

With the same `editor_launcher` and `shell_fixture` examples built, run the private-desktop suite for SHOW, CODE and OPEN. It records Windows handoffs with disposable paths and checks that a slow SHOW leaves the next summon usable.

```powershell
$env:ORDER_NATIVE_SUITE = '1'
node tools/shell-smoke.mjs
Remove-Item Env:ORDER_NATIVE_SUITE
```

Run the isolated conversation suite on the private Win32 desktop with disposable workspaces and scripted ACP peers. It covers separate drafts and pending requests, form review and cancellation, scoped permissions, policy reload, shared process interruption, retry and the popup command boundary.

```powershell
npm.cmd run build:ui
cargo build --locked -p order --example shell_fixture
cargo build --locked -p order --example editor_launcher --features custom-protocol
cargo build --locked -p order-agent --example scripted_agent
$env:ORDER_CONVERSATION_SUITE = '1'
node tools/shell-smoke.mjs
Remove-Item Env:ORDER_CONVERSATION_SUITE
```

Conversation latency qualification is deferred. The suite uses the same fixture executable override as the search suite.

With the private-desktop fixtures above, set `ORDER_SETTINGS_SUITE=1` for the Settings editor checks or `ORDER_ACCESS_SUITE=1` for mouse and keyboard interaction checks. Run each flag separately with `node tools/shell-smoke.mjs`. Native On-Screen Keyboard use and behavior on physical multi-monitor setups still need manual release verification.

Build `cargo build --locked -p order --example command_fixture` alongside `shell_fixture` and `editor_launcher`. Set `ORDER_EXEC_SUITE=1` to check registered commands with `node tools/shell-smoke.mjs`. The suite uses a disposable profile and recording executable to verify settings workflows, exact argument boundaries, review and cancellation. `ORDER_COMMAND_FIXTURE` can select a different build of the recording fixture.

Set `ORDER_PRESENTER_SUITE=1` to test the inherited presenter pipe with and without assistant text. This uses the same private desktop and scripted agent.

Set `ORDER_CHAT_ONLY=1` for the scripted chat suite. It exercises the release app with a disposable ACP peer, including lost connections, sign-in, cancellation, concurrent sessions, permission decisions and Markdown. Set `ORDER_LIVE_COPILOT=1` to run real model turns against synthetic attachments in a disposable workspace. That opt-in test uses your existing CLI login and provider quota. To check the signed-out experience with the real executable, set `ORDER_SIGNED_OUT_COPILOT=1`. It supplies a disposable empty Copilot home and GitHub CLI configuration.

Set `ORDER_WORKSPACE_SUITE=1` to exercise workspace switching, model selection, denial, daily-note export, and history across an actual app restart on the private desktop. `ORDER_LIVE_WORKSPACES=1` runs the continuation and denied-edit checks against the installed Copilot CLI using disposable files and your provider quota.

Set `ORDER_PROVIDER_SUITE=1` for the private-desktop provider, custom-action and session-resume suite. Run `tools/installer-smoke.ps1` from a clean test account with the installer and debug fixtures built. It installs into a temporary directory, runs the installed binary, updates and uninstalls it, then compares settings and transcript bytes.

To check a locally installed upstream adapter, build `cargo build --locked -p order-agent --example provider_probe` and run `target\debug\examples\provider_probe.exe codex auto --resume`, substituting the provider ID or an absolute ACP entry as needed. `--resume` sends two real model requests using a synthetic image and a temporary workspace. Without this flag the probe only opens a session. `tools/gemini-transport-check.mjs` accepts an absolute Gemini JavaScript entry and exercises the real CLI against a loopback endpoint.

### Documents

| Document | Contents |
| --- | --- |
| [docs/README.md](docs/README.md) | Complete documentation index |
| [docs/DESIGN.md](docs/DESIGN.md) | Visual aesthetic, glass/tint tokens, typography, and surface principles |
| [docs/spec.md](docs/spec.md) | Windows, input, actions, popup, Settings and performance targets |
| [docs/releases/0.2.0.md](docs/releases/0.2.0.md) | Release notes and known limitations for 0.2.0 |
| [docs/release-qualification.md](docs/release-qualification.md) | Preparing and validating local release artifacts |
| [docs/architecture.md](docs/architecture.md) | How it is built: crates, processes, windows, commands and events, agent service, settings, security, testing |
| [docs/decisions/0001-stack.md](docs/decisions/0001-stack.md) | Rust and Tauri v2 with a web UI |
| [docs/decisions/0002-global-hotkey.md](docs/decisions/0002-global-hotkey.md) | Alt+Space through `RegisterHotKey` |
| [docs/decisions/0003-agent-integration.md](docs/decisions/0003-agent-integration.md) | A long-lived Agent Client Protocol connection |
| [docs/decisions/0004-obsidian-write-path.md](docs/decisions/0004-obsidian-write-path.md) | Direct file access to the vault |
| [docs/decisions/0005-markdown-rendering.md](docs/decisions/0005-markdown-rendering.md) | `pulldown-cmark`, rendered block by block |
| [docs/decisions/0006-screen-capture.md](docs/decisions/0006-screen-capture.md) | Order's own capture overlay |
| [docs/decisions/0007-attachment-intake.md](docs/decisions/0007-attachment-intake.md) | Paste and drop through the web view, with a file-path bridge |
| [CHANGELOG.md](CHANGELOG.md) | Release history |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Development setup, verification checks, and PR guidelines |
| [SECURITY.md](SECURITY.md) | Vulnerability reporting and trust boundaries |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Community standards |

### Stack

The shell uses Rust and Tauri v2 with WebView2, Svelte 5, TypeScript and Vite. Agents connect through the Agent Client Protocol, and answers render with `pulldown-cmark`. [Stack decision](docs/decisions/0001-stack.md)
