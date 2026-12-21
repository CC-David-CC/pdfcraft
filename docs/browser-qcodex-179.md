# Find a page and rotate a PDF copy with browser QCodex 0.179

## Signed browser check on 21 December 2026

[ksu.codes](https://ksu.codes/) · browser QCodex 0.179.0 · viewer `daa756588e8b`

Ask QCodex to find a phrase, rotate that page, save a new PDF and reopen the copy. Specify a fresh filename and keep the original open until you see both windows.

In the signed run, `mcp__pdfcraft__doc_save_copy` returned the requested path. The agent used `mcp__pdfcraft__doc_open` on that exact copy and found the phrase on page 2 again. One search overlapped an inspection and succeeded on retry. There was one rotation and one copy save.

An independent check found three pages with rotations of 0°, 90° and 0°. The original matched its initial bytes. A fresh browser reopened the matching copy through Files. All 150 browser PdfCraft functions were available in the full 253-function menu. The test exercised a subset.

The signed Qwen4 run used 12 requests including the title, took 582 seconds and settled at 7,627 CC. Reopening from Files in a fresh browser used no model requests. These are results from one test.

## Reopening the saved copy through QCodex

After `mcp__pdfcraft__doc_save_copy` succeeds, ask QCodex to open the exact
new path with `mcp__pdfcraft__doc_open` and inspect it. In the matching
Desktop and QCodex builds the original stays open with its unsaved edits.
Only the new copy gets the active link. A person can still use Files to
inspect either document.

The editor passes the confirmed Files revision and digest to Desktop.
Those checks stay local. Changing the original, replacing the saved copy,
or using a different path prevents the handoff. The browser checks covered
a matching copy, another revision with identical bytes, an intervening
edit and independent verification of both PDFs.

## Earlier browser checks

**21 December 2026 · Browser QCodex 0.179.0 · [ksu.codes](https://ksu.codes/)**

Viewer `44d8252d` offered 150 functions under `mcp__pdfcraft`. The five-editor profile
offered 236 app functions across eight namespaces. Its terminal tools are counted separately.
The signed checks used Qwen4 on R730 and disposable files. Costs describe individual runs.

A signed chat located a phrase on page 2 and rotated that page by 90 degrees.
Independent checks of both downloads and a new browser confirmed the new PDF and the
unchanged original. The agent could not reopen the copy while the original was linked.
Use Files to inspect the copy separately on this release. This run used 13 requests
including the title and settled at 45,109 CC.

## Linux desktop with QCodex

The native server listed **233 tools**. A visible Linux window saved a PDF and a copy. The desktop has a wider command set.
Install matching `pdfcraft` and `pdfcraft-cli` binaries and configure the `pdfcraft` MCP
server in your QCodex profile. Use `pdfcraft-cli mcp --when-closed launch` as the command
in a graphical session. Set `--automation-read-root` and `--automation-write-root` to a dedicated project directory.
See the [native MCP guide](mcp.md) for file access and connection options.

The check left the window idle for 34 seconds before continuing. The connection refresh happens before a command. An uncertain edit is never replayed automatically.
The controlled window skips the startup update prompt. Manual update checks remain available.
The desktop tests used the native QCodex app server with scripted calls. They do not establish
that a model will select every listed tool.

## Try a three-page document

Use a disposable PDF with a unique phrase on page 2.

1. Open it from **Files**. Press **Ctrl+F** or use the magnifier in a compact window. Type the
   phrase and verify the highlight. **Ctrl+K** opens the command palette.
2. On a narrow display, use **Previous page** and **Next page**. Clear any multi-page selection. On
   page 2, choose **Rotate page…** and confirm 90° clockwise.
3. Use **Save As** with a new filename. Reopen both PDFs. Check the page count, text and angles.
   Only page 2 of the copy should have changed.

In the signed-in browser, start with an unedited PDF and choose its window under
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
[host checks](../webos/tests/host-boundary.test.mjs). The
[QCodex fixture](https://github.com/CC-David-CC/webos-qcodex/blob/bdaf1f20dc67f981c8cf9005e5ef1b9abb65c3a85404e375b59053a0679414ab/tests/pdfcraft-mcp.integration.mjs)
now supplies the revision callback used by the browser host. The recovery test passed.
Physical phones and agent-only reopening of a saved copy still need verification.
