"""The local hook and CI must enforce the same commit header."""
import argparse
import contextlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from scripts import check_commits as commits


class CommitChecks(unittest.TestCase):
    def test_headers(self):
        for kind in commits.TYPES:
            for suffix in ("", "!", "(cli)", "(model/v1)!"):
                with self.subTest(kind=kind, suffix=suffix):
                    self.assertIsNone(commits.error(f"{kind}{suffix}: 公開契約を検査する"))

    def test_invalid_headers(self):
        for message in ("", "fix:", "fix:  ", "fix:  subject", "fix:subject",
                        "Fix: something", "feat(): invalid", "feat(  ): invalid",
                        "feat(missing: invalid", "unknown: subject", "Merge pull request #4",
                        "fixup! fix: later", "squash! docs: later", 'Revert "docs: example"'):
            with self.subTest(message=message):
                self.assertTrue(commits.error(message))

    def test_body_and_breaking_change(self):
        for separator in (" ", "-"):
            footer = f"BREAKING{separator}CHANGE: rename input"
            for prefix in ("", "Details\n\n", "Details\n\nRefs #12\n"):
                self.assertIsNone(commits.error("feat: change input\n\n" + prefix + footer))
            self.assertTrue(commits.error("feat: change input\n\nDetails\n" + footer))
        self.assertTrue(commits.error("fix: test\nMissing blank line"))
        self.assertTrue(commits.error("fix: test\n\nBREAKING CHANGE: "))

    def test_hook(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "message with spaces"
            for text, code in (("# comment\ndocs: 説明を追加\n", 0),
                               ("# comments only\n", 1), ("oops\n", 1)):
                path.write_text(text, encoding="utf-8")
                p = subprocess.run([root / ".githooks/commit-msg", path],
                                   cwd=root, capture_output=True)
                self.assertEqual(p.returncode, code, p.stderr)

    def test_range_reports_older_invalid_commit(self):
        data = (b"a" * 40 + b"\0feat: change\n\nBody\n\0"
                + b"b" * 40 + b"\0unformatted\n\0")
        stderr = io.StringIO()
        with patch("subprocess.check_output", return_value=data) as log, \
                patch.object(sys, "argv", ["check_commits.py", "--range", "base..head"]), \
                contextlib.redirect_stderr(stderr):
            self.assertEqual(commits.main(), 1)
        self.assertIn("b" * 12, stderr.getvalue())
        self.assertNotIn("a" * 12, stderr.getvalue())
        self.assertEqual(log.call_args.args[0][-3:], ["--end-of-options", "base..head", "--"])

    def test_empty_range(self):
        with patch("subprocess.check_output", return_value=b""):
            args = argparse.Namespace(file=None, range="HEAD..HEAD")
            self.assertEqual(list(commits.messages(args)), [])


if __name__ == "__main__":
    unittest.main()
