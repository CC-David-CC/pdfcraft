//! Help ▸ About: the framework's hosted About dialog over the app's info and the baked credits.

use craft::behavior::IconId;
use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::patterns::form_dialogs::{AboutInfo, AboutLink, AboutTab, HostedAbout};
use craft::ui::patterns::form_dialogs::{Credits, FormDialog};
use craft::ui::sections::{DialogRole, FooterButton};

use crate::PdfCraftApp;

/// The address of the About window's Copy button. The framework's link row reports an activated link's
/// address and the app acts on it; this one is no web address, so it is never opened.
const COPY_LINK: &str = "pdfcraft:copy-version-info";

/// What the About tab shows: PdfCraft's name, blurb and version, the ArtCraft brand, and the community links
/// with the Copy version info action after them. `version` is the one the running app gives for itself, so
/// the tab shows the version that Copy version info copies.
fn info(version: Option<&str>) -> AboutInfo {
    let info = AboutInfo::new(
        "PdfCraft",
        tl!("A clean-room, open-source PDF application written in Rust. MIT OR Apache-2.0."),
        pdfcraft_engine::build_info::version_reported(version),
    )
    .built_with("Rendering: hayro (bootstrap) · UI: egui · Icons: Lucide (ISC) · Fonts: Inter, JetBrains Mono, Dancing Script (OFL)");
    let copy = AboutLink::new(tl!("Copy version info").to_string(), COPY_LINK).icon(IconId::new("copy"));
    info.links(
        pdfcraft_engine::links::LINKS
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let label = if i == 0 { tl!("Join our Discord") } else { tl!(l.label) };
                AboutLink::new(label.to_string(), l.url).icon(IconId::new(l.icon))
            })
            .chain(std::iter::once(copy)),
    )
}

/// The workspace keeps the credits local. Contributor names are ordinary selectable text.
struct WorkspaceAbout {
    tab: AboutTab,
    credits: Credits,
}

impl StackDialog for WorkspaceAbout {
    type Result = ();

    fn id(&self) -> DialogId {
        dialog_id("pdfcraft-workspace-about")
    }

    fn show(&mut self, ui: &mut egui::Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        let credits = &self.credits;
        let close = FooterButton::new(tl!("Close").to_string(), DialogRole::Cancel);
        let out =
            FormDialog::new(tl!("About PdfCraft").to_string(), Bind::bound(&mut self.tab)).shaped(|d| d.buttons([close])).show(ui, |ui, _, tab| {
                ui.horizontal_wrapped(|ui| {
                    for (page, name) in
                        [(AboutTab::About, tl!("About")), (AboutTab::Contributors, tl!("Contributors")), (AboutTab::Models, tl!("Models"))]
                    {
                        ui.selectable_value(tab, page, name.to_string());
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| match *tab {
                    AboutTab::Contributors => {
                        for person in credits.contributors.iter() {
                            let name = person.display_name.as_deref().or(person.real_name.as_deref()).unwrap_or(person.login.as_ref());
                            ui.label(format!("{name} · {} {}", person.commits, tl!("Commits")));
                        }
                    }
                    AboutTab::Models => {
                        for model in credits.models.iter() {
                            ui.label(format!("{} · {} {} · {} {}", model.company, model.model, model.version, model.commits, tl!("Commits")));
                        }
                    }
                    _ => {
                        ui.heading(format!("PdfCraft {}", pdfcraft_engine::build_info::version()));
                        ui.label(tl!("A clean-room, open-source PDF application written in Rust. MIT OR Apache-2.0.").to_string());
                        ui.label(
                            tl!("Rendering: hayro (bootstrap) · UI: egui · Icons: Lucide (ISC) · Fonts: Inter, JetBrains Mono, Dancing Script (OFL)")
                                .to_string(),
                        );
                    }
                });
                true
            });
        out.closed.map(|_| DialogResult::Cancel)
    }
}

impl PdfCraftApp {
    /// Opens the About window on `tab` (Help ▸ About, `help.about`).
    pub(crate) fn open_about(&mut self, tab: AboutTab) {
        let credits = crate::credits_data::credits();
        if self.document_host.is_some() {
            crate::dialogs::host::open(self, WorkspaceAbout { tab, credits });
        } else {
            crate::dialogs::host::open(self, HostedAbout::new(info(self.build_version.as_deref()), credits).tab(tab));
        }
    }

    /// Opens the link the user activated in the About window, the way the `help.*` link commands do.
    pub(crate) fn about_pass(&mut self, _ctx: &egui::Context) {
        let _ = self.dialogs.take::<WorkspaceAbout>();
        let Some(url) = self.dialogs.get_mut::<HostedAbout>().and_then(HostedAbout::take_link) else {
            return;
        };
        if url == COPY_LINK {
            self.copy_about_text();
        } else {
            self.open_url(&url);
        }
    }

    /// Puts the version, build, machine and renderer on the clipboard and says so.
    fn copy_about_text(&mut self) {
        let text = pdfcraft_engine::build_info::about_text_here(
            self.build_version.as_deref(),
            self.build_commit.as_deref(),
            self.build_date.as_deref(),
            self.renderer.as_deref(),
        );
        self.cancel_text_copies();
        if self.put_text(&text) {
            self.notify_tr("Copied the version info");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use craft::host::queue::{JobQueue, Priority, QueueOptions};
    use craft::host::{ManualJobs, Wake};
    use craft::platform::clipboard::{Clipboard, EventClipboard};

    use super::PdfCraftApp;

    #[test]
    fn about_community_links_keep_their_icons_and_destinations() {
        let info = super::info(None);
        assert_eq!(info.links.len(), pdfcraft_engine::links::LINKS.len() + 1);
        for (shown, expected) in info.links.iter().zip(pdfcraft_engine::links::LINKS) {
            assert_eq!(shown.url, expected.url);
            assert_eq!(shown.icon, Some(craft::behavior::IconId::new(expected.icon)));
        }
    }

    #[test]
    fn about_copy_keeps_the_report_when_an_older_document_copy_finishes() {
        for finished in [false, true] {
            let recorded = Arc::new(Mutex::new(Vec::new()));
            let writes = recorded.clone();
            let mut app = PdfCraftApp::for_unit_tests();
            app.clipboard = Clipboard::new(EventClipboard::new(
                || 0,
                move |flavors| {
                    writes.lock().unwrap().push(flavors[0].data.clone());
                    Ok(0)
                },
            ));
            app.create_blank();
            app.text_copies = JobQueue::new(Arc::new(ManualJobs::new()), Wake::none(), QueueOptions::default());
            let id = app.views[0].id;
            app.text_copies.submit(id, Priority::BACKGROUND, |_| crate::state::CopyStep::Done("Older document text".into()));
            if finished {
                assert!(app.text_copies.finish(std::time::Duration::from_secs(1)));
            }
            app.copy_about_text();
            assert!(app.text_copies.finish(std::time::Duration::from_secs(1)));
            app.drain_text_copies(&egui::Context::default());
            let writes = recorded.lock().unwrap();
            assert_eq!(writes.len(), 1);
            assert!(std::str::from_utf8(&writes[0]).unwrap().starts_with("PdfCraft "));
        }
    }
}
