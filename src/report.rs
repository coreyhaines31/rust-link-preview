//! Turns a document into a report: what the page declares, what a share card would most likely
//! show, and what is missing. Renders it as text or JSON.

use std::fmt::Write as _;

use serde::Serialize;
use url::Url;

use crate::extract::{charset_of, extract, Page, Tag};
use crate::fetch::{is_url, Document, Hop};

/// What a link preview most likely shows. Each field takes the first of: the Open Graph tag, the
/// Twitter tag, then the plain HTML value. URLs are absolute when the page's address is known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Card {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub url: Option<String>,
    pub site_name: Option<String>,
    pub card: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub source: String,
    pub final_url: Option<String>,
    pub status: Option<u16>,
    pub redirects: Vec<Hop>,
    pub content_type: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The canonical URL, made absolute when the page's address is known.
    pub canonical: Option<String>,
    pub open_graph: Vec<Tag>,
    pub twitter: Vec<Tag>,
    pub preview: Card,
    pub warnings: Vec<String>,
}

/// What `--json` prints when the page cannot be read.
#[derive(Serialize)]
struct Failure<'a> {
    source: &'a str,
    error: &'a str,
}

pub const TITLE_LIMIT: usize = 60;
pub const DESCRIPTION_LIMIT: usize = 160;

/// Builds the report for `doc`.
pub fn report(doc: Document) -> Report {
    let page = extract(&doc.html);
    let base = base_url(doc.final_url.as_deref(), page.base.as_deref());
    let base = base.as_deref();
    let canonical = resolve_opt(base, page.canonical.as_deref());
    let og = &page.open_graph;
    let tw = &page.twitter;
    let preview = Card {
        title: first(og, "og:title")
            .or_else(|| first(tw, "twitter:title"))
            .or_else(|| page.title.clone()),
        description: first(og, "og:description")
            .or_else(|| first(tw, "twitter:description"))
            .or_else(|| page.description.clone()),
        image: resolve_opt(
            base,
            image_of(og, "og:image")
                .or_else(|| image_of(tw, "twitter:image"))
                .as_deref(),
        ),
        url: resolve_opt(
            base,
            first(og, "og:url")
                .or_else(|| page.canonical.clone())
                .or_else(|| doc.final_url.clone())
                .as_deref(),
        ),
        site_name: first(og, "og:site_name"),
        card: first(tw, "twitter:card"),
    };
    // The HTTP header wins over the page's own <meta charset>, as in browsers.
    let charset = doc
        .content_type
        .as_deref()
        .and_then(charset_of)
        .or_else(|| page.charset.clone());
    let mut warnings = warnings_for(&page, charset.as_deref());
    if downgrades(&doc.redirects, doc.final_url.as_deref()) {
        warnings.push(
            "A redirect goes from https:// to http://. Some apps refuse to show a card for it."
                .into(),
        );
    }
    Report {
        source: doc.source,
        final_url: doc.final_url,
        status: doc.status,
        redirects: doc.redirects,
        content_type: doc.content_type,
        title: page.title,
        description: page.description,
        canonical,
        open_graph: page.open_graph,
        twitter: page.twitter,
        preview,
        warnings,
    }
}

/// Problems a marketer would want to fix before sharing the link.
fn warnings_for(page: &Page, charset: Option<&str>) -> Vec<String> {
    let mut w: Vec<String> = Vec::new();
    match &page.title {
        None => w.push("No <title>. Search results and browser tabs fall back to the URL.".into()),
        Some(t) => {
            let n = t.chars().count();
            if n > TITLE_LIMIT {
                w.push(format!(
                    "The title is {n} characters. Search results usually cut titles after about {TITLE_LIMIT}."
                ));
            }
        }
    }
    match &page.description {
        None => w.push(
            "No meta description. Search engines pick their own snippet from the page.".into(),
        ),
        Some(d) => {
            let n = d.chars().count();
            if n > DESCRIPTION_LIMIT {
                w.push(format!(
                    "The meta description is {n} characters. Search results usually cut it after about {DESCRIPTION_LIMIT}."
                ));
            }
        }
    }
    if page.canonical.is_none() {
        w.push("No canonical link. Search engines guess which URL is the main one.".into());
    }
    if first(&page.open_graph, "og:title").is_none() {
        w.push("No og:title. Facebook, LinkedIn and Slack fall back to the <title>.".into());
    }
    if first(&page.open_graph, "og:description").is_none() {
        w.push(
            "No og:description. Facebook, LinkedIn and Slack fall back to the meta description."
                .into(),
        );
    }
    match image_of(&page.open_graph, "og:image") {
        None => w.push("No og:image. Most apps show the link without a picture.".into()),
        Some(img) if !is_url(&img) => w.push(format!(
            "og:image is a relative URL ({img}). Crawlers expect an absolute URL."
        )),
        Some(_) => {}
    }
    if first(&page.open_graph, "og:url").is_none() {
        w.push("No og:url. Shares of this page may be counted under different URLs.".into());
    }
    if first(&page.twitter, "twitter:card").is_none() {
        w.push("No twitter:card. X needs it to show a card for the link.".into());
    }
    if let Some(cs) = charset {
        if cs != "utf-8" && cs != "utf8" {
            w.push(format!(
                "The page is encoded as {cs}. v1 reads text as UTF-8, so accented or non-Latin characters may be wrong."
            ));
        }
    }
    w
}

/// Whether a redirect in the chain leaves HTTPS for plain HTTP.
fn downgrades(hops: &[Hop], final_url: Option<&str>) -> bool {
    let urls: Vec<String> = hops
        .iter()
        .map(|h| h.url.as_str())
        .chain(final_url)
        .map(str::to_ascii_lowercase)
        .collect();
    urls.windows(2)
        .any(|pair| pair[0].starts_with("https://") && pair[1].starts_with("http://"))
}

/// The first value of `property`, or of its `:url` and `:src` spellings, which some pages use
/// for images.
fn image_of(tags: &[Tag], property: &str) -> Option<String> {
    first(tags, property)
        .or_else(|| first(tags, &format!("{property}:url")))
        .or_else(|| first(tags, &format!("{property}:src")))
}

/// The first non-empty value of `property`.
fn first(tags: &[Tag], property: &str) -> Option<String> {
    tags.iter()
        .find(|t| t.property == property && !t.content.is_empty())
        .map(|t| t.content.clone())
}

/// The URL relative links on the page resolve against: the page's own address, adjusted by
/// `<base href>` if it has one. A relative `<base>` on a local file stays relative, so links
/// resolved against it stay as written.
fn base_url(page_url: Option<&str>, base: Option<&str>) -> Option<String> {
    match base {
        None => page_url.map(String::from),
        Some(b) if is_url(b) => Some(b.to_string()),
        Some(b) => resolve_opt(page_url, Some(b)),
    }
}

/// `href` resolved against `base`, or `href` as written when either is missing or invalid.
pub fn resolve_opt(base: Option<&str>, href: Option<&str>) -> Option<String> {
    let href = href?;
    let resolved = base
        .and_then(|b| Url::parse(b).ok())
        .and_then(|b| b.join(href).ok());
    Some(resolved.map_or_else(|| href.to_string(), String::from))
}

/// The report as pretty-printed JSON, ending in a newline.
pub fn render_json(r: &Report) -> String {
    let mut s = serde_json::to_string_pretty(r).expect("a report always serializes");
    s.push('\n');
    s
}

/// The JSON `--json` prints when `source` cannot be read.
pub fn render_json_error(source: &str, error: &str) -> String {
    let mut s = serde_json::to_string_pretty(&Failure { source, error })
        .expect("a failure always serializes");
    s.push('\n');
    s
}

/// The report as text for a terminal.
pub fn render_text(r: &Report) -> String {
    let mut out = format!("Link preview for {}\n", r.source);
    if let Some(final_url) = &r.final_url {
        section(&mut out, "Fetched");
        row(&mut out, "Final URL", final_url);
        row(&mut out, "Status", &r.status.unwrap_or(0).to_string());
        if r.redirects.is_empty() {
            row(&mut out, "Redirects", "none");
        } else {
            row(&mut out, "Redirects", &r.redirects.len().to_string());
            for (i, hop) in r.redirects.iter().enumerate() {
                row(
                    &mut out,
                    "",
                    &format!("{}. {} {}", i + 1, hop.status, hop.url),
                );
            }
        }
        row(
            &mut out,
            "Content type",
            r.content_type.as_deref().unwrap_or("(not sent)"),
        );
    }
    section(&mut out, "Page");
    row(&mut out, "Title", or_none(&r.title));
    row(&mut out, "Description", or_none(&r.description));
    row(&mut out, "Canonical", or_none(&r.canonical));
    tags(&mut out, "Open Graph", &r.open_graph);
    tags(&mut out, "Twitter card", &r.twitter);
    section(&mut out, "Share preview");
    let p = &r.preview;
    row(&mut out, "Title", or_none(&p.title));
    row(&mut out, "Description", or_none(&p.description));
    row(&mut out, "Image", or_none(&p.image));
    row(&mut out, "URL", or_none(&p.url));
    row(&mut out, "Site name", or_none(&p.site_name));
    row(&mut out, "Card type", or_none(&p.card));
    if r.warnings.is_empty() {
        section(&mut out, "Warnings: none");
    } else {
        section(&mut out, &format!("Warnings ({})", r.warnings.len()));
        for w in &r.warnings {
            let _ = writeln!(out, "  - {w}");
        }
    }
    out
}

fn or_none(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("(none)")
}

fn section(out: &mut String, name: &str) {
    let _ = write!(out, "\n{name}\n");
}

/// One `label  value` line, with labels padded to one column.
fn row(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(out, "  {label:<14}{value}");
}

fn tags(out: &mut String, name: &str, list: &[Tag]) {
    if list.is_empty() {
        section(out, &format!("{name}: none"));
        return;
    }
    section(out, &format!("{name} ({})", list.len()));
    let width = list
        .iter()
        .map(|t| t.property.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    for t in list {
        let _ = writeln!(out, "  {:<width$}{}", t.property, t.content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR")))
            .expect("fixture")
    }

    /// `fixtures/{name}` as if it had been fetched from `url`.
    fn fetched(name: &str, url: &str) -> Document {
        Document {
            source: url.into(),
            final_url: Some(url.into()),
            status: Some(200),
            content_type: Some("text/html".into()),
            html: read_fixture(name),
            ..Document::default()
        }
    }

    fn html_doc(html: &str) -> Document {
        Document {
            source: "page.html".into(),
            html: html.into(),
            ..Document::default()
        }
    }

    fn some(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn a_complete_page_has_a_full_share_preview_and_no_warnings() {
        let r = report(fetched(
            "full.html",
            "https://acme.example/rockets?utm_source=x",
        ));
        assert_eq!(
            r.preview,
            Card {
                title: some("Acme Rockets"),
                description: some("Reusable rockets for small teams."),
                image: some("https://acme.example/img/og-rockets.png"),
                url: some("https://acme.example/rockets"),
                site_name: some("Acme"),
                card: some("summary_large_image"),
            }
        );
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert_eq!(r.title, some("Acme Rockets – Launch faster"));
    }

    #[test]
    fn relative_urls_resolve_against_base_href_and_the_final_url() {
        let r = report(fetched("relative.html", "https://site.example/2026/hello"));
        assert_eq!(
            r.canonical,
            some("https://site.example/blog/posts/hello?ref=nav")
        );
        assert_eq!(r.preview.image, some("https://site.example/img/cover.jpg"));
        assert_eq!(
            r.preview.url,
            some("https://site.example/blog/posts/hello?ref=nav")
        );
        assert_eq!(
            r.warnings,
            [
                "The title is 83 characters. Search results usually cut titles after about 60.",
                "The meta description is 172 characters. Search results usually cut it after about 160.",
                "No og:description. Facebook, LinkedIn and Slack fall back to the meta description.",
                "og:image is a relative URL (../img/cover.jpg). Crawlers expect an absolute URL.",
                "No og:url. Shares of this page may be counted under different URLs.",
                "No twitter:card. X needs it to show a card for the link.",
                "The page is encoded as windows-1252. v1 reads text as UTF-8, so accented or non-Latin characters may be wrong.",
            ]
        );
    }

    #[test]
    fn an_absolute_base_href_wins_over_the_page_url() {
        let r = report(Document {
            final_url: some("https://site.example/a/b"),
            ..html_doc("<base href='https://cdn.example/x/'><meta property=og:image content=i.png>")
        });
        assert_eq!(r.preview.image, some("https://cdn.example/x/i.png"));
        assert_eq!(r.preview.url, some("https://site.example/a/b"));
    }

    #[test]
    fn a_local_file_keeps_relative_urls_as_written() {
        let r = report(Document {
            source: "relative.html".into(),
            html: read_fixture("relative.html"),
            ..Document::default()
        });
        assert_eq!(r.canonical, some("posts/hello?ref=nav"));
        assert_eq!(r.preview.image, some("../img/cover.jpg"));
    }

    #[test]
    fn a_bare_page_warns_about_every_missing_tag_and_previews_its_own_url() {
        let r = report(fetched("bare.html", "https://site.example/bare"));
        assert_eq!(
            r.preview,
            Card {
                url: some("https://site.example/bare"),
                ..Card::default()
            }
        );
        assert_eq!(r.warnings.len(), 8);
        assert_eq!(
            r.warnings[0],
            "No <title>. Search results and browser tabs fall back to the URL."
        );
        assert_eq!(
            r.warnings[7],
            "No twitter:card. X needs it to show a card for the link."
        );
    }

    #[test]
    fn the_preview_falls_back_from_open_graph_to_twitter_to_plain_html() {
        let tw = report(html_doc(
            "<title>Plain</title><meta name=twitter:title content=Tweet><meta name=twitter:image content=https://x.example/t.png>",
        ));
        assert_eq!(tw.preview.title, some("Tweet"));
        assert_eq!(tw.preview.image, some("https://x.example/t.png"));
        let plain = report(html_doc(
            "<title>Plain</title><meta name=description content=Desc>",
        ));
        assert_eq!(plain.preview.title, some("Plain"));
        assert_eq!(plain.preview.description, some("Desc"));
        let url_form = report(html_doc(
            "<meta property=og:image:url content=https://x.example/u.png>",
        ));
        assert_eq!(url_form.preview.image, some("https://x.example/u.png"));
        let empty_og = report(html_doc(
            "<title>Plain</title><meta property=og:title content=''>",
        ));
        assert_eq!(empty_og.preview.title, some("Plain"));
    }

    #[test]
    fn the_http_charset_wins_over_the_pages_meta_charset() {
        let r = report(Document {
            content_type: some("text/html; charset=ISO-8859-1"),
            ..fetched("full.html", "https://acme.example/rockets")
        });
        assert_eq!(
            r.warnings,
            ["The page is encoded as iso-8859-1. v1 reads text as UTF-8, so accented or non-Latin characters may be wrong."]
        );
    }

    #[test]
    fn a_redirect_from_https_to_http_is_a_warning() {
        let hop = |url: &str| Hop {
            url: url.into(),
            status: 301,
        };
        let r = report(Document {
            redirects: vec![hop("https://acme.example/r")],
            ..fetched("full.html", "http://acme.example/rockets")
        });
        assert_eq!(
            r.warnings,
            ["A redirect goes from https:// to http://. Some apps refuse to show a card for it."]
        );
        let safe = report(Document {
            redirects: vec![hop("http://acme.example/r")],
            ..fetched("full.html", "https://acme.example/rockets")
        });
        assert!(safe.warnings.is_empty());
    }

    #[test]
    fn the_json_report_has_the_documented_shape() {
        let json = render_json(&report(fetched(
            "full.html",
            "https://acme.example/rockets",
        )));
        assert!(json.ends_with("}\n"));
        let root: serde_json::Value = serde_json::from_str(&json).unwrap();
        // The top-level keys appear in this order, each at two spaces of indent.
        let keys: Vec<&str> = json
            .lines()
            .filter_map(|l| l.strip_prefix("  \"")?.split('"').next())
            .collect();
        assert_eq!(
            keys,
            [
                "source",
                "final_url",
                "status",
                "redirects",
                "content_type",
                "title",
                "description",
                "canonical",
                "open_graph",
                "twitter",
                "preview",
                "warnings"
            ]
        );
        assert_eq!(root["final_url"], "https://acme.example/rockets");
        assert_eq!(root["status"], 200);
        assert_eq!(root["preview"]["card"], "summary_large_image");
        assert_eq!(root["open_graph"][0]["property"], "og:type");
        let file = render_json(&report(html_doc("<title>x</title>")));
        assert!(file.contains("\"final_url\": null"), "{file}");
        assert!(file.contains("\"redirects\": []"), "{file}");
    }

    #[test]
    fn the_json_error_names_the_source_and_the_reason() {
        let json = render_json_error("https://a.example/", "HTTP 404 from https://a.example/");
        let root: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            root,
            serde_json::json!({ "source": "https://a.example/", "error": "HTTP 404 from https://a.example/" })
        );
    }

    #[test]
    fn the_text_report_lists_every_section() {
        let text = render_text(&report(fetched(
            "full.html",
            "https://acme.example/rockets",
        )));
        assert!(text.starts_with("Link preview for https://acme.example/rockets\n\nFetched\n"));
        assert!(text.contains(
            "\n  Final URL     https://acme.example/rockets\n  Status        200\n  Redirects     none\n"
        ));
        assert!(text.contains("\nOpen Graph (9)\n  og:type          website\n"));
        assert!(text.contains("\nTwitter card (4)\n  twitter:card   summary_large_image\n"));
        assert!(text.contains("\nShare preview\n  Title         Acme Rockets\n"));
        assert!(text.ends_with("\nWarnings: none\n"));
        let bare = render_text(&report(html_doc("")));
        assert!(!bare.contains("Fetched"));
        assert!(bare.contains("\nOpen Graph: none\n"));
        assert!(bare.contains("\nWarnings (8)\n  - No <title>."));
    }

    #[test]
    fn the_text_report_for_a_local_file_matches_the_readme() {
        let r = report(Document {
            source: "fixtures/full.html".into(),
            html: read_fixture("full.html"),
            ..Document::default()
        });
        let expected = "\
Link preview for fixtures/full.html

Page
  Title         Acme Rockets – Launch faster
  Description   Acme builds reusable rockets for small teams. Book a launch in minutes.
  Canonical     https://acme.example/rockets

Open Graph (9)
  og:type          website
  og:site_name     Acme
  og:title         Acme Rockets
  og:description   Reusable rockets for small teams.
  og:url           https://acme.example/rockets
  og:image         https://acme.example/img/og-rockets.png
  og:image:width   1200
  og:image:height  630
  og:image:alt     A rocket lifting off at dawn

Twitter card (4)
  twitter:card   summary_large_image
  twitter:site   @acme
  twitter:title  Acme Rockets on X
  twitter:image  https://acme.example/img/x-rockets.png

Share preview
  Title         Acme Rockets
  Description   Reusable rockets for small teams.
  Image         https://acme.example/img/og-rockets.png
  URL           https://acme.example/rockets
  Site name     Acme
  Card type     summary_large_image

Warnings: none
";
        assert_eq!(render_text(&r), expected);
    }
}
