#!/usr/bin/env python3
"""Build a reviewed PdfCraft development browser graph into a new external directory."""
import argparse
import hashlib
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parent.parent


def git(root, *args):
    return subprocess.check_output(['git', '--no-optional-locks', '-C', str(root), *args], text=True).strip()


def external(value, *, provider=False):
    path = Path(value).absolute()
    if '..' in path.parts or any(p.is_symlink() for p in (path, *path.parents)) or path.is_relative_to(ROOT) or ROOT.is_relative_to(path):
        raise ValueError('Direct paths outside source required for outputs and compiler cache')
    if any((p/'.git').exists() or (not provider and (p/'HEAD').is_file() and (p/'objects').is_dir()) for p in (path,*path.parents)):
        raise ValueError('Generated artifacts must be outside all source and bare repositories')
    return path


def verify_inputs(fonts, translations):
    result = {}
    for name, path, pinfile in [('fonts', fonts, ROOT/'webos/craft-fonts.rev'), ('translations', translations, ROOT/'craft-i18n.rev')]:
        pin = pinfile.read_text().strip()
        if git(path, 'rev-parse', 'HEAD') != pin or git(path, 'status', '--porcelain'):
            raise ValueError('The '+name+' input must be the clean source-pinned checkout')
        result[name] = {'commit': pin}
    return result


def model_inputs(directory):
    entries = [v for v in tomllib.loads((ROOT/'ATTRIBUTION.toml').read_text())['fetched'] if v['kind']=='model']
    allowed = {'ATTRIBUTION.txt'}
    for entry in entries:
        for name, expected in [(entry['file'],entry['sha256']), (entry['file']+'.LICENCE.txt',entry['licence_sha256'])]:
            path=directory/name
            if path.is_symlink() or not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest()!=expected:
                raise ValueError('Missing or changed pinned OCR input: '+name)
            allowed.add(name)
    if directory.is_symlink() or any(p.is_symlink() or not p.is_file() for p in directory.iterdir()) or not (directory/'ATTRIBUTION.txt').is_file() or {p.name for p in directory.iterdir()}!=allowed:
        raise ValueError('Expected only source-pinned models, their licences and generated attribution')
    attribution="PdfCraft's text recognition (Scan & OCR) uses these models, unmodified.\n"
    for entry in entries:
        attribution+=f"\n{entry['file']}\n  {entry['title']}\n  by {entry['author']}\n  from {entry['source']}\n  licence: {entry['licence']} ({entry['licence_url']}; full text in {entry['file']}.LICENCE.txt)\n"
    if (directory/'ATTRIBUTION.txt').read_text()!=attribution:
        raise ValueError('Model attribution must match the source manifest')
    return entries


class InlineModules(HTMLParser):
    def __init__(self, text):
        super().__init__()
        self.text, self.pending, self.modules = text, None, []
        self.lines = text.splitlines(keepends=True)
        self.feed(text)

    def source_offset(self):
        row, column = self.getpos()
        return sum(map(len, self.lines[:row-1]))+column

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == 'script' and 'src' not in attrs:
            if attrs.get('type') != 'module':
                raise ValueError('Unexpected inline initializer')
            start = self.source_offset()
            self.pending = (start, start+len(self.get_starttag_text()))

    def handle_endtag(self, tag):
        if tag == 'script' and self.pending:
            start, content = self.pending
            self.modules.append((start, self.source_offset()+len('</script>'), self.text[content:self.source_offset()]))
            self.pending = None


def copy_licence_documents(directory, notices, *, declared_licence_directory=False):
    for path in directory.rglob('*'):
        named_licence = path.suffix.lower() in ('.txt', '.md') and ('license' in path.name.lower() or 'licence' in path.name.lower() or path.name.startswith('OFL'))
        if path.is_file() and (declared_licence_directory or named_licence):
            if path.is_symlink():
                raise ValueError('Regular licence documents required')
            dest = notices/directory.name/path.relative_to(directory)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, dest)


def finalize(output, fonts, translations, models, tools, *, compiled_source_commit=None):
    html = (output/'index.html').read_text()
    modules = InlineModules(html).modules
    if len(modules) != 1:
        raise ValueError('Review the changed Trunk initializer before packaging')
    start, end, code = modules[0]
    loader = 'pdfcraft-loader-'+hashlib.sha256(code.encode()).hexdigest()[:16]+'.mjs'
    (output/loader).write_text(code)
    (output/'index.html').write_text(html[:start]+'<script type="module" src="./'+loader+'"></script>'+html[end:])
    notices = output/'notices'
    notices.mkdir()
    for name in ['LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'ATTRIBUTION.md']:
        shutil.copy2(ROOT/name, notices/name)
    manifest=tomllib.loads((ROOT/'ATTRIBUTION.toml').read_text())
    # Dependency-bundled assets have no per-entry licence_file. Their supplied
    # notices live in NOTICE and licenses/, which are copied below.
    for entry in manifest.get('asset',[]):
        relative=Path(entry['licence_file'])
        if relative.is_absolute() or '..' in relative.parts:
            raise ValueError('Source-relative asset licence required')
        source=ROOT/relative
        git(ROOT,'ls-files','--error-unmatch','--',str(relative))
        if source.is_symlink() or not source.is_file():
            raise ValueError('Regular tracked asset licence required')
        destination=notices/relative
        destination.parent.mkdir(parents=True,exist_ok=True)
        shutil.copy2(source,destination)
    for directory in [ROOT/'licenses', ROOT/'assets/fonts', fonts, translations]:
        # Every document in the declared licence directory must ship, including
        # egui-UFL, egui-OFL and egui-Hack-Regular, whose names lack "LICENSE".
        copy_licence_documents(directory, notices, declared_licence_directory=directory == ROOT/'licenses')
    entries=model_inputs(models)
    shutil.copytree(models,output/'models')
    files = []
    for path in sorted(output.rglob('*')):
        if path.is_symlink():
            raise ValueError('Public artifacts must not refer outside their graph')
        if path.is_file():
            data = path.read_bytes()
            files.append({'path': path.relative_to(output).as_posix(), 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()})
    if sum(f['path'].endswith('.wasm') for f in files) != 2 or 'name="pdfcraft-ocr-worker"' not in (output/'index.html').read_text():
        raise ValueError('The native app and OCR worker graph must both be present')
    packaging_commit = git(ROOT, 'rev-parse', 'HEAD')
    receipt = {'schema': 'webos-component-build/1', 'component': 'pdfcraft', 'sourceCommit': compiled_source_commit or packaging_commit,
               'packagingSourceCommit': packaging_commit,
               'profile': 'development', 'tools': tools, 'buildInputs': verify_inputs(fonts, translations),
               'cargoLockSHA256': hashlib.sha256((ROOT/'Cargo.lock').read_bytes()).hexdigest(), 'files': files,
               'totalBytes': sum(f['bytes'] for f in files), 'qualification': 'Built native browser graph; account/browser acceptance is separate'}
    receipt['buildInputs']['models']=[{'file':e['file'],'sha256':e['sha256'],'licence':e['licence']} for e in entries]
    (output/'component-build.json').write_text(json.dumps(receipt, indent=2)+'\n')
    return receipt


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['output', 'target-dir', 'fonts', 'translations', 'models', 'craft-libs-origin', 'egui-origin']:
        parser.add_argument('--'+name, type=Path, required=True)
    parser.add_argument('--jobs', type=int, choices=range(1, 9), default=2)
    args = parser.parse_args()
    output, target = external(args.output), external(args.target_dir)
    if output.exists() or output.is_relative_to(target) or target.is_relative_to(output):
        parser.error('Use a new output directory separate from the one compiler cache')
    if git(ROOT, 'status', '--porcelain'):
        parser.error('Review and commit component changes before creating a reproducible artifact')
    if shutil.disk_usage(output.parent).free < 8*1024**3:
        parser.error('Keep an 8 GiB free-space reserve')
    verify_inputs(args.fonts, args.translations)
    model_inputs(args.models)
    channel = tomllib.loads((ROOT/'webos/rust-toolchain.toml').read_text())['toolchain']['channel']
    env = dict(os.environ, RUSTUP_TOOLCHAIN=channel, CARGO_TARGET_DIR=str(target), CARGO_BUILD_JOBS=str(args.jobs),
               CARGO_PROFILE_DEV_DEBUG='0', CARGO_NET_OFFLINE='true', PDFCRAFT_SYSTEM_FONTS='0',
               CRAFT_FONTS_DIR=str(args.fonts), CRAFT_FONTS_REQUIRED='1', CRAFT_I18N_DIR=str(args.translations), CRAFT_I18N_REQUIRED='1')
    for key in list(env):
        if key in ('RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','CARGO_BUILD_RUSTFLAGS','RUSTC_BOOTSTRAP') or key.startswith('CARGO_TARGET_') and key.endswith('_RUSTFLAGS'):
            env.pop(key,None)
    env['RUSTC']=subprocess.check_output(['rustup','which','--toolchain',channel,'rustc'],env=env,text=True).strip()
    env['RUSTDOC']=subprocess.check_output(['rustup','which','--toolchain',channel,'rustdoc'],env=env,text=True).strip()
    env['RUSTC_WRAPPER']=env['RUSTC_WORKSPACE_WRAPPER']=''
    env.setdefault('CARGO_INCREMENTAL','1')
    env.pop('NO_COLOR', None)
    tools = {name: subprocess.check_output([name, '--version'], env=env, text=True).strip() for name in ['rustc', 'cargo', 'trunk', 'wasm-bindgen']}
    tools['rustc']=subprocess.check_output([env['RUSTC'],'--version'],env=env,text=True).strip()
    tools['rustcVerbose']=subprocess.check_output([env['RUSTC'],'--version','--verbose'],env=env,text=True).strip()
    tools['buildConfiguration']={'jobs':args.jobs,'incremental':env['CARGO_INCREMENTAL'],
        'profileOverrides':{key:value for key,value in env.items() if key.startswith('CARGO_PROFILE_')},
        'sourceCargoConfigSHA256':hashlib.sha256((ROOT/'.cargo/config.toml').read_bytes()).hexdigest()}
    if tools['trunk'] != 'trunk 0.21.14':
        parser.error('The reviewed build uses Trunk 0.21.14')
    # Read exact dependency identities from the lockfile, including upstream's shortened pins.
    sources = {p.get('source', '') for p in tomllib.loads((ROOT/'Cargo.lock').read_text())['package']}
    bindgen = next(p['version'] for p in tomllib.loads((ROOT/'Cargo.lock').read_text())['package'] if p['name'] == 'wasm-bindgen')
    if tools['wasm-bindgen'] != 'wasm-bindgen '+bindgen:
        parser.error('The wasm-bindgen CLI must match Cargo.lock')
    count = int(env.get('GIT_CONFIG_COUNT', '0'))
    for origin, url in [(args.craft_libs_origin, 'https://github.com/storytold/craft-libs'), (args.egui_origin, 'https://github.com/storytold/egui.git')]:
        origin = external(origin,provider=True)
        if git(origin, 'rev-parse', '--is-bare-repository') != 'true' or (origin/'objects/info/alternates').exists():
            parser.error('A self-contained local dependency provider is required')
        for source in sources:
            if source.startswith('git+'+url+'?'):
                git(origin, 'cat-file', '-e', source.rsplit('#', 1)[1]+'^{commit}')
        env['GIT_CONFIG_KEY_'+str(count)] = 'url.'+origin.as_uri()+'.insteadOf'
        env['GIT_CONFIG_VALUE_'+str(count)] = url
        count += 1
    env['GIT_CONFIG_KEY_'+str(count)], env['GIT_CONFIG_VALUE_'+str(count)] = 'protocol.file.allow', 'always'
    env['GIT_CONFIG_COUNT'] = str(count+1)
    env['CARGO_NET_GIT_FETCH_WITH_CLI'] = 'true'
    commit = git(ROOT, 'rev-parse', 'HEAD')
    os.umask(0o077)
    registry = subprocess.check_output(['cargo', 'run', '--locked', '--offline', '--quiet',
        '-p', 'pdfcraft-automation', '--example', 'webos_registry'], cwd=ROOT, env=env)
    entries = json.loads(registry)
    if not isinstance(entries, list) or not 0 < len(entries) <= 256 or len({t['name'] for t in entries}) != len(entries):
        raise ValueError('Invalid PdfCraft registry')
    subprocess.run(['trunk', 'build', '--locked', '--skip-version-check', '--color', 'never', '--cargo-profile', 'dev',
                    '--dist', str(output), '--public-url', './', str(ROOT/'webos/index.html')], cwd=ROOT/'apps/pdfcraft-web', env=env, check=True)
    if git(ROOT, 'rev-parse', 'HEAD') != commit or git(ROOT, 'status', '--porcelain'):
        raise RuntimeError('Source changed while building; output is unqualified')
    (output/'mcp-tools.json').write_bytes(registry)
    receipt = finalize(output, args.fonts, args.translations, args.models, tools)
    print(json.dumps({'component': 'pdfcraft', 'bytes': receipt['totalBytes'], 'files': len(receipt['files'])}))


if __name__ == '__main__':
    main()
