"""Offline Pages checks using a tiny, isolated project site."""
from pathlib import Path
import tempfile
import unittest

from scripts.check_docs import FILES, verify

PIN = "b" * 64


class DocsChecks(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.docs = Path(temp.name)
        for name in FILES:
            (self.docs / name).write_text("", encoding="utf-8")
        self.write("index.html", """
            <h1 id="home">HND</h1><a href="./guide.html#start"></a>
            <a href="architecture.html"></a><a href="reference.html"></a>
            <link href="site.css"><img src="mark.svg"><script src="site.js"></script>
            <script src="cases.js"></script><script src="lab.js"></script>""")
        self.write("guide.html", PIN + """
            <p id="start"></p><a href="#start"></a><a href="./#home"></a>
            <a href="https://mise.jdx.dev/"></a><a href="https://github.com/example"></a>""")
        self.write("reference.html", PIN)
        self.write("lab.js", PIN)
        self.write("architecture.html", '<script src="evidence.js"></script>')
        verify(self.docs, PIN, write=True)

    def write(self, name, text):
        (self.docs / name).write_text(text, encoding="utf-8")

    def test_valid_graph(self):
        self.assertGreater(verify(self.docs, PIN), 0)

    def test_asset_change_requires_new_url(self):
        index = self.docs / "index.html"
        html = index.read_text()
        self.assertIn('href="site.css?v=e3b0c44298fc"', html)
        self.assertIn('src="site.js?v=e3b0c44298fc"', html)
        self.write("site.css", "body {}")
        with self.assertRaisesRegex(ValueError, "asset version for site.css"):
            verify(self.docs, PIN)
        verify(self.docs, PIN, write=True)
        updated = index.read_text()
        self.assertNotIn("site.css?v=e3b0c44298fc", updated)
        self.assertIn("site.js?v=e3b0c44298fc", updated)
        verify(self.docs, PIN)
        verify(self.docs, PIN, write=True)
        self.assertEqual(index.read_text(), updated)

    def test_missing_or_invalid_version(self):
        for link in ("site.js", "site.js?v=123", "site.js?v=e3b0c44298fc&extra=1",
                     "index.html?v=123"):
            with self.subTest(link=link), self.assertRaises(ValueError):
                self.write("reference.html", PIN + f'<a href="{link}"></a>')
                verify(self.docs, PIN)

    def test_links_and_ids(self):
        for href in ("#missing", "guide.html#home", "./#start", "lost.html", "../lab.js",
                     "//github.com", "/index.html", "javascript:alert(1)", "http://github.com/",
                     "https://github.com@evil.invalid", "https://github.com.evil.invalid"):
            with self.subTest(href=href), self.assertRaises(ValueError):
                self.write("reference.html", PIN + f'<a href="{href}"></a>')
                verify(self.docs, PIN)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.write("reference.html", PIN + '<p id="copy"></p><p id="copy"></p>')
            verify(self.docs, PIN)

    def test_remote_script_and_unused_asset(self):
        with self.assertRaisesRegex(ValueError, "URL"):
            self.write("site.css", '@import "//unlisted.invalid/style.css";')
            verify(self.docs, PIN)
        self.write("site.css", "")
        with self.assertRaisesRegex(ValueError, "URL"):
            self.write("architecture.html", '<script src="https://github.com/x.js"></script>')
            verify(self.docs, PIN)
        with self.assertRaisesRegex(ValueError, "evidence.js"):
            self.write("architecture.html", "")
            verify(self.docs, PIN)

    def test_digest_in_every_example(self):
        for name in ("reference.html", "lab.js", "guide.html"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "digest"):
                self.write(name, "stale")
                verify(self.docs, PIN)
            self.write(name, PIN)

    def test_private_references(self):
        for text in ("library-file:example", "/workspace/private", "file:///tmp/a",
                     "https://chatgpt&#46;com/space/example"):
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, "Private"):
                self.write("cases.js", text)
                verify(self.docs, PIN)

    def test_extra_file_or_symlink(self):
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            self.write("unlisted.txt", "")
            verify(self.docs, PIN)
        (self.docs / "unlisted.txt").unlink()
        path = self.docs / "mark.svg"
        path.unlink()
        path.symlink_to("site.css")
        with self.assertRaisesRegex(ValueError, "regular file"):
            verify(self.docs, PIN)
