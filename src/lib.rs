//! `link-preview` shows what a link will look like when someone shares it: the page title, meta
//! description, canonical URL, Open Graph and Twitter card tags, the share preview most apps build
//! from them, and anything missing. It never runs the page's JavaScript.

mod decode;
mod entities;
mod extract;

pub use decode::{decode_entities, Context};
pub use extract::{charset_of, clean_text, extract, Page, Tag};
