//! Decodes HTML character references such as `&amp;`, `&#39;` and `&mdash;`, following the rules
//! browsers use: the longest named reference wins, legacy names may omit the `;`, and numeric
//! references that name no valid character become U+FFFD.

use crate::entities::{ENTITIES, MAX_NAME_LEN};

/// Where the text came from. Inside an attribute value, a legacy reference without `;` that is
/// followed by a letter, digit or `=` stays as written, so `?a=1&copy=2` keeps its `&copy`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Context {
    Text,
    Attribute,
}

/// `s` with every character reference decoded.
pub fn decode_entities(s: &str, context: Context) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut copied = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            i += 1;
            continue;
        }
        let decoded = if bytes.get(i + 1) == Some(&b'#') {
            numeric(bytes, i + 2)
        } else {
            named(bytes, i + 1, context)
        };
        match decoded {
            Some((text, end)) => {
                out.push_str(&s[copied..i]);
                out.push_str(&text);
                i = end;
                copied = end;
            }
            None => i += 1,
        }
    }
    out.push_str(&s[copied..]);
    out
}

/// A numeric reference whose digits start at `i`, and the offset just past it.
fn numeric(bytes: &[u8], i: usize) -> Option<(String, usize)> {
    let hex = matches!(bytes.get(i), Some(b'x' | b'X'));
    let start = if hex { i + 1 } else { i };
    let radix = if hex { 16 } else { 10 };
    let mut end = start;
    let mut value: u32 = 0;
    while let Some(d) = bytes.get(end).and_then(|&b| (b as char).to_digit(radix)) {
        // Saturate: anything past U+10FFFF is replaced anyway.
        value = value.saturating_mul(radix).saturating_add(d);
        end += 1;
    }
    if end == start {
        return None;
    }
    if bytes.get(end) == Some(&b';') {
        end += 1;
    }
    Some((code_point(value).to_string(), end))
}

/// The character a numeric reference names, as the HTML spec maps it.
fn code_point(value: u32) -> char {
    // Windows-1252 code points that pages often write as `&#128;` through `&#159;`.
    const C1: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let value = match value {
        0x80..=0x9F => C1[(value - 0x80) as usize],
        _ => value,
    };
    match value {
        0 => char::REPLACEMENT_CHARACTER,
        _ => char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER),
    }
}

/// The longest named reference whose name starts at `i`, and the offset just past it.
fn named(bytes: &[u8], i: usize, context: Context) -> Option<(String, usize)> {
    let mut end = i;
    while end < bytes.len() && end - i < MAX_NAME_LEN && bytes[end].is_ascii_alphanumeric() {
        end += 1;
    }
    if bytes.get(end) == Some(&b';') {
        end += 1;
    }
    // Names are ASCII, so every prefix is valid UTF-8.
    let candidate = std::str::from_utf8(&bytes[i..end]).ok()?;
    for len in (1..=candidate.len()).rev() {
        let name = &candidate[..len];
        let Ok(at) = ENTITIES.binary_search_by(|(n, _)| n.cmp(&name)) else {
            continue;
        };
        let after = i + len;
        if context == Context::Attribute && !name.ends_with(';') {
            let next = bytes.get(after);
            if next.is_some_and(|&b| b == b'=' || b.is_ascii_alphanumeric()) {
                return None;
            }
        }
        return Some((ENTITIES[at].1.to_string(), after));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> String {
        decode_entities(s, Context::Text)
    }

    #[test]
    fn named_and_numeric_references_decode() {
        assert_eq!(
            text("Tom &amp; Jerry&#39;s &quot;Show&quot;"),
            "Tom & Jerry's \"Show\""
        );
        assert_eq!(text("a &mdash; b &#x2014; c &#X2014; d"), "a — b — c — d");
        assert_eq!(text("&#x1F600;"), "😀");
    }

    #[test]
    fn legacy_names_without_semicolons_use_the_longest_match() {
        assert_eq!(text("&amp &copy 2026"), "& © 2026");
        assert_eq!(text("&notit;"), "¬it;");
        assert_eq!(text("&notin;"), "∉");
    }

    #[test]
    fn invalid_code_points_become_replacement_characters() {
        assert_eq!(
            text("&#0;&#xD800;&#1114112;&#99999999999;"),
            "\u{FFFD}".repeat(4)
        );
        assert_eq!(text("&#128;&#150;"), "€–");
    }

    #[test]
    fn unknown_or_empty_references_stay_as_written() {
        assert_eq!(
            text("&nosuch; & &; &# &#x; AT&T"),
            "&nosuch; & &; &# &#x; AT&T"
        );
    }

    #[test]
    fn attributes_keep_legacy_references_that_run_into_a_name() {
        let href = "/a?x=1&copy=2&amp;y&ampz&amp";
        assert_eq!(
            decode_entities(href, Context::Attribute),
            "/a?x=1&copy=2&y&ampz&"
        );
        assert_eq!(decode_entities(href, Context::Text), "/a?x=1©=2&y&z&");
    }
}
