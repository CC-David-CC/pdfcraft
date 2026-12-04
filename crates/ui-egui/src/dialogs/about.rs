//! Help ▸ About: the framework's hosted About dialog over the app's info and the baked credits.

use craft::behavior::IconId;
use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::patterns::form_dialogs::{AboutInfo, AboutLink, AboutTab, HostedAbout};
use craft::ui::patterns::form_dialogs::{Credits, FormDialog};
use craft::ui::sections::{DialogRole, FooterButton};

use crate::PdfCraftApp;

/// The app's plain-text credits and community links.
fn info() -> AboutInfo {
    let info = AboutInfo::new(
        "PdfCraft",
        tl!("A clean-room, open-source PDF application written in Rust. MIT OR Apache-2.0."),
        pdfcraft_engine::build_info::version(),
    )
    .built_with("Rendering: hayro (bootstrap) · UI: egui · Icons: Lucide (ISC) · Fonts: Inter, JetBrains Mono, Dancing Script (OFL)");
    info.links(pdfcraft_engine::links::LINKS.iter().enumerate().map(|(i, l)| {
        let label = if i == 0 { tl!("Join our Discord") } else { tl!(l.label) };
        AboutLink::new(label.to_string(), l.url).icon(IconId::new(l.icon))
    }))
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
            crate::dialogs::host::open(self, HostedAbout::new(info(), credits).tab(tab));
        }
    }

    /// Opens the link the user activated in the About window, the way the `help.*` link commands do.
    pub(crate) fn about_pass(&mut self, _ctx: &egui::Context) {
        let _ = self.dialogs.take::<WorkspaceAbout>();
        let Some(url) = self.dialogs.get_mut::<HostedAbout>().and_then(HostedAbout::take_link) else {
            return;
        };
        self.open_url(&url);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn about_community_links_keep_their_icons_and_destinations() {
        let info = super::info();
        assert_eq!(info.links.len(), pdfcraft_engine::links::LINKS.len());
        for (shown, expected) in info.links.iter().zip(pdfcraft_engine::links::LINKS) {
            assert_eq!(shown.url, expected.url);
            assert_eq!(shown.icon, Some(craft::behavior::IconId::new(expected.icon)));
        }
    }
}
