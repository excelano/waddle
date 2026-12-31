//! The runs of a paragraph as `text:span` and `text:a` elements, for ODT and
//! ODP.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use crate::inline::{Position, Run, merge_adjacent, outside_links};
use crate::xml;

/// The font the span styles name for code, which the package declares.
pub const FONT_FACES: &str = r#"<office:font-face-decls>
<style:font-face style:name="Liberation Mono" svg:font-family="'Liberation Mono'" style:font-family-generic="modern" style:font-pitch="fixed"/>
</office:font-face-decls>
"#;

/// The formatting of a `text:span`, without the text. One automatic style
/// is declared per distinct value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    script: Position,
    code: bool,
}

impl Span {
    /// The span a run needs, or none for plain text.
    pub fn of(run: &Run) -> Option<Span> {
        let span = Span {
            bold: run.bold,
            italic: run.italic,
            underline: run.underline,
            strike: run.strike,
            script: run.script,
            code: run.code,
        };
        let plain = Span {
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            script: Position::Baseline,
            code: false,
        };
        (span != plain).then_some(span)
    }

    fn properties(&self) -> String {
        let mut p = String::new();
        if self.bold {
            p.push_str(r#" fo:font-weight="bold" style:font-weight-asian="bold" style:font-weight-complex="bold""#);
        }
        if self.italic {
            p.push_str(r#" fo:font-style="italic" style:font-style-asian="italic" style:font-style-complex="italic""#);
        }
        if self.underline {
            p.push_str(r#" style:text-underline-style="solid" style:text-underline-width="auto" style:text-underline-color="font-color""#);
        }
        if self.strike {
            p.push_str(
                r#" style:text-line-through-style="solid" style:text-line-through-type="single""#,
            );
        }
        match self.script {
            Position::Baseline => {}
            Position::Sub => p.push_str(r#" style:text-position="sub 58%""#),
            Position::Super => p.push_str(r#" style:text-position="super 58%""#),
        }
        if self.code {
            p.push_str(r#" style:font-name="Liberation Mono""#);
        }
        p
    }
}

/// The automatic styles of the spans written.
pub fn styles_xml(spans: &[Span]) -> String {
    let style = |(i, span): (usize, &Span)| {
        format!(
            "<style:style style:name=\"T{}\" style:family=\"text\"><style:text-properties{}/></style:style>\n",
            i + 1,
            span.properties()
        )
    };
    spans.iter().enumerate().map(style).collect()
}

/// The runs of a paragraph in ODT. Consecutive runs with the same link share
/// one `text:a`.
pub fn write(out: &mut String, spans: &mut Vec<Span>, runs: &[Run]) {
    let runs = merge_adjacent(outside_links(runs));
    let mut at_start = true;
    for linked in runs.chunk_by(|a, b| a.href == b.href) {
        let mut texts = String::new();
        for run in linked {
            texts.push_str(&spanned(spans, run, &text(run, &mut at_start)));
        }
        match &linked[0].href {
            Some(href) => out.push_str(&format!(
                "<text:a xlink:type=\"simple\" xlink:href=\"{}\" text:style-name=\"Internet_20_link\">{texts}</text:a>",
                xml::attr(href)
            )),
            None => out.push_str(&texts),
        }
    }
}

/// The runs of a paragraph on a slide. Each link is inside its span, because
/// LibreOffice shows none of the text of a span inside a link there.
pub fn write_on_slide(out: &mut String, spans: &mut Vec<Span>, runs: &[Run]) {
    let mut at_start = true;
    for run in merge_adjacent(outside_links(runs)) {
        let mut inside = text(&run, &mut at_start);
        if let Some(href) = &run.href {
            inside = format!(
                "<text:a xlink:href=\"{}\">{inside}</text:a>",
                xml::attr(href)
            );
        }
        out.push_str(&spanned(spans, &run, &inside));
    }
}

fn text(run: &Run, at_start: &mut bool) -> String {
    let mut text = String::new();
    xml::odf_text(&mut text, &run.text, at_start);
    text
}

/// `inside` in the span a run needs, if it needs one.
fn spanned(spans: &mut Vec<Span>, run: &Run, inside: &str) -> String {
    match Span::of(run) {
        Some(span) => format!(
            "<text:span text:style-name=\"{}\">{inside}</text:span>",
            name(spans, span)
        ),
        None => inside.to_string(),
    }
}

fn name(spans: &mut Vec<Span>, span: Span) -> String {
    let index = spans.iter().position(|s| *s == span).unwrap_or_else(|| {
        spans.push(span);
        spans.len() - 1
    });
    format!("T{}", index + 1)
}
