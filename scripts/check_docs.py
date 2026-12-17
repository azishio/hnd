"""Verify the public Pages payload and local links without network access."""
from html.parser import HTMLParser
from pathlib import Path
import re
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
FILES = {"index.html", "site.css", "mark.svg", "site.js"}


class Index(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = set()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                if not value or value in self.ids:
                    raise ValueError(f"Missing or duplicate id on {tag}: {value}")
                self.ids.add(value)
            if key in ("href", "src"):
                self.links.add(value)


def main():
    if DOCS.is_symlink() or {p.name for p in DOCS.iterdir()} != FILES:
        raise SystemExit("Unexpected Pages files. Review the docs/ allowlist.")
    for p in DOCS.iterdir():
        if p.is_symlink() or not p.is_file():
            raise SystemExit(f"Expected a regular file: {p.name}")
        if re.search(r"chatgpt\.com/space|library-file:|/workspace/|file://", p.read_text(encoding="utf-8")):
            raise SystemExit(f"Private or local reference in {p.name}")

    html = (DOCS / "index.html").read_text(encoding="utf-8")
    page = Index()
    page.feed(html)
    page.close()
    for link in page.links:
        uri = urlsplit(link)
        if uri.scheme == "https" and uri.hostname in {"github.com", "mise.jdx.dev"}:
            continue
        if link in FILES or (link.startswith("#") and uri.fragment in page.ids):
            continue
        raise SystemExit(f"Unexpected or broken link: {link}")
    for asset in FILES - {"index.html"}:
        if asset not in page.links:
            raise SystemExit(f"Unused asset: {asset}")
    if (ROOT / "lab/checks.sha256").read_text().strip() not in html:
        raise SystemExit("Demo digest in the public guide needs updating")
    print(f"Pages OK: {len(FILES)} files, {len(page.links)} distinct links")


if __name__ == "__main__":
    main()
