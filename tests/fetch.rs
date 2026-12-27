//! Fetching against a local fixture HTTP server, and reading local files.

mod common;

use common::{fixture_path, Site};
use link_preview::{extract, fetch, read_source, report, Hop};

fn error_of(source: &str) -> String {
    match read_source(source) {
        Err(e) => e.0,
        Ok(_) => "no error".into(),
    }
}

#[test]
fn a_page_is_fetched_over_local_http() {
    let site = Site::start();
    let doc = fetch(&site.url("/page")).expect("page");
    assert_eq!(doc.status, Some(200));
    assert_eq!(doc.final_url, Some(site.url("/page")));
    assert!(doc.redirects.is_empty());
    assert_eq!(
        doc.content_type.as_deref(),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        extract(&doc.html).title.as_deref(),
        Some("Acme Rockets – Launch faster")
    );
}

#[test]
fn redirects_are_followed_and_every_hop_is_reported() {
    let site = Site::start();
    let doc = fetch(&site.url("/old")).expect("page");
    assert_eq!(doc.source, site.url("/old"));
    assert_eq!(doc.final_url, Some(site.url("/page")));
    assert_eq!(
        doc.redirects,
        [
            Hop {
                url: site.url("/old"),
                status: 301
            },
            Hop {
                url: site.url("/moved"),
                status: 302
            },
        ]
    );
    assert_eq!(doc.status, Some(200));
}

#[test]
fn a_redirect_loop_a_missing_location_and_too_many_hops_are_read_errors() {
    let site = Site::start();
    assert_eq!(
        error_of(&site.url("/loop")),
        format!("redirect loop at {}", site.url("/loop"))
    );
    assert_eq!(
        error_of(&site.url("/no-location")),
        format!(
            "HTTP 302 redirect from {} has no Location header",
            site.url("/no-location")
        )
    );
    assert_eq!(
        error_of(&site.url("/hop/0")),
        format!("more than 10 redirects, starting at {}", site.url("/hop/0"))
    );
}

#[test]
fn ten_redirects_are_allowed_and_eleven_are_not() {
    let site = Site::start();
    let ok = fetch(&site.url("/chain/10")).expect("ten hops succeed");
    assert_eq!(ok.redirects.len(), 10);
    assert_eq!(ok.final_url, Some(site.url("/chain/0")));
    assert_eq!(
        error_of(&site.url("/chain/11")),
        format!(
            "more than 10 redirects, starting at {}",
            site.url("/chain/11")
        )
    );
}

#[test]
fn an_error_status_and_a_non_html_response_are_read_errors() {
    let site = Site::start();
    assert_eq!(
        error_of(&site.url("/missing")),
        format!("HTTP 404 from {}", site.url("/missing"))
    );
    assert_eq!(
        error_of(&site.url("/data.json")),
        format!(
            "{} is not an HTML page (Content-Type: application/json)",
            site.url("/data.json")
        )
    );
}

#[test]
fn a_page_over_5_mib_is_refused() {
    let site = Site::start();
    assert_eq!(
        error_of(&site.url("/big")),
        format!(
            "cannot fetch {}: the page is larger than 5242880 bytes",
            site.url("/big")
        )
    );
}

#[test]
fn a_response_without_a_content_type_is_read_as_html() {
    let site = Site::start();
    let doc = fetch(&site.url("/no-type")).expect("page");
    assert_eq!(doc.content_type, None);
    assert_eq!(extract(&doc.html).title.as_deref(), Some("No Content-Type"));
}

#[test]
fn the_http_charset_is_reported_as_a_warning() {
    let site = Site::start();
    let r = report(fetch(&site.url("/latin1")).expect("page"));
    assert_eq!(
        r.warnings,
        ["The page is encoded as iso-8859-1. v1 reads text as UTF-8, so accented or non-Latin characters may be wrong."]
    );
}

#[test]
fn a_closed_port_is_a_read_error() {
    // Port 1 (tcpmux) is reserved and nothing listens on it here.
    let err = error_of("http://127.0.0.1:1/");
    assert!(
        err.starts_with("cannot fetch http://127.0.0.1:1/: could not connect"),
        "{err}"
    );
}

#[test]
fn an_invalid_url_is_a_read_error() {
    let err = error_of("http://exa mple.com/");
    assert!(
        err.starts_with("cannot fetch http://exa mple.com/: invalid URL"),
        "{err}"
    );
}

#[test]
fn a_local_file_is_read_without_the_network() {
    let path = fixture_path("full.html");
    let doc = read_source(&path).expect("file");
    assert_eq!(doc.source, path);
    assert_eq!(doc.final_url, None);
    assert_eq!(doc.status, None);
    assert!(doc.redirects.is_empty());
    assert_eq!(
        extract(&doc.html).canonical.as_deref(),
        Some("https://acme.example/rockets")
    );
    let prefixed = read_source(&format!("file://{}", fixture_path("bare.html"))).expect("file");
    assert!(prefixed.html.contains("no metadata"));
}

#[test]
fn a_missing_file_is_a_read_error_that_hints_at_urls() {
    let hint = "(to fetch a URL, start it with http:// or https://)";
    let err = error_of("example.com");
    assert!(err.starts_with("cannot read file example.com: "), "{err}");
    assert!(err.ends_with(hint), "{err}");
    assert!(error_of("www.example.com/pricing").ends_with(hint));
    for path in ["fixtures/nope", "nope.html", "./nope"] {
        let err = error_of(path);
        assert!(err.starts_with("cannot read file "), "{err}");
        assert!(!err.contains("to fetch a URL"), "{err}");
    }
}
