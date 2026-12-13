# ADR 0005: Render Markdown in Rust, block by block

- **Status:** Accepted.

## Context

The popup shows an agent's answer as it streams. The answer is Markdown and arrives in small pieces, many per second. Three properties matter:

1. **Cost.** `pulldown-cmark` has no incremental mode. Parsing the whole answer again for every piece does work proportional to the square of the answer's length, and replacing the whole view on every piece makes the page re-lay-out everything.
2. **Stability.** Text that has already been rendered must not flicker or lose the user's selection while more arrives.
3. **Safety.** The answer is untrusted. It can contain raw HTML, script URLs and remote images.

Order uses `pulldown-cmark` in Rust so Markdown parsing and sanitization live in one place.

## Decision

### Parsing

1. Each message has a renderer that keeps the **source of its unfinished part** only.
2. When text arrives, the renderer appends it and parses the unfinished part with `pulldown-cmark`, using the offset iterator to find the byte range of each top-level block.
3. **Every top-level block except the last is final.** It is rendered once, sent to the page as a `block` event, and its source is dropped.
4. **The last block is the tail.** It is rendered and sent as a `tail` event that replaces the previous tail. If it is an open fenced code block, it is rendered as code up to the text received so far.
5. When the turn ends, the tail becomes a final block.

A top-level block can no longer change once another block follows it, with one exception: reference-style link definitions that appear later in the document. Order accepts that such a link renders as plain text. Agents rarely use them.

### Pacing

Pieces are coalesced: the renderer runs at most once per display frame per message.

### Extensions

Tables, strikethrough and task lists are enabled. Footnotes are not, because a footnote's rendering depends on a definition that may arrive later, which would break rule 3. Mathematics is not rendered in the first release.

Inline markers that are still open in the tail, such as an unclosed `**`, show as literal characters until their closing marker arrives. Only an open code fence is repaired.

### Code highlighting

Final code blocks are highlighted in Rust with `syntect` before they are sent, using bat's syntax set (from `two-face`, with the Oniguruma engine, so TypeScript, TSX, TOML, PowerShell and Svelte are covered). The HTML carries CSS classes (`hl-` + scope part); the page's stylesheet colours them, and a UI test keeps every colour at 4.5:1 on the code background. Blocks over 64 KiB or 2,000 lines stay plain. The tail is not highlighted, so a long code block streams as plain monospaced text and gains colour when it closes. Syntax definitions load lazily, on the first code block.

The 0.2.0 build enables Syntect's HTML and Oniguruma features and uses the `two-face` newline-aware grammar collection. It excludes the separate Syntect default grammar and theme packs. The [release notices](../release-assets.md) retain the syntax, native regex engine and supporting data attributions.

### Safety

| Input | Handling |
| --- | --- |
| Raw HTML, block or inline | Emitted as escaped text |
| Link target | Kept only for `http`, `https` and `mailto`; otherwise the link text is shown without a link |
| Image with a remote URL | Replaced by a link to the image |
| Image with a local path inside the workspace or a thread's attachments | Shown through Tauri's asset protocol |

The page applies the HTML with `innerHTML` and has a content security policy that forbids inline script and remote resources, as a second barrier.

## Consequences

Positive:

- Work per piece is proportional to the size of the last block, not the whole answer.
- Finished blocks are never touched again, so selection and scroll position are stable.
- All sanitizing happens in one place, in Rust, with tests.
- The page needs no Markdown or highlighting library.

Negative:

- A very long single block, such as a 2,000-line code listing, is parsed again on each frame until it closes. Parsing a fenced block is cheap, and pacing bounds the rate.
- Highlighting in Rust adds `syntect` to the binary.
- Later-defined reference links are not resolved.

## Alternatives considered

| Alternative | Why not chosen |
| --- | --- |
| Parse the full answer on every piece | Quadratic cost and full re-layout |
| A JavaScript Markdown library in the page | Moves untrusted-input handling into the page and adds bundle weight compared to Rust `pulldown-cmark` |
| The `mdstream` crate | Implements the same block-commit idea, but is at version 0.3. The rule above is small enough to own |

## Validation

A property test in `order-core`: for any document and any way of cutting it into pieces, the final blocks, concatenated, equal the rendering of the whole document in one pass. Documents containing reference-style links are excluded.
