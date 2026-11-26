# PdfCraft on the Galaxy S10+

WebOS wrapper `c3f655e957604f11c227923c10d3578f64a2f0ee` in viewer `66dcd85df4ad` uses the retained native PDF engine. Build and test instructions are in the [WebOS integration guide](../../webos/README.md).

1. In **Files → Documents**, open a PDF in PdfCraft. The test used a one-page PDF exported from DeckCraft with the title **Harbor lights**.
2. Tap **Zoom in** and check that the page enlarges. Enter text edit mode, tap the page, type a short note, and finish adding text.
3. Open **Save As**. Cancel once and verify the edit stays in the document. Open **Save As** again, enter a bare name in Documents, and save. PdfCraft adds `.pdf`.
4. In a fresh signed-in session, open the saved copy from **My files**. Scroll the list if needed. Check that both the title and the added text render.

Chrome 158.0.8127.92 ran on the physical S10+ at 411 CSS pixels and with a reduced viewport while the Android keyboard was open. Chromium at 820 and 1300 CSS pixels repeated the open, zoom, edit, save, and reopen cycle. The saved PDF at each size contained the exact added text. The bind and save footer used the dark desktop surface and measured about 29 CSS pixels with a visible status. The wrapper removes the margins and collapses the footer when its message and recovery indicator are empty.

The phone check covers Files launch, reading and zoom, adding text, and saving and reopening a PDF. Automated input used the native editor's command interface to choose the text tool and open Save As, plus a touch on the page and Chrome text input. The native tool search palette clipped on the phone. Document Find, multi-page navigation, other edit tools, printing, and full desktop parity remain open.

On box-webhost, `sudo python3 -I -B /var/backups/webos-pdfcraft-phone-files-66dcd85df4ad/deploy-viewer.py rollback` restores viewer `1899c82ed7a8`.

![Edited PDF reopened from My files on the Galaxy S10+](s10-pdfcraft-reopened.png)
