# PdfCraft's WebOS document host

This directory implements PdfCraft's WebOS document host. Actual local/hosted
qualification, selected source pins and deployment status belong to the selecting
WebOS assembly's PdfCraft report and general Craft integration guide. Source or
build presence does not qualify every upstream tool.

The maintained fork owns the native PDF engine/UI and this public adapter. The
parent owns composition, selected submodule commits, whole-system tests and
separately authorized deployment. Upstream-tracking `main` remains separate from
the maintained `webos/...` branch.

`mount(host)` synchronously returns an element and disposal function. Its `ready`
promise represents actual native document adoption, including a password prompt
or cancellation. Failed account reads keep their requested identity and Retry;
they do not become successful blank documents.

The host supplies explicit instance/session identity, validated account profile,
shared file service, authorization, Desktop activation/New/Open/Close and an
account-owned recovery journal. Its public `execute` validates the exact live
instance/session/native document/account resource before native dispatch. Internal
storage acknowledgements and pause/restore operations are not public document
commands. Same-origin apps remain trusted code; repository boundaries provide no
security sandbox.

The PDF object graph stays native. `documentHost=1` routes document lifetime to
Desktop; ordinary standalone builds retain native tabs. Hosted Save serializes a
native prepared state, sends identified bytes over the same-origin WebOS bridge, and waits
for account Storage confirmation. The host returns the canonical authorized path
through `ui.documentHost`, with its exact native save ticket. A bare transport
success or generic `saved` event cannot mark the hosted model saved. Newer edits
and typing remain unsaved; a failed Save As leaves its original binding intact.
Unknown outcomes retain the pending write and require verification/recovery,
without blindly repeating an overwrite.

### Page controls on phones

Use **Previous page** and **Next page** to turn a page or a spread.
**Rotate page…** asks which direction to turn the indicated page by 90°.
If you have selected several pages, clear that selection first. Rotation
edits the PDF. Use **Save** or **Save As** when you want to keep the edit.

These controls call the same hosted commands as the native editor through
the current document's authorized operation interface. They verify the
result using the native page angle. They do not change file permissions,
save automatically or enable additional agent access.

### Saving from Files

Use **Save** to update the current revision. **Save As** suggests a copy
in the same folder. It rejects the current path even if you leave off the
PDF extension. An existing destination remains protected by Files. The
status bar reports unsaved changes as soon as you edit again. In guest mode,
download your PDF from Files before leaving the tab.

An authorized host can request `file.saveAs` with a different
PDF path in `args.path` relative to My files or `file.save` for the current file. A successful
write returns the confirmed path and SHA-256. A rejected destination preserves
the current document and unsaved edits. Desktop command availability depends
on the host registration.

Ordinary PDF edits retain incremental history. The existing deliberate full
rewrite for page deletion, redaction and security changes is preserved. Save
acknowledgement rebases matching undo states without restoring an older live
graph over edits made during storage.

Recovery version 1 contains native PDF bytes plus the current pending text/form
edits, encoded for the shared Runtime journal. Capturing does not close the live
editing box or rerun document-opening scripts. Encryption and the native
password-field filtering are preserved; passwords and opaque save tokens never
enter the recovery record. Recovery restores a document snapshot, not its full
undo history or every unfinished tool workflow. An OCR review must be resolved
before checkpointing/closing. Failed checkpoints remain visible and keep the
previous committed draft.

Preferences use the supplied account key without an unscoped `pdfcraft`/
`printcraft` fallback. Hosted mode also clears inherited global egui widget memory
and disables writing that global record. Account preference namespaces are not
server synchronization or isolation from trusted same-origin code.

## QCodex and the linked PDF

The app exports `pdfcraftServer` from `@webos/pdfcraft/mcp`. The selected desktop
assembly supplies `craftServer`, the tool catalog and the authenticated writer.
Expose the `pdfcraft` provider using the same `craftGuest` integration as the other
Craft apps. Load `pdfcraft/mcp-tools.json` from the matching component build.
No hand-written PDF actions are registered with the guest.

The Rust example `webos_registry` generates this file from the same document and
window definitions used at runtime. Inspect the exact set for a checkout with

```sh
cargo run --locked --quiet -p pdfcraft-automation --example webos_registry
```

The browser projection keeps single-document operations and removes desktop-only
file arguments. A note or highlight needs no attachment file. Text watermarks and
solid backgrounds need no external image. Superscript and subscript are text formatting. Signature listing reads existing
field status. The agent can copy or cut objects between pages of the linked
PDF. This private clipboard expires on a document change or an intervening edit.
The browser cannot invoke arbitrary
control methods, local paths, devices, trust changes or external programs.
A new single-document tool is included when its schema passes the projection in
`crates/automation/src/linked.rs`. Check its side effects and add a behavioral
test before exposing a new capability.

The desktop routes `api.pdfcraft` to the private `pdfcraft-mcp` writer and checks
the selected window number. The editor supplies its own document ID, verifies
the current revision and consumes one grant per call. Any new human edit
requires a fresh `doc_inspect`, `doc_info` or `doc_list` before writing.
`ui_state`, `ui_inspect` and `ui_screenshot` inspect the shared editor. Screenshots
and page renders use MCP image content. Account profile settings stay private.

With no window linked, `doc_open` opens and links a PDF under `/workspace/`.
`doc_save_copy` creates a new account PDF through Files and checks its digest and
accepted revision. The original binding, unsaved changes and undo histories stay
in place. If confirmation is lost, check Files before taking another action.
The [native MCP guide](../docs/mcp.md#working-together-on-one-pdf) explains
**Separate** and **Shared** history, the guarded human undo tool and conflicts.

### Reproduce the collaboration check

Use a disposable three-page PDF with unique text on page two. Open the original
and find the phrase. Have the person rotate the first page and the agent rotate
the second page. Undo each change independently, then redo both. Switch to
Shared and undo across participants. Switch back, leave only page two rotated,
save a new copy and reopen both. Check text, page count and rotations in an
independent reader. Check that an old edit ID, a different window and an existing
copy path are refused. Run the app-level checks from the repository root with the
WebOS workspace dependencies available, including `@webos/runtime`. The linked
automation tests are a module in the `it` test binary.

```sh
cargo test --locked -p pdfcraft-engine --lib participant::
cargo test --locked -p pdfcraft-automation --test it linked::
cargo test --locked -p pdfcraft-ui-egui --lib linked
node --experimental-vm-modules --test webos/tests/*.test.mjs
python3 -m unittest discover -s webos/tests
```

The desktop assembly must register the provider and include the screenshot and
render tools in its image response budget. Building this repository alone does
not change a running WebOS installation.

## Browser builds

Use the toolchain pinned in `webos/rust-toolchain.toml`, Trunk 0.21.14 and the locked
wasm-bindgen version. Make locked dependencies available from the reviewed local
bare providers before building; the build itself runs Cargo offline. Use one
current compiler target directory outside all source repositories.

Provide clean font and translation checkouts at `webos/craft-fonts.rev` and
`craft-i18n.rev`. Prepare the source-manifest-pinned OCR inputs outside source
using `cargo xtask models DIRECTORY`; their hashes, licence texts and generated
attribution are checked before packaging. These are required runtime inputs, not
old intermediate builds.

```sh
python3 webos/build.py \
  --output "$PDFCRAFT_BROWSER_OUTPUT" \
  --target-dir "$WEBOS_COMPILER_TARGET" \
  --fonts "$CRAFT_FONTS_DIR" --translations "$CRAFT_I18N_DIR" \
  --models "$PDFCRAFT_MODEL_INPUTS" \
  --craft-libs-origin "$CRAFT_LIBS_LOCAL_ORIGIN" \
  --egui-origin "$EGUI_LOCAL_ORIGIN" --jobs 2
```

The default is development. It retains the native editor, OCR worker, fonts,
translations and models. Use the command above with a new output directory and
append `--profile release` for the optimized browser build.

The release build uses the same pinned dependencies and model licences. Use
absolute build paths without whitespace, symlinks or equals signs. Start with
empty `wasm32-unknown-unknown/release` and `wasm-bindgen/release` directories
under the target directory, or let the builder create them. Use the supplied
Cargo configuration without external profile or build overrides.

The browser editor and OCR worker both use Cargo release with size optimization
`z`, fat LTO, one code generation unit, abort on panic and no incremental
compilation. Target-specific path remapping retains the tracked SIMD setting.
The native registry generator and OCR worker link hook keep their usual host
profiles. Trunk runs offline in release mode with minification disabled.
Both WebOS links disable its implicit Binaryen pass, so this recipe needs no
additional optimizer. Standalone Trunk builds use their own HTML.

The release receipt records the verified Cargo settings and both module names.
The builder checks release compiler flags and compares the linked WebAssembly
bytes against wasm-bindgen output. Every build records its source, tool versions,
inputs and public file hashes. Browser and account qualification remain separate.

Run the offline packaging tests from the repository root.

```sh
python3 -IB -m unittest discover -s webos/tests -p 'test_build.py'
```

The parent Craft integration guide and running log record shared lessons and
selected whole-system results. This application's transport tests use synthetic
endpoints and do not establish PDF fidelity or account synchronization.

Run the adapter/recovery boundary tests with Node's VM modules enabled:
`node --experimental-vm-modules --test webos/tests/*.test.mjs`.


## Integration with upstream 81a475e55

The working fork reference was `192634ec71af14baee5f4582eb5bbbcdda27ea94`.
The selecting WebOS reference `8d593a8bb46167ef4aa325e1e6d9cc2f58717a3f`
used `53e5be96642ee1d7ea3d622d010a1b7ac02234a4`.

| Fork commits | Current implementation |
|---|---|
| `1bca761ef`, `670f25726`, `a5b512846` | Upstream supplies standalone file intake, browser saves, preferences and navigation warnings. The Desktop mode owns document windows and account paths, migrates only the matching preference record, and returns the Storage result to the identified native save. An untouched starter is clean. |
| `0fdb61abe`, `eb445d11e`, `16e5c9b69` | The packager uses source offsets for Trunk's inline module, copies declared licence documents and records build provenance. |
| `4cbecb35c`, `53e5be966` | Upstream supplies the current PDF graph, script-aware save, password filtering and undo history. A prepared save records the editing generation and saved base. Acknowledgement rebases matching states and retains subsequent editing. |
| `bbefc6cbd`, `1eab1a032`, `c3f655e95` | The wrapper retains distinct temporary-workspace labels, the narrow reader, compact status footer, and PDF extension completion. |
| `0d90fb15e` | Upstream supplies Set Page Boxes, physical margin units and page range handling. Remove white margins measures visible content per selected page and applies the crop in one undo step through the same editing engine. |
| `192634ec7` | Upstream supplies catalog loading, the shared UI font stack and native Simplified Chinese fonts. Browser builds add the licensed catalog-sized UI subset outside the PDF font registry. |
| `34c5920fe`, `47c5e6a66` | Deployment and device qualification remain with the selecting parent. The historical phone check applies to its original build. |

The separate Slovak rollout pairs PdfCraft `902a35042ebf18c7f9ad33fe091524fc140e40f6`
with shared craft-i18n `9349b199f050627bc08522a4aa2d646291f30c15`.
This integration uses upstream's catalog revision in `craft-i18n.rev`.

## WebOS desktop checks on December 13, 2026

In Files, open a three-page PDF, rotate the second page, then save a
separate copy. Try cancelling Close after another edit and save again.
Checks verified both downloads, the original bytes and the final rotation
after reopening. An open signed-in Files window updated automatically.

The native canvas clips rotation labels on narrow screens. The rehearsal used
widget positions from the editor to click the controls. Keyboard-only use and
screen reader navigation still need work. The desktop did not register
PdfCraft commands for either guest or ordinary account sessions.

These workflows passed in Chromium 141 with Intel UHD 620 graphics and with
SwiftShader software rendering. Tests used 1366 px desktop and emulated
390 px touch layouts on both renderers, plus an 820 px software layout.
Physical phone testing and broader compatibility remain open.

## Search and page turns

Use Ctrl+F or the magnifier in a compact window to search the open PDF.
The command palette stays on Ctrl+K. A quick first letter stays in the
same search, including an immediate Backspace correction. The editor
drops pending search text if focus leaves, the file changes or the person
cancels. If a phrase has no command match,
choose the row that searches the document. Run the following local browser
check with Playwright and sandboxed Chromium. It checks the visible highlight
before querying the editor because an inspection can itself trigger a repaint.

```sh
python3 -IB webos/tests/find_browser.py --site "$PDFCRAFT_SITE" --chromium "$CHROMIUM"
```

An inspection can wait up to 1.5 seconds for a pending Next or Previous
page tap. A write during navigation is refused before it can change the PDF.
Inspect the current document again before deciding on another edit. Never
automatically repeat an unconfirmed edit or save.
