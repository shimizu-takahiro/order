# ADR 0004: Write to PKM vaults and Markdown notes by direct file access

- **Status:** Accepted and extended. Originally designed for Obsidian vaults, the direct journaled writer now powers generalized `[vault]` adapters across **Obsidian**, **Logseq**, **Zettlr**, **Foam (VS Code)**, and **plain Markdown folders**, supporting Wikilinks, portable relative Markdown links, and inline Base64 image embedding.

## Context

`TODO` and `DONE` change today's daily note. The write must feel instant, must work whether or not Obsidian is running, and must never corrupt a note.

Obsidian has an official command-line interface with commands that fit: `daily:append`, `tasks` and `task … toggle`. On the installed version, 1.15.0, it has properties that conflict with the requirements:

| Property | Conflict |
| --- | --- |
| It needs the app running, and launches it otherwise | Not instant when Obsidian is closed |
| Errors are printed as text with exit code 0 | Order cannot tell failure from success reliably |
| It decodes `\n` and `\t` in content regardless of quoting | A Windows path in a task would be damaged |
| Long non-ASCII arguments are corrupted or crash | Japanese text is at risk |
| Captured output can be empty (fixed in 1.15.1) | Listing tasks from another program is unreliable |
| It has no command to copy an attachment into the vault | Images need direct file access anyway |

Obsidian documents that it picks up external changes to vault files. The one documented hazard is an automatic merge when the same note has edits in the editor that are not yet saved, a window of about two seconds.

The vault Order was designed against has no community plugins, uses plain checkboxes, and is usually not open in Obsidian.

## Decision

1. **Order reads and writes vault files directly for every `TODO` and `DONE`.**
2. **Order reads Obsidian's own settings files** to find the vault, the daily-note path, the template, the attachment folder and the link style. Order's settings file can override each; the keys are in the architecture document.
3. **Order creates a missing daily note itself** from the core template, substituting the documented variables.
4. **Order does not call the CLI.** Its daily-note path comes from Obsidian's settings files, and was checked against the CLI's `daily:path` before the build.
5. **Writes stage a complete sibling file**, preserve encoding and line endings, and check for conflicting saves. Publishing a replacement keeps a recoverable backup. [Write procedure](../architecture.md#write-procedure)

## Consequences

Positive:

- A task can be captured locally while Obsidian is closed.
- Failures are real I/O errors that Order can report.
- The same code copies attachments and edits notes.

Negative:

- Order must reproduce Obsidian's path rules. It supports the numeric date tokens, literals and folder separators, and refuses formats that depend on Obsidian's language setting.
- Templates for the Templater plugin cannot run outside Obsidian. Order then creates a minimal note and says so.
- If the user has unsaved keystrokes in today's note at the instant of the write, Obsidian merges the two versions with an undocumented algorithm.
- Recurring tasks managed by the Tasks plugin cannot be completed correctly from outside. Order declines to tick them.

## Alternatives considered

| Alternative | Why not chosen |
| --- | --- |
| CLI when Obsidian is running, files otherwise | Two code paths with different failure modes, and the CLI path is the less reliable one |
| `obsidian://` links | Launches the app, returns no result, cannot list tasks |
| Local REST API or Advanced URI plugins | Require a plugin, a running app and, for the first, a stored key |

## Validation

Checked before the build, on a throwaway vault first and then on a copy of a real one. The task suites (`tools/task-smoke.mjs`, and `tools/task-editor-check.mjs` with the installed Obsidian) repeat the editor, template and failure checks:

1. Append to today's note while it is open in Obsidian with no pending edits. The editor must show the new line without a prompt.
2. Append while typing in the same note. Record what the merge does.
3. Compare writing in place with replacing the file by rename, for Obsidian's reaction and for the vault's Git status.
4. Create a missing note from the template and compare it byte for byte with the one Obsidian creates.
5. Call `daily:path` and compare it with Order's result.
6. Exercise disk-full staging, concurrent first creation, a same-length external edit, duplicate task titles and interruption during replacement. Check the surviving versions, the draft and the effect of retrying once.

## Revisit when

Obsidian's CLI returns real exit codes and handles arbitrary text safely, and a headless mode exists that does not open the app window.
