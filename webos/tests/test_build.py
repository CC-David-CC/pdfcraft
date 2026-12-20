"""Offline PdfCraft browser packaging regressions."""
import importlib.util
import json
import sys
from types import SimpleNamespace
from unittest.mock import patch
from pathlib import Path
import unittest
import tempfile

spec = importlib.util.spec_from_file_location('pdfcraft_build', Path(__file__).resolve().parents[1] / 'build.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class InlineModuleTests(unittest.TestCase):
    def test_declared_font_notices_are_copied_despite_nonstandard_filenames(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root/'licenses'
            source.mkdir()
            expected = ['egui-UFL.txt', 'egui-OFL.txt', 'egui-Hack-Regular.txt']
            for name in expected:
                (source/name).write_text('Required notice: '+name)
            output = root/'notices'
            module.copy_licence_documents(source, output, declared_licence_directory=True)
            self.assertEqual(sorted(p.name for p in (output/'licenses').iterdir()), sorted(expected))
            for name in expected:
                self.assertEqual((output/'licenses'/name).read_bytes(), (source/name).read_bytes())

    def test_extracts_only_inline_module_with_exact_source_offsets(self):
        html = '<!doctype html>\n<script type="module" src="engine.js"></script>\n<script type="module">\nimport init from "./engine.js";\nawait init();\n</script>\n'
        [(start, end, code)] = module.InlineModules(html).modules
        self.assertEqual(code, '\nimport init from "./engine.js";\nawait init();\n')
        self.assertEqual(html[start:end], '<script type="module">' + code + '</script>')

    def test_refuses_unexpected_inline_classic_script(self):
        with self.assertRaisesRegex(ValueError, 'Unexpected inline initializer'):
            module.InlineModules('<script>alert(1)</script>')


class BrowserProfiles(unittest.TestCase):
    """Exercise the packager offline with synthetic compiler artifacts for both modules."""

    def setUp(self):
        tmp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.root, self.output, self.target = tmp/'source', tmp/'site', tmp/'target'
        self.cargo = tmp/'cargo'
        self.cargo.mkdir()
        (self.root/'.cargo').mkdir(parents=True)
        for name in ('Cargo.lock', '.cargo/config.toml', 'webos/rust-toolchain.toml', 'webos/index.html'):
            path = self.root/name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((module.ROOT/name).read_bytes())
        for name in ('ATTRIBUTION.toml', 'ATTRIBUTION.md', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE'):
            (self.root/name).write_text('')
        (tmp/'models').mkdir()
        self.enterContext(patch.object(module, 'ROOT', self.root))
        self.enterContext(patch.object(module, 'git', side_effect=self.git))
        self.enterContext(patch.object(module, 'model_inputs', return_value=[]))
        self.enterContext(patch.object(module, 'verify_inputs', return_value={}))
        self.enterContext(patch.object(module.subprocess, 'check_output', side_effect=self.command))
        self.enterContext(patch.object(module.subprocess, 'run', side_effect=self.trunk))
        self.enterContext(patch.object(module.shutil, 'disk_usage', return_value=SimpleNamespace(free=10 * 1024**3)))
        self.enterContext(patch.dict(module.os.environ, {
            'HOME':str(tmp/'home'), 'CARGO_HOME':str(self.cargo), 'CARGO_INCREMENTAL':'1',
            'CARGO_PROFILE_RELEASE_OPT_LEVEL':'0', 'CARGO_ENCODED_RUSTFLAGS':'--unexpected',
            'CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS':'--unexpected',
        }, clear=True))
        self.args = ['build.py', '--target-dir', str(self.target), '--output', str(self.output)]
        for name in ('fonts', 'translations', 'models', 'craft-libs-origin', 'egui-origin'):
            self.args.extend(['--'+name, str(tmp/name)])
        self.mismatch = None
        self.embedded = {}

    def git(self, root, *args):
        return {'--is-bare-repository': 'true', 'HEAD': 'a'*40}.get(args[-1], '')

    def command(self, args, *, env, **kwargs):
        if args[0] == 'rustup':
            return str(self.root.parent/'rustup/toolchain/bin'/args[-1])
        if args[0] == 'cargo' and 'config' in args:
            self.assertEqual(kwargs['cwd'], self.root/'apps/pdfcraft-web')
            key = args[-2].removeprefix('profile.release.')
            value = env['CARGO_PROFILE_RELEASE_'+key.upper().replace('-', '_')]
            if key == 'codegen-units':
                value = int(value)
            if key == 'lto' and self.mismatch == 'profile':
                value = 'thin'
            return json.dumps({'profile': {'release': {key: value}}})
        if args[:2] == ['cargo', 'run']:
            self.assertEqual(args[2:], ['--locked', '--offline', '--quiet', '-p', 'pdfcraft-automation', '--example', 'webos_registry'])
            self.registry_env = env.copy()
            return b'[{"name":"inspect"}]'
        return {'trunk':'trunk 0.21.14', 'wasm-bindgen':'wasm-bindgen 0.2.129'}.get(args[0], 'pinned')

    def trunk(self, args, *, env, cwd, check):
        self.options, self.env = args, env
        self.assertTrue(check)
        self.assertEqual(cwd, self.root/'apps/pdfcraft-web')
        self.assertEqual(args[-1], str(self.root/'webos/index.html'))
        self.assertEqual(env['CARGO_NET_OFFLINE'], 'true')
        self.assertIn('--locked', args)
        self.output.mkdir()
        (self.output/'index.html').write_text('<meta name="pdfcraft-ocr-worker"><script type="module">load()</script>')
        for name in ('pdfcraft-web', 'pdfcraft-ocr-worker'):
            linked = self.output/(name+'-1234_bg.wasm')
            linked.write_bytes(name.encode() + self.embedded.get(name, b''))
            if self.mismatch == 'extra':
                (self.output/'extra.wasm').write_bytes(b'other')
            if '--release' not in args:
                continue
            cargo = self.target/'wasm32-unknown-unknown/release'
            bindgen = self.target/'wasm-bindgen/release'
            directory = cargo/'build'/name/'hash/fingerprint'
            directory.mkdir(parents=True)
            bindgen.mkdir(parents=True, exist_ok=True)
            (cargo/(name+'.wasm')).write_bytes(b'raw')
            (bindgen/(name+'_bg.wasm')).write_bytes(linked.read_bytes())
            flags = ['-C', 'target-feature=+simd128', *env['CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS'].split()]
            if self.mismatch == 'simd' and name == 'pdfcraft-web':
                flags = flags[2:]
            if self.mismatch == 'worker' and name == 'pdfcraft-ocr-worker':
                linked.write_bytes(b'different')
            (directory/('bin-'+name+'.json')).write_text(json.dumps({'rustflags': flags}))

    def package(self, *options):
        with patch.object(sys, 'argv', self.args + list(options)), patch('builtins.print'):
            module.main()
        return json.loads((self.output/'component-build.json').read_text())

    def test_default_remains_the_development_graph(self):
        receipt = self.package()
        self.assertEqual(receipt['profile'], 'development')
        self.assertEqual(self.options[6:8], ['--cargo-profile', 'dev'])
        self.assertNotIn('--release', self.options)
        self.assertNotIn('CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS', self.env)
        self.assertEqual(self.env['CARGO_INCREMENTAL'], '1')

    def test_release_preserves_simd_and_keeps_registry_separate(self):
        with patch.dict(module.os.environ, {'TRUNK_BUILD_CARGO_PROFILE':'dev', 'CARGO_PROFILE_RELEASE_DEBUG':'true'}):
            receipt = self.package('--profile', 'release')
        self.assertEqual(receipt['profile'], 'release')
        self.assertEqual(receipt['packagingSourceCommit'], receipt['sourceCommit'])
        self.assertEqual(self.options[6:9], ['--release', '--offline', '--minify=false'])
        self.assertNotIn('--cargo-profile', self.options)
        self.assertNotIn('TRUNK_BUILD_CARGO_PROFILE', self.env)
        self.assertNotIn('CARGO_PROFILE_RELEASE_DEBUG', self.env)
        self.assertNotIn('CARGO_ENCODED_RUSTFLAGS', self.env)
        self.assertNotIn('CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS', self.registry_env)
        flags = self.env['CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS'].split()
        for path, label in [(self.target, 'target'), (self.root, 'source'), (self.cargo, 'cargo')]:
            self.assertIn(f'--remap-path-prefix={path}=/webos/{label}', flags)
        config = receipt['tools']['buildConfiguration']
        self.assertTrue(config['trunkRelease'] and config['remapSourcePaths'])
        self.assertFalse(config['wasmOpt'])
        self.assertEqual(config['incremental'], '0')
        self.assertEqual(config['cargoRelease'], {'opt-level':'z', 'codegen-units':1, 'lto':'fat', 'panic':'abort'})
        self.assertEqual(config['verifiedModules'], ['pdfcraft-web', 'pdfcraft-ocr-worker'])
        self.assertEqual(config['profileOverrides'], {'CARGO_PROFILE_DEV_DEBUG':'0'})
        for name, value in {'OPT_LEVEL':'z', 'CODEGEN_UNITS':'1', 'LTO':'fat', 'PANIC':'abort'}.items():
            key = 'CARGO_PROFILE_RELEASE_'+name
            self.assertEqual(self.env[key], value)
            self.assertEqual(config['wasmProfile'][key], value)
            self.assertNotIn(key, self.registry_env)

    def test_both_hosted_modules_disable_the_implicit_binaryen_pass(self):
        links = [line for line in (self.root/'webos/index.html').read_text().splitlines() if 'rel="rust"' in line]
        self.assertEqual(len(links), 2)
        for name in ('pdfcraft-web', 'pdfcraft-ocr-worker'):
            [link] = [line for line in links if f'../apps/{name}/Cargo.toml' in line]
            self.assertIn('data-wasm-opt="0"', link)
            if name.endswith('worker'):
                self.assertIn('data-loader-shim', link)
                self.assertIn('data-type="worker"', link)

    def test_release_refuses_shadow_profiles_and_stale_targets(self):
        for directory in (self.cargo, self.root/'apps/pdfcraft-web/.cargo'):
            directory.mkdir(parents=True, exist_ok=True)
            config = directory/'config.toml'
            config.write_text('[profile.release]\nopt-level = 0\n')
            with self.assertRaisesRegex(ValueError, 'overrides'):
                self.package('--profile', 'release')
            config.unlink()
        stale = self.target/'wasm-bindgen/release'
        stale.mkdir(parents=True)
        (stale/'prior.wasm').write_bytes(b'old')
        with self.assertRaisesRegex(ValueError, 'fresh'):
            self.package('--profile', 'release')
        self.assertFalse(self.output.exists())

    def test_release_refuses_a_different_effective_cargo_profile(self):
        self.mismatch = 'profile'
        with self.assertRaisesRegex(ValueError, 'Cargo did not accept'):
            self.package('--profile', 'release')
        self.assertFalse(self.output.exists())

    def test_release_refuses_missing_simd(self):
        self.mismatch = 'simd'
        with self.assertRaisesRegex(ValueError, 'pdfcraft-web'):
            self.package('--profile', 'release')
        self.assertFalse((self.output/'component-build.json').exists())

    def test_release_refuses_source_checkout_embedded_in_matching_main_module(self):
        self.embedded['pdfcraft-web'] = module.os.fsencode(self.root/'crates/ocr') + b'../../assets/models'
        with self.assertRaisesRegex(ValueError, 'Private build path.*pdfcraft-web'):
            self.package('--profile', 'release')
        self.assertFalse((self.output/'component-build.json').exists())

    def test_release_refuses_private_path_in_matching_worker(self):
        self.embedded['pdfcraft-ocr-worker'] = b'/home/example/build-worker/src/lib.rs'
        with self.assertRaisesRegex(ValueError, 'Private build path.*pdfcraft-ocr-worker'):
            self.package('--profile', 'release')
        self.assertFalse((self.output/'component-build.json').exists())

    def test_release_checks_configured_roots_alongside_public_remaps(self):
        path = self.root/'example.wasm'
        flags = ['--remap-path-prefix=/cargo=/webos/cargo', '--remap-path-prefix=/build/project=/webos/source']
        public = b'/webos/cargo/registry\0/webos/source/crates/ocr'
        path.write_bytes(public)
        module.verify_wasm_paths(path, flags, 'pdfcraft-web')
        for marker in (b'/cargo', b'/build/project', b'/Users/guest', b'/var/tmp/build'):
            with self.subTest(marker=marker):
                path.write_bytes(public+b'\0'+marker)
                with self.assertRaisesRegex(ValueError, 'Private build path'):
                    module.verify_wasm_paths(path, flags, 'pdfcraft-web')

    def test_release_refuses_an_unchecked_module(self):
        self.mismatch = 'extra'
        with self.assertRaisesRegex(ValueError, 'Unexpected release WASM'):
            self.package('--profile', 'release')
        self.assertFalse((self.output/'component-build.json').exists())

    def test_release_refuses_unrelated_ocr_bytes(self):
        self.mismatch = 'worker'
        with self.assertRaisesRegex(ValueError, 'pdfcraft-ocr-worker'):
            self.package('--profile', 'release')
        self.assertFalse((self.output/'component-build.json').exists())


if __name__ == '__main__':
    unittest.main()
