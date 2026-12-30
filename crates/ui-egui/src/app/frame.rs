use super::PdfCraftApp;

use craft::ui::runtime::frame::FrameInput;
use craft::ui::shell::embed;

/// On the web, an entire keyboard shortcut and the beginning of a query
/// can arrive in one paint. The shortcut fires on the next frame. Hold
/// only literal characters for that opening, never key commands or paste.
#[cfg(target_arch = "wasm32")]
pub(crate) struct PaletteTyping {
    doc: Option<super::DocId>,
    text: String,
    pub(crate) field: Option<egui::Id>,
}

impl PdfCraftApp {
    /// The app's part of [`eframe::App::raw_input_hook`], before egui reads the frame's input:
    /// the runtime hands over what it gathered since the last frame (the commands fired) and takes this frame's root values,
    /// command states and host. eframe calls the hook once per frame, before the first pass, so
    /// a second pass of the same frame runs on what this call set and fires nothing twice.
    pub(super) fn prepare_raw_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.host_paused() {
            #[cfg(target_arch = "wasm32")]
            { self.palette_typing = None; }
            raw.events.clear();
            raw.dropped_files.clear();
            raw.hovered_files.clear();
            self.control_before_input(ctx);
            return;
        }
        // The toolkit gives the undecorated window its caption back whenever it changes the window's flags (maximize,
        // restore, ...): take it off again before the frame is laid out.
        #[cfg(target_os = "windows")]
        if let Some(window_frame) = self.window_frame.as_mut() {
            window_frame();
        }
        // Preferences and the control channel only change `title_bar_choice`; the window follows on the
        // next frame. Asking the policy again when nothing changed would re-read the platform each frame.
        if self.applied_title_bar != Some(self.title_bar_choice) {
            self.applied_title_bar = Some(self.title_bar_choice);
            self.set_title_bar_choice(ctx, self.title_bar_choice);
        }
        self.control_before_input(ctx);
        let typing_refused = std::mem::take(&mut self.typing_refused);
        #[cfg(target_arch = "wasm32")]
        let mut opened = false;
        let command_guard = self.take_agent_command_guard();
        embed::before_input(ctx, |output| {
            crate::agent_scope::confine(command_guard.as_ref(), || {
                for fired in &output.fired {
                    // A key pressed with typing the field refused (⌘S right after Enter) goes with the refusal.
                    if typing_refused && fired.source == craft::ui::runtime::commands::FireSource::Key {
                        continue;
                    }
                #[cfg(target_arch = "wasm32")]
                let was_open = self.palette_open;
                self.run_fired(ctx, fired);
                #[cfg(target_arch = "wasm32")]
                if !was_open && self.palette_open && fired.source == craft::ui::runtime::commands::FireSource::Key
                    && fired.command.id.as_str() == "view.palette"
                {
                    opened = true;
                }
            }
            });
            for declined in &output.declined {
                self.run_declined(declined);
            }
            self.sync_host_locale();
            let commands = crate::commands::catalog::command_input(self, ctx);
            FrameInput::new(self.root_env(ctx)).commands(commands).host(self.host.clone())
        });
        #[cfg(target_arch = "wasm32")]
        self.route_palette_typing(ctx, raw, opened);
        self.last_frame_active = self.active_ids().map(|(_, id)| id);
    }

    #[cfg(target_arch = "wasm32")]
    fn route_palette_typing(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, opened: bool) {
        use egui::{Event, Key};
        let doc = self.active_ids().map(|(_, id)| id);
        let prior = self.palette_typing.take().filter(|pending| pending.doc == doc);
        if !raw.focused || self.modal_open() || self.host_paused() || raw.events.iter().any(|e| matches!(e,
            Event::WindowFocused(false) | Event::PointerButton { pressed: true, .. } |
            Event::Key { key: Key::Escape | Key::Tab, pressed: true, .. })) {
            return;
        }
        if self.palette_open && !opened {
            // Only the exact focused search field can take the prefix. Consume
            // it once, ahead of any more characters that arrived in this frame.
            if let Some(pending) = prior
                && let Some(field) = pending.field
                && ctx.memory(|m| m.has_focus(field))
            {
                raw.events.insert(0, Event::Text(pending.text));
            }
            return;
        }
        let mut text = String::new();
        let start = if opened {
            if !self.palette_open {
                return;
            }
            // Do not lose a previously accepted prefix when this frame also
            // carries a non-text event. Leave that event with its original owner.
            self.palette_typing = prior.filter(|p| p.field.is_none());
            if let Some(pending) = &self.palette_typing {
                text.clone_from(&pending.text);
                ctx.request_repaint();
            }
            0
        } else if let Some(i) = raw.events.iter().position(|e| matches!(e,
            Event::Key { key: Key::K, pressed: true, modifiers, .. }
                if modifiers.command && !modifiers.shift && !modifiers.alt))
        {
            i + 1
        } else {
            return;
        };
        // Accept only literal runs from the canvas. A printable key normally
        // arrives as Text then a matching Key. Keep shortcuts, paste, IME and
        // navigation with the normal dispatcher instead of delaying them.
        let mut pair = None;
        for event in &raw.events[start..] {
            // Releasing Ctrl or Command emits a separate modifier update.
            // It can share a frame with the first letter after opening.
            // Preserve that update for egui without discarding text or its key.
            if matches!(event, Event::ModifiersChanged(m)
                if !m.command && !m.ctrl && !m.alt && !m.mac_cmd)
                || matches!(event, Event::Key { key: Key::ShiftLeft | Key::ShiftRight, .. })
            {
                continue;
            }
            let expected = pair.take();
            match event {
                Event::Text(s) if !s.chars().any(char::is_control) => {
                    text.push_str(s);
                    if s.chars().count() == 1 {
                        pair = Key::from_name(s);
                    }
                }
                Event::Key { pressed: false, .. } => {}
                Event::Key { key, modifiers, .. } if Some(*key) == expected && !modifiers.command && !modifiers.alt => {}
                Event::Key { key: Key::Backspace, modifiers, .. }
                    if modifiers.is_none() && !text.is_empty() && text.is_ascii() => {
                    text.pop();
                }
                _ => return,
            }
        }
        // Leave releases, including the shortcut release, in the current batch.
        let mut i = 0;
        raw.events.retain(|event| {
            let pass = i < start
                || matches!(event, Event::Key { pressed: false, .. }
                    | Event::Key { key: Key::ShiftLeft | Key::ShiftRight, .. }
                    | Event::ModifiersChanged(_));
            i += 1;
            pass
        });
        self.palette_typing = (!text.is_empty()).then_some(PaletteTyping { doc, text, field: None });
        if self.palette_typing.is_some() {
            ctx.request_repaint();
        }
    }

    fn sync_host_locale(&mut self) {
        let Some(catalogs) = self.host.i18n() else { return };
        let language = crate::i18n::Lang::from_pref(&self.language);
        let date_language = self.session.date_language().unwrap_or(language.code());
        if self.host_date_language.as_deref() != Some(date_language) {
            catalogs.set_dates(craft_i18n::DateFormat::new(&craft_i18n::Region::from_tag(date_language)));
            self.host_date_language = Some(date_language.to_string());
        }
        // The shared widgets' own words (Preferences' title, page list, OK, Apply, Cancel) follow open Preferences'
        // language pick, as the app's strings do, so the preview is one language. Dates keep the saved one.
        let drawn = self.drawn_language();
        let lang = catalogs.from_code(drawn.code()).unwrap_or(craft_i18n::Lang::EN);
        if self.host.lang() != lang {
            self.host = std::sync::Arc::new(self.host.with_lang(lang));
        }
    }
}
