# ADR 0007: Take paste and drop through the web view, with a bridge for file paths

- **Status:** Accepted. Validated by hand with Explorer, Chrome, Edge, Firefox, Snipping Tool and a Japanese input method.

## Context

Attachments arrive by paste and by drop, from Explorer and from web browsers. Order needs two different things from them:

| Source | Needed |
| --- | --- |
| A file from Explorer | Its **path**, so `TODO` can copy it and an agent can open the original |
| An image dragged from a web page | Its **content**, because there is no local path |
| A link or text dragged from a web page | The text |

Tauri gives a window one of two drop modes, not both:

- Its own handler reports paths for Explorer files, and blocks HTML5 drop events on Windows.
- With that handler disabled, the page gets standard HTML5 events with full `DataTransfer` contents, and no paths.

WebView2 has a documented way to recover the path of a `File` object: the page passes the object to the host with `chrome.webview.postMessageWithAdditionalObjects`, and the host reads `ICoreWebView2File.Path`.

What browsers put in an image drag, from their source code:

| Browser | Payload |
| --- | --- |
| Chrome and Edge | A virtual file (the image as an in-memory stream), a URL and HTML. No file list. The virtual file is left out for a cross-origin image the page could not read, leaving only the URL |
| Firefox | A file list pointing at a temporary file that Firefox removes on a timer, a virtual file, bitmap formats, a URL and HTML |

So a browser image has no stable path, and sometimes no content at all, only a URL.

## Decision

1. **Disable Tauri's drop handler on both windows**, so the page receives HTML5 `dragover`, `drop` and `paste` events.
2. **Recover the paths of dropped files through the WebView2 file bridge.** `order-win` registers a web-message handler on each window's WebView2 controller. The page posts a tagged string with the dropped `File` objects; Rust replies with their paths.
3. **For a dropped `File` with no path**, the page reads its bytes and sends them to Rust to be staged.
4. **For a paste of files or an image**, Rust reads the native clipboard formats itself: the file list, then PNG, then device-independent bitmap. It controls format priority and transparency handling there, and a file list gives paths directly, so the bridge is not involved. The page only decides whether a paste is an attachment or text.
5. **For an image that arrives only as a URL**, Rust downloads it into the staging folder. Only `http` and `https` are fetched, at most 5 redirects are followed, and the download is limited to 20 MB and 10 seconds. The data is kept only if it decodes as an image, whatever media type the server declares. If it fails, the URL goes into the text instead.
6. **Dropped files are copied into staging as soon as they arrive when their path is in a temp directory**, because Firefox deletes its temporary file shortly after the drop.
7. **Windows are declared statically** in `tauri.conf.json`, where the drop setting is known to take effect.
8. **Treat a matching InternetShortcut as a link.** On a non-image link drop, Firefox can provide both a URI and a file containing that URI. When the sole file is a small InternetShortcut whose URL matches the supplied URI, insert the URL once. Preserve a file whose embedded URI differs.

## Consequences

Positive:

- One code path in the page for every kind of drop.
- The browser engine does the work of turning a browser's virtual-file drag into a `File`.
- Paths are preserved for Explorer files.

Negative:

- The bridge reaches below Tauri's API into WebView2, so it must be re-tested on Tauri and WebView2 upgrades.
- Bytes of a browser image cross from the page to Rust once. For images this is a few megabytes at most.

## Fallback

If a Tauri or WebView2 upgrade breaks the bridge, `order-win` can implement its own OLE drop target, registers it in place of the web view's, reads the formats directly (`CF_HDROP`, `FileGroupDescriptorW` with `FileContents`, `HTML Format`, `UniformResourceLocatorW`) and forwards a normalized result to the page. This is more code, which is why it is the fallback.

## Validation

The bridge serves both drop and multi-file selection. Plain-text paste uses the focused editor. The launcher submits ordered attachment IDs to the writer. The attachment suite (`tools/attachment-smoke.mjs`) repeats the bridge, virtual files, browser image and link payloads, URL download, retry and cleanup in a disposable vault on every run.

Before the build, each gesture was checked by hand, recording what the page and the bridge received:

| Gesture | Sources to test |
| --- | --- |
| Drag files and a folder | Explorer |
| Drag an image | Chrome, Edge, Firefox |
| Drag an image served from a different site than its page | Chrome, Edge |
| Drag a link; drag selected text | Chrome, Edge, Firefox |
| Drag a download from the browser's download list | Chrome, Edge |
| Paste a screenshot | Snipping Tool (Win+Shift+S) |
| Paste a copied image | Chrome, Edge, Firefox |
| Paste copied files | Explorer |

Three further checks the decision depends on:

- A Firefox image drag's temporary file still exists when Rust copies it.
- The window can take the foreground when something is dropped on it. Windows does not activate a drop target by itself.
- A drag that starts in another application while the launcher is focused and empty can end on the launcher.

All held: Explorer files yield paths, browser images yield either file content or a URL in every tested browser, and a drag from another application can end on the launcher.
