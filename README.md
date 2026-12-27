# rust-link-preview

`link-preview` shows what a link will look like when someone shares it. Give it a URL or a local HTML file and it prints the page title, meta description, canonical URL, Open Graph tags and Twitter card tags. It also shows the share preview most apps will build from them and lists anything missing. It is one small native binary, and it never runs the page's JavaScript.

This is the Rust version of [blood-link-preview](https://github.com/coreyhaines31/blood-link-preview), with the same flags, report, JSON shape and exit codes. There is also a Go version, [`go-link-preview`](https://github.com/coreyhaines31/go-link-preview).

## Build

You need Rust 1.85 or newer and a C compiler (`cc`, `gcc` or `clang`), which the TLS library uses to build its cryptography.

```sh
git clone https://github.com/coreyhaines31/rust-link-preview
cd rust-link-preview
cargo test
cargo build --release
```

`cargo build --release` writes a single binary, `./target/release/link-preview`. To put it on your `PATH`, run `cargo install --path .`.

### Dependencies

The versions are pinned in `Cargo.lock`.

- [`ureq`](https://crates.io/crates/ureq): the HTTP/1.1 client, built with its `rustls` feature only. TLS uses [`rustls`](https://crates.io/crates/rustls) with `aws-lc-rs` for cryptography and the Mozilla root certificates from [`webpki-roots`](https://crates.io/crates/webpki-roots), so it doesn't depend on OpenSSL or the system certificate store.
- [`rustls`](https://crates.io/crates/rustls): already used by `ureq`; named directly only to recognize certificate errors.
- [`url`](https://crates.io/crates/url): resolves relative links and redirects the way browsers do.
- [`serde`](https://crates.io/crates/serde) and [`serde_json`](https://crates.io/crates/serde_json): the `--json` output.

The HTML scanner and the entity decoder use only `std`. The table of named character references in `src/entities.rs` is generated from the [WHATWG list](https://html.spec.whatwg.org/entities.json) and committed, so building needs no network beyond fetching crates.

## Run

```sh
link-preview https://example.com/pricing
link-preview --json https://example.com/pricing
link-preview path/to/page.html
link-preview --json path/to/page.html | jq .preview
```

The examples assume `link-preview` is on your `PATH`; otherwise run `./target/release/link-preview`. Flags may come before or after the source. `--help` prints usage and `--version` prints the version.

For a local file the report has no "Fetched" section, and relative URLs stay as written unless the page has an absolute `<base href>`. A `file://` prefix is accepted.

```text
$ link-preview fixtures/full.html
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
```

For a URL, a "Fetched" section comes first. It shows the final URL after redirects, the status code, each redirect hop with its status, and the `Content-Type`:

```text
$ link-preview http://127.0.0.1:8080/old
Link preview for http://127.0.0.1:8080/old

Fetched
  Final URL     http://127.0.0.1:8080/page
  Status        200
  Redirects     2
                1. 301 http://127.0.0.1:8080/old
                2. 302 http://127.0.0.1:8080/moved
  Content type  text/html; charset=utf-8

Page
  …
```

A page that can't be read prints one line to standard error:

```text
$ link-preview https://example.com/nope
link-preview: HTTP 404 from https://example.com/nope
$ link-preview example.com
link-preview: cannot read file example.com: not found (to fetch a URL, start it with http:// or https://)
```

### What it reads

- **Title:** the first `<title>`. Titles inside inline SVG or MathML are tooltips and are skipped.
- **Description:** the first `<meta name="description">`.
- **Canonical URL:** the first `<link rel="canonical">`, made absolute against the final URL and any `<base href>`.
- **Open Graph:** every `<meta property="og:…">` in document order, duplicates included, so all `og:image` tags appear.
- **Twitter card:** every `<meta name="twitter:…">` (or `property="twitter:…"`), in order.
- **Share preview:** for each field, the Open Graph tag, then the Twitter tag, then the plain HTML value. For example, the title is `og:title`, else `twitter:title`, else `<title>`. Image and URL fields are made absolute. Each app has its own rules, so treat this as the most likely result, not a guarantee.
- **Warnings:** missing title, description, canonical, `og:title`, `og:description`, `og:image`, `og:url` or `twitter:card`; a relative `og:image`; a title over 60 characters or a description over 160; a redirect from `https://` to `http://`; a declared charset other than UTF-8.

Comments and the contents of `<script>`, `<style>`, `<template>`, `<textarea>` and similar elements are skipped. A tag that only exists after JavaScript runs is not found, which matches what most link-preview crawlers see. Character references such as `&amp;`, `&#39;` and `&mdash;` are decoded with the same rules browsers use, whitespace is collapsed, and control characters become spaces so a page can't send escape codes to your terminal.

### JSON

`--json` prints the same report. Missing values are `null`, and lists are always present:

```json
{
  "source": "https://example.com/old",
  "final_url": "https://example.com/new",
  "status": 200,
  "redirects": [{ "url": "https://example.com/old", "status": 301 }],
  "content_type": "text/html; charset=utf-8",
  "title": "…",
  "description": "…",
  "canonical": "…",
  "open_graph": [{ "property": "og:title", "content": "…" }],
  "twitter": [{ "property": "twitter:card", "content": "summary_large_image" }],
  "preview": { "title": "…", "description": "…", "image": "…", "url": "…", "site_name": "…", "card": "…" },
  "warnings": ["…"]
}
```

For a local file, `final_url`, `status` and `content_type` are `null` and `redirects` is `[]`. When the page can't be read, `--json` prints `{ "source": "…", "error": "…" }` to standard output and the command still exits 1.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | The page was read. Missing tags are warnings, not failures. |
| 1 | The page could not be read: a network or TLS error, a status outside 200–299, a redirect loop, more than 10 redirects, a response that isn't HTML, a page over 5 MiB, or a file that can't be opened. |
| 2 | Usage error, such as a missing argument, a second source or an unknown flag. |

## Tests

`cargo test` runs 54 tests. None of them use the public internet:

- Unit tests in `src/` read the HTML fixtures in [`fixtures/`](fixtures/), which cover a complete page, a page with no metadata, relative URLs with `<base href>`, and a page full of traps such as tags in comments, scripts, templates and SVG. They also cover entity decoding, the share preview fallbacks, every warning, both output formats and argument parsing.
- Integration tests in `tests/` start a small HTTP server on a random `127.0.0.1` port. It serves the fixture page, redirect chains, a redirect loop, a 404, a JSON response, a page over 5 MiB and a page in another charset. `tests/fetch.rs` fetches from it through the library, and `tests/cli.rs` runs the built `link-preview` binary against it and against local files, checking its output and exit codes.

[CI](.github/workflows/ci.yml) runs `cargo test`, `cargo clippy --all-targets` and `cargo build --release` on stable Rust, runs the binary on the fixtures, and runs the tests again on Rust 1.85.

## Limits of v1

- **No JavaScript.** Pages that add their tags in the browser, as some single-page apps do, show up without them.
- **UTF-8 only.** Pages in other encodings are read as UTF-8, invalid bytes become `�`, and the report warns about it.
- **GET over HTTP/1.1, one request per hop.** There are no cookies, no logins, no custom headers and no retries. Each request, including its body, times out after 60 seconds. `<meta http-equiv="refresh">` redirects are not followed.
- **No proxies.** `HTTP_PROXY` and similar variables are ignored, so the request always goes straight to the page.
- **Reads, doesn't judge images.** It doesn't download `og:image` to check its size or whether it loads.
- **Local and private addresses are allowed**, along with plain `http://`, because you run this against pages you choose, including your own staging server. Don't expose it as a service that fetches URLs for other people.
- **No compression.** It doesn't ask servers for compressed responses, so pages download uncompressed, up to 5 MiB.

There are no accounts, no hosted service, no analytics and no tracking: the only network request is the one to the page you name, sent with the user agent `rust-link-preview/0.1`.

## Related

For marketing work beyond link previews, [Marketing Skills](https://marketing-skills.com) by Corey Haines is an open library of skills that AI agents load for SEO, copywriting, conversion and other marketing tasks. [Magister](https://magistermarketing.com/) is a marketing agent platform.

## Other Rust primitives

Other small open-source tools in the same set of Rust primitives:

- [rust-analytics](https://github.com/coreyhaines31/rust-analytics): a small self-hosted collector for pageviews and custom events
- [rust-seo-crawler](https://github.com/coreyhaines31/rust-seo-crawler): crawls a site and reports SEO problems
- [rust-forms](https://github.com/coreyhaines31/rust-forms): a single-binary endpoint that stores HTML form submissions
- [rust-links](https://github.com/coreyhaines31/rust-links): a short-link and UTM redirector with click reports
- [rust-email-verifier](https://github.com/coreyhaines31/rust-email-verifier): checks whether an email address can receive mail
- [rust-sitemap](https://github.com/coreyhaines31/rust-sitemap): checks sitemaps and robots.txt, and generates sitemaps
- [rust-structured-data](https://github.com/coreyhaines31/rust-structured-data): checks a page's JSON-LD structured data
- [rust-og-image](https://github.com/coreyhaines31/rust-og-image): writes 1200x630 Open Graph PNG images
- [rust-uptime](https://github.com/coreyhaines31/rust-uptime): checks a site's status, response time, and TLS certificate expiry
- [rust-webhooks](https://github.com/coreyhaines31/rust-webhooks): stores incoming webhooks and forwards them with retries
- [rust-invoice](https://github.com/coreyhaines31/rust-invoice): renders an invoice PDF from JSON
- [rust-email-auth](https://github.com/coreyhaines31/rust-email-auth): checks a domain's SPF, DMARC, and DKIM records
- [rust-llms-txt](https://github.com/coreyhaines31/rust-llms-txt): checks that a site's llms.txt exists and has the usual shape

## License

[MIT](LICENSE)
