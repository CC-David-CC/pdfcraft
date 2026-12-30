//! The top slot: the menus, the mode strip, the document buttons and the command search.

use std::borrow::Cow;

use craft::behavior::{DisplayOrder, IconId, ItemSource, SelectionChange};
use craft::keymap::CommandRef;
use craft::ui::bars::{Bar, BarKind};
use craft::ui::buttons::{CommandSearch, IconButton};
use craft::ui::contract::{Bind, CollectionEvent, Pad, Props as _, Show as _, ShowCollection as _, ShowContainer as _};
use craft::ui::layout_components::Row;
use craft::ui::menu::{HelpEntry, SearchIndex, SearchWords, Synonyms};
use craft::ui::patterns::panels::CommandPalette;
use craft::ui::runtime::env::Env;
use craft::ui::tabs::{Tab, TabKind, TabStrip};

use pdfcraft_engine::catalog::{Availability, TOOL_GROUPS};

use crate::{Mode, PdfCraftApp};

/// The modes the strip offers. Read is a View command, not a tab.
const MODES: [(Mode, &str); 4] = [(Mode::AllTools, "All tools"), (Mode::Edit, "Edit"), (Mode::Convert, "Convert"), (Mode::Sign, "E-Sign")];

/// The mode labels, keyed by position.
struct ModeTabs;

impl DisplayOrder<usize> for ModeTabs {
    fn len(&self) -> usize {
        MODES.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < MODES.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        MODES.get(at).map(|(_, label)| Cow::Borrowed(tl!(*label)))
    }
}

impl ItemSource<usize> for ModeTabs {}

/// Draw the menus, the mode strip and the buttons after it, then the command palette over them.
pub(super) fn show(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    let hidden = app.hidden_interface();
    let menus = app.native_menu.is_none() && !hidden.menubar;
    Row::new().fill().show(ui, |ui, _| {
        if menus {
            // The mode bar insets its controls by the control pad. Give the menu titles the same inset.
            Row::new().pad(Pad::Control).show(ui, |ui, _| app.menu_bar_ui(ui));
        }
        // Production replaces the search field with its icon when the field cannot keep its minimum width.
        let history = app.active_ids().is_some();
        let compact_history = ui.available_width() < 520.0;
        let occupied = if !history {
            0.0
        } else if compact_history {
            76.0
        } else {
            165.0
        };
        let compact_search = ui.available_width() < 140.0 + 116.0 + occupied;
        // Below room for the current mode, the search icon and the three document buttons, the buttons give way
        // (their commands stay in the menus and on their shortcuts) so the search never lands on the strip.
        let document_buttons = ui.available_width() >= 200.0 + occupied;
        // A tab shows its tools panel. With the panel closed, no tab is selected, so the
        // framework can select the same workspace again by pointer, keyboard, or accessibility.
        let shown = MODES.iter().position(|(mode, _)| app.left_open() && *mode == app.mode);
        let mut selected = None;
        Bar::new(tl!("Modes"), BarKind::Tool)
            .trailing(|ui, _| {
                if hidden.toolbar {
                    return;
                }
                app.history_menu(ui, compact_history);
                if compact_search && history && cfg!(target_arch = "wasm32") {
                    // The single magnifier searches this PDF. Command search stays in View and on Ctrl+K.
                    IconButton::command(IconId::new("search"), "edit.find").label(tl!("Find")).show(ui);
                } else if compact_search {
                    IconButton::command(IconId::new("search"), "view.palette").label(tl!("Find tools and commands")).show(ui);
                } else {
                    CommandSearch::new("view.palette", tl!("Find tools and commands")).show(ui);
                }
                // Production puts the search first and the document buttons at the right edge.
                if document_buttons {
                    IconButton::command(IconId::new("info"), "file.properties").show(ui);
                    IconButton::command(IconId::new("save"), "file.save").show(ui);
                    IconButton::command(IconId::new("printer"), "print.dialog").show(ui);
                }
            })
            .show(ui, |ui, _| {
                if hidden.toolbar {
                    return;
                }
                // The bar lays its parts out along an unbounded row, so the strip takes its natural length (16.3).
                // With no menus before it the strip starts at the window edge: give it the panel inset.
                if !menus {
                    ui.add_space(Env::of(ui).tokens.space.pad.regular);
                }
                let strip = TabStrip::new(tl!("Modes")).kind(TabKind::Text).natural_height(true);
                let strip = match shown {
                    Some(at) => strip.shown(at),
                    None => strip,
                };
                let out = strip
                    .show_items(ui, &ModeTabs, &mut |key, _| Tab::new(tl!(MODES[*key % MODES.len()].1)).text_role(craft::theme::TypeRole::Label));
                for event in out.response.events {
                    if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
                        && let Some((mode, _)) = keys.last().and_then(|at| MODES.get(*at))
                    {
                        selected = Some(*mode);
                    }
                }
            });
        if let Some(mode) = selected {
            app.switch_mode(ui.ctx(), mode, true);
        }
    });
    if app.palette_open {
        let ctx = ui.ctx().clone();
        let entries = palette_entries(app, &ctx);
        let env = Env::of(ui);
        let view = env.view();
        let index = SearchIndex::new(&view, &entries, &Synonyms::of(&view.words::<SearchWords>()));
        let active = app.active_ids().filter(|_| cfg!(target_arch = "wasm32"));
        let palette = CommandPalette::new(tl!("Find tools and commands"), &entries, &index, Bind::bound(&mut app.palette_open));
        // Keep command matches first. Only an explicit pick passes the literal query to Find.
        let palette = if active.is_some() {
            palette.fallback(craft::ui::runtime::env::WordTemplate::new(tl!("Find “{text}” in PDF")))
        } else {
            palette
        };
        #[cfg(target_arch = "wasm32")]
        let focus_before = ctx.memory(|memory| memory.focused());
        let shown = palette.show(ui);
        // The modal focuses its search field after layout. Web IME ownership is
        // resolved at pass start, so publish its caret before the next key.
        #[cfg(target_arch = "wasm32")]
        if app.palette_open && ctx.memory(|memory| memory.focused()).is_some_and(|id| Some(id) != focus_before) {
            if let Some(pending) = app.palette_typing.as_mut().filter(|p| p.field.is_none()) {
                pending.field = ctx.memory(|memory| memory.focused());
            }
            if craft::ui::runtime::frame::discardable(&ctx) {
                craft::ui::runtime::frame::discard_pass(&ctx, "command search gained keyboard focus");
            } else {
                ctx.request_repaint();
            }
        }
        if let (Some((index, _)), Some(text)) = (active, shown.fallback) {
            let view = &mut app.views[index];
            view.open_find();
            if let Some(find) = view.find.as_mut() {
                find.in_panel = false;
                find.replacing = false;
                find.query = text;
            }
            view.rerun_find();
            ctx.request_repaint();
        }
    }
}

/// What the palette searches: the menus' commands, each ready tool group, and the catalogue items
/// that are not commands of their own.
fn palette_entries(app: &PdfCraftApp, ctx: &egui::Context) -> Vec<HelpEntry> {
    let mut entries = app.menu_bar(ctx).help_entries(crate::menus::shell_target(ctx), &crate::menus::layout_options());
    for group in TOOL_GROUPS {
        if group.availability == Availability::Ready {
            let select = CommandRef::with_params("tool.group", serde_json::json!({ "group": group.id }));
            entries.push(HelpEntry::new(select, tl!(group.label)).with_path([tl!("Tool")]));
        }
        for section in group.sections {
            for item in section.items {
                if item.availability == Availability::Ready && pdfcraft_engine::commands::command(item.command).is_none() {
                    entries.push(HelpEntry::new(item.command, tl!(item.label)).with_path([tl!(group.label)]));
                }
            }
        }
    }
    entries
}
