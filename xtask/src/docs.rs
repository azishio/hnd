//! Offline verification for the GitHub Pages artifact. Refuse unexpected files
//! and validate all local URLs before rewriting any asset references.
use anyhow::{Context, Result, ensure};
use percent_encoding::percent_decode_str;
use regex::{Captures, Regex};
use scraper::{ElementRef, Html};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::LazyLock,
};

const PAGES: &[&str] = &[
    "index.html",
    "architecture.html",
    "guide.html",
    "reference.html",
];
const ASSETS: &[&str] = &[
    "site.css",
    "mark.svg",
    "cases.js",
    "site.js",
    "lab.js",
    "evidence.js",
];

type Versions = BTreeMap<&'static str, String>;

#[derive(Default)]
struct Page {
    ids: BTreeSet<String>,
    links: BTreeSet<(String, bool)>,
}

impl Page {
    fn parse(text: &str) -> Result<Self> {
        let mut page = Page::default();
        let document = Html::parse_document(text);
        for e in document.tree.nodes().filter_map(ElementRef::wrap) {
            let tag = e.value().name();
            ensure!(
                tag != "base" && !(tag == "meta" && e.attr("http-equiv").is_some()),
                "unsupported navigation element {tag}"
            );
            for (key, value) in e.value().attrs() {
                match key {
                    "id" => ensure!(
                        !value.is_empty() && page.ids.insert(value.into()),
                        "missing or duplicate id {value:?}"
                    ),
                    "srcset" | "srcdoc" | "ping" | "action" | "formaction" | "data" | "poster" => {
                        anyhow::bail!("unsupported URL attribute {key}")
                    }
                    "href" | "src" | "xlink:href" => {
                        page.links
                            .insert((value.into(), tag == "a" && key == "href"));
                    }
                    _ => (),
                }
            }
        }
        Ok(page)
    }
}

fn target<'a>(
    source: &'a str,
    link: &'a str,
    anchor: bool,
    pages: &BTreeMap<&str, Page>,
    versions: &Versions,
) -> Result<Option<&'a str>> {
    ensure!(
        !link.is_empty()
            && !link.starts_with('/')
            && !link
                .chars()
                .any(|c| c.is_whitespace() || c.is_ascii_control() || c == '\\'),
        "invalid URL {link:?}"
    );
    if let Ok(url) = url::Url::parse(link) {
        // Require an exact authority. No user info, port or subdomains.
        let authority = link
            .strip_prefix("https://")
            .and_then(|s| s.split(['/', '?', '#']).next());
        ensure!(
            anchor
                && matches!(authority, Some("github.com" | "mise.jdx.dev"))
                && url.host_str() == authority,
            "unexpected URL {link:?}"
        );
        return Ok(None);
    }

    let (local, fragment) = link.split_once('#').unwrap_or((link, ""));
    let (path, query) = local.split_once('?').unwrap_or((local, ""));
    let path = match path {
        "." | "./" => "index.html",
        "" => source,
        _ => path.strip_prefix("./").unwrap_or(path),
    };
    if let Some(version) = versions.get(path) {
        ensure!(
            query == version,
            "stale or missing asset version for {path}. Run mise run docs-update"
        );
    } else {
        ensure!(
            PAGES.contains(&path) && query.is_empty(),
            "broken link {link:?}"
        );
    }
    if !fragment.is_empty() {
        let id = percent_decode_str(fragment).decode_utf8()?;
        ensure!(
            pages
                .get(path)
                .is_some_and(|page| page.ids.contains(id.as_ref())),
            "broken fragment {link:?}"
        );
    }
    Ok(Some(path))
}

fn validate_text(name: &str, text: &str, pin: &str) -> Result<()> {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)chatgpt\.com|library-file:|\bpage_(?:space_)?[a-f0-9]{32}\b|",
            r"\bfile:/{1,3}|/(?:workspace|home|Users|root|codex)/",
        ))
        .unwrap()
    });
    static EXTERNAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)https?://|['"]//|@import\b|\burl\s*\("#).unwrap());
    let unescaped = html_escape::decode_html_entities(text);
    let decoded = percent_decode_str(&unescaped).decode_utf8_lossy();
    ensure!(
        !PRIVATE.is_match(&decoded),
        "private or local reference in {name}"
    );
    if name.ends_with(".js") || name.ends_with(".css") {
        ensure!(
            !EXTERNAL.is_match(&decoded),
            "unexpected asset URL in {name}"
        );
    }
    if matches!(name, "guide.html" | "reference.html" | "lab.js") {
        ensure!(text.contains(pin), "demo digest in {name} needs updating");
    }
    Ok(())
}

fn stamp(html: &str, versions: &Versions) -> String {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"((?:href|src)="(?:\./)?)([\w.-]+)(?:\?v=[0-9a-f]+)?""#).unwrap()
    });
    REFERENCE
        .replace_all(html, |caps: &Captures<'_>| match versions.get(&caps[2]) {
            Some(version) => format!("{}{}?{version}\"", &caps[1], &caps[2]),
            None => caps[0].to_owned(),
        })
        .into_owned()
}

fn verify(docs: &Path, pin: &str, write: bool) -> Result<usize> {
    ensure!(
        fs::symlink_metadata(docs)?.is_dir(),
        "expected docs directory"
    );
    let files: BTreeSet<_> = PAGES.iter().chain(ASSETS).copied().collect();
    let entries: BTreeSet<_> = fs::read_dir(docs)?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    ensure!(
        entries.len() == files.len()
            && files
                .iter()
                .all(|name| entries.contains(std::ffi::OsStr::new(name))),
        "unexpected Pages files. Review the docs/ allowlist"
    );

    let mut versions = Versions::new();
    let mut sources = BTreeMap::new();
    for &name in &files {
        let path = docs.join(name);
        ensure!(
            fs::symlink_metadata(&path)?.is_file(),
            "expected a regular file: {name}"
        );
        let text = fs::read_to_string(path)?;
        validate_text(name, &text, pin)?;
        if ASSETS.contains(&name) {
            let hash = format!("{:x}", Sha256::digest(text.as_bytes()));
            versions.insert(name, format!("v={}", &hash[..12]));
        }
        if PAGES.contains(&name) || name == "mark.svg" {
            sources.insert(name, text);
        }
    }

    let mut updates = BTreeMap::new();
    let mut pages = BTreeMap::new();
    for (name, text) in sources {
        let updated = if write && PAGES.contains(&name) {
            stamp(&text, &versions)
        } else {
            text.clone()
        };
        pages.insert(name, Page::parse(&updated).context(name)?);
        if updated != text {
            updates.insert(name, updated);
        }
    }

    let mut edges = BTreeMap::new();
    for (&name, page) in &pages {
        let mut paths = BTreeSet::new();
        for (link, anchor) in &page.links {
            if let Some(path) = target(name, link, *anchor, &pages, &versions).context(name)? {
                paths.insert(path);
            }
        }
        edges.insert(name, paths);
    }
    let mut reached = BTreeSet::new();
    let mut pending = vec!["index.html"];
    while let Some(name) = pending.pop() {
        if reached.insert(name)
            && let Some(paths) = edges.get(name)
        {
            pending.extend(paths.iter().copied());
        }
    }
    let unreachable = files.difference(&reached).collect::<Vec<_>>();
    ensure!(
        unreachable.is_empty(),
        "unreachable Pages files: {unreachable:?}"
    );

    for (name, text) in updates {
        fs::write(docs.join(name), text)?;
    }
    Ok(pages.values().map(|page| page.links.len()).sum())
}

pub(super) fn check(write: bool) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crate::demo::check(root, write)?;
    let pin = fs::read_to_string(root.join("lab/checks.sha256"))?;
    let pin = pin.trim();
    ensure!(
        pin.len() == 64
            && pin
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid demo digest"
    );
    let links = verify(&root.join("docs"), pin, write)?;
    println!(
        "Pages OK: {} files, {links} links",
        PAGES.len() + ASSETS.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "fixture-digest";

    fn fixture() -> tempfile::TempDir {
        let site = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(site.path().join(name), text).unwrap();
        for name in PAGES.iter().chain(ASSETS) {
            write(name, "");
        }
        write(
            "index.html",
            r#"
            <h1 id="home">HND</h1><a href="./guide.html#start"></a>
            <a href="architecture.html"></a><a href="reference.html"></a>
            <link href="site.css"><img src="mark.svg"><script src="./site.js"></script>
            <script src="cases.js"></script><script src="lab.js"></script>"#,
        );
        write(
            "guide.html",
            &format!(
                r##"{PIN}
            <p id="start"></p><a href="#%73tart"></a><a href="./#home"></a>
            <a href="https://mise.jdx.dev/"></a><a href="https://github.com/example"></a>"##
            ),
        );
        write("reference.html", PIN);
        write("lab.js", PIN);
        write(
            "architecture.html",
            r#"<script src="evidence.js"></script>"#,
        );
        verify(site.path(), PIN, true).unwrap();
        site
    }

    #[test]
    fn content_hashes_refresh_only_changed_assets() {
        let site = fixture();
        let docs = site.path();
        let index = || fs::read_to_string(docs.join("index.html")).unwrap();
        assert!(verify(docs, PIN, false).unwrap() > 0);
        assert!(index().contains("site.css?v=e3b0c44298fc"));
        fs::write(docs.join("site.css"), "body {}").unwrap();
        assert!(verify(docs, PIN, false).is_err());
        verify(docs, PIN, true).unwrap();
        let updated = index();
        assert!(!updated.contains("site.css?v=e3b0c44298fc"));
        assert!(updated.contains("./site.js?v=e3b0c44298fc"));
        verify(docs, PIN, false).unwrap();
        verify(docs, PIN, true).unwrap();
        assert_eq!(updated, index());
    }

    #[test]
    fn reject_invalid_links_and_versions() {
        let site = fixture();
        for href in [
            "#missing",
            "guide.html#home",
            "./#start",
            "lost.html",
            "../lab.js",
            "site.js",
            "site.js?v=123",
            "site.js?v=e3b0c44298fc&extra=1",
            "index.html?v=123",
            "//github.com",
            "/index.html",
            "javascript:alert(1)",
            "http://github.com/",
            "https://github.com@evil.invalid",
            "https://github.com.evil.invalid",
        ] {
            let html = format!(r#"{PIN}<a href="{href}"></a>"#);
            fs::write(site.path().join("reference.html"), html).unwrap();
            assert!(verify(site.path(), PIN, false).is_err(), "{href}");
        }
    }

    #[test]
    fn failed_validation_leaves_existing_urls_untouched() {
        let site = fixture();
        let docs = site.path();
        let index = docs.join("index.html");
        let original = fs::read(&index).unwrap();
        fs::write(docs.join("site.js"), "void 0;").unwrap();
        for html in [
            "",
            r#"<script src="https://github.com/x.js"></script>"#,
            r#"<script src="evidence.js"></script><p id="copy"></p><p id="copy"></p>"#,
        ] {
            fs::write(docs.join("architecture.html"), html).unwrap();
            assert!(verify(docs, PIN, true).is_err());
            assert_eq!(fs::read(&index).unwrap(), original);
        }
    }

    #[test]
    fn reject_remote_assets_and_private_references() {
        for text in [
            "library-file:example",
            "/workspace/private",
            "file:///tmp/a",
            "https://chatgpt&#46;com/space/example",
            "%2Fhome%2Fprivate",
        ] {
            assert!(
                validate_text("reference.html", &format!("{PIN} {text}"), PIN).is_err(),
                "{text}"
            );
        }
        assert!(
            validate_text(
                "site.css",
                r#"@import "//unlisted.invalid/style.css";"#,
                PIN
            )
            .is_err()
        );
        assert!(validate_text("cases.js", "fetch('https://github.com')", PIN).is_err());
    }

    #[test]
    fn require_demo_digest_in_every_example() {
        for name in ["reference.html", "lab.js", "guide.html"] {
            assert!(validate_text(name, "stale", PIN).is_err(), "{name}");
        }
    }

    #[test]
    fn reject_unlisted_files() {
        let site = fixture();
        fs::write(site.path().join("unlisted.txt"), "").unwrap();
        assert!(verify(site.path(), PIN, false).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reject_symlink_to_an_allowed_file() {
        let site = fixture();
        let path = site.path().join("mark.svg");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("site.css", path).unwrap();
        assert!(verify(site.path(), PIN, false).is_err());
    }
}
