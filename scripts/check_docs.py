"""Verify the public Pages payload and its link graph without network access."""
import argparse
from hashlib import sha256
from html import unescape
from html.parser import HTMLParser
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
PAGES = {"index.html", "architecture.html", "guide.html", "reference.html"}
FILES = PAGES | {"site.css", "mark.svg", "cases.js", "site.js", "lab.js", "evidence.js"}
ASSETS = FILES - PAGES
HOSTS = {"github.com", "mise.jdx.dev"}
PRIVATE = re.compile(
    r"chatgpt\.com|library-file:|\bpage_(?:space_)?[a-f0-9]{32}\b|"
    r"\bfile:/{1,3}|/(?:workspace|home|Users|root|codex)/", re.I
)


class Page(HTMLParser):
    def __init__(self, name, text):
        super().__init__()
        self.name = name
        self.ids = set()
        self.links = set()
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        # This site uses only ordinary anchors and local resources.
        if tag == "base" or (tag == "meta" and "http-equiv" in dict(attrs)):
            raise ValueError(f"{self.name}: unsupported navigation element {tag}")
        for key, value in attrs:
            if key == "id":
                if not value or value in self.ids:
                    raise ValueError(f"{self.name}: missing or duplicate id {value!r}")
                self.ids.add(value)
            if key in {"srcset", "srcdoc", "ping", "action", "formaction", "data", "poster"}:
                raise ValueError(f"{self.name}: unsupported URL attribute {key}")
            if key in {"href", "src", "xlink:href"}:
                self.links.add((value, tag == "a" and key == "href"))


def target(source, link, anchor, pages, versions):
    """Return the local filename, or None for a permitted external anchor."""
    if not link or link.startswith("/") or re.search(r"[\s\\\x00-\x1f\x7f]", link):
        raise ValueError(f"{source}: invalid URL {link!r}")
    uri = urlsplit(link)
    if uri.scheme or uri.netloc:
        if anchor and uri.scheme == "https" and uri.netloc in HOSTS:
            return None
        raise ValueError(f"{source}: unexpected URL {link!r}")

    # On a project site, ./ is the project root and #fragment stays on this page.
    path = uri.path
    if path in (".", "./"):
        path = "index.html"
    else:
        path = path.removeprefix("./") or source
    if path not in FILES or (path not in ASSETS and uri.query):
        raise ValueError(f"{source}: broken link {link!r}")
    if path in ASSETS and uri.query != versions[path]:
        raise ValueError(f"{source}: stale or missing asset version for {path}. Run mise run docs-update")
    if uri.fragment and (path not in pages or unquote(uri.fragment) not in pages[path].ids):
        raise ValueError(f"{source}: broken fragment {link!r}")
    return path


def stamp_assets(html, versions):
    """Change only the cache keys on this site's local asset references."""
    for name, version in versions.items():
        pattern = rf'((?:href|src)="(?:\./)?{re.escape(name)})(?:\?v=[0-9a-f]+)?(")'
        html = re.sub(pattern, rf'\1?{version}\2', html)
    return html


def verify(docs, digest, *, write=False):
    if docs.is_symlink() or {p.name for p in docs.iterdir()} != FILES:
        raise ValueError("Unexpected Pages files. Review the docs/ allowlist.")
    versions = {}
    sources = {}
    for name in sorted(FILES):
        path = docs / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Expected a regular file: {name}")
        data = path.read_bytes()
        if name in ASSETS:
            versions[name] = "v=" + sha256(data).hexdigest()[:12]
        text = data.decode("utf-8")
        decoded = unquote(unescape(text))
        if PRIVATE.search(decoded):
            raise ValueError(f"Private or local reference in {name}")
        # The bundled scripts and stylesheet are self-contained. External
        # navigation is limited to checked HTML anchors.
        if path.suffix in {".css", ".js"} and re.search(
            r"""https?://|['"]//|@import\b|\burl\s*\(""", decoded, re.I
        ):
            raise ValueError(f"Unexpected asset URL in {name}")
        if name in {"guide.html", "reference.html", "lab.js"} and digest not in text:
            raise ValueError(f"Demo digest in {name} needs updating")
        if name in PAGES or name == "mark.svg":
            sources[name] = text

    updates = {}
    if write:
        for name in PAGES:
            updated = stamp_assets(sources[name], versions)
            if updated != sources[name]:
                updates[name] = sources[name] = updated
    pages = {name: Page(name, html) for name, html in sources.items()}

    # Check every page, including ones that might have fallen out of the menu.
    edges = {
        name: {target(name, link, anchor, pages, versions) for link, anchor in page.links} - {None}
        for name, page in pages.items()
    }
    reached = set()
    pending = {"index.html"}
    while pending:
        name = pending.pop()
        reached.add(name)
        pending.update(edges.get(name, set()) - reached)
    if FILES - reached:
        raise ValueError(f"Unreachable Pages files: {sorted(FILES - reached)}")
    for name, html in updates.items():
        (docs / name).write_text(html, encoding="utf-8")
    return sum(len(page.links) for page in pages.values())


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--write", action="store_true", help="refresh content hashes in asset URLs")
    args = parser.parse_args()
    try:
        pin = (ROOT / "lab/checks.sha256").read_text(encoding="utf-8").strip()
        if not re.fullmatch(r"[a-f0-9]{64}", pin):
            raise ValueError("Invalid demo digest")
        count = verify(DOCS, pin, write=args.write)
    except (OSError, ValueError) as exc:
        raise SystemExit(str(exc)) from exc
    print(f"Pages OK: {len(FILES)} files, {count} links")


if __name__ == "__main__":
    main()
