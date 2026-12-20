//! Build-time projection of the same tool definitions the native MCP server advertises.
use pdfcraft_automation::{linked, mcp::tool_json, tools};
fn main() -> Result<(), String> {
    let mut entries: Vec<_> = linked::document_tools().iter().map(tool_json).chain(std::iter::once(tool_json(&linked::page_show()))).collect();
    // Files supplies the read grant and binds the opened window. A
    // password cannot be passed to the desktop file picker.
    entries.extend(linked::window_reads());
    let mut open = tool_json(tools().iter().find(|t| t.name == "doc_open").ok_or("Missing native doc_open")?);
    open["inputSchema"]["properties"].as_object_mut().ok_or("Invalid doc_open schema")?.remove("password");
    open["description"] =
        serde_json::json!("Open and link a PDF file under /workspace when no editor is linked. Use doc_list to inspect the linked window.");
    entries.push(open);
    println!("{}", serde_json::Value::Array(entries));
    Ok(())
}
