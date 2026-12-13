# ADR 0003: Drive agents through a long-lived ACP connection

**Status** Accepted. The built-in profiles cover GitHub Copilot CLI, Claude Code, Codex and Gemini CLI, including ACP form elicitation.

**Profile extension.** [Provider profiles](../../crates/order-core/src/providers.rs) describe discovery, arguments, permission modes and session-event extensions. A user can register another ACP agent with an absolute command in Settings. Workspace and prompt references resolve to profiles when the configuration loads. The transport consumes the selected profile. An unavailable profile keeps a historical transcript readable and prevents new requests until the agent is configured again. [Configuration example](../../README.md#add-an-acp-agent)

## Context

`ASK` must send text, images and files to an agent CLI, stream the answer, let the user approve or deny tool use, and accept follow-ups. The agents are GitHub Copilot CLI, Claude Code, Codex CLI and Gemini CLI.

Copilot CLI offers three integration surfaces:

| Surface | Streaming | Images | Approval prompts | Follow-up cost | Other agents |
| --- | --- | --- | --- | --- | --- |
| One-shot `copilot -p … --output-format json` | Yes | Yes | No. The CLI denies anything that would prompt | A new process each turn, about 4 s | Each CLI has a different format |
| ACP server, `copilot --acp` | Yes | Yes | Yes | About 1 s in a warm session | Gemini natively; Claude and Codex through official adapters |
| Microsoft Copilot SDK | Yes | Yes | Yes | Low | Copilot only |

Measured with Copilot CLI 1.0.114 before the build: both of the first two surfaces work, including an image question, a file link, a file-edit approval and a session reload. The ACP handshake took 5.3 s on the first launch of the day and 0.6 s afterwards.

T3 Code and Orca both drive Copilot through ACP.

## Decision

1. **Order implements one ACP version 1 client in Rust** and uses it for every agent.
2. **One ACP process per agent stays running** once started. Order starts it on the first request that needs it, a question or the model list, and keeps it warm for later turns.
3. **The internal adapter interface is modelled on ACP's events** (`AgentAdapter`, `AgentSession`, `AgentEvent` in the architecture document).
4. **The one-shot JSONL mode is the contingency.** Build it behind the same interface only if a CLI update breaks ACP; it is listed under Future work in the [spec](../spec.md#future-work). Its header must say that interactive approvals are unavailable. Existing tool grants can still authorize writes. [Copilot programmatic options](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-programmatic-reference)
5. **The Copilot SDK is not used.**
6. **"The answer is finished" is the `assistant.idle` event**, a Copilot extension that Order subscribes to. The `session/prompt` response means only that nothing is left running.

## Consequences

Positive:

- Approvals, streaming, images and follow-ups come from one mechanism.
- Adding Gemini, Claude or Codex means configuring a command, not writing a parser.
- Japanese text travels in UTF-8 JSON over stdio and never through command-line arguments.

Negative:

- Copilot's ACP mode is in public preview and changes often. Order ignores unknown message types and keeps the protocol layer isolated.
- A long-lived child process must be supervised and restarted.
- A new session carries about 17,000 tokens of baseline context, so each new thread has a fixed cost.
- ACP version 2 is in preview and will need a second protocol module.

## Details fixed by this decision

- Sessions are created on the first submitted turn, because closing an unused session leaves provider state on disk.
- The client advertises no file-system or terminal services. The agent uses its own tools, and its own permission checks apply.
- The client advertises form elicitation support (`clientCapabilities.elicitation.form`) for non-sensitive structured inputs.
- Permission option ids from the agent are returned unchanged. Order never synthesizes an option.
- `COPILOT_ALLOW_ALL` and `COPILOT_ASSISTED_APPROVAL` are removed from the child's environment, following Orca's source.
- The child runs with `--no-auto-update`, so a background update cannot stall a question.
- The CLI path is resolved explicitly, because a VS Code shim named `copilot.exe` can precede the real CLI on `PATH`.

## Alternatives considered

| Alternative | Why not chosen |
| --- | --- |
| One-shot JSONL as the main path | No approvals; four times slower for follow-ups; undocumented event format |
| Copilot SDK | One vendor only; ships its own pinned runtime instead of using the installed CLI; a private protocol |
| Running the CLI in a pseudo-terminal and reading the screen | Fragile, and the popup is a chat view, not a terminal |

## Implementation

`order-agent` implements the provider traits and connects the official Rust ACP library to owned stdio streams. Its Windows job terminates the server and descendants when Order exits. Each conversation has its own provider session, retained attachments and pending responders. A failed or interrupted turn offers explicit retry. [Provider source](../../crates/order-agent/src/acp.rs)

Order selects the ACP transport by the thread’s stored provider. Copilot alone subscribes to the GitHub idle extension. Claude and Codex use their ACP bridges, and Gemini uses its native ACP flag. Order takes model and permission options from the agent and checks image and resume capabilities before sending. A missing adapter or expired login produces provider-specific recovery instructions.

## Form elicitation and scoped responders

Order advertises ACP v1 `clientCapabilities.elicitation.form` for non-sensitive input. The adapter checks the schema before presenting a request, and the conversation state checks the submitted values again. The bar and the activated popup support named choices, review and editing, acceptance, decline and cancel. URL mode stays disabled. The client handles tool permissions through `session/request_permission`. A prose question uses the ordinary reply field.

A responder belongs to one connection, agent session, host thread and turn. Routing also verifies the actual caller's window, its current input grant and the opaque request ID. The launcher and an explicitly activated popup can each answer a pending request. A response consumes that request once. Requests expire after five minutes and close on stop, prompt completion or disconnect. History records question messages and outcomes. Accepted values go to the active agent session. Replaying a transcript creates no responder.

A stop that requires terminating a shared ACP process interrupts its other active turns. Each affected thread retains its partial output and requires an explicit retry. The popup presents output without activation. Either the bar or the explicitly activated popup can answer an active request. Attachments and screen capture stay in the bar. [Conversation state](../../crates/order-app/src/chat.rs)

## Validation

These scenarios were exercised against Copilot CLI 1.0.114 before the build. The chat suite (`tools/chat-smoke.mjs`) and `crates/order-agent/tests/acp.rs` repeat cancellation, approval and denial, concurrent sessions, lost connections and the signed-out path against scripted agents on every run.

1. The official Rust ACP library delivers the `github.com/copilot/sessionEvent` notification, through its untyped notification handler.
2. `session/cancel` during streaming.
3. A shell-command approval and the `reject_once` path.
4. Two sessions prompting at once in one process.
5. That an unused pooled session leaves no clutter in the user's Copilot session list.
6. The signed-out error path.
7. That a file in the temp directory, outside the working directory, is read with no permission request.
8. What the "Always allow" option covers and how long it lasts.
9. The `allow_all` config option, which the allow-all policy depends on.
