"""The CSP packaging parser must work with Python 3.14's HTMLParser attributes."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('pdfcraft_build', Path(__file__).resolve().parents[1] / 'build.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class InlineModuleTests(unittest.TestCase):
    def test_extracts_only_inline_module_with_exact_source_offsets(self):
        html = '<!doctype html>\n<script type="module" src="engine.js"></script>\n<script type="module">\nimport init from "./engine.js";\nawait init();\n</script>\n'
        [(start, end, code)] = module.InlineModules(html).modules
        self.assertEqual(code, '\nimport init from "./engine.js";\nawait init();\n')
        self.assertEqual(html[start:end], '<script type="module">' + code + '</script>')

    def test_refuses_unexpected_inline_classic_script(self):
        with self.assertRaisesRegex(ValueError, 'Unexpected inline initializer'):
            module.InlineModules('<script>alert(1)</script>')


if __name__ == '__main__':
    unittest.main()
