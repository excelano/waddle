//! What `--to` names: a package `waddle-core` writes, or a PDF.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::fmt;
use std::str::FromStr;

use waddle_core::Target;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Package(Target),
    Pdf,
}

impl fmt::Display for Format {
    /// The name, which is also the file extension.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Format::Package(target) => target.fmt(f),
            Format::Pdf => f.write_str("pdf"),
        }
    }
}

impl FromStr for Format {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("pdf") {
            return Ok(Format::Pdf);
        }
        s.parse().map(Format::Package).map_err(|_| {
            format!("unknown output format `{s}`; expected odt, docx, ods, odp, xlsx, pptx or pdf")
        })
    }
}
