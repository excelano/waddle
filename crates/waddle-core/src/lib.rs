//! waddle's core: office packages written from a docling `DoclingDocument`.
//!
//! A `DoclingDocument` in, the bytes of an OpenDocument or Office Open XML
//! package out. Nothing here reads a file, prints to a terminal or draws a
//! window; the command-line tool and any application are callers over this
//! crate. `DESIGN.md` in the repository is the reasoning.
//!
//! The only docling dependency is `docling-core`, the model crate. Each
//! writer names every variant of [`Node`] where it takes a node first, and
//! warns about one it does not know: what docling.rs adds is reported, never
//! dropped without a word.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

#![forbid(unsafe_code)]

pub mod docx;
mod error;
mod inline;
pub mod language;
mod list;
mod margin;
mod measure;
mod media;
pub mod node;
pub mod odp;
pub mod ods;
pub mod odt;
mod package;
pub mod pptx;
pub mod report;
pub mod sheet;
mod slides;
pub mod target;
pub mod xlsx;
mod xml;

/// The model crate, re-exported so a caller uses the version this crate
/// was built against.
pub use docling_core;
pub use docling_core::{DoclingDocument, Node};
pub use error::Error;
pub use language::Language;
pub use report::{Output, Reason, Warning};
pub use target::Target;

pub fn heading_identifier(
    markdown: &str,
    taken: &mut std::collections::HashSet<String>,
) -> Option<String> {
    let runs = inline::collapse_spaces(inline::from_markdown(markdown));
    (!inline::is_blank(&runs)).then(|| inline::heading_identifier(&runs, taken))
}
