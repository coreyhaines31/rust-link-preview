//! Reads a page's preview metadata from its HTML without running any script.
//!
//! The scanner walks the markup once, front to back. It reads `<title>`, `<meta>`, `<link>` and
//! `<base>` tags, skips comments and the contents of raw-text elements such as `<script>` and
//! `<style>`, and ignores `<title>` elements inside inline SVG or MathML. It is not a full HTML5
//! tree builder: it reads tags wherever they appear, which is also what link-preview crawlers do.

use serde::Serialize;

use crate::decode::{decode_entities, Context};

/// One Open Graph or Twitter card tag, in document order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub property: String,
    pub content: String,
}

/// The metadata a page declares in its markup, with entities decoded and whitespace collapsed.
/// URLs are kept as written; the report makes them absolute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub title: Option<String>,
    pub description: Option<String>,
    pub canonical: Option<String>,
    /// The first `<base href>`, which relative URLs on the page resolve against.
    pub base: Option<String>,
    /// The charset from `<meta charset>` or `<meta http-equiv="content-type">`, lowercased.
    pub charset: Option<String>,
    pub open_graph: Vec<Tag>,
    pub twitter: Vec<Tag>,
}

/// A start tag: its lowercased name, its attributes and the offset just past its `>`.
struct StartTag {
    name: String,
    /// Names are lowercased; values are as written.
    attrs: Vec<(String, String)>,
    end: usize,
    self_closing: bool,
}

impl StartTag {
    /// The value of attribute `name`, entity-decoded, if the tag has it.
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| decode_entities(v, Context::Attribute))
    }
}

/// Whether `name` is an element whose contents are text, not markup, so a `<meta>` inside it is
/// not a tag. `<template>` is markup, but it is never rendered, so it is skipped the same way.
fn is_raw_text(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "textarea"
            | "title"
            | "iframe"
            | "noembed"
            | "noframes"
            | "xmp"
            | "template"
    )
}

/// Extracts the preview metadata from `doc`.
pub fn extract(doc: &str) -> Page {
    let bytes = doc.as_bytes();
    let lower = doc.to_ascii_lowercase();
    let lower = lower.as_bytes();
    let n = bytes.len();
    let mut page = Page::default();
    // Depth inside <svg> or <math>, where <title> is a tooltip, not the page title.
    let mut foreign: usize = 0;
    let mut i = 0;
    while i < n {
        if bytes[i] != b'<' || i + 1 >= n {
            i += 1;
            continue;
        }
        let next = bytes[i + 1];
        if lower[i..].starts_with(b"<!--") {
            i = after(lower, b"-->", i + 4);
        } else if next == b'!' || next == b'?' {
            i = after(lower, b">", i + 2);
        } else if next == b'/' {
            let name_end = name_end_at(lower, i + 2);
            let name = &lower[i + 2..name_end];
            if (name == b"svg" || name == b"math") && foreign > 0 {
                foreign -= 1;
            }
            i = after(lower, b">", name_end);
        } else if next.is_ascii_alphabetic() {
            let tag = read_start_tag(bytes, lower, i);
            i = tag.end;
            if tag.name == "svg" || tag.name == "math" {
                if !tag.self_closing {
                    foreign += 1;
                }
            } else if is_raw_text(&tag.name) && !tag.self_closing {
                let close_tag = format!("</{}", tag.name);
                let close = find_from(lower, close_tag.as_bytes(), i).unwrap_or(n);
                if tag.name == "title" && foreign == 0 && page.title.is_none() {
                    let raw = String::from_utf8_lossy(&bytes[i..close]);
                    page.title = non_empty(clean_text(&decode_entities(&raw, Context::Text)));
                }
                i = after(lower, b">", close);
            } else if foreign == 0 {
                read_head_tag(&tag, &mut page);
            }
        } else {
            i += 1;
        }
    }
    page
}

/// Records what a `<meta>`, `<link>` or `<base>` tag says about the page.
fn read_head_tag(tag: &StartTag, page: &mut Page) {
    match tag.name.as_str() {
        "meta" => {
            if let Some(cs) = tag.attr("charset") {
                if page.charset.is_none() {
                    page.charset = non_empty(cs.trim().to_ascii_lowercase());
                }
            }
            let equiv = tag.attr("http-equiv").unwrap_or_default();
            let Some(raw) = tag.attr("content") else {
                return;
            };
            let content = clean_text(&raw);
            if equiv.trim().eq_ignore_ascii_case("content-type") && page.charset.is_none() {
                page.charset = charset_of(&content);
                return;
            }
            let key = tag
                .attr("property")
                .or_else(|| tag.attr("name"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if key.starts_with("og:") {
                page.open_graph.push(Tag {
                    property: key,
                    content,
                });
            } else if key.starts_with("twitter:") {
                page.twitter.push(Tag {
                    property: key,
                    content,
                });
            } else if key == "description" && page.description.is_none() {
                page.description = non_empty(content);
            }
        }
        "link" => {
            let rel = tag.attr("rel").unwrap_or_default().to_ascii_lowercase();
            if page.canonical.is_none() && rel.split_ascii_whitespace().any(|t| t == "canonical") {
                if let Some(href) = tag.attr("href") {
                    page.canonical = non_empty(clean_text(&href));
                }
            }
        }
        "base" if page.base.is_none() => {
            if let Some(href) = tag.attr("href") {
                page.base = non_empty(clean_text(&href));
            }
        }
        _ => {}
    }
}

/// The charset named in a `Content-Type` value such as `text/html; charset=UTF-8`, lowercased.
pub fn charset_of(content_type: &str) -> Option<String> {
    let lower = content_type.to_ascii_lowercase();
    let at = lower.find("charset=")?;
    let rest = lower[at + "charset=".len()..].trim();
    let end = rest
        .find(|c: char| c == ';' || c.is_ascii_whitespace())
        .unwrap_or(rest.len());
    non_empty(rest[..end].replace(['"', '\''], ""))
}

/// Reads the start tag whose `<` is at `i`. Quoted values may contain `>`.
fn read_start_tag(doc: &[u8], lower: &[u8], i: usize) -> StartTag {
    let n = doc.len();
    let name_end = name_end_at(lower, i + 1);
    let name = String::from_utf8_lossy(&lower[i + 1..name_end]).into_owned();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut j = name_end;
    let mut self_closing = false;
    loop {
        while j < n && (is_space(doc[j]) || doc[j] == b'/') {
            self_closing = doc[j] == b'/';
            j += 1;
        }
        if j >= n {
            return StartTag {
                name,
                attrs,
                end: n,
                self_closing,
            };
        }
        if doc[j] == b'>' {
            return StartTag {
                name,
                attrs,
                end: j + 1,
                self_closing,
            };
        }
        self_closing = false;
        let start = j;
        // A name may begin with `=`, so step over the first byte before looking for the end.
        j += 1;
        while j < n && !is_space(doc[j]) && !matches!(doc[j], b'=' | b'>' | b'/') {
            j += 1;
        }
        let attr_name = String::from_utf8_lossy(&lower[start..j]).into_owned();
        while j < n && is_space(doc[j]) {
            j += 1;
        }
        let mut value = String::new();
        if j < n && doc[j] == b'=' {
            j += 1;
            while j < n && is_space(doc[j]) {
                j += 1;
            }
            if j < n && (doc[j] == b'"' || doc[j] == b'\'') {
                let close = find_from(doc, &doc[j..j + 1], j + 1).unwrap_or(n);
                value = String::from_utf8_lossy(&doc[j + 1..close]).into_owned();
                j = (close + 1).min(n);
            } else {
                let vstart = j;
                while j < n && !is_space(doc[j]) && doc[j] != b'>' {
                    j += 1;
                }
                value = String::from_utf8_lossy(&doc[vstart..j]).into_owned();
            }
        }
        // The first of two attributes with the same name wins, as in browsers.
        if !attrs.iter().any(|(n, _)| *n == attr_name) {
            attrs.push((attr_name, value));
        }
    }
}

/// The offset where a tag name that starts at `i` ends.
fn name_end_at(s: &[u8], i: usize) -> usize {
    let mut j = i.min(s.len());
    while j < s.len() && !is_space(s[j]) && s[j] != b'/' && s[j] != b'>' {
        j += 1;
    }
    j
}

/// The offset of the next `needle` at or after `from`.
fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|at| from + at)
}

/// The offset just past the next `lit` at or after `from`, or the end of `s`.
fn after(s: &[u8], lit: &[u8], from: usize) -> usize {
    find_from(s, lit, from).map_or(s.len(), |at| at + lit.len())
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// `s` with every run of whitespace or control characters turned into one space, trimmed.
/// Control characters go too, so a page can't send escape sequences to a terminal.
pub fn clean_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        // ASCII whitespace is all at or below U+0020, and C0, DEL and C1 are all controls.
        if c == ' ' || c.is_control() {
            gap = !out.is_empty();
        } else {
            if gap {
                out.push(' ');
                gap = false;
            }
            out.push(c);
        }
    }
    out
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Page {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        extract(&std::fs::read_to_string(path).expect("fixture"))
    }

    fn tag(property: &str, content: &str) -> Tag {
        Tag {
            property: property.into(),
            content: content.into(),
        }
    }

    #[test]
    fn a_complete_page_yields_every_field_in_document_order() {
        let p = fixture("full.html");
        assert_eq!(p.title.as_deref(), Some("Acme Rockets – Launch faster"));
        assert_eq!(
            p.description.as_deref(),
            Some("Acme builds reusable rockets for small teams. Book a launch in minutes.")
        );
        assert_eq!(p.canonical.as_deref(), Some("https://acme.example/rockets"));
        assert_eq!(p.charset.as_deref(), Some("utf-8"));
        assert_eq!(p.base, None);
        assert_eq!(
            p.open_graph,
            [
                tag("og:type", "website"),
                tag("og:site_name", "Acme"),
                tag("og:title", "Acme Rockets"),
                tag("og:description", "Reusable rockets for small teams."),
                tag("og:url", "https://acme.example/rockets"),
                tag("og:image", "https://acme.example/img/og-rockets.png"),
                tag("og:image:width", "1200"),
                tag("og:image:height", "630"),
                tag("og:image:alt", "A rocket lifting off at dawn"),
            ]
        );
        assert_eq!(
            p.twitter,
            [
                tag("twitter:card", "summary_large_image"),
                tag("twitter:site", "@acme"),
                tag("twitter:title", "Acme Rockets on X"),
                tag("twitter:image", "https://acme.example/img/x-rockets.png"),
            ]
        );
    }

    #[test]
    fn comments_scripts_styles_templates_and_svg_titles_are_not_metadata() {
        let p = fixture("tricky.html");
        assert_eq!(p.title.as_deref(), Some("The real title — tricky"));
        assert_eq!(
            p.open_graph,
            [
                tag("og:title", "Tom & Jerry's \"Show\""),
                tag("og:description", "Single \"quoted\" > still inside"),
                tag("og:image", "Content before property"),
                tag("og:image", "https://cdn.example/second.png"),
                tag("og:locale", "en_US"),
            ]
        );
    }

    #[test]
    fn the_first_description_and_canonical_win_and_rel_is_a_token_list() {
        let p = fixture("tricky.html");
        assert_eq!(p.description.as_deref(), Some("Unquoted"));
        assert_eq!(p.canonical.as_deref(), Some("https://example.com/tricky"));
        assert_eq!(
            p.twitter,
            [
                tag("twitter:card", "summary"),
                tag("twitter:description", "Spread over lines")
            ]
        );
    }

    #[test]
    fn a_page_without_metadata_yields_nothing() {
        assert_eq!(fixture("bare.html"), Page::default());
    }

    #[test]
    fn base_relative_urls_and_a_legacy_charset_are_kept_as_written() {
        let p = fixture("relative.html");
        assert_eq!(p.base.as_deref(), Some("/blog/"));
        assert_eq!(p.canonical.as_deref(), Some("posts/hello?ref=nav"));
        assert_eq!(p.charset.as_deref(), Some("windows-1252"));
        assert_eq!(
            p.open_graph,
            [
                tag("og:image", "../img/cover.jpg"),
                tag("og:title", "Hello")
            ]
        );
    }

    #[test]
    fn unterminated_markup_ends_the_scan_without_panicking() {
        assert_eq!(
            extract("<title>Never closed"),
            Page {
                title: Some("Never closed".into()),
                ..Page::default()
            }
        );
        assert_eq!(
            extract("<meta property=\"og:title\" content=\"cut"),
            Page {
                open_graph: vec![tag("og:title", "cut")],
                ..Page::default()
            }
        );
        for doc in [
            "<!-- open comment <title>x</title>",
            "<",
            "</",
            "<meta",
            "<a b=",
            "<!",
        ] {
            assert_eq!(extract(doc), Page::default(), "{doc:?}");
        }
    }

    #[test]
    fn multibyte_text_next_to_markup_is_kept_whole() {
        let p = extract("<title>Café 🚀</title><meta name=description content=naïve>é<");
        assert_eq!(p.title.as_deref(), Some("Café 🚀"));
        assert_eq!(p.description.as_deref(), Some("naïve"));
    }

    #[test]
    fn charset_of_reads_a_content_type_value() {
        assert_eq!(
            charset_of("text/html; charset=UTF-8").as_deref(),
            Some("utf-8")
        );
        assert_eq!(
            charset_of("text/html;charset=\"ISO-8859-1\"; x=y").as_deref(),
            Some("iso-8859-1")
        );
        assert_eq!(charset_of("text/html"), None);
    }

    #[test]
    fn clean_text_collapses_whitespace_and_drops_control_characters() {
        assert_eq!(clean_text("  a \n\t b  "), "a b");
        assert_eq!(clean_text("red\x1b[31mtext"), "red [31mtext");
        assert_eq!(clean_text("c1\u{9b}31m"), "c1 31m");
        assert_eq!(clean_text(""), "");
    }
}
