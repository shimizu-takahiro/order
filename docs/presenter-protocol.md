# External presenter protocol

Order's character model projects conversation and launcher activity into expression, attention, and behavior. The display reader is optional and can run in a separate process. The application still owns all actions and conversation input.

## Connect on startup

Have the renderer start `order.exe --presenter-stdout` with a dedicated, inherited stdout pipe. For example, a Node renderer can start the executable with `spawn(executable, ['--presenter-stdout'], { stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true })` and read `child.stdout` line by line as UTF-8. The production executable is a Windows GUI application and uses the inherited Win32 handle directly. Use a fresh Order instance. Starting a second copy while Order is already running follows the existing single-instance behavior and cannot attach a reader to that instance.

The opt-in is per process. Order requires stdout to be a pipe with its own handle and keeps a non-inheritable copy for the writer. The reader's launching process controls who can read its pipe. The connection exposes no requests, acknowledgments, or listeners. If the pipe is unavailable, the shell starts normally and reports the transport error on stderr when available.

## Frames

Each line is a complete JSON object. `version` is the protocol version and is currently `1`. `state` is always present. Replace the previous state when you receive a frame. A quiet connection sends no repeated frames. The first frame reflects the current app state. A slow reader can skip intermediate transitions and resume with the latest state after it catches up.

```json
{"version":1,"state":{"expression":"waiting","attention":"question","behavior":"awaitingAnswer","launcherVisible":false,"conversationVisible":true,"activeConversations":1,"activeCommands":0,"pendingApprovals":0,"pendingQuestions":1,"notice":null}}
```

| Field | Values |
| --- | --- |
| `expression` | `neutral`, `attentive`, `focused`, `waiting`, `concerned`, `pleased` |
| `attention` | `none`, `launcher`, `dropTarget`, `screen`, `conversation`, `approval`, `question`, `command`, `notice` |
| `behavior` | `idle`, `listening`, `receivingDrop`, `selectingArea`, `awaitingApproval`, `awaitingAnswer`, `thinking`, `responding`, `executing`, `completed`, `interrupted`, `showingNotice`, `error` |
| `notice` | `null`, `information`, `warning` |

The visibility flags describe the launcher and conversation display. Screen capture suspends both. Counts cover all open conversations and active commands, including work in the background. Application events cover summon/hide, drag enter/leave/drop, screen capture, accepted builtin and configured commands, and notice severity. A drop briefly keeps the drop pose after release. The most recent completion, interruption, or error can remain visible for up to two seconds.

Screen selection and active drag hover take precedence. The displayed conversation's pending approval or question comes next, followed by background requests. Warnings and storage errors follow requests. Displayed work, active commands, and background chat work precede the brief drop cue, recent outcomes, informational notices, and the idle launcher. Hiding or summoning the launcher or starting a screen capture clears the drop cue. Each count remains available even when another activity determines the pose.

By default the frame contains only typed state, visibility, and counts. Conversation messages, titles, IDs, permission and form details, tool output, paths, command lines, clipboard data, and input authority stay in Order. A hidden conversation can affect the pose and counts.

## Optional assistant preview

Add `--presenter-text` alongside `--presenter-stdout` when the renderer should show an answer bubble. Frames may then contain an `answer` object with `text`, `provider`, and `truncated`. `text` is the first 2,048 UTF-8 bytes of the current visible turn's accumulated assistant answer, clipped on a character boundary. The provider label uses the same boundary rule with a 96-byte limit. `truncated` describes the answer text.

The preview is raw assistant Markdown. Treat it as text or render it with the renderer's own Markdown sanitization. An assistant answer can itself mention sensitive information. Each frame supplies a replacement prefix, so append operations and previous frames are unnecessary. Clear the bubble when `answer` is absent. Changing threads, beginning a new turn, hiding the conversation, or starting capture can clear it.

## Delivery and verification

`order-app::presenter::PresenterStream` holds replay under the same lock used by publishers. A renderer observes the latest revision through a separate cursor, while local consumers can independently subscribe to conversation and application events. The dedicated writer thread emits at most ten frames per second and holds at most its current output while waiting on a slow pipe. A broken pipe ends the writer on its next write.

`ORDER_PRESENTER_SUITE=1` selects the private-desktop integration suite in `tools/shell-smoke.mjs`. It exercises the built launcher with a real inherited pipe, validated recording fixtures, private profile, and simulated capture. The portable tests cover state priorities, expiry, reconnect after lag, and default redaction.
