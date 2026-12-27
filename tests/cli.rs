//! Runs the built `link-preview` binary end to end and checks its output and exit codes.

mod common;

use std::process::Command;

use common::Site;

/// What one run of the command printed and returned.
struct Run {
    code: i32,
    out: String,
    err: String,
}

/// Runs the binary with `args` from the repository root, so `fixtures/…` paths work.
fn run(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_link-preview"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run link-preview");
    Run {
        code: output.status.code().expect("exit code"),
        out: String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        err: String::from_utf8(output.stderr).expect("UTF-8 stderr"),
    }
}

#[test]
fn the_report_shows_the_final_url_and_each_redirect() {
    let site = Site::start();
    let base = &site.base;
    let r = run(&[&site.url("/old")]);
    assert_eq!((r.code, r.err.as_str()), (0, ""));
    assert!(r.out.starts_with(&format!("Link preview for {base}/old\n")));
    assert!(r.out.contains(&format!(
        "\n  Final URL     {base}/page\n  Status        200\n  Redirects     2\n"
    )));
    assert!(r.out.contains(&format!(
        "\n                1. 301 {base}/old\n                2. 302 {base}/moved\n"
    )));
    assert!(r
        .out
        .contains("\n  Content type  text/html; charset=utf-8\n"));
    assert!(r
        .out
        .contains("\n  Title         Acme Rockets – Launch faster\n"));
}

#[test]
fn json_prints_the_same_report_as_json() {
    let site = Site::start();
    let r = run(&["--json", &site.url("/page")]);
    assert_eq!((r.code, r.err.as_str()), (0, ""));
    let root: serde_json::Value = serde_json::from_str(&r.out).expect("JSON");
    assert_eq!(root["source"], site.url("/page"));
    assert_eq!(root["final_url"], site.url("/page"));
    assert_eq!(root["status"], 200);
    assert_eq!(root["redirects"], serde_json::json!([]));
    assert_eq!(
        root["preview"]["image"],
        "https://acme.example/img/og-rockets.png"
    );
    assert_eq!(root["twitter"][0]["content"], "summary_large_image");
    assert_eq!(root["warnings"], serde_json::json!([]));
}

#[test]
fn a_bare_page_exits_0_with_warnings() {
    let site = Site::start();
    let r = run(&[&site.url("/bare")]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("\nWarnings (8)\n  - No <title>."));
    assert!(r
        .out
        .contains(&format!("\n  URL           {}\n", site.url("/bare"))));
}

#[test]
fn an_unreadable_page_exits_1_with_the_reason() {
    let site = Site::start();
    let r = run(&[&site.url("/missing")]);
    assert_eq!((r.code, r.out.as_str()), (1, ""));
    assert_eq!(
        r.err,
        format!("link-preview: HTTP 404 from {}\n", site.url("/missing"))
    );
    let j = run(&["--json", &site.url("/data.json")]);
    assert_eq!((j.code, j.err.as_str()), (1, ""));
    let root: serde_json::Value = serde_json::from_str(&j.out).expect("JSON");
    assert_eq!(root["source"], site.url("/data.json"));
    assert!(root["error"]
        .as_str()
        .unwrap()
        .ends_with("is not an HTML page (Content-Type: application/json)"));
    assert_eq!(root.as_object().unwrap().len(), 2);
}

#[test]
fn a_redirect_loop_exits_1() {
    let site = Site::start();
    let r = run(&[&site.url("/loop")]);
    assert_eq!(r.code, 1);
    assert_eq!(
        r.err,
        format!("link-preview: redirect loop at {}\n", site.url("/loop"))
    );
}

#[test]
fn a_local_file_is_reported_without_a_fetched_section() {
    let r = run(&["fixtures/full.html"]);
    assert_eq!((r.code, r.err.as_str()), (0, ""));
    assert!(r
        .out
        .starts_with("Link preview for fixtures/full.html\n\nPage\n"));
    assert!(!r.out.contains("Fetched"));
    assert!(r.out.ends_with("\nWarnings: none\n"));
}

#[test]
fn a_missing_file_exits_1() {
    let r = run(&["fixtures/does-not-exist.html"]);
    assert_eq!((r.code, r.out.as_str()), (1, ""));
    assert!(
        r.err
            .starts_with("link-preview: cannot read file fixtures/does-not-exist.html: "),
        "{}",
        r.err
    );
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        &[][..],
        &["--nope", "fixtures/full.html"][..],
        &["a.html", "b.html"][..],
        &["--json"][..],
    ] {
        let r = run(args);
        assert_eq!(r.code, 2, "{args:?}");
        assert_eq!(r.out, "", "{args:?}");
        assert!(r.err.starts_with("link-preview: "), "{args:?}: {}", r.err);
        assert!(r.err.contains("Usage: link-preview [--json] <URL|FILE>"));
    }
}

#[test]
fn help_and_version_exit_0() {
    let help = run(&["--help"]);
    assert_eq!(help.code, 0);
    assert!(help.out.contains("Usage: link-preview [--json] <URL|FILE>"));
    assert!(help.out.contains("--json"));
    let version = run(&["--version"]);
    assert_eq!(version.code, 0);
    assert_eq!(
        version.out,
        format!("link-preview {}\n", env!("CARGO_PKG_VERSION"))
    );
}
