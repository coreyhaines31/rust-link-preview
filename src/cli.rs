//! The `link-preview` command: parses its arguments, reads the page and prints the report.

use std::io::Write;

use crate::fetch::read_source;
use crate::report::{render_json, render_json_error, render_text, report};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The page was read. Missing tags are warnings, not failures.
pub const EXIT_OK: u8 = 0;
/// The page could not be read.
pub const EXIT_UNREADABLE: u8 = 1;
/// The arguments were wrong.
pub const EXIT_USAGE: u8 = 2;

const USAGE: &str = "Usage: link-preview [--json] <URL|FILE>";

const HELP: &str = "\
link-preview reads a page's link preview tags. It never runs JavaScript.

Usage: link-preview [--json] <URL|FILE>

Arguments:
  <URL|FILE>     An http:// or https:// URL, or the path of a local HTML file

Options:
  --json         Print the report as JSON
  -h, --help     Print this help
  -V, --version  Print the version

Exit codes: 0 when the page was read, 1 when it could not be, 2 for a usage error.
";

/// What the arguments asked for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Preview { json: bool, source: String },
}

/// Parses `args` (without the program name), or explains what is wrong with them.
fn parse(args: &[String]) -> Result<Command, String> {
    let mut json = false;
    let mut source: Option<&String> = None;
    let mut only_positional = false;
    for arg in args {
        if !only_positional && arg.starts_with('-') && arg != "-" {
            match arg.as_str() {
                "--json" => json = true,
                "-h" | "--help" => return Ok(Command::Help),
                "-V" | "--version" => return Ok(Command::Version),
                "--" => only_positional = true,
                _ => return Err(format!("unknown option '{arg}'")),
            }
        } else if let Some(first) = source {
            return Err(format!("unexpected argument '{arg}' after '{first}'"));
        } else {
            source = Some(arg);
        }
    }
    match source {
        Some(source) => Ok(Command::Preview {
            json,
            source: source.clone(),
        }),
        None => Err("missing <URL|FILE>".into()),
    }
}

/// Runs the command with `args` (without the program name), writing the report to `out` and
/// messages to `err`, and returns its exit status: 0 when the page was read, 1 when it could not
/// be, 2 for a usage error.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (json, source) = match parse(args) {
        Ok(Command::Help) => return write_or_fail(out, HELP),
        Ok(Command::Version) => return write_or_fail(out, &format!("link-preview {VERSION}\n")),
        Ok(Command::Preview { json, source }) => (json, source),
        Err(message) => {
            let _ = write!(
                err,
                "link-preview: {message}\n{USAGE}\nRun 'link-preview --help' for more.\n"
            );
            return EXIT_USAGE;
        }
    };
    let doc = match read_source(&source) {
        Ok(doc) => doc,
        Err(e) => {
            if json {
                let _ = out.write_all(render_json_error(&source, &e.0).as_bytes());
            } else {
                let _ = writeln!(err, "link-preview: {e}");
            }
            return EXIT_UNREADABLE;
        }
    };
    let r = report(doc);
    let text = if json {
        render_json(&r)
    } else {
        render_text(&r)
    };
    write_or_fail(out, &text)
}

/// Writes `text` and returns 0, or 1 when the output is closed, as in `link-preview URL | head`.
/// A closed pipe is not worth a message.
fn write_or_fail(out: &mut dyn Write, text: &str) -> u8 {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => EXIT_OK,
        Err(_) => EXIT_UNREADABLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn preview(json: bool, source: &str) -> Result<Command, String> {
        Ok(Command::Preview {
            json,
            source: source.into(),
        })
    }

    #[test]
    fn flags_may_come_before_or_after_the_source() {
        assert_eq!(parse(&args(&["a.html"])), preview(false, "a.html"));
        assert_eq!(parse(&args(&["--json", "a.html"])), preview(true, "a.html"));
        assert_eq!(parse(&args(&["a.html", "--json"])), preview(true, "a.html"));
        assert_eq!(
            parse(&args(&["--", "-odd.html"])),
            preview(false, "-odd.html")
        );
    }

    #[test]
    fn help_and_version_win_over_other_arguments() {
        assert_eq!(parse(&args(&["--help", "--nope"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["a.html", "-V"])), Ok(Command::Version));
    }

    #[test]
    fn usage_errors_name_the_problem() {
        assert_eq!(parse(&args(&[])), Err("missing <URL|FILE>".into()));
        assert_eq!(parse(&args(&["--json"])), Err("missing <URL|FILE>".into()));
        assert_eq!(
            parse(&args(&["--nope", "a.html"])),
            Err("unknown option '--nope'".into())
        );
        assert_eq!(
            parse(&args(&["a.html", "b.html"])),
            Err("unexpected argument 'b.html' after 'a.html'".into())
        );
    }

    #[test]
    fn a_closed_output_exits_1_without_a_message() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let path = format!("{}/fixtures/full.html", env!("CARGO_MANIFEST_DIR"));
        let mut err = Vec::new();
        assert_eq!(run(&[path], &mut Closed, &mut err), EXIT_UNREADABLE);
        assert!(err.is_empty());
    }
}
