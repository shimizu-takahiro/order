# ADR 0002: Register Alt+Space with `RegisterHotKey`

- **Status:** Accepted. Validated on 2026-12-09.

## Context

The user wants Alt+Space. That combination has two complications on Windows:

1. It is the system shortcut that opens the foreground window's system menu.
2. Other launchers and assistants, such as PowerToys Run and the ChatGPT app, default to it or to nearby combinations.

Windows offers two mechanisms for a global hotkey:

| Mechanism | How it works | Cost |
| --- | --- | --- |
| `RegisterHotKey` | Windows delivers a `WM_HOTKEY` message to one registered owner | Only one program can own a combination. Registration fails with error 1409 if it is taken |
| Low-level keyboard hook (`WH_KEYBOARD_LL`) | Windows calls the program for every key press in the system, and the program may swallow keys | The program's code runs in the path of every key press; Windows removes a hook that responds too slowly |

What other launchers do:

- PowerToys Run registers Alt+Space with `RegisterHotKey` and `MOD_NOREPEAT`. It falls back to a low-level hook only if registration fails. A comment in its source says it uses a registered hotkey "so that it can get focus".
- Command Palette and Flow Launcher also use `RegisterHotKey`, with a hook as an opt-in setting.
- Command Palette's developers added the hook setting because registration "doesn't always explicitly fail if the OS reserves that hotkey".

Windows gives the handler of a registered hotkey the right to take the foreground when the hotkey fires. A hook is not known to carry that right. Windows also removes a low-level hook, without notice, if its callback exceeds a time limit.

Measured on a machine running PowerToys, ChatGPT and Claude: registering Alt+Space succeeded, as do Alt+Shift+Space, Ctrl+Space and Win+Alt+Space. Ctrl+Alt+Space is taken. This shows the slot is free. It does not show that a key press reaches Order while another program has a keyboard hook, or that the system menu stays closed.

## Decision

1. **Order registers its hotkeys with `RegisterHotKey` and `MOD_NOREPEAT`**, through Tauri's `global-shortcut` plugin.
2. **Defaults:** Alt+Space for the launcher, Alt+Shift+Space for the popup. Both are settings.
3. **If registration fails, Order says so and does not guess.** The tray icon shows a warning, one of Order's own notices (see the spec) names the hotkey and the setting, and the launcher remains reachable from the tray. Order does not silently pick another combination.
4. **No low-level hook.** One may be added as an opt-in setting if real use shows that registered delivery is unreliable. It is listed under Future work in the [spec](../spec.md#future-work).

## Consequences

Positive:

- No code of Order's runs on ordinary key presses.
- A registered hotkey gives Order the right to take the foreground when it fires, which the summon sequence depends on.
- Conflicts are visible and explained.

Negative:

- If another program takes Alt+Space first, the user must change one of the two settings.
- A bare Windows-key hotkey, which Raycast offers, is impossible without a hook.

## Validation

Checked on a prototype before the build, with PowerToys, ChatGPT and Claude running:

1. Press the hotkey 100 times over several foreground applications, including a full-screen one and an elevated one. Every press must reach Order.
2. The foreground window's system menu must never open.
3. Holding the keys down must produce one summon, not a stream.
4. Start Order while another program owns the hotkey and confirm the warning.

Results:

1. **Held, with about 70 real presses rather than 100.** The presses were made over Notepad, Explorer, a browser, a full-screen browser video, an elevated Task Manager and a second virtual desktop. Each press was logged once and none was reported missed. About 1,900 injected presses were also all delivered.
2. **Held.** The system menu never opened, in automated or manual summons.
3. **Held.** Thirty auto-repeats gave one hotkey event. `global-hotkey` 0.8.0 registers with `MOD_NOREPEAT`.
4. **Held.** The plugin returned `HotKey already registered`, and the prototype showed it.

Two findings that shaped the window manager:

- **Taking the foreground:** call `SetForegroundWindow` directly. Tauri's `set_focus()` injects an Alt key press when `SetForegroundWindow` fails.
- **Escape:** hide on Escape key-up. Hiding on key-down lets the previous application receive the rest of the press: a full-screen browser left full-screen.

## Revisit when

Users report missed presses, an opened system menu or repeated summons.
