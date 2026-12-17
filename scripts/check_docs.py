"""Verify the public Pages payload and its link graph without network access."""
from html import unescape
from html.parser import HTMLParser
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
PAGES = {"index.html", "architecture.html", "guide.html", "reference.html"}
FILES = PAGES | {"site.css", "mark.svg", "cases.js", "site.js", "lab.js", "evidence.js"}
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


def target(source, link, anchor, pages):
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
    if path not in FILES or uri.query:
        raise ValueError(f"{source}: broken link {link!r}")
    if uri.fragment and (path not in pages or unquote(uri.fragment) not in pages[path].ids):
        raise ValueError(f"{source}: broken fragment {link!r}")
    return path


def verify(docs, digest):
    if docs.is_symlink() or {p.name for p in docs.iterdir()} != FILES:
        raise ValueError("Unexpected Pages files. Review the docs/ allowlist.")
    pages = {}
    for name in sorted(FILES):
        path = docs / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Expected a regular file: {name}")
        text = path.read_text(encoding="utf-8")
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
            pages[name] = Page(name, text)

    # Check every page, including ones that might have fallen out of the menu.
    edges = {
        name: {target(name, link, anchor, pages) for link, anchor in page.links} - {None}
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
    return sum(len(page.links) for page in pages.values())


def main():
    try:
        pin = (ROOT / "lab/checks.sha256").read_text(encoding="utf-8").strip()
        if not re.fullmatch(r"[a-f0-9]{64}", pin):
            raise ValueError("Invalid demo digest")
        count = verify(DOCS, pin)
    except (OSError, ValueError) as exc:
        raise SystemExit(str(exc)) from exc
    print(f"Pages OK: {len(FILES)} files, {count} links")


if __name__ == "__main__":
    main()
