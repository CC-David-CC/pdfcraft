"""Check Find in a local PdfCraft graph. No account, credentials or installed service.

Run with Python Playwright and Chromium.
python3 webos/tests/find_browser.py --site /path/to/pdfcraft [--chromium /path/to/chromium]
"""
import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import mimetypes
from pathlib import Path
import shutil
import threading
import time
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

PHRASE = 'Violet Orchard 427'


def fixture():
    """Generate an original PDF with one searchable phrase on the middle page."""
    objects = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Count 3 /Kids [3 0 R 5 0 R 7 0 R] >>']
    for text in ('North Pier 138', PHRASE, 'Silver Meadow 862'):
        stream = f'BT /F1 26 Tf 70 520 Td ({text}) Tj ET\n'
        objects.append('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 680] '
                       f'/Resources << /Font << /F1 9 0 R >> >> /Contents {len(objects)+2} 0 R >>')
        objects.append(f'<< /Length {len(stream)} >>\nstream\n{stream}endstream')
    objects.append('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>')
    pdf, offsets = '%PDF-1.5\n', []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf += f'{index} 0 obj\n{obj}\nendobj\n'
    xref = len(pdf)
    pdf += 'xref\n0 10\n0000000000 65535 f \n'
    pdf += ''.join(f'{offset:010d} 00000 n \n' for offset in offsets)
    pdf += f'trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'
    return base64.b64encode(pdf.encode('ascii')).decode('ascii')


def assets(site):
    """Only serve verified local files listed by the builder."""
    root = site.resolve()
    receipt = json.loads((root/'component-build.json').read_bytes())
    if receipt['component'] != 'pdfcraft':
        raise ValueError('Expected a PdfCraft site')
    files = {}
    for entry in receipt['files']:
        path = root/entry['path']
        if path.resolve() != path or not path.is_relative_to(root) or path.stat().st_size != entry['bytes']:
            raise ValueError('Invalid browser asset')
        with path.open('rb') as file:
            if hashlib.file_digest(file, 'sha256').hexdigest() != entry['sha256']:
                raise ValueError('Browser asset differs from the build receipt')
        files['/'+entry['path']] = path
    print('PdfCraft', receipt['sourceCommit'], receipt['profile'], flush=True)

    class Assets(BaseHTTPRequestHandler):
        def do_GET(self):
            path = files.get(urlsplit(self.path).path)
            if path is None:
                return self.send_error(404)
            self.send_response(200)
            self.send_header('Content-Type', mimetypes.guess_type(path)[0] or 'application/octet-stream')
            self.send_header('Content-Length', str(path.stat().st_size))
            self.end_headers()
            with path.open('rb') as src:
                shutil.copyfileobj(src, self.wfile)

        def log_message(self, *args):
            pass

    return ThreadingHTTPServer(('127.0.0.1', 0), Assets)


# Reproduce the document-host startup protocol without Desktop, account storage or a chat link.
PAGE = """<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
<style>body {margin:0} iframe {display:block; width:100vw; height:100vh; border:0}</style>
<script>
window.addEventListener('message', event => {
  if (event.origin === location.origin && event.source === document.querySelector('iframe')?.contentWindow &&
      event.data?.type === 'pdfcraft:ready') window.editorReady = true;
});
</script>
<iframe src="/index.html?host=parent&documentHost=1&control=1&hostProfile=offline-find"></iframe>"""

OPEN = """async data => {
  const request = (method, args) => window.pdfcraft.request(method, args);
  const doc = (command, params) => request('ui.documentHost', {command, params});
  await doc('file.open', {path:'Documents/Find.pdf', data});
  await doc('ui.backstage', {value:false});
  const view = await request('ui.state', {});
  if (innerWidth <= 540 && view.mode === 'AllTools' && view.left_panel === 'AllTools')
    await request('ui.command', {id:'view.read_mode'});
}"""

# Read only the active view and its rendered widgets. All Find actions use real keyboard or touch input.
READ_UI = """async () => {
  const state = await window.pdfcraft.request('ui.state', {});
  const {widgets} = await window.pdfcraft.request('ui.inspect', {});
  const field = label => widgets.find(w => w.label === label);
  const active = state.active;
  const doc = state.documents.find(d => d.active);
  return {
    clean: doc?.dirty === false && doc.pages === 3, page: active?.page,
    current: field('Current page')?.value, palette: state.palette_open,
    find: active?.find_open, button: field('Find')?.rect, query: field('Find text')?.value,
    input: document.activeElement.tagName, count: field('1 of 1')?.value,
    pageRect: active?.pages_on_screen.find(p => p.page === 2 && p.rect[1] < innerHeight && p.rect[3] > 0)?.rect
  };
}"""


# The fixture prints this line 70pt from the left and 160pt from the top.
# Check only that line on page two. The Find bar and page controls are outside it.
HIGHLIGHT = """async ([png, [left, top, right, bottom]]) => {
  const bytes = Uint8Array.from(atob(png), c => c.charCodeAt(0));
  const image = await createImageBitmap(new Blob([bytes], {type:'image/png'}));
  const canvas = new OffscreenCanvas(image.width, image.height);
  const ctx = canvas.getContext('2d');
  ctx.drawImage(image, 0, 0);
  image.close();
  const sx = (right-left)/500, sy = (bottom-top)/680;
  const x = Math.round(left+68*sx), y = Math.round(top+132*sy);
  const w = Math.round(234*sx), h = Math.round(40*sy);
  if (w <= 0 || h <= 0 || x < 0 || y < 0 || x+w > canvas.width || y+h > canvas.height) return 0;
  const data = ctx.getImageData(x, y, w, h).data;
  let amber = 0;
  for (let i=0; i<data.length; i+=4) {
    const r=data[i], g=data[i+1], b=data[i+2];
    if (r >= 120 && r >= g+9 && g >= b+16) amber++;
  }
  return amber/(w*h);
}"""


def wait_ui(frame, **expected):
    # Evaluate the awaited response first. A pending Promise cannot count as a match.
    deadline = time.monotonic() + 8
    while True:
        state = frame.evaluate(READ_UI)
        if state.get('clean') is True and state.get('palette') is False and all(
                state.get(key) == value for key, value in expected.items()):
            return state
        if time.monotonic() >= deadline:
            raise AssertionError(f'Expected {expected}, got {state}')
        frame.page.wait_for_timeout(250)


def exercise(browser, origin, touch, palette):
    page = browser.new_page(viewport={'width': 390, 'height': 693} if touch else {'width': 1320, 'height': 871},
                            locale='en-US', color_scheme='light', is_mobile=touch, has_touch=touch, service_workers='block',
                            device_scale_factor=3 if touch else 1)
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin+'/') else route.abort())
    page.route(origin+'/', lambda route: route.fulfill(content_type='text/html', body=PAGE))
    page.route_web_socket('**/*', lambda socket: socket.close())
    if palette == 'burst':
        # Simulate one busy frame while actual keyboard events keep arriving.
        # Keep the six normal Find and command checks independent of this hook.
        page.add_init_script("""(() => {
          const raf = window.requestAnimationFrame.bind(window);
          window.requestAnimationFrame = callback => raf(function ready(time) {
            if (window.holdPaint) return raf(ready);
            callback(time);
          });
        })()""")
    page.goto(origin+'/')
    page.wait_for_function('window.editorReady', timeout=30000)
    frame = page.frames[1]
    frame.evaluate(OPEN, fixture())
    ready = wait_ui(frame, page=1, current='1', find=False)
    if palette:
        frame.locator('canvas').focus()
        if palette == 'burst':
            frame.evaluate('window.holdPaint = true')
        page.keyboard.press('Control+k')
        if palette in ('correction', 'burst'):
            # A first character and its correction can arrive with the shortcut.
            page.keyboard.press('R')
            page.keyboard.press('Backspace')
        if palette == 'shift':
            # Hold a physical Shift key while entering the first capital.
            page.keyboard.press('Shift+V')
            page.keyboard.type(PHRASE[1:], delay=50)
        else:
            page.keyboard.type(PHRASE, delay=50)
        if palette == 'burst':
            frame.evaluate('window.holdPaint = false')
        page.wait_for_timeout(600)
        page.keyboard.press('Enter')
    elif touch:
        if not ready.get('button'):
            raise AssertionError('No compact Find control for the open PDF')
        x0, y0, x1, y1 = ready['button']
        if not (0 <= x0 < x1 <= 390 and 0 <= y0 < y1 <= 693):
            raise AssertionError('Compact Find control is outside the editor')
        page.touchscreen.tap((x0+x1)/2, (y0+y1)/2)
    else:
        frame.locator('canvas').focus()
        page.keyboard.press('Control+f')
    if not palette:
        wait_ui(frame, find=True, query='', input='INPUT')
        page.keyboard.type(PHRASE, delay=50)
    # The inspection API can itself trigger a redraw. Capture the idle editor before
    # any query or mouse movement could conceal a missing highlight.
    page.wait_for_timeout(5000)
    png = page.screenshot(scale='css', timeout=5000)
    result = wait_ui(frame, find=True, query=PHRASE, count='1 of 1', page=2, current='2')
    if not result.get('pageRect'):
        raise AssertionError('The selected page is outside the editor')
    coverage = page.evaluate(HIGHLIGHT, [base64.b64encode(png).decode('ascii'), result['pageRect']])
    if not isinstance(coverage, (int, float)) or not 0.25 <= coverage <= 1:
        raise AssertionError(f'Missing visible highlight on page two, amber coverage {coverage!r}')
    result['highlight'] = round(coverage, 3)
    print('PASS', 'touch' if touch else 'desktop', route_name(palette), result, flush=True)
    page.close()


def route_name(palette):
    if palette == 'burst':
        return 'shortcut plus a corrected query in one frame'
    if palette == 'shift':
        return 'physical Shift after Ctrl+K'
    if palette == 'correction':
        return 'correcting a fast first letter'
    return 'palette' if palette else 'Find'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--site', required=True, type=Path)
    parser.add_argument('--chromium')
    args = parser.parse_args()
    failures = []
    with assets(args.site) as server, sync_playwright() as pw:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for touch, palette in ((False, False), (True, False), (False, True), (True, True), (False, 'correction'), (True, 'correction'),
                                   (False, 'shift'), (True, 'shift'), (False, 'burst'), (True, 'burst')):
                browser = pw.chromium.launch(executable_path=args.chromium, chromium_sandbox=True,
                    args=['--force-device-scale-factor='+('3' if touch else '1'), '--use-angle=swiftshader',
                          '--disable-background-networking', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1'])
                try:
                    exercise(browser, f'http://127.0.0.1:{server.server_port}', touch, palette)
                except AssertionError as error:
                    failures.append(str(error))
                    print('FAIL', 'touch' if touch else 'desktop', route_name(palette), error, flush=True)
                finally:
                    browser.close()
        finally:
            server.shutdown()
    if failures:
        raise SystemExit(f"{len(failures)} Find checks failed")


if __name__ == '__main__':
    main()
