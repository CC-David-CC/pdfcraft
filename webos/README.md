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
native prepared state, sends identified bytes through `craft-web-host`, and waits
for account Storage confirmation. The host returns the canonical authorized path
through `ui.documentHost`, with its exact native save ticket. A bare transport
success or generic `saved` event cannot mark the hosted model saved. Newer edits
and typing remain unsaved; a failed Save As leaves its original binding intact.
Unknown outcomes retain the pending write and require verification/recovery,
without blindly repeating an overwrite.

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

## Development build

Use the toolchain pinned in `rust-toolchain.toml`, Trunk 0.21.14 and the locked
wasm-bindgen version. Make locked dependencies available from the reviewed local
bare providers before building; the build itself runs Cargo offline. Use one
current compiler target directory outside all source repositories.

Provide clean font and translation checkouts at `craft-fonts.rev` and
`../craft-i18n.rev`. Prepare the source-manifest-pinned OCR inputs outside source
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

The development build retains the complete native app/worker/font graph and
required model inputs, without a release optimization pass. The output receipt
identifies the exact reviewed source, tool versions, inputs and every public file
hash. Building an artifact is separate from browser/account qualification.

The parent Craft integration guide and running log record shared lessons and
selected whole-system results. This application's transport tests use synthetic
endpoints and do not establish PDF fidelity or account synchronization.

Run the adapter/recovery boundary tests with Node's VM modules enabled:
`node --experimental-vm-modules --test webos/tests/*.test.mjs`.
