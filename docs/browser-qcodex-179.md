# Find a page and rotate a PDF copy with browser QCodex 0.179

**20 December 2026 · Isolated browser review.** The 274-function review catalog includes 150
PdfCraft functions. The signed `e0108600` profile offered 28 app functions and excluded PdfCraft.
Only selected workflows were exercised end to end.

## Try a three-page document

Use a disposable PDF with a unique phrase on page 2.

1. Open it from **Files**. Press **Ctrl+F** or use the magnifier in a compact window. Type the
   phrase and verify the highlight. **Ctrl+K** opens the command palette.
2. On a narrow display, use **Previous page** and **Next page**. Clear any multi-page selection. On
   page 2, choose **Rotate page…** and confirm 90° clockwise.
3. Use **Save As** with a new filename. Reopen both PDFs. Check the page count, text and angles.
   Only page 2 of the copy should have changed.

In the signed-in review build, start with an unedited PDF and choose its window under
**Apps → Edit together**. Use a test file whose text and previews can be shared with the model and
saved chat.

> Find “Violet Orchard 427” and show me the match. If it is on page 2, rotate just that page
> clockwise by 90 degrees. Export a new copy as Documents/Turned.pdf and leave the source file
> untouched. Stop if the name is taken.

**The copy command keeps the original window linked.** The rotation remains in that window’s
unsaved draft. Pressing **Save** there can still update the original. Inspect the exported copy
separately in Files. Check that an existing destination stayed untouched.

## What the tools can do

The [linked PDF adapter](../webos/mcp.mjs) uses
[`mcp__pdfcraft`](https://github.com/CC-David-CC/webos-qcodex/blob/229c79c2a23d24ddfeeda231e3471c52837414f961e47b0ca9b9a1fe77fafc22/server/pdfcraft_catalog.py).
With no link, `doc_open` takes a PDF path under `/workspace/`. Use `doc_list` and `doc_inspect` to
identify the document. Run `text_find`, then `page_show`. For `page_rotate`, specify `pages` as
`[2]` and `degrees` as `90`. Omitting the page list can rotate every page. Use
`mcp__pdfcraft__doc_save_copy` with a new PDF path.

You and QCodex share the page view. **Separate** history follows each participant’s edits.
**Shared** follows their combined order. Finish or cancel any open rotation dialog. The editor
refuses stale writes and can wait up to 1.5 seconds for a pending page change during inspection.
Ask for a fresh inspection after intervening edits. Check Files before repeating an unconfirmed
export.

## Build and evidence

The [native MCP server](mcp.md) has broader desktop access. The browser uses the Rust editor and
OCR worker with
[WebOS host `59374100`](https://github.com/CC-David-CC/pdfcraft/tree/59374100c14f22543ca8e5d08d63dacad339df72).
The tested engine came from `4adb784f`. Later changes affected the wrapper and tests.

The [release recipe](../webos/README.md#browser-builds) uses `webos/build.py --profile release`,
Trunk 0.21.14, locked wasm-bindgen, pinned fonts, translations and OCR inputs. Supply
`--pdfcraft-site` to the
[WebOS viewer](https://github.com/CC-David-CC/WebOS/blob/b74031b39bf432e9c6ded30bc087215662ca14e7/docs/browser-qcodex-179-review.md#pdfcraft-browser-review).
Desktop, Files, the ARM64 browser client, the shared editor bridge, `mcp-tools.json` and the signed
catalog must match.

### Browser results

Isolated Chromium on Intel hardware and SwiftShader software passed desktop and emulated 390 px
touch checks. Scripted calls found the phrase, exported and reopened the copy and verified page 2
alone changed orientation. The original file stayed byte-identical. Four overlapping edits were
refused while the link stayed intact.

### Test coverage and gaps

All 62 local WebOS tests passed, including the
[host checks](../webos/tests/host-boundary.test.mjs). In the separate
[QCodex integration suite](https://github.com/CC-David-CC/webos-qcodex/blob/229c79c2a23d24ddfeeda231e3471c52837414f961e47b0ca9b9a1fe77fafc22/tests/pdfcraft-mcp.integration.mjs#L403-L416),
13 of 14 tests passed. Its human-edit fixture omits the `readRevision` callback supplied by the
[browser host](../webos/index.mjs). The recovery case passed in a diagnostic copy with that
callback. The checked-in fixture still needs updating.

Physical phone input, signed ARM64 natural-language requests, production storage and billing remain
unverified.
