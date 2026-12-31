//! What a writer hands back: the package bytes and what it could not carry.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::fmt;

/// A written package and the warnings raised while writing it.
///
/// A warning is not a failure: the bytes are complete and the package opens.
/// A caller that wants none, such as the CLI under `--strict`, refuses a
/// non-empty list before writing the bytes anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub bytes: Vec<u8>,
    pub warnings: Vec<Warning>,
}

/// One node the target could not carry as it was, named by its variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// The variant name from [`crate::node::kind`], or `slide`,
    /// `page_header` or `page_footer`.
    pub node: &'static str,
    pub reason: Reason,
}

/// Why a node was dropped or degraded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The node sits on a content layer the target has no place for:
    /// `furniture`, `notes` or `invisible`.
    Layer(&'static str),
    /// The target has no construct for the node in this release.
    Unsupported,
    /// The node was written as a placeholder, such as a picture without bytes.
    Placeholder,
    /// A track was written without the audio or video its cues are timed to.
    Recording,
    /// The slide with this number has more on it than fits at the smallest
    /// text size.
    TooFull(usize),
    /// A picture in a PDF has no alt text.
    Undescribed,
    /// No font on the machine has this character, and a PDF shows a box.
    NoGlyph(char),
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reason {
            Reason::Layer(layer) => write!(f, "{}: dropped, on the {layer} layer", self.node),
            Reason::Unsupported => {
                write!(f, "{}: dropped, not supported by this target", self.node)
            }
            Reason::Placeholder => write!(f, "{}: written as a placeholder", self.node),
            Reason::Recording => write!(f, "{}: written without its recording", self.node),
            Reason::TooFull(number) => write!(
                f,
                "{} {number}: too full, its end runs off the bottom",
                self.node
            ),
            Reason::Undescribed => {
                write!(f, "{}: no alt text, so the PDF is not PDF/UA", self.node)
            }
            Reason::NoGlyph(character) => write!(
                f,
                "{}: no installed font has {character} (U+{:04X}), so the PDF is not PDF/UA",
                self.node, *character as u32
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_read_as_one_line() {
        let w = Warning {
            node: "picture",
            reason: Reason::Placeholder,
        };
        assert_eq!(w.to_string(), "picture: written as a placeholder");
        let w = Warning {
            node: "paragraph",
            reason: Reason::Layer("furniture"),
        };
        assert_eq!(w.to_string(), "paragraph: dropped, on the furniture layer");
    }
}
