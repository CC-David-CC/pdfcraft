//! Desktop-owned document windows. PDF editing, save state and recovery stay native.

use std::collections::BTreeMap;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use pdfcraft_engine::{DocId, Edit, PreparedSave};
use serde_json::{Value, json};

use crate::{PdfCraftApp, SaveTarget};

pub const MAX_HOST_FILE_BYTES: usize = 128 * 1024 * 1024;

/// Serialization identity, not an access grant. The host authorizes its own account resource.
pub struct HostSaveRequest<'a> {
    pub id: String,
    pub document: String,
    pub revision: String,
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub save_as: bool,
}

pub type IdentifiedSaveFn = Box<dyn Fn(&HostSaveRequest<'_>) -> Result<(), String>>;
pub type DocumentRequestFn = Box<dyn Fn(&Value) -> Result<(), String>>;
pub type DocumentStateFn = Box<dyn Fn(&Value)>;

pub(crate) type HostSaveThen = Box<dyn FnOnce(&mut PdfCraftApp, &egui::Context)>;

struct PendingSave {
    prepared: PreparedSave,
    path: Option<String>,
    redactions: usize,
    after: HostSaveThen,
    failed: Option<HostSaveThen>,
}

#[derive(PartialEq)]
struct LiveState {
    document: DocId,
    generation: u64,
    history_epoch: u64,
    drafts: Vec<Edit>,
    dirty: bool,
    typed_text: Vec<String>,
}

/// All fields are session-local. None of the saved tokens/passwords enter browser preferences.
pub struct HostedDocuments {
    save: IdentifiedSaveFn,
    request: DocumentRequestFn,
    report: DocumentStateFn,
    pending: BTreeMap<u64, PendingSave>,
    next_save: u64,
    revision: u64,
    last_native: Option<LiveState>,
    reported: Value,
    initialized: bool,
    adopting: bool,
    opening: bool,
    opened: Option<DocId>,
    recovering: bool,
    open_path: Option<String>,
    requested_path: Option<String>,
    pause: Option<String>,
    pause_epoch: u64,
}

impl PdfCraftApp {
    /// Home is a UI location, not the destruction of the window's account document. Keep its
    /// native identity even while no document tab is selected, and reject unrelated buffers.
    fn host_owned_ids(&self) -> Option<(usize, DocId)> {
        let host = self.document_host.as_ref()?;
        let document = host.opened.or_else(|| self.views.first().map(|v| v.id))?;
        self.active
            .and_then(|i| self.views.get(i).filter(|v| v.id == document).map(|v| (i, v.id)))
            .or_else(|| self.views.iter().enumerate().find(|(_, v)| v.id == document).map(|(i, v)| (i, v.id)))
    }

    pub fn enable_document_host(
        &mut self,
        ctx: &egui::Context,
        save: IdentifiedSaveFn,
        request: DocumentRequestFn,
        report: DocumentStateFn,
    ) -> Result<(), String> {
        if self.document_host.is_some() || !self.views.is_empty() {
            return Err("document hosting must be configured before opening files".into());
        }
        // An untouched starter page is the editing baseline, not imported work.
        // It has no account path; explicit Save still goes through host confirmation.
        // open_new marks generated/imported content unsaved, which would make even
        // opening and immediately closing a blank document ask for a save.
        let (width, height) = self.blank_paper.points();
        let bytes = self.session.create_blank(width, height, 1).map_err(|e| e.to_string())?;
        self.open_bytes(ctx, "Untitled.pdf", None, bytes.as_ref().clone())?;
        if self.views.len() != 1 {
            return Err("could not create the initial PDF".into());
        }
        self.document_host = Some(HostedDocuments {
            save,
            request,
            report,
            pending: BTreeMap::new(),
            next_save: 0,
            revision: 0,
            last_native: None,
            reported: Value::Null,
            initialized: false,
            adopting: false,
            opening: false,
            opened: None,
            recovering: false,
            open_path: None,
            requested_path: None,
            pause: None,
            pause_epoch: 0,
        });
        self.sync_document_host();
        Ok(())
    }

    pub(crate) fn host_paused(&self) -> bool {
        self.document_host.as_ref().is_some_and(|h| h.pause.is_some())
    }

    pub(crate) fn cached_host_state(&self) -> Value {
        self.document_host.as_ref().map_or(Value::Null, |h| h.reported.clone())
    }

    pub(crate) fn host_input_epoch(&self) -> u64 {
        self.document_host.as_ref().map_or(0, |h| h.pause_epoch)
    }

    pub(crate) fn host_control(&mut self, ctx: &egui::Context, params: &Value) -> Result<Value, String> {
        let command = params["command"].as_str().ok_or("missing hosted command")?;
        let doc = params.get("doc").map(|d| d.as_u64().map(DocId).ok_or("invalid PDF identity")).transpose()?;
        let result = self.document_host_command(ctx, command, &params["params"], doc);
        self.sync_document_host();
        result
    }

    pub(crate) fn route_desktop(&mut self, command: &str, params: Value) -> bool {
        if !self.host_routes_documents() {
            return false;
        }
        if let Err(error) = self.request_host_document(command, params) {
            self.notify(error);
        }
        true
    }

    pub(crate) fn host_routes_documents(&self) -> bool {
        self.document_host.as_ref().is_some_and(|h| !h.adopting)
    }

    /// The same native edits click-away/Save would commit, captured without ending the editor's
    /// text box or moving focus. Password-field edits are stripped by the engine snapshotter.
    fn host_draft_edits(&self) -> Result<Vec<Edit>, String> {
        let (_, id) = self.host_owned_ids().ok_or("no owned PDF")?;
        self.document_drafts(id)
    }

    pub(crate) fn document_drafts(&self, id: DocId) -> Result<Vec<Edit>, String> {
        let doc = self.session.get(id).ok_or("no active PDF")?;
        let mut edits = Vec::new();
        for view in self.views.iter().filter(|v| v.id == id) {
            if view.session.content.blocked().is_some() {
                return Err("finish or correct the text the PDF font cannot draw before checkpointing".into());
            }
            if let Some(edit) = view.session.pending_edit.clone() {
                edits.push(edit);
            }
            if let Some(edit) = view.session.forms.focus.as_ref().and_then(|f| crate::forms_ui::draft_edit(f, &doc.form)) {
                edits.push(edit);
            }
            if let Some(edit) = view.session.content.clone().finish_draft(doc.added()) {
                edits.push(edit);
            }
            if let Some(edit) = view.session.line_editor.clone().filter(|e| e.has_changes()).and_then(crate::edit_text_ui::finished_edit) {
                edits.push(edit);
            }
            if let Some(text) = view.session.fill_text.as_ref().filter(|t| !t.text.trim().is_empty()) {
                let look = crate::fill_sign::TypedLook { color: text.color, border: text.border };
                edits.push(crate::fill_sign::typed_with(
                    text.page,
                    text.at,
                    text.text.trim(),
                    text.size,
                    crate::comments::page_rotation(&doc.info, text.page),
                    &self.comment_prefs.author,
                    look,
                ));
            }
        }
        Ok(edits)
    }

    pub fn host_document_state(&mut self) -> Value {
        let Some((_, id)) = self.host_owned_ids() else { return json!({"active":null,"documents":[]}) };
        let Some(doc) = self.session.get(id) else { return json!({"active":null,"documents":[]}) };
        let generation = doc.edit_generation();
        let dirty = self.views.iter().enumerate().any(|(i, v)| v.id == id && self.has_unsaved_work(i)) || self.ocr_verify.holds_reading_of(id);
        let drafts = self.host_draft_edits().unwrap_or_default();
        // An undrawable draft cannot be serialized yet, but continued typing still invalidates
        // a close/pause confirmation. This private string never enters inspect or persistence.
        let blocked_text =
            self.views.iter().filter(|v| v.id == id).filter_map(|v| v.session.content.draft.as_ref().map(|d| d.text.clone())).collect();
        let key = LiveState { document: id, generation, history_epoch: doc.history_epoch(), drafts, dirty, typed_text: blocked_text };
        let Some(host) = self.document_host.as_mut() else { return Value::Null };
        if host.last_native.as_ref() != Some(&key) {
            host.revision = host.revision.saturating_add(1);
            host.last_native = Some(key);
        }
        json!({"active":id.0.to_string(),"documents":[{"id":id.0.to_string(),"revision":host.revision.to_string(),
            "dirty":dirty,"pendingSaves":host.pending.len()}]})
    }

    pub(crate) fn sync_document_host(&mut self) {
        if self.document_host.is_none() {
            return;
        }
        let state = self.host_document_state();
        if let Some(host) = self.document_host.as_mut()
            && state != host.reported
        {
            (host.report)(&state);
            host.reported = state;
        }
    }

    pub(crate) fn request_host_document(&mut self, command: &str, params: Value) -> Result<(), String> {
        if self.host_paused() {
            return Err("the desktop is ending this session".into());
        }
        let state = self.host_document_state();
        let host = self.document_host.as_ref().ok_or("no document host")?;
        (host.request)(&json!({"command":command,"params":params,"document":state["active"],"revision":host.revision.to_string()}))
    }

    pub(crate) fn forward_host_import(&mut self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        if self.document_host.as_ref().is_some_and(|h| h.opening && !h.adopting) {
            return Err("finish the pending PDF password/open operation first".into());
        }
        if !self.document_host.as_ref().is_some_and(|h| h.initialized && !h.adopting && !h.opening) {
            return Ok(false);
        }
        if bytes.len() > MAX_HOST_FILE_BYTES {
            return Err("PDF exceeds the hosted file limit".into());
        }
        self.request_host_document("file.import", json!({"name":name,"data":STANDARD.encode(bytes)}))?;
        Ok(true)
    }

    pub(crate) fn begin_host_save(
        &mut self,
        id: DocId,
        name: &str,
        target: SaveTarget,
        after: HostSaveThen,
        failed: &mut Option<HostSaveThen>,
    ) -> Result<u64, String> {
        if self.host_owned_ids().map(|(_, owned)| owned) != Some(id) {
            return Err("the save does not target this window's document".into());
        }
        if self.host_paused() {
            return Err("the desktop is ending this session".into());
        }
        let state = self.host_document_state();
        let host = self.document_host.as_ref().ok_or("no document host")?;
        if !host.pending.is_empty() || host.opening {
            return Err("wait for the pending document operation".into());
        }
        let prepared = self.session.prepare_save(id).map_err(|e| e.to_string())?;
        if prepared.bytes().len() > MAX_HOST_FILE_BYTES {
            return Err("PDF exceeds the hosted file limit".into());
        }
        let redactions = self.views.iter().find(|v| v.id == id).map_or(0, |v| v.redactions_applied);
        let host = self.document_host.as_mut().ok_or("no document host")?;
        host.next_save = host.next_save.checked_add(1).ok_or("save identity exhausted")?;
        let ticket = host.next_save;
        let pending = PendingSave { prepared, path: host.requested_path.take(), redactions, after, failed: None };
        // Queue before dispatch: a same-page host may acknowledge synchronously.
        host.pending.insert(ticket, pending);
        let pending = host.pending.get(&ticket).ok_or("save request unavailable")?;
        let result = (host.save)(&HostSaveRequest {
            id: format!("pdfcraft-save-{ticket}"),
            document: id.0.to_string(),
            revision: state["documents"][0]["revision"].as_str().unwrap_or_default().to_owned(),
            name,
            bytes: pending.prepared.bytes(),
            save_as: target == SaveTarget::As,
        });
        if let Err(error) = result {
            host.pending.remove(&ticket);
            return Err(error);
        }
        if let Some(pending) = host.pending.get_mut(&ticket) {
            pending.failed = failed.take();
        }
        Ok(ticket)
    }

    /// Invoked through the existing opt-in native control channel. The account host checks
    /// instance/session/resource authorization before calling; this is trusted same-origin code.
    pub fn document_host_command(&mut self, ctx: &egui::Context, command: &str, params: &Value, doc: Option<DocId>) -> Result<Value, String> {
        if self.document_host.is_none() {
            return Err("document hosting is not enabled".into());
        }
        let state = self.host_document_state();
        let (view_index, id) = self.host_owned_ids().ok_or("no owned PDF")?;
        if doc.is_some_and(|target| target != id) {
            return Err("the PDF target changed".into());
        }
        if self.host_paused() && !matches!(command, "ui.hostPause" | "document.inspect") {
            return Err("the desktop is ending this session".into());
        }
        match command {
            "document.inspect" => {
                let document = self.session.get(id).ok_or("no active PDF")?;
                let pages: Vec<Value> =
                    document.info.pages.iter().map(|p| json!({"width":p.width,"height":p.height,"rotation":p.rotation})).collect();
                Ok(json!({"id":id.0,"state":state,"pages":pages,"name":document.name,"path":document.path,"title":document.info.title}))
            }
            "document.pendingSave" => {
                let ticket = params.get("ticket").and_then(Value::as_u64).ok_or("missing save ticket")?;
                let pending = self.document_host.as_ref().and_then(|h| h.pending.get(&ticket)).ok_or("no matching pending save")?;
                Ok(json!({"path":pending.path,"document":pending.prepared.document().0}))
            }
            "ui.hostSaveResult" => self.finish_host_save(ctx, params),
            "ui.hostPause" => {
                let lease = params.get("lease").and_then(Value::as_str).filter(|v| !v.is_empty() && v.len() <= 128).ok_or("invalid pause lease")?;
                let paused = params.get("paused").and_then(Value::as_bool).ok_or("missing pause state")?;
                if paused {
                    if self.host_paused()
                        || state["documents"][0]["revision"] != params["revision"]
                        || !self.document_host.as_ref().is_some_and(|h| h.pending.is_empty() && !h.opening)
                        || self.password_prompt.is_some()
                        || self.modal_open()
                        || self.ocr_verify.holds_reading_of(id)
                    {
                        return Err("PDF changed or still has an unfinished operation".into());
                    }
                    self.save_settings();
                    if let Some(host) = self.document_host.as_mut() {
                        host.pause = Some(lease.to_owned());
                        host.pause_epoch = host.pause_epoch.saturating_add(1);
                    }
                } else {
                    let host = self.document_host.as_mut().ok_or("no document host")?;
                    if host.pause.as_deref() != Some(lease) {
                        return Err("pause lease does not match".into());
                    }
                    host.pause = None;
                    host.pause_epoch = host.pause_epoch.saturating_add(1);
                }
                Ok(json!({"paused":paused}))
            }
            "document.recoverySnapshot" => {
                if self.ocr_verify.holds_reading_of(id) {
                    return Err("accept or reject the OCR review before checkpointing".into());
                }
                let edits = self.host_draft_edits()?;
                let snapshot = self.session.recovery_snapshot_with_edits(id, &edits).map_err(|e| e.to_string())?;
                if snapshot.bytes.len() > MAX_HOST_FILE_BYTES {
                    return Err("recovery PDF exceeds the hosted file limit".into());
                }
                Ok(json!({"version":1,"data":STANDARD.encode(snapshot.bytes.as_slice()),"revision":state["documents"][0]["revision"]}))
            }
            "file.save" | "file.saveAs" => {
                if self.document_host.as_ref().is_some_and(|h| !h.pending.is_empty() || h.opening) {
                    return Err("wait for the pending document operation".into());
                }
                let path = params.get("path").and_then(Value::as_str).map(account_path).transpose()?;
                self.active = Some(view_index);
                if let Some(host) = self.document_host.as_mut() {
                    host.requested_path = path;
                }
                let before = self.document_host.as_ref().map(|h| h.next_save).unwrap_or(0);
                self.save_active(ctx, if command == "file.saveAs" { SaveTarget::As } else { SaveTarget::InPlace });
                let ticket = self.document_host.as_ref().map(|h| h.next_save).unwrap_or(0);
                if ticket == before || !self.document_host.as_ref().is_some_and(|host| host.pending.contains_key(&ticket)) {
                    if let Some(host) = self.document_host.as_mut() {
                        host.requested_path = None;
                    }
                    return Err("the native save did not start or needs confirmation".into());
                }
                Ok(json!({"pendingSave":ticket}))
            }
            "file.open" | "document.restoreSnapshot" => self.adopt_host_pdf(ctx, command, params),
            "document.openResult" => self.poll_host_open(),
            "file.new" => {
                if self.document_host.as_ref().is_some_and(|h| h.initialized) {
                    return Err("new documents belong in a new desktop window".into());
                }
                if let Some(h) = self.document_host.as_mut() {
                    h.initialized = true;
                }
                Ok(json!({"id":id.0,"saved":false}))
            }
            "ui.backstage" => Ok(json!({"visible":false})),
            other => {
                self.active = Some(view_index);
                if !self.execute(ctx, other) {
                    return Err(format!("{other} is unavailable"));
                }
                Ok(json!({"ran":other}))
            }
        }
    }

    fn finish_host_save(&mut self, ctx: &egui::Context, params: &Value) -> Result<Value, String> {
        let ticket = params.get("ticket").and_then(Value::as_u64).ok_or("missing save ticket")?;
        let outcome = params.get("outcome").and_then(Value::as_str).ok_or("missing save outcome")?;
        if outcome == "unknown" {
            return Err("the save outcome is unknown; retain this window and verify the server file before retrying".into());
        }
        if !matches!(outcome, "saved" | "failed" | "cancelled" | "conflict") {
            return Err("invalid save outcome".into());
        }
        let path = if outcome == "saved" {
            Some(account_path(params.get("path").and_then(Value::as_str).ok_or("missing confirmed account path")?)?)
        } else {
            None
        };
        let tickets = &mut self.document_host.as_mut().ok_or("no document host")?.pending;
        let pending = tickets.get(&ticket).ok_or("save ticket is not pending")?;
        if outcome != "saved" {
            if let Some(failed) = tickets.remove(&ticket).and_then(|p| p.failed) {
                failed(self, ctx);
            }
            return Ok(json!({"saved":false,"outcome":outcome}));
        }
        let id = pending.prepared.document();
        let confirmed_clean = self.session.acknowledge_save(pending.prepared.clone(), path).map_err(|e| e.to_string())?;
        let pending = tickets.remove(&ticket).ok_or("save ticket is not pending")?;
        let clean = confirmed_clean && !self.views.iter().enumerate().any(|(i, v)| v.id == id && self.has_unsaved_typing(i));
        if let Some(doc) = self.session.get(id)
            && let Some(view) = self.views.iter_mut().find(|v| v.id == id)
        {
            view.document_changed(ctx, &doc.info);
            view.redactions_downloaded = pending.redactions;
        }
        if clean {
            self.placed_signatures.remove(&id);
            (pending.after)(self, ctx);
        } else if let Some(failed) = pending.failed {
            failed(self, ctx);
        }
        Ok(json!({"saved":true,"clean":clean}))
    }

    fn adopt_host_pdf(&mut self, ctx: &egui::Context, command: &str, params: &Value) -> Result<Value, String> {
        let host = self.document_host.as_ref().ok_or("no document host")?;
        if host.initialized || host.opening || !host.pending.is_empty() {
            return Err("the window already owns a document".into());
        }
        let data = params.get("data").and_then(Value::as_str).ok_or("missing PDF bytes")?;
        if data.len() > MAX_HOST_FILE_BYTES.div_ceil(3) * 4 {
            return Err("PDF exceeds the hosted file limit".into());
        }
        let bytes = STANDARD.decode(data).map_err(|_| "invalid PDF encoding")?;
        if bytes.len() > MAX_HOST_FILE_BYTES || !bytes.starts_with(b"%PDF-") {
            return Err("expected bounded PDF bytes".into());
        }
        let recovering = command == "document.restoreSnapshot";
        if recovering && self.host_document_state()["documents"][0]["revision"] != params["expectedRevision"] {
            return Err("the recovery target changed".into());
        }
        if recovering && params.get("version").and_then(Value::as_u64) != Some(1) {
            return Err("unsupported recovery schema".into());
        }
        let path = params.get(if recovering { "sourcePath" } else { "path" }).and_then(Value::as_str).map(account_path).transpose()?;
        let name = path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or("Recovered.pdf").to_owned();
        if let Some(h) = self.document_host.as_mut() {
            h.adopting = true;
            h.opening = true;
            h.recovering = recovering || params.get("unsaved") == Some(&Value::Bool(true));
            h.open_path = path.clone();
        }
        let result = self.open_bytes(ctx, &name, path, bytes);
        if let Some(h) = self.document_host.as_mut() {
            h.adopting = false;
        }
        if let Err(error) = result {
            if let Some(h) = self.document_host.as_mut() {
                h.opening = false;
            }
            return Err(error);
        }
        self.poll_host_open()
    }

    pub(crate) fn poll_host_open(&mut self) -> Result<Value, String> {
        let host = self.document_host.as_ref().ok_or("no document host")?;
        if let Some(id) = host.opened {
            return Ok(json!({"id":id.0,"saved":!host.recovering}));
        }
        if !host.opening {
            return Err("the PDF open was cancelled".into());
        }
        if self.password_prompt.is_some() {
            return Ok(json!({"pendingOpen":true,"password":true}));
        }
        if self.views.len() < 2 {
            if let Some(h) = self.document_host.as_mut() {
                h.opening = false;
            }
            return Err("the PDF open was cancelled".into());
        }
        let id = self.active_ids().map(|(_, id)| id).ok_or("no opened PDF")?;
        let recovering = host.recovering;
        let path = host.open_path.clone();
        if recovering {
            self.session.mark_recovered(id, path);
        }
        // Only the untouched boot placeholder is removed. Ordinary New/Open requests never
        // reach this route after ownership was established.
        if let Some(h) = self.document_host.as_mut() {
            h.adopting = true;
        }
        self.close_tab(0);
        if let Some(h) = self.document_host.as_mut() {
            h.adopting = false;
            h.opening = false;
            h.initialized = true;
            h.opened = Some(id);
        }
        Ok(json!({"id":id.0,"saved":!recovering}))
    }
}

fn account_path(value: &str) -> Result<String, String> {
    if value.is_empty()
        || value.len() > 2048
        || value.starts_with('/')
        || value.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.chars().any(|c| c.is_control() || c == '\\'))
    {
        return Err("an account-relative path is required".into());
    }
    Ok(value.to_owned())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    fn hosted() -> (egui::Context, PdfCraftApp, Rc<RefCell<Vec<Value>>>) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let save = calls.clone();
        let request = calls.clone();
        let ctx = egui::Context::default();
        PdfCraftApp::install_runtime(&ctx);
        let mut app = PdfCraftApp::for_unit_tests();
        let enabled = app.enable_document_host(
            &ctx,
            Box::new(move |r| {
                save.borrow_mut().push(json!({"id":r.id,"document":r.document,"revision":r.revision,"saveAs":r.save_as,"bytes":r.bytes.len()}));
                Ok(())
            }),
            Box::new(move |value| {
                request.borrow_mut().push(value.clone());
                Ok(())
            }),
            Box::new(|_| {}),
        );
        assert!(enabled.is_ok(), "initialize document host for save tests: {enabled:?}");
        (ctx, app, calls)
    }

    #[test]
    fn linked_undo_cannot_cross_a_history_mode_change_or_a_pending_save() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.new", &json!({}), Some(id)).unwrap();
        let req = |revision: Value| json!({"name":"edit_undo","arguments":{"doc":id.0},"documentId":id.0.to_string(),"revision":revision});
        let inspect = |app: &mut PdfCraftApp| app.host_document_state()["documents"][0]["revision"].clone();
        let before = req(inspect(&mut app));
        assert!(app.linked_target(&before).is_ok());
        app.session.set_history_mode(id, pdfcraft_engine::HistoryMode::Shared).unwrap();
        assert!(app.linked_target(&before).is_err());
        assert!(!app.session.get(id).unwrap().dirty);
        let mut now = req(inspect(&mut app));
        assert!(app.linked_target(&now).is_ok());
        now["documentId"] = json!("999");
        assert!(app.linked_target(&now).is_err());
        app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/blank.pdf"}), Some(id)).unwrap();
        let saving = req(inspect(&mut app));
        assert!(app.linked_target(&saving).is_err());
    }

    #[test]
    fn untouched_hosted_blank_is_clean_and_can_be_explicitly_saved() {
        let (ctx, mut app, calls) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.new", &json!({}), Some(id)).unwrap();
        assert!(!app.session.get(id).unwrap().dirty);
        assert_eq!(app.session.get(id).unwrap().path, None);
        assert_eq!(app.host_document_state()["documents"][0]["dirty"], false);
        app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/blank.pdf"}), Some(id)).unwrap();
        assert_eq!(calls.borrow().len(), 1);
        assert!(!app.session.get(id).unwrap().dirty);
        assert_eq!(app.session.get(id).unwrap().path, None, "no account identity before confirmation");
        assert_eq!(app.host_document_state()["documents"][0]["pendingSaves"], 1);
        let result = app
            .document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"saved","path":"Documents/blank.pdf"}), Some(id))
            .unwrap();
        assert_eq!(result["clean"], true);
        assert_eq!(app.session.get(id).unwrap().path.as_deref(), Some("Documents/blank.pdf"));
    }

    #[test]
    fn undoing_the_first_edit_returns_a_hosted_blank_to_its_clean_baseline() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        assert!(app.execute(&ctx, "page.rotate"));
        assert!(app.session.get(id).unwrap().dirty);
        assert!(app.execute(&ctx, "edit.undo"));
        assert!(!app.session.get(id).unwrap().dirty);
        assert_eq!(app.session.get(id).unwrap().path, None);
    }

    #[test]
    fn host_save_waits_for_confirmation_and_preserves_newer_edits() {
        let (ctx, mut app, calls) = hosted();
        let id = app.active_ids().unwrap().1;
        let started = app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/first.pdf"}), Some(id)).unwrap();
        assert_eq!(started["pendingSave"], 1);
        assert_eq!(calls.borrow().len(), 1);
        assert!(!app.session.get(id).unwrap().dirty, "saving an unchanged blank does not edit it");
        assert_eq!(app.session.get(id).unwrap().path, None);
        app.session.apply(id, Edit::RotatePages { pages: vec![0], degrees: 90 }).unwrap();
        let result = app
            .document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"saved","path":"Documents/first.pdf"}), Some(id))
            .unwrap();
        assert_eq!(result["clean"], false);
        let doc = app.session.get(id).unwrap();
        assert!(doc.dirty);
        assert_eq!(doc.name, "first.pdf");
        assert_eq!(doc.path.as_deref(), Some("Documents/first.pdf"));
        assert!(app.document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"saved","path":"wrong.pdf"}), Some(id)).is_err());
    }

    #[test]
    fn failures_do_not_adopt_a_path_and_unknown_writes_cannot_be_repeated() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        app.session.apply(id, Edit::RotatePages { pages: vec![0], degrees: 90 }).unwrap();
        app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/first.pdf"}), Some(id)).unwrap();
        assert!(app.document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"unknown"}), Some(id)).is_err());
        assert!(app.document_host_command(&ctx, "file.saveAs", &json!({"path":"retry.pdf"}), Some(id)).is_err());
        assert_eq!(app.host_document_state()["documents"][0]["pendingSaves"], 1);
        app.document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"conflict"}), Some(id)).unwrap();
        assert!(app.session.get(id).unwrap().dirty);
        assert_eq!(app.session.get(id).unwrap().path, None);
        assert_eq!(app.host_document_state()["documents"][0]["pendingSaves"], 0);
    }

    #[test]
    fn desktop_owns_new_open_import_and_close_without_discarding_the_buffer() {
        let (ctx, mut app, calls) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.new", &json!({}), Some(id)).unwrap();
        let bytes = app.session.get(id).unwrap().bytes.clone();
        app.open_dialog();
        app.request_close_tab(&ctx, 0);
        app.create_blank();
        app.open_bytes(&ctx, "import.pdf", None, bytes.as_ref().clone()).unwrap();
        assert_eq!(app.views.len(), 1);
        assert_eq!(app.active_ids().unwrap().1, id);
        assert_eq!(calls.borrow()[0]["command"], "file.open");
        assert_eq!(calls.borrow()[1]["command"], "file.close");
        assert_eq!(calls.borrow()[2]["command"], "file.import");
        assert_eq!(calls.borrow()[3]["command"], "file.import");
    }

    #[test]
    fn recovery_captures_live_text_drafts_without_ending_the_native_editor() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        app.views[0].session.content.draft = Some(typing("Unsaved typing"));
        let state = app.host_document_state();
        let snapshot = app.document_host_command(&ctx, "document.recoverySnapshot", &json!({}), Some(id)).unwrap();
        assert_eq!(snapshot["version"], 1);
        assert_eq!(snapshot["revision"], state["documents"][0]["revision"]);
        assert!(app.views[0].session.content.draft.is_some(), "checkpointing does not close the text box");
        assert!(app.session.get(id).unwrap().can_undo().is_none());
        let bytes = STANDARD.decode(snapshot["data"].as_str().unwrap()).unwrap();
        let mut recovered = PdfCraftApp::for_unit_tests();
        recovered.open_bytes(&ctx, "recover.pdf", None, bytes).unwrap();
        assert!(recovered.session.get(recovered.active_ids().unwrap().1).unwrap().info.pages.len() == 1);
        assert!(
            recovered.session.get(recovered.active_ids().unwrap().1).unwrap().text_lines(0).iter().any(|line| line.text.contains("Unsaved typing"))
        );
    }

    #[test]
    fn pause_lease_checks_revision_and_blocks_native_commands() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        let state = app.host_document_state();
        let revision = state["documents"][0]["revision"].clone();
        assert!(app.document_host_command(&ctx, "ui.hostPause", &json!({"paused":true,"lease":"a","revision":"wrong"}), Some(id)).is_err());
        app.document_host_command(&ctx, "ui.hostPause", &json!({"paused":true,"lease":"a","revision":revision}), Some(id)).unwrap();
        assert!(!app.execute(&ctx, "edit.undo"));
        assert!(app.document_host_command(&ctx, "file.save", &json!({}), Some(id)).is_err());
        assert!(app.document_host_command(&ctx, "ui.hostPause", &json!({"paused":false,"lease":"b"}), Some(id)).is_err());
        app.document_host_command(&ctx, "ui.hostPause", &json!({"paused":false,"lease":"a"}), Some(id)).unwrap();
        assert!(!app.host_paused());
    }

    fn typing(text: &str) -> crate::TextDraft {
        crate::TextDraft::new(0, None, [30., 30., 300., 80.], text.into(), Default::default())
    }

    #[test]
    fn generated_and_revision_documents_use_desktop_import_without_rebinding_the_source() {
        let (ctx, mut app, calls) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.new", &json!({}), Some(id)).unwrap();
        let bytes = app.session.get(id).unwrap().bytes.clone();
        app.open_created("Generated.pdf", bytes.clone(), "Created");
        app.open_revision(1);
        app.view_signed_version(bytes.len(), 1);
        assert_eq!(calls.borrow().len(), 3);
        assert!(calls.borrow().iter().all(|v| v["command"] == "file.import"));
        assert_eq!(app.views.len(), 1);
        assert_eq!(app.session.docs().len(), 1);
        assert_eq!(app.active_ids().unwrap().1, id);
    }

    #[test]
    fn typing_during_storage_keeps_the_window_open_after_the_earlier_save() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        let closed = Arc::new(AtomicBool::new(false));
        let after = closed.clone();
        assert!(!app.save_then(&ctx, 0, SaveTarget::As, move |_, _| after.store(true, Ordering::Relaxed), |_, _| {}));
        app.views[0].session.content.draft = Some(typing("Newer draft"));
        let result = app
            .document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"saved","path":"Documents/Original.pdf"}), Some(id))
            .unwrap();
        assert_eq!(result["clean"], false);
        assert!(!closed.load(Ordering::Relaxed));
        assert!(app.views[0].session.content.draft.is_some());
        assert_eq!(app.host_document_state()["documents"][0]["dirty"], true);
    }

    #[test]
    fn a_split_views_inactive_typing_is_included_in_recovery() {
        let (ctx, mut app, _) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/Original.pdf"}), Some(id)).unwrap();
        app.document_host_command(&ctx, "ui.hostSaveResult", &json!({"ticket":1,"outcome":"saved","path":"Documents/Original.pdf"}), Some(id))
            .unwrap();
        app.split_tab(&ctx, 0, false);
        assert_eq!(app.views.len(), 2);
        app.active = Some(1);
        app.views[0].session.content.draft = Some(typing("Inactive pane typing"));
        assert_eq!(app.host_document_state()["documents"][0]["dirty"], true);
        let snapshot = app.document_host_command(&ctx, "document.recoverySnapshot", &json!({}), Some(id)).unwrap();
        let bytes = STANDARD.decode(snapshot["data"].as_str().unwrap()).unwrap();
        let mut restored = PdfCraftApp::for_unit_tests();
        restored.open_bytes(&ctx, "recover.pdf", None, bytes).unwrap();
        assert!(
            restored
                .session
                .get(restored.active_ids().unwrap().1)
                .unwrap()
                .text_lines(0)
                .iter()
                .any(|line| line.text.contains("Inactive pane typing"))
        );
        assert!(app.views[0].session.content.draft.is_some());
        assert!(!app.session.get(id).unwrap().dirty, "checkpointing leaves the authoritative graph unchanged");
    }

    #[test]
    fn hosted_apps_never_write_origin_global_egui_memory() {
        assert!(eframe::App::persist_egui_memory(&PdfCraftApp::for_unit_tests()));
        let (_, app, _) = hosted();
        assert!(!eframe::App::persist_egui_memory(&app));
    }

    #[test]
    fn home_preserves_the_owned_document_identity_and_commands_target_it() {
        let (ctx, mut app, calls) = hosted();
        let id = app.active_ids().unwrap().1;
        app.document_host_command(&ctx, "file.new", &json!({}), Some(id)).unwrap();
        app.set_option(&ctx, "home", "true").unwrap();
        assert_eq!(app.active, None);
        assert_eq!(app.host_document_state()["active"], id.0.to_string());
        app.open_dialog();
        assert_eq!(calls.borrow()[0]["document"], id.0.to_string());
        app.document_host_command(&ctx, "file.saveAs", &json!({"path":"Documents/FromHome.pdf"}), Some(id)).unwrap();
        assert_eq!(app.active_ids().unwrap().1, id);
        assert_eq!(calls.borrow()[1]["document"], id.0.to_string());
        assert_eq!(app.session.docs().len(), 1);
    }
}
