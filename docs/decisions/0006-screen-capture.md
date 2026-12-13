# ADR 0006: Capture screen rectangles with Order's own overlay

- **Status:** Accepted for SDR displays. HDR displays and physical monitors with different scale factors are untested.

## Context

Ctrl+Shift+S in the launcher or popup must let the user select a rectangle of the screen and attach it. The spec requires that the screen freezes, that Order's own windows are not in the image, and that the launcher returns with the text and caret unchanged.

The cheapest design would hand the job to the Windows snipping tool. Research rules that out:

| Route | Finding |
| --- | --- |
| The old `ms-screenclip:` URI | Documented by Microsoft as deprecated and no longer supported |
| The new `ms-screenclip://capture/image` URI with a callback | The result can be redeemed only by an app with package identity. Order is an unpackaged desktop app |
| Sending Win+Shift+S and watching the clipboard | Depends on the user's Snipping Tool settings, gives no cancel signal, and leaves Order guessing when it is finished |

What other capture tools do: ShareX, PowerToys ZoomIt and PowerToys Text Extractor copy the screen with GDI and draw their own selection overlay. ShareX added an HDR path only in version 22, as an option.

## Decision

1. **Order implements the capture itself.**
2. **Freeze first.** When the shortcut is pressed, Order hides its windows, copies every monitor into memory, and only then shows the overlay. The user selects on the frozen image, so menus and hover states that were on screen stay capturable.
3. **Capture with GDI `BitBlt`**, one copy per monitor, in physical pixels. GDI was kept after a comparison with the `xcap` crate for speed and colours.
4. **The overlay is a native Win32 window per monitor**, drawn by Rust code in `order-win`. It is not a web view, so it appears within a frame and no large image crosses into a page.
5. **Selection:**

   | Input | Effect |
   | --- | --- |
   | Drag with the left button | Select a rectangle; releasing confirms |
   | Click without dragging | Select the window under the pointer |
   | Arrow keys | Move the pointer 1 pixel; with Shift, 10 pixels |
   | Space | Start the rectangle at the pointer; press again to confirm |
   | Enter | Confirm the current rectangle |
   | Escape or right click | Cancel |

6. **The result** is cropped from the in-memory copy, encoded as PNG, staged, and attached. Order then summons the window the capture started from.
7. **Pasting a snip made with Win+Shift+S always works too**, through the ordinary paste path. It needs no code beyond clipboard images.

## Consequences

Positive:

- Order controls the timing, the cancel path and the return to the launcher.
- The same overlay also selects a whole window, and can later take a whole monitor.
- No dependency on a system tool that Microsoft has changed twice.

Negative:

- More code than delegating: capture, overlay, selection, encoding.
- **HDR displays.** GDI capture is not colour-managed, and washed-out colours are reported on HDR displays. The README lists this limit. The remedy is a floating-point capture through DXGI desktop duplication with tone mapping, as ShareX 22 does; it is listed under Future work in the [spec](../spec.md#future-work).
- Order must make sure its own windows have left the screen before copying. `DwmFlush` does not guarantee that.

## Alternatives considered

| Alternative | Why not chosen |
| --- | --- |
| Windows snipping tool through a URI | Not available to an unpackaged app; see Context |
| Windows.Graphics.Capture | Its capture border cannot be removed reliably without package identity |
| DXGI desktop duplication for everything | More set-up than a one-shot copy needs; kept for the HDR path |
| A web-view overlay | Slower to appear, and each monitor's image would have to be encoded and sent to a page |
| Live selection with no freeze | Menus and tooltips disappear when the overlay takes focus |

## Validation

The GDI capture path lives in `order-win`. The launcher hides both Order windows, waits for the compositor, and runs the overlay on a dedicated thread. With `ORDER_INPUT_FIXTURE=1`, the attachment suite supplies known monitor pixels, then drives the crop, Escape, keyboard acceptance, draft restoration and publication.

Checked on a prototype before the build, on a 2560 × 1080 display:

1. Shortcut to overlay and release to attached, against targets of 100 ms and 150 ms.
2. Keeping Order's windows out of the image: hiding them and waiting for the compositor, confirmed over 100 captures.
3. `BitBlt` against `xcap` for speed and for correct colours.

No HDR display or second monitor with a different scale factor was available, so both remain untested.

## Revisit when

The user works on an HDR display, or Order becomes a packaged app, which would make the system snipping tool's callback usable.
