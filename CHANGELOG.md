# Changelog

All notable changes to **Order** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-13

Initial public open-source release of **Order** for Windows 11 x64.

### Features

- **Low-latency Windows 11 launcher:** System tray host with `Alt+Space` global hotkey, cloaked WebView2 summoning, keyboard and pointer parity, fuzzy match highlighting, split `<kbd>` keycaps, clipboard paste, drag-and-drop intake, and native GDI rectangle screen capture (`Ctrl+Shift+S`).
- **Obsidian Glass UI & Clear transparency:** Deep neutral charcoal dark theme, crisp porcelain light theme, automatic Windows system accent adaptation with warm coral-ember fallback, full `0%–100%` glass tint slider, and blur-free **Clear glass (see through)** mode alongside Windows Acrylic, Compatibility Acrylic, and Solid backdrops.
- **Generalized PKM Notes & Vault system (`[vault]`):**
  - Built-in adapters for **Obsidian**, **Logseq** (`logseq/config.edn`, `- TODO`/`- DONE`, `journals/yyyy_MM_dd.md`), **Zettlr**, **Foam (VS Code)** (`.vscode/settings.json` + `.foam/templates/daily-note.md`), and **Plain Markdown folders** (no vault app required).
  - Atomic journaled note writes with recovery backups, customizable link styles (**Wikilink** and portable relative **Plain Markdown** links), **inline Base64 image embedding** (`data:image/...;base64,...`, up to 10 MiB), customizable `NOTE` capture templates, configurable task syntax, and configurable note openers (`auto`, `default-app`, `obsidian`, `logseq`, `code`, `reveal`).
- **AI Agent companion (ACP):** Long-lived Agent Client Protocol integration for GitHub Copilot, Claude, Codex, Gemini, and custom ACP profiles—streaming formatted Markdown responses, tool activity, structured forms, and scoped permission approvals in a non-focus-stealing auto-sizing popup and conversation bar, with durable local thread history.
- **Workspace tools & custom commands:** `FIND` (filenames), `GREP` (UTF-8 text search honoring `.gitignore`/`.ignore`), `SHOW` (Explorer), `CODE` (VS Code), `OPEN` (reviewed local documents & web URLs), `CALC` (inline calculator), `SWITCH` (workspace switcher), `EXEC` (registered apps), plus graphical **Settings** for custom Prompts, Apps, Scripts, URL templates, and trusted `script_folders` (supporting `@order.*` and Raycast metadata).
- **External character presenter protocol:** Opt-in `--presenter-stdout` (and `--presenter-text`) JSONL pipe exposing typed expression, attention, and behavior states for external desktop character renderers.
- **Permissive open-source distribution:** MIT-licensed with strict SPDX verification (`npm run check:licenses`), NSIS installer & portable ZIP packaging, CycloneDX SBOM (`sbom.cdx.json`), `THIRD-PARTY-NOTICES.txt`, and `SHA256SUMS`.

[0.2.0]: https://github.com/shimizu-takahiro/order/releases/tag/v0.2.0
