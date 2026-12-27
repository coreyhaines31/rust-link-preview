//! `link-preview` shows what a link will look like when someone shares it: the page title, meta
//! description, canonical URL, Open Graph and Twitter card tags, the share preview most apps build
//! from them, and anything missing. It never runs the page's JavaScript.

mod cli;
mod decode;
mod entities;
mod extract;
mod fetch;
mod report;

pub use cli::{run, EXIT_OK, EXIT_UNREADABLE, EXIT_USAGE, VERSION};
pub use decode::{decode_entities, Context};
pub use extract::{charset_of, clean_text, extract, Page, Tag};
pub use fetch::{
    fetch, is_html_type, is_url, read_source, Document, Hop, ReadError, MAX_PAGE_BYTES,
    MAX_REDIRECTS, TIMEOUT, USER_AGENT,
};
pub use report::{
    render_json, render_json_error, render_text, report, resolve_opt, Card, Report,
    DESCRIPTION_LIMIT, TITLE_LIMIT,
};
