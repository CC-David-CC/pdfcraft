//! A linked editor lends the registered tools its live session synchronously.
//! No second parse, backing-file reopen or transfer of the user's selection.
use crate::{Automation, Content, ToolDef, ToolError, error::failed, tools};
use pdfcraft_engine::{DocId, Participant, Session};
use serde_json::{Value, json};
use std::path::Path;

/// Native and hosted readers share the same window schemas. No raw UI
/// command or synthetic input is exposed to the browser guest.
pub fn window_reads() -> [Value; 3] {
    let read_only =
        |title: &str| json!({"title": title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false});
    let object = |properties: Value, required: Vec<&str>| json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    [
        json!({"name": "ui_state", "title": "Window state",
            "description": "The open PdfCraft window: its documents (name, path, page count, dirty), the active document, page and zoom, mode, panels, open dialog and notices. Needs a linked window.",
            "inputSchema": object(json!({}), vec![]), "annotations": read_only("Window state")}),
        json!({"name": "ui_inspect", "title": "Window controls",
            "description": "The controls of the open PdfCraft window in tree order: id, role, label, value, rect (points), enabled, toggled, focused. Filter by query (words in the label), role or focus. The limit caps the list. Needs the open window.",
            "inputSchema": object(json!({"query": {"type": "string"}, "role": {"type": "string"}, "focused": {"type": "boolean"}, "limit": {"type": "integer", "minimum": 1}}), vec![]),
            "annotations": read_only("Window controls")}),
        json!({"name": "ui_screenshot", "title": "Window screenshot",
            "description": "A PNG of the open PdfCraft window, or of region {x, y, width, height} in points. Needs the open window.",
            "inputSchema": object(json!({"region": {"type": "object", "additionalProperties":false, "required":["x","y","width","height"], "properties": {"x": {"type": "number"}, "y": {"type": "number"}, "width": {"type": "number"}, "height": {"type": "number"}}}}), vec![]),
            "annotations": read_only("Window screenshot")}),
    ]
}

/// Browser and desktop both obtain the additional window tool from here.
pub fn page_show() -> ToolDef {
    ToolDef {
        name: "page_show",
        title: "Show a PDF page",
        description: "Show one page in the linked window. Page numbers start at 1. Does not edit the PDF.",
        input_schema: json!({"type":"object","properties":{"doc":{"type":"integer","minimum":1},"page":{"type":"integer","minimum":1}},
                             "required":["doc","page"],"additionalProperties":false}),
        read_only: true,
        destructive: false,
        command: None,
    }
}

/// Project the native registry to one document. Exclude calls which open
/// another document, address the operating system, run arbitrary commands,
/// change trust or require files outside this editor. All paths are also
/// refused at the automation resolver while the session is on loan.
fn available(t: &ToolDef) -> bool {
    if matches!(t.name, "doc_list" | "doc_inspect" | "page_show" | "doc_save_copy") {
        return true;
    }
    let Some(keys) = t.input_schema["properties"].as_object() else { return false };
    if !keys.contains_key("doc") || t.name.starts_with("js_") || t.name.starts_with("ocr_") || (t.name.starts_with("sign_") && t.name != "sign_list")
    {
        return false;
    }
    // text_script selects superscript/subscript from a closed enum.
    // It never executes document code.
    if (keys.contains_key("script") && t.name != "text_script")
        || ["other", "out_dir", "out", "password", "folder", "file", "source_doc", "target_doc", "to_doc"].iter().any(|key| keys.contains_key(*key))
        || keys.get("paths").is_some_and(|p| p["type"] != "boolean")
        || keys.get("path").is_some_and(|p| p["type"] == "string")
    {
        return false;
    }
    !matches!(
        t.name,
        "doc_open_revision"
            | "doc_save"
            | "doc_print"
            | "doc_reduce"
            | "doc_optimize"
            | "doc_close"
            | "doc_rename"
            | "doc_protect"
            | "doc_unprotect"
            | "doc_compare"
            | "doc_compare_mark"
            | "doc_export_all_images"
            | "page_extract"
            | "doc_split"
            | "link_open"
            | "link_run_javascript"
            | "command_list"
            | "bookmark_copy"
            | "form_set_actions"
            | "form_set_script"
    )
}

/// Keep the in-document variants of tools that optionally read an external
/// file. The same filtered definition drives discovery and dispatch.
fn project(source: &ToolDef) -> Option<ToolDef> {
    let mut t = source.clone();
    let props = t.input_schema["properties"].as_object_mut()?;
    let restrict = |props: &mut serde_json::Map<String, Value>, field: &str, omit: &[&str]| {
        if let Some(kinds) = props.get_mut(field).and_then(|p| p["enum"].as_array_mut()) {
            kinds.retain(|kind| kind.as_str().is_some_and(|s| !omit.contains(&s)));
        }
    };
    match t.name {
        "comment_add" => {
            props.remove("path");
            restrict(props, "type", &["attachment"]);
            t.description = "Add a note, text markup, stamp or drawing. Use at [x,y] for a note, find for text highlights or rect for a rectangle. Coordinates are displayed page points from the top left. See comment_list for IDs.";
        }
        "fill_sign_add" => {
            for key in ["path", "scan", "sensitivity"] {
                props.remove(key);
            }
            restrict(props, "type", &["signature", "initials"]);
            t.description = "Place a typed form entry, check, cross, dot, line or date at [x,y] in displayed page points.";
        }
        "image_edit" => {
            props.remove("path");
            restrict(props, "action", &["replace"]);
            t.description = "Move, crop, rotate, transform, flip, reorder or delete an existing page image by number from page_images.";
        }
        "doc_watermark" | "doc_background" => {
            props.remove("file");
            props.remove("file_page");
            if t.name == "doc_watermark" {
                t.description = "Add a text watermark to the selected pages. Omit pages for the whole PDF.";
                t.input_schema["required"].as_array_mut()?.push(json!("text"));
            } else {
                t.description = "Set the background color of selected pages. Omit pages for the whole PDF.";
            }
        }
        "sign_list" => {
            t.description =
                "Read signature fields and the PDF viewer's current validation status for this document. Unknown is not a trusted signature.";
        }
        "object_copy" => {
            t.description = "Copy objects from object_list, or every object on a page with all=true. Use cut=true to remove them too. The agent clipboard is private to this linked PDF and expires on the next intervening edit.";
        }
        "object_paste" => {
            t.description = "Paste objects from object_copy onto a page of this same PDF. Copy again after any intervening edit or document change.";
        }
        "content_copy" => {
            props.remove("to_doc");
            t.description = "Copy added content within this PDF. Use page and index from content_list and an optional to_page and position at [x,y].";
        }
        "content_update" => {
            props.remove("image");
            t.description = "Move, resize, retype or restyle content from content_list. Use page and index to identify it.";
        }
        _ => {}
    }
    available(&t).then_some(t)
}

pub fn document_tools() -> &'static [ToolDef] {
    static ENTRIES: std::sync::OnceLock<Vec<ToolDef>> = std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| crate::tools().iter().filter_map(project).collect())
}

/// Create-only export. This is intentionally independent of Save As. Neither
/// the working PDF's path nor its saved baseline and history move to the copy.
pub(crate) fn save_copy(session: &Session, id: DocId, path: &Path) -> Result<Value, ToolError> {
    use std::io::Write;
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
        return Err(failed("Choose a new PDF path ending in .pdf."));
    }
    let bytes = session.save_bytes(id).map_err(failed)?;
    session.check_save(id, &bytes).map_err(failed)?;
    let mut stage = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(|| failed("Missing output directory."))?).map_err(failed)?;
    stage.write_all(&bytes).map_err(failed)?;
    stage.as_file().sync_all().map_err(failed)?;
    stage.persist_noclobber(path).map_err(|e| failed(format!("Could not create a new PDF copy. {}", e.error)))?;
    Ok(json!({"doc":id.0,"path":path,"bytes":bytes.len(),"savedCopy":true}))
}

/// Keep listing and rendering caches on this window only. Switching tabs
/// clears state such as the paragraph numbers returned by text_paragraphs.
#[derive(Default)]
pub struct WindowTools {
    auto: Automation,
    document: Option<DocId>,
    clipboard_revision: Option<u64>,
}

pub type WindowOutput = Result<(Value, Option<Vec<u8>>), String>;

impl WindowTools {
    /// The host checks file authority before calling, including save_copy.
    pub fn call(&mut self, session: &mut Session, id: DocId, name: &str, args: &Value) -> WindowOutput {
        let def = document_tools().iter().find(|d| d.name == name).ok_or("This tool is unavailable on the linked document.")?;
        tools::check_args(def, args).map_err(|e| e.to_string())?;
        if let Some(fields) = args.as_object() {
            for (key, value) in fields {
                if def.input_schema["properties"][key]["enum"].as_array().is_some_and(|choices| !choices.contains(value)) {
                    return Err(format!("Invalid linked {key}. Check the tool schema."));
                }
            }
        }
        if args.get("doc").is_some_and(|v| v.as_u64() != Some(id.0)) {
            return Err("The active PDF changed. Inspect the document again.".into());
        }
        if self.document != Some(id) {
            self.auto = Automation::new();
            self.auto.in_window = true;
            self.document = Some(id);
            self.clipboard_revision = None;
        }
        let doc = session.get(id).ok_or("No linked PDF.")?;
        // A copy belongs to this PDF and revision only. In particular an
        // undo or redaction must not make old content available to paste.
        if name == "object_copy" || self.clipboard_revision != Some(doc.edit_generation()) {
            self.auto.objects_clipboard = None;
            self.clipboard_revision = None;
        }
        if name == "doc_list" || (name == "doc_inspect" && args.get("doc").is_none()) {
            let summary = if name == "doc_list" { crate::summary(doc) } else { crate::info(doc, &Default::default()) };
            return Ok((json!({"documents":[summary]}), None));
        }
        if name == "doc_save_copy" {
            let path = Path::new(args["path"].as_str().ok_or("Give a new PDF path.")?);
            return save_copy(session, id, path).map(|v| (v, None)).map_err(|e| e.to_string());
        }
        let mut input = args.clone();
        input["doc"] = json!(id.0);
        // A failing codec or provider must not strand the window's session.
        std::mem::swap(&mut self.auto.session, session);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Participant::Agent.run(|| self.auto.call(name, &input))));
        std::mem::swap(&mut self.auto.session, session);
        let blocks = result.map_err(|_| "PDF tool interrupted. Inspect the document before continuing.")?.map_err(|e| e.to_string())?;
        if matches!(name, "object_copy" | "object_paste") {
            self.clipboard_revision = session.get(id).map(|doc| doc.edit_generation());
        }
        let mut text = Vec::new();
        let mut png = None;
        for block in blocks {
            match block {
                Content::Json(value) => text.push(value),
                Content::Png { data, .. } => {
                    if png.replace(data).is_some() {
                        return Err("A linked preview needs exactly one image.".into());
                    }
                }
            }
        }
        let output = if text.len() == 1 { text.remove(0) } else { json!({"results":text}) };
        Ok((output, png))
    }
}
