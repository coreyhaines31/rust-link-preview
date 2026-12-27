//! Loads the HTML for a URL or a local file. Nothing on the page is run: the body is only read.

use std::fmt;
use std::io::ErrorKind;
use std::time::Duration;

use serde::Serialize;
use url::Url;

/// One redirect that was followed: the URL that answered and its status code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hop {
    pub url: String,
    pub status: u16,
}

/// HTML and where it came from. URL-only fields are `None` for a local file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub source: String,
    pub final_url: Option<String>,
    pub status: Option<u16>,
    pub redirects: Vec<Hop>,
    pub content_type: Option<String>,
    pub html: String,
}

/// The page could not be read: a network or file error, a status outside 200 to 299, too many
/// redirects, or a response that is not HTML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError(pub String);

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadError {}

pub const MAX_REDIRECTS: usize = 10;
/// Pages larger than this are refused rather than cut, so the report never describes half a page.
pub const MAX_PAGE_BYTES: u64 = 5 * 1024 * 1024;
/// How long one request, including reading its body, may take.
pub const TIMEOUT: Duration = Duration::from_secs(60);
pub const USER_AGENT: &str =
    "rust-link-preview/0.1 (+https://github.com/coreyhaines31/rust-link-preview)";
const ACCEPT: &str = "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5";

/// Whether `source` names a URL rather than a file.
pub fn is_url(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Reads `source`: fetches it if it is an `http://` or `https://` URL, otherwise reads it as a
/// file path. A `file://` prefix is accepted for files.
pub fn read_source(source: &str) -> Result<Document, ReadError> {
    if is_url(source) {
        return fetch(source);
    }
    let path = source.strip_prefix("file://").unwrap_or(source);
    let bytes = std::fs::read(path).map_err(|e| {
        let hint = if looks_like_domain(source) {
            " (to fetch a URL, start it with http:// or https://)"
        } else {
            ""
        };
        ReadError(format!("cannot read file {path}: {}{hint}", io_reason(&e)))
    })?;
    Ok(Document {
        source: source.to_string(),
        html: String::from_utf8_lossy(&bytes).into_owned(),
        ..Document::default()
    })
}

/// A short reason for a file error, such as `not found`, without the OS error code.
fn io_reason(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "not found".into(),
        ErrorKind::PermissionDenied => "permission denied".into(),
        ErrorKind::IsADirectory => "is a directory".into(),
        _ => e.to_string(),
    }
}

/// Whether a source that is not a file looks like a URL without its scheme, such as
/// `example.com/pricing`: its first path segment has a dot and it does not name an HTML file.
fn looks_like_domain(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    let first = lower.split('/').next().unwrap_or("");
    let html_file = [".html", ".htm", ".xhtml"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    !lower.contains("://") && !html_file && first.contains('.') && !first.starts_with('.')
}

/// Fetches `url` with GET, following up to `MAX_REDIRECTS` redirects, and returns the final page.
pub fn fetch(url: &str) -> Result<Document, ReadError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        // Redirects are followed here, so each hop can be reported and loops caught.
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        // The only request goes to the page named, never to a proxy from the environment.
        .proxy(None)
        .build()
        .into();
    let mut current = url.to_string();
    let mut redirects: Vec<Hop> = Vec::new();
    loop {
        let target = Url::parse(&current)
            .map_err(|e| ReadError(format!("cannot fetch {current}: invalid URL ({e})")))?;
        let mut resp = agent
            .get(target.as_str())
            .header("User-Agent", USER_AGENT)
            .header("Accept", ACCEPT)
            .call()
            .map_err(|e| ReadError(describe(&current, &e)))?;
        let status = resp.status().as_u16();
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        };
        if is_redirect(status) {
            let Some(location) = header("location") else {
                return Err(ReadError(format!(
                    "HTTP {status} redirect from {current} has no Location header"
                )));
            };
            if redirects.len() >= MAX_REDIRECTS {
                return Err(ReadError(format!(
                    "more than {MAX_REDIRECTS} redirects, starting at {url}"
                )));
            }
            let next = target.join(location.trim()).map_err(|_| {
                ReadError(format!(
                    "redirect from {current} to an invalid URL: {location}"
                ))
            })?;
            let next = next.to_string();
            if next == current || redirects.iter().any(|h| h.url == next) {
                return Err(ReadError(format!("redirect loop at {next}")));
            }
            redirects.push(Hop {
                url: std::mem::replace(&mut current, next),
                status,
            });
            continue;
        }
        if !(200..=299).contains(&status) {
            return Err(ReadError(format!("HTTP {status} from {current}")));
        }
        let content_type = header("content-type");
        if let Some(ct) = &content_type {
            if !is_html_type(ct) {
                return Err(ReadError(format!(
                    "{current} is not an HTML page (Content-Type: {ct})"
                )));
            }
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(MAX_PAGE_BYTES)
            .read_to_vec()
            .map_err(|e| ReadError(describe(&current, &e)))?;
        return Ok(Document {
            source: url.to_string(),
            final_url: Some(current),
            status: Some(status),
            redirects,
            content_type,
            html: String::from_utf8_lossy(&body).into_owned(),
        });
    }
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Whether a Content-Type names HTML or XHTML. Some servers send a page as `text/plain`, but a
/// preview crawler would not read it either.
pub fn is_html_type(content_type: &str) -> bool {
    let media = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    media == "text/html" || media == "application/xhtml+xml" || media.is_empty()
}

/// A one-line description of a client failure.
fn describe(url: &str, e: &ureq::Error) -> String {
    let why = match e {
        ureq::Error::BodyExceedsLimit(max) => format!("the page is larger than {max} bytes"),
        ureq::Error::HostNotFound => format!("could not resolve {}", host_of(url)),
        ureq::Error::Timeout(phase) => format!("timed out ({phase})"),
        ureq::Error::BadUri(detail) => format!("invalid URL ({detail})"),
        ureq::Error::Tls(detail) => format!("TLS failed ({detail})"),
        ureq::Error::Rustls(detail) => format!("TLS failed ({detail})"),
        ureq::Error::ConnectionFailed => "could not connect".to_string(),
        ureq::Error::Io(io) if is_tls(io) => format!("TLS failed ({io})"),
        ureq::Error::Io(io) if !resolves(url) => {
            format!("could not resolve {} ({io})", host_of(url))
        }
        ureq::Error::Io(io) => match io.kind() {
            ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::AddrNotAvailable
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable => format!("could not connect ({io})"),
            ErrorKind::TimedOut => format!("timed out ({io})"),
            _ => format!("the connection failed ({io})"),
        },
        other => format!("the connection failed ({other})"),
    };
    format!("cannot fetch {url}: {why}")
}

/// Whether an I/O error carries a certificate or handshake error from the TLS layer.
fn is_tls(io: &std::io::Error) -> bool {
    io.get_ref()
        .is_some_and(|inner| inner.is::<rustls::Error>())
}

/// The host part of `url`, or `url` itself when it has none.
fn host_of(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| url.to_string())
}

/// Whether `url`'s host still has an address. A failed lookup reaches us as an I/O error of no
/// particular kind, so after a failure the lookup is repeated once to tell it apart.
fn resolves(url: &str) -> bool {
    use std::net::ToSocketAddrs;
    let Ok(u) = Url::parse(url) else { return true };
    match (u.host(), u.port_or_known_default()) {
        (Some(url::Host::Domain(host)), Some(port)) => (host, port).to_socket_addrs().is_ok(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_sources_are_urls() {
        assert!(is_url("https://example.com") && is_url("HTTP://example.com"));
        assert!(!is_url("example.com"));
        assert!(!is_url("file:///tmp/a.html"));
        assert!(!is_url("ftp://example.com"));
    }

    #[test]
    fn html_content_types_are_recognized() {
        assert!(is_html_type("text/html"));
        assert!(is_html_type("Text/HTML; charset=utf-8"));
        assert!(is_html_type("application/xhtml+xml"));
        assert!(!is_html_type("application/json"));
        assert!(!is_html_type("image/png"));
    }

    #[test]
    fn bare_domains_are_told_apart_from_file_paths() {
        assert!(looks_like_domain("example.com"));
        assert!(looks_like_domain("www.example.com/pricing"));
        assert!(!looks_like_domain("fixtures/nope"));
        assert!(!looks_like_domain("nope.html"));
        assert!(!looks_like_domain("./nope"));
    }
}
