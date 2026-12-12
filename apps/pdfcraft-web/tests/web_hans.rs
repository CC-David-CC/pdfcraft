//! Run with the release-pinned CRAFT_FONTS_DIR and CRAFT_I18N_DIR on wasm32-unknown-unknown,
//! with wasm-bindgen-test-runner as the target runner for `pdfcraft-web`.

#![cfg(target_arch = "wasm32")]

use std::collections::BTreeSet;

use egui::FontFamily;
use pdfcraft_ui_egui::{fonts::ui_fonts, i18n::Lang};
use skrifa::{FontRef, MetadataProvider};
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn browser_simplified_chinese_fallback_covers_the_catalogs() {
    let lang = Lang::from_code("zh-hans").expect("the pinned Simplified Chinese catalogs must be embedded");
    let han: BTreeSet<char> = lang
        .catalog_texts()
        .flat_map(str::lines)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split('\t').nth(2))
        .flat_map(str::chars)
        .filter(|c| matches!(*c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}' | '\u{30000}'..='\u{3347f}'))
        .collect();
    assert!(han.contains(&'欢'), "expected the pinned catalog's Han repertoire");

    let zh = ui_fonts(lang).stack().flat_definitions();
    let fallback = "LXGW WenKai Lite UI Regular";
    let face = zh.font_data.get(fallback).expect("browser UI is missing the packaged Simplified Chinese fallback");
    let bytes = face.font.as_ref().as_ref();
    assert!(bytes.len() <= 4 << 20, "browser fallback exceeds the existing CJK size cap");
    let font = FontRef::from_index(bytes, face.index).expect("packaged fallback must be a valid TrueType face");
    let cmap = font.charmap();
    let missing: String = han.iter().copied().filter(|&c| cmap.map(c).is_none()).collect();
    assert!(missing.is_empty(), "packaged fallback lacks {} of {} catalog Han characters: {missing}", missing.chars().count(), han.len());
    println!("Packaged fallback covers all {} catalog Han characters in {} bytes.", han.len(), bytes.len());

    let default = ui_fonts(Lang::from_code("ja").unwrap()).stack().flat_definitions();
    for family in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("medium".into()), FontFamily::Name("semibold".into())] {
        let order = |stack: &[String]| {
            let hans = stack.iter().position(|name| name == fallback).expect("Han fallback in every UI family");
            let japanese = stack.iter().position(|name| name == "BIZ UDPGothic Regular").expect("existing Japanese UI face");
            (hans, japanese)
        };
        let (hans, japanese) = order(&zh.families[&family]);
        assert!(hans < japanese, "{family:?} must prefer Simplified Chinese in Simplified Chinese mode");
        let (hans, japanese) = order(&default.families[&family]);
        assert!(japanese < hans, "{family:?} must otherwise prefer the original Japanese UI face");
    }
    assert!(pdfcraft_fonts::ui_chinese_fonts().is_empty(), "the browser UI subset must stay out of the PDF font registry");
}
