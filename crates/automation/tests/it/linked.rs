use pdfcraft_automation::linked::{WindowTools, document_tools};
use pdfcraft_engine::{DocId, Session};
use serde_json::json;
use std::collections::BTreeSet;

fn fixture() -> (Session, DocId, WindowTools) {
    let mut session = Session::new();
    let blank = session.create_blank(400., 500., 3).unwrap();
    let id = session.open("Three.pdf", None, blank, None).unwrap();
    (session, id, WindowTools::default())
}

#[test]
fn one_registry_drives_window_dispatch_without_external_files() {
    let all = document_tools();
    let names = all.iter().map(|t| t.name).collect::<BTreeSet<_>>();
    assert_eq!(names.len(), all.len());
    for name in ["doc_list", "doc_info", "doc_save_copy", "page_rotate", "undo_human_edit", "comment_add", "measure_snap"] {
        assert!(names.contains(name), "{name}");
    }
    for name in ["doc_open", "doc_close", "doc_save", "doc_print", "doc_compare", "command_run", "js_run", "form_set_actions", "page_insert_file"] {
        assert!(!names.contains(name), "{name}");
    }
    let (mut session, id, mut window) = fixture();
    for (name, args) in [
        ("page_rotate", json!({"doc":id.0+1,"pages":[2],"degrees":90})),
        ("page_rotate", json!({"doc":id.0,"pages":[1],"degrees":90,"another":true})),
        ("comment_add", json!({"doc":id.0,"page":1,"type":"attachment","path":"other.pdf"})),
        ("image_edit", json!({"doc":id.0,"page":1,"image":1,"action":"replace"})),
        ("content_copy", json!({"doc":id.0,"page":1,"index":1,"to_doc":id.0+1})),
        ("doc_save", json!({"doc":id.0,"path":"other.pdf"})),
        ("command_run", json!({"command":"file.close"})),
    ] {
        assert!(window.call(&mut session, id, name, &args).is_err(), "{name}");
        assert!(!session.get(id).unwrap().dirty);
    }
    let (doc, _) = window.call(&mut session, id, "page_rotate", &json!({"doc":id.0,"pages":[2],"degrees":90})).unwrap();
    assert_eq!(doc["undoAuthor"], "Agent");
    assert!(session.undo(id).is_err());
    let (info, _) = window.call(&mut session, id, "doc_inspect", &json!({"doc":id.0})).unwrap();
    assert_eq!(info["pages"][1]["rotation"], 90);
    window.call(&mut session, id, "edit_undo", &json!({"doc":id.0})).unwrap();
    assert!(!session.get(id).unwrap().dirty);
}

#[test]
fn save_copy_keeps_the_original_path_dirty_state_and_history_and_never_replaces() {
    let (mut session, id, mut window) = fixture();
    window.call(&mut session, id, "page_rotate", &json!({"doc":id.0,"pages":[1],"degrees":90})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.pdf");
    let args = json!({"doc":id.0,"path":path});
    let (answer, _) = window.call(&mut session, id, "doc_save_copy", &args).unwrap();
    let data = std::fs::read(&path).unwrap();
    assert_eq!(answer["bytes"], data.len());
    assert_eq!(session.get(id).unwrap().path, None);
    assert!(session.get(id).unwrap().dirty);
    window.call(&mut session, id, "edit_undo", &json!({"doc":id.0})).unwrap();
    assert!(!session.get(id).unwrap().dirty);
    assert!(window.call(&mut session, id, "doc_save_copy", &args).is_err());
    assert_eq!(data, std::fs::read(&path).unwrap());
    let copy = session.open("copy.pdf", None, std::sync::Arc::new(data), None).unwrap();
    let (info, _) = window.call(&mut session, copy, "doc_info", &json!({"doc":copy.0})).unwrap();
    assert_eq!(info["pages"][0]["rotation"], 90);
}

#[test]
fn clipboard_is_private_to_the_current_document_and_expires_on_edit() {
    let (mut session, id, mut window) = fixture();
    let add = json!({"doc":id.0, "page":1, "text":"Sample", "at":[50,100]});
    window.call(&mut session, id, "page_add_text", &add).unwrap();
    let copy = json!({"doc":id.0, "page":1, "all":true});
    let paste = json!({"doc":id.0, "page":2});
    let (result, _) = window.call(&mut session, id, "object_copy", &copy).unwrap();
    assert_eq!(result["copied"], 1);
    assert!(WindowTools::default().call(&mut session, id, "object_paste", &paste).is_err());
    let (result, _) = window.call(&mut session, id, "object_paste", &paste).unwrap();
    assert_eq!(result["pasted"], 1);
    window.call(&mut session, id, "edit_undo", &json!({"doc":id.0})).unwrap();
    assert!(window.call(&mut session, id, "object_paste", &paste).is_err());
    window.call(&mut session, id, "object_copy", &copy).unwrap();
    let blank = session.create_blank(400., 500., 2).unwrap();
    let other = session.open("Other.pdf", None, blank, None).unwrap();
    assert!(window.call(&mut session, other, "object_paste", &json!({"doc":other.0,"page":2})).is_err());
    assert!(window.call(&mut session, id, "object_paste", &paste).is_err());
    assert!(!session.get(other).unwrap().dirty);
}

#[test]
fn formatting_and_listing_do_not_enable_scripts_or_signing() {
    let (mut session, id, mut window) = fixture();
    let (value, _) = window.call(&mut session, id, "sign_list", &json!({"doc":id.0})).unwrap();
    assert_eq!(value["signed"], 0);
    let def = document_tools().iter().find(|t| t.name == "text_script").unwrap();
    assert_eq!(def.input_schema["properties"]["script"]["enum"], json!(["superscript", "subscript"]));
    assert!(!document_tools().iter().any(|t| t.name.starts_with("js_") || t.name == "sign_document" || t.name == "sign_trust"));
    assert!(!session.get(id).unwrap().dirty);
}
