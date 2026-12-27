//! A small fixture site on a loopback port, for tests that fetch over real HTTP. Nothing here
//! leaves the machine: the server listens on 127.0.0.1 only.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

/// The repository's `fixtures/` directory.
pub fn fixture_path(name: &str) -> String {
    format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// A running fixture site. Its thread ends with the test process.
pub struct Site {
    /// The site's address, such as `http://127.0.0.1:41234`.
    pub base: String,
}

impl Site {
    /// Starts a fresh site on a free port. It serves `fixtures/full.html` at `/page`, plus
    /// redirects and failure cases.
    pub fn start() -> Site {
        let page = std::fs::read_to_string(fixture_path("full.html")).expect("fixture");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("local address"));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let page = page.clone();
                thread::spawn(move || serve(stream, &page));
            }
        });
        Site { base }
    }

    /// `path` on this site.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// Answers one request on `stream`, then closes it.
fn serve(stream: TcpStream, page: &str) {
    let mut reader = BufReader::new(&stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    // Skip the headers; no route needs them.
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
        line.clear();
    }
    let path = request_line.split(' ').nth(1).unwrap_or("/");
    let html = "text/html; charset=utf-8";
    let (status, headers, body): (u16, Vec<(&str, String)>, String) = match path {
        "/page" => (200, vec![("Content-Type", html.into())], page.into()),
        // A relative redirect, then a relative path without a leading slash.
        "/old" => (301, vec![("Location", "/moved".into())], String::new()),
        "/moved" => (302, vec![("Location", "page".into())], String::new()),
        "/loop" => (302, vec![("Location", "/loop".into())], String::new()),
        "/missing" => (
            404,
            vec![("Content-Type", "text/html".into())],
            "<title>Not found</title>".into(),
        ),
        "/data.json" => (
            200,
            vec![("Content-Type", "application/json".into())],
            "{\"title\": \"not html\"}".into(),
        ),
        "/no-location" => (302, vec![], String::new()),
        "/no-type" => (200, vec![], "<title>No Content-Type</title>".into()),
        "/big" => (
            200,
            vec![("Content-Type", "text/html".into())],
            format!("<title>Big</title>{}", "x".repeat(5 * 1024 * 1024)),
        ),
        "/latin1" => (
            200,
            vec![("Content-Type", "text/html; charset=ISO-8859-1".into())],
            page.into(),
        ),
        // n redirects, then the page.
        _ if path.starts_with("/chain/") => match path["/chain/".len()..].parse::<u64>() {
            Ok(0) | Err(_) => (200, vec![("Content-Type", html.into())], page.into()),
            Ok(n) => (
                302,
                vec![("Location", format!("/chain/{}", n - 1))],
                String::new(),
            ),
        },
        _ if path.starts_with("/hop/") => {
            let n: u64 = path["/hop/".len()..].parse().unwrap_or(0);
            (
                307,
                vec![("Location", format!("/hop/{}", n + 1))],
                String::new(),
            )
        }
        "/bare" => (
            200,
            vec![("Content-Type", "text/html".into())],
            "<p>No metadata here.</p>".into(),
        ),
        _ => (
            404,
            vec![("Content-Type", "text/plain".into())],
            "not found".into(),
        ),
    };
    let mut response = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let mut stream = &stream;
    // The client may hang up early, as it does for a page that is too large.
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        307 => "Temporary Redirect",
        404 => "Not Found",
        _ => "Unknown",
    }
}
