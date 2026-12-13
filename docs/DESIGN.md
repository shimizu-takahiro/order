# Order Design System

Order is a keyboard-first Windows 11 command launcher and AI companion surface inspired by **Raycast**, **PowerToys Run**, **T3 Code**, **Orca**, and future **Desktop Mate**–style 3D companions.

## Core Aesthetic Principles

1. **Obsidian Glass & Precision Instrument (No AI Slop)**
   - **Dark mode** uses deep neutral obsidian charcoal (`#111215`, `#17191e`, `#1f222a`), never washed-out slate or purple-to-blue SaaS gradients.
   - **Light mode** uses crisp porcelain alabaster (`#fafbfc`, `#f0f2f6`, `#e7ebf2`) with clean dark ink (`#111318`).
   - **Unified single-sheet glass & full `0%–100%` tint**: Native Windows 11 Acrylic (`acrylic`), Compatibility Acrylic (`acrylic-accent`), blur-free **Clear glass** (`clear`, keeping background window text readable), or Solid (`none`). The tint slider spans the full `0%` (completely transparent) to `100%` (completely solid) range (default `35%`), with adaptive glass text-shadow and translucent selection fills at low tint.
   - **Signature accent**: Respects the Windows system accent color with automatic WCAG contrast adaptation; falls back to warm coral-ember (`#ff6b57` dark / `#d94e3b` light) instead of generic indigo/violet.
   - **Native geometry alignment**: `--radius-window: 8px` matches Windows 11 `DWMWCP_ROUND`. Acrylic and Solid modes retain native DWM elevation, Clear glass uses pure alpha composition without DWM blur, and Settings respects `DWMWA_USE_IMMERSIVE_DARK_MODE`.

2. **Clear Typographic & Luminance Hierarchy**
   - **UI display**: `Segoe UI Variable Display` for composer input and headings; `Segoe UI Variable Text` for dense lists and controls.
   - **Monospace**: `Cascadia Code` / `Cascadia Mono` / `JetBrains Mono` with `tabular-nums` for live timers, counters, shortcuts, and results.
   - **Four distinct text tiers**: primary (`--text`), secondary (`--text-secondary`), tertiary (`--text-tertiary`), and muted (`--text-muted-solid`) — calibrated so titles, descriptions, section headers, and keycaps scan effortlessly while meeting WCAG AA.

3. **Zero-Latency Input, Alive AI Feedback**
   - Keystrokes, filtering, and launcher summoning remain instantaneous with zero blocking transitions.
   - Asynchronous AI activity uses calm, purposeful motion (`order-shimmer`, `order-pulse`, `order-fade-up`), disabled automatically under `prefers-reduced-motion: reduce`.

4. **Surface Discipline**
   - **Main bar (Launcher)**: User actions, quick capture/attach, fuzzy match highlighting, quiet Raycast-style footer with split `<kbd>` keycaps, generous `520px` max height.
   - **AI Popup**: Sleek message-from-AI card that auto-sizes vertically to fit content (up to 65% work-area height), draggable from the entire header, with distinct Markdown headings, inline code pills, language-labeled code blocks, and collapsible activity pills.
   - **Settings**: Single unified sidebar chrome (no duplicate top title bar), clean full-perimeter controls, elevated popovers, and a realistic live appearance preview.
