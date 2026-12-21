//! The binaries install their shared registry dispatcher. The UI owns focus,
//! document identity and file authority. An MCP command borrows the session
//! for one synchronous call and cannot outlive the window.
use crate::PdfCraftApp;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use pdfcraft_engine::{DocId, HistoryMode, Participant, Session};
use serde_json::{Value, json};

pub(crate) type WindowHandler = Box<dyn FnMut(&mut Session, DocId, &str, &Value) -> Result<(Value, Option<Vec<u8>>), String>>;

impl PdfCraftApp {
    pub fn install_window_tools(
        &mut self,
        handler: impl FnMut(&mut Session, DocId, &str, &Value) -> Result<(Value, Option<Vec<u8>>), String> + 'static,
    ) {
        self.window_tools = Some(Box::new(handler));
    }

    pub(crate) fn linked_target(&mut self, p: &Value) -> Result<(usize, DocId), String> {
        let name = p["name"].as_str().ok_or("Missing PDF tool name.")?;
        let args = &p["arguments"];
        if !args.is_object() {
            return Err("Expected a PDF tool argument object.".into());
        }
        let (index, id) = self.active_ids().ok_or("Select the PDF to use.")?;
        if args.get("doc").is_some_and(|value| value.as_u64() != Some(id.0))
            || (name != "doc_list" && name != "doc_inspect" && name != "render_preview" && args.get("doc").is_none())
        {
            return Err("The current PDF does not match this request.".into());
        }
        if self.modal_open()
            || self.palette_open
            || self.host_paused()
            || self.ocr_verify.holds_reading_of(id)
            || !self.document_drafts(id)?.is_empty()
        {
            return Err("Finish the current interaction in PdfCraft before using a document tool.".into());
        }
        if self.document_host.is_some() {
            let state = self.host_document_state();
            let current = &state["documents"][0];
            if current["id"].as_str().and_then(|s| s.parse::<u64>().ok()) != Some(id.0)
                || current["pendingSaves"] != 0
                || current["revision"].as_str().is_none()
                || current["revision"] != p["revision"]
                || p["documentId"].as_str() != current["id"].as_str()
            {
                return Err("The linked PDF has changed. Inspect it again.".into());
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let doc = self.session.get(id).ok_or("No active PDF.")?;
            use crate::agent_scope::{FileUse, check};
            use std::path::Path;
            if let Some(path) = doc.path.as_deref() {
                check(Path::new(path), FileUse::Read)?;
            }
            if name == "doc_save_copy" {
                check(Path::new(args["path"].as_str().ok_or("Give a new PDF path.")?), FileUse::Write)?;
            }
        }
        Ok((index, id))
    }

    pub(crate) fn linked_tool(&mut self, ctx: &egui::Context, p: &Value) -> Result<Value, String> {
        // An unbound desktop query can list an empty window. An explicit
        // document or revision still needs a matching target.
        if matches!(p["name"].as_str(), Some("doc_list" | "doc_inspect"))
            && p.as_object().is_some_and(|o| o.len() == 2)
            && p["arguments"].as_object().is_some_and(|o| o.is_empty())
            && self.document_host.is_none()
            && self.views.is_empty()
            && self.session.docs().is_empty()
            && !self.modal_open()
            && !self.palette_open
        {
            return Ok(json!({"documents":[]}));
        }
        let (index, id) = self.linked_target(p)?;
        let name = p["name"].as_str().ok_or("Missing PDF tool name.")?;
        let args = &p["arguments"];
        if name == "doc_save_copy" && self.document_host.is_some() {
            // The Files host supplies and checks the destination. Return
            // only the exact inspected revision, without adopting it.
            if args.as_object().is_none_or(|o| o.len() != 1) {
                return Err("The Files writer owns the copy destination.".into());
            }
            let bytes = self.session.save_bytes(id).map_err(|e| e.to_string())?;
            self.session.check_save(id, &bytes).map_err(|e| e.to_string())?;
            if bytes.len() > 128 * 1024 * 1024 {
                return Err("This PDF exceeds the Files size limit.".into());
            }
            return Ok(json!({"copy":STANDARD.encode(bytes.as_slice()),"revision":p["revision"]}));
        }
        let doc = self.session.get(id).ok_or("No active PDF.")?;
        let before = doc.edit_generation();
        if name == "page_show" {
            if args.as_object().is_none_or(|o| o.len() != 2) {
                return Err("Give a document and a page.".into());
            }
            let page = args["page"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0 && *n <= doc.info.pages.len())
                .ok_or("No such page in this PDF.")?;
            self.views[index].go_to_page(page - 1);
            ctx.request_repaint();
            return Ok(json!({"doc":id.0,"page":page,"pages":doc.info.pages.len(),"revision":before.to_string()}));
        }
        let tool = self.window_tools.as_mut().ok_or("Window tools are unavailable.")?;
        let result = Participant::Agent.run(|| tool(&mut self.session, id, name, args));
        let doc = self.session.get(id).ok_or("The active PDF went away.")?;
        if before != doc.edit_generation() {
            for view in self.views.iter_mut().filter(|view| view.id == id) {
                view.document_changed(ctx, &doc.info);
                view.session.comments.history_stepped();
            }
            self.sync_document_host();
            ctx.request_repaint();
        }
        let (mut value, image) = result?;
        if let Some(png) = image {
            if !value.is_object() {
                value = json!({"result":value});
            }
            value["base64"] = json!(STANDARD.encode(png));
        }
        if matches!(name, "doc_inspect" | "doc_info" | "doc_list") {
            value["currentPage"] = json!(self.views[index].current() + 1);
        }
        Ok(value)
    }

    pub(crate) fn history_menu(&mut self, ui: &mut egui::Ui, compact: bool) {
        let Some((_, id)) = self.active_ids() else { return };
        let Some(doc) = self.session.get(id).filter(|d| d.editable()) else { return };
        let mode = doc.history_mode();
        let mut choice = mode;
        let mut command = None;
        let title = if compact {
            tl!("Undo").to_string()
        } else {
            format!("{} · {}", tl!("Undo"), if mode == HistoryMode::Separate { tl!("Separate") } else { tl!("Shared") })
        };
        ui.menu_button(title, |ui| {
            ui.label(tl!("Human and agent undo history"));
            let separate = ui.selectable_value(&mut choice, HistoryMode::Separate, tl!("Separate"));
            let shared = ui.selectable_value(&mut choice, HistoryMode::Shared, tl!("Shared"));
            if separate.clicked() || shared.clicked() {
                ui.close();
            }
            ui.separator();
            for (redo, verb) in [(false, tl!("Undo")), (true, tl!("Redo"))] {
                let step = doc.next_history_edit(redo, Participant::Human);
                let title = step.map_or_else(
                    || verb.to_string(),
                    |(who, label)| {
                        let author = if who == Participant::Agent { tl!("Agent") } else { tl!("Human") };
                        format!("{} · {} · {}", verb, author, crate::i18n::edit_label(label))
                    },
                );
                if ui.add_enabled(step.is_some(), egui::Button::new(title)).clicked() {
                    command = Some(if redo { "edit.redo" } else { "edit.undo" });
                    ui.close();
                }
            }
        });
        if mode != choice {
            match self.session.set_history_mode(id, choice) {
                Err(error) => self.notify_error(error),
                Ok(()) => self.notify(if choice == HistoryMode::Separate { "Separate" } else { "Shared" }),
            }
        }
        if let Some(cmd) = command {
            self.execute(ui.ctx(), cmd);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn empty_window_lists_no_pdfs_without_accepting_a_document_target() {
        let ctx = egui::Context::default();
        PdfCraftApp::install_runtime(&ctx);
        let mut app = PdfCraftApp::for_unit_tests();
        assert!(app.active_ids().is_none());
        for name in ["doc_list", "doc_inspect"] {
            let list = json!({"name":name,"arguments":{}});
            let value = app.linked_tool(&ctx, &list).unwrap();
            assert_eq!(value, json!({"documents":[]}));
            for args in [json!({"doc":1}), json!({"doc":null}), json!([]), json!(null)] {
                assert!(app.linked_tool(&ctx, &json!({"name":name,"arguments":args})).is_err());
            }
            let bound = json!({"name":name,"arguments":{},"documentId":"1","revision":1});
            assert!(app.linked_tool(&ctx, &bound).is_err());
        }
        for name in ["doc_info", "doc_save_copy", "edit_undo", "render_preview"] {
            assert!(app.linked_tool(&ctx, &json!({"name":name,"arguments":{}})).is_err());
        }
        assert!(app.views.is_empty() && app.session.docs().is_empty());
    }
}
