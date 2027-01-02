//! Inline runs: the formatted pieces of one paragraph, from wherever the
//! model kept them.
//!
//! A node that came through a reader with run support carries
//! [`InlineRun`]s. A node that came through the DocLang, JSON or Markdown
//! reader carries its formatting as Markdown markers inside the text, in
//! docling's dialect: `***`, `**`, `*`, `~~`, backticks, `[text](url)`,
//! with `_` escaped as `\_` and `&`, `<`, `>` as HTML entities. This module
//! turns either into one list of [`Run`]s, which is what a writer emits.
//!
//! docling-core's own scanner of that dialect keeps no link target and trims
//! every run, and a general Markdown parser would read block structure,
//! HTML and entities into text that is inline by definition. So this is a
//! scanner of the dialect and nothing more. An unmatched marker stays
//! literal, as it does in docling's.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::borrow::Cow;
use std::collections::HashSet;

use docling_core::tree::{TreeItem, TreeKind};
use docling_core::{DoclingDocument, InlineRun, Script, ScriptRun};

/// One run of text with one formatting.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub script: Position,
    pub code: bool,
    pub href: Option<String>,
}

/// Where a run sits relative to the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Baseline,
    Sub,
    Super,
}

impl Run {
    /// The same formatting with different text.
    fn with_text(&self, text: String) -> Run {
        Run {
            text,
            href: self.href.clone(),
            ..*self
        }
    }
}

/// One plain run.
pub fn plain(text: &str) -> Run {
    Run {
        text: text.to_string(),
        ..Run::default()
    }
}

/// The Pandoc identifier of a heading, numbered when another heading has it.
pub fn heading_identifier(runs: &[Run], taken: &mut HashSet<String>) -> String {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let base = docling_core::pandoc::auto_identifier(&text);
    let mut id = base.clone();
    let mut n = 0;
    while taken.contains(&id) {
        n += 1;
        id = format!("{base}-{n}");
    }
    taken.insert(id.clone());
    id
}

/// Adds a heading's identifier to the bookmarks waiting for it, unless one of
/// them is that identifier already, as in a document a reader gave it to.
pub fn add_heading_bookmark(runs: &[Run], taken: &mut HashSet<String>, waiting: &mut Vec<String>) {
    for id in waiting.iter() {
        taken.remove(id);
    }
    let id = heading_identifier(runs, taken);
    if !waiting.contains(&id) {
        waiting.push(id);
    }
    taken.extend(waiting.iter().cloned());
}

/// Whether the runs hold no visible text.
pub fn is_blank(runs: &[Run]) -> bool {
    runs.iter().all(|r| r.text.trim().is_empty())
}

/// Runs of spaces become one space. The readers return headings and list
/// items as flat Markdown with a space at every run boundary, so a second
/// trip would otherwise widen every gap.
pub fn collapse_spaces(runs: Vec<Run>) -> Vec<Run> {
    runs.into_iter()
        .map(|run| {
            let mut text = String::with_capacity(run.text.len());
            let mut last_space = false;
            for c in run.text.chars() {
                if c == ' ' {
                    if !last_space {
                        text.push(c);
                    }
                    last_space = true;
                } else {
                    text.push(c);
                    last_space = false;
                }
            }
            Run { text, ..run }
        })
        .collect()
}

/// Whitespace at either end of a linked run moved out of the link, as its
/// own plain run. Both readers trim a link at its edges, so a space kept
/// inside would be lost on the way back and the second trip would differ.
pub fn outside_links(runs: &[Run]) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        if run.href.is_none() {
            out.push(run.clone());
            continue;
        }
        let trimmed = run.text.trim();
        let lead = run.text.len() - run.text.trim_start().len();
        let trail = run.text.len() - run.text.trim_end().len();
        if lead > 0 {
            out.push(plain(&run.text[..lead]));
        }
        if !trimmed.is_empty() {
            out.push(Run {
                text: trimmed.to_string(),
                ..run.clone()
            });
        }
        if trail > 0 && !trimmed.is_empty() {
            out.push(plain(&run.text[run.text.len() - trail..]));
        }
    }
    out
}

/// Adjacent runs with the same formatting and link joined into one, so a
/// writer emits one element for them.
pub fn merge_adjacent(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for run in runs {
        match out.last_mut() {
            Some(last) if last.with_text(String::new()) == run.with_text(String::new()) => {
                last.text.push_str(&run.text);
            }
            _ => out.push(run),
        }
    }
    out
}

/// The runs of a node that carries them.
pub fn from_inline_runs(runs: &[InlineRun]) -> Vec<Run> {
    runs.iter()
        .map(|r| Run {
            text: r.text.clone(),
            bold: r.bold,
            italic: r.italic,
            underline: r.underline,
            strike: r.strike,
            script: position(r.script),
            code: r.code,
            href: r.hyperlink.clone(),
        })
        .collect()
}

/// The runs of a PDF item the script-position stage marked. Each run's
/// text is raw, spaces included, and its link covers that run alone.
pub fn from_script_runs(runs: &[ScriptRun]) -> Vec<Run> {
    runs.iter()
        .map(|r| Run {
            text: r.text.clone(),
            script: position(r.script),
            href: r.hyperlink.clone(),
            ..Run::default()
        })
        .collect()
}

fn position(script: Script) -> Position {
    match script {
        Script::Baseline => Position::Baseline,
        Script::Sub => Position::Sub,
        Script::Super => Position::Super,
    }
}

/// A standalone caption's runs: its own inline markup, under the caption's
/// hyperlink annotation. The annotation covers the whole caption, so it is
/// applied to every run that carries no link of its own — which is what
/// docling's Markdown renders as one link around the text.
pub fn caption_runs(text: &str, href: Option<&str>) -> Vec<Run> {
    let mut runs = from_markdown(text);
    if let Some(href) = href {
        for run in &mut runs {
            run.href.get_or_insert_with(|| href.to_string());
        }
    }
    runs
}

/// A text without what docling's Markdown shows in a picture's place, in a
/// table cell too. The same characters typed in a document are escaped.
fn without_picture_markers(text: &str) -> Cow<'_, str> {
    const MARKER: &str = "<!-- image -->";
    if text.contains(MARKER) {
        Cow::Owned(text.replace(MARKER, "").trim().to_string())
    } else {
        Cow::Borrowed(text)
    }
}

/// The runs of a text in docling's Markdown dialect.
pub fn from_markdown(text: &str) -> Vec<Run> {
    let chars: Vec<char> = without_picture_markers(text).chars().collect();
    let mut out = Vec::new();
    scan(&chars, &Run::default(), &mut out);
    out
}

/// What the item tree says about the document's Markdown and the Markdown
/// does not.
#[derive(Default)]
pub struct Dialect {
    /// The LaTeX of every formula in the text. A list item, a heading and a
    /// table cell have theirs as `$...$`, like a price.
    formulas: HashSet<String>,
    /// Whether docling put a space of its own between every two runs. The PPTX
    /// reader keeps the spaces of its runs and does not say so in the tree,
    /// and docling then joins them as if they had been trimmed.
    joined: bool,
}

impl Dialect {
    pub fn of(doc: &DoclingDocument) -> Dialect {
        let Some(tree) = doc.item_tree() else {
            return Dialect::default();
        };
        let text = |item: &TreeItem, wanted: &str| match &item.kind {
            TreeKind::Text { label, text, .. } if label == wanted => Some(text.clone()),
            _ => None,
        };
        let latex = tree.items.iter().filter_map(|item| text(item, "formula"));
        let latex = latex.map(|latex| latex.trim().to_string());
        let is_inline = |item: &&TreeItem| matches!(&item.kind, TreeKind::Group { label, .. } if label == "inline");
        let mut runs = tree.items.iter().filter(is_inline).flat_map(|group| {
            let children = group.children.iter().map(|&c| &tree.items[c]);
            children.filter_map(|item| match &item.kind {
                TreeKind::Text { text, .. } => Some(text),
                _ => None,
            })
        });
        Dialect {
            formulas: latex.filter(|latex| !latex.is_empty()).collect(),
            joined: !tree.inline_whitespace
                && crate::slides::is_deck(doc)
                && runs.any(|text| text.trim() != text),
        }
    }

    /// The runs of an inline group.
    pub fn group(&self, md_text: &str, runs: &[InlineRun]) -> Vec<Run> {
        from_group(md_text, runs, self.joined)
    }

    /// The runs of a list item, whose Markdown docling joins like a group's.
    pub fn item(&self, text: &str) -> Vec<Run> {
        let mut runs = self.markdown(text);
        if self.joined {
            for i in 1..runs.len() {
                if runs[i].text.starts_with(' ') {
                    runs[i].text.remove(0);
                } else if runs[i - 1].text.ends_with(' ') {
                    runs[i - 1].text.pop();
                }
            }
        }
        runs
    }

    /// The runs of a text in docling's Markdown dialect, its formulas without
    /// their dollar signs and not read as Markdown.
    pub fn markdown(&self, text: &str) -> Vec<Run> {
        let mut aside = String::new();
        let mut formulas = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            let (before, from) = rest.split_at(at);
            aside.push_str(before);
            let formula = ["$$", "$"].into_iter().find_map(|delimiter| {
                let (latex, after) = from.strip_prefix(delimiter)?.split_once(delimiter)?;
                self.formulas
                    .contains(latex.trim())
                    .then_some((latex, after))
            });
            if let Some((latex, after)) = formula {
                aside.push(VERBATIM);
                formulas.push(latex.trim());
                rest = after;
            } else {
                aside.push('$');
                rest = &from[1..];
            }
        }
        if formulas.is_empty() {
            return from_markdown(text);
        }
        aside.push_str(rest);
        let mut formulas = formulas.into_iter();
        let mut runs = from_markdown(&aside);
        for run in &mut runs {
            let mut parts = run.text.split(VERBATIM);
            let mut text = parts.next().unwrap_or_default().to_string();
            for part in parts {
                text.push_str(formulas.next().unwrap_or_default());
                text.push_str(part);
            }
            run.text = text;
        }
        runs
    }
}

/// Scan `chars` under the formatting `style`, appending runs to `out`.
/// Longest markers first, so `***` is not read as `**` and `*`. A marker
/// opens only against non-space and closes only after non-space, as in
/// CommonMark, so `2 * 3 ** 4` stays arithmetic.
fn scan(chars: &[char], style: &Run, out: &mut Vec<Run>) {
    let mut plain = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if escape_at(chars, i) {
            plain.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '&'
            && let Some((decoded, len)) = entity(&chars[i..])
        {
            plain.push(decoded);
            i += len;
            continue;
        }
        if let Some((marker, apply)) = marker_at(chars, i)
            && let Some(end) = closing(chars, i + marker.len(), marker)
        {
            flush(&mut plain, style, out);
            let inner = apply(style);
            scan(&chars[i + marker.len()..end], &inner, out);
            i = end + marker.len();
            continue;
        }
        if c == '`'
            && let Some(end) = find(chars, i + 1, &['`'])
        {
            flush(&mut plain, style, out);
            let code: String = chars[i + 1..end].iter().collect();
            out.push(Run {
                text: unescape_entities(&code).replace("\\_", "_"),
                code: true,
                ..style.with_text(String::new())
            });
            i = end + 1;
            continue;
        }
        // An image reference the reader left unresolved, which the readers
        // keep as paragraph text: kept as written rather than read as a `!`
        // before a link.
        if c == '!'
            && chars.get(i + 1) == Some(&'[')
            && let Some((_, dest_end)) = link_at(chars, i + 1)
        {
            plain.extend(&chars[i..=dest_end]);
            i = dest_end + 1;
            continue;
        }
        if c == '['
            && let Some((anchor_end, dest_end)) = link_at(chars, i)
        {
            flush(&mut plain, style, out);
            let uri: String = chars[anchor_end + 2..dest_end].iter().collect();
            let linked = Run {
                href: Some(decode_destination(&uri)),
                ..style.with_text(String::new())
            };
            scan(&chars[i + 1..anchor_end], &linked, out);
            i = dest_end + 1;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut plain, style, out);
}

/// Whether an escape starts at `i`. docling writes `\_` for every underscore,
/// in code spans too, and `\*` for the stars of a RIS document; it writes no
/// other, so any other backslash is the document's own.
fn escape_at(chars: &[char], i: usize) -> bool {
    chars[i] == '\\' && matches!(chars.get(i + 1), Some('_' | '*'))
}

/// The closing `marker` for one opened just before `from`: the content must
/// start and end with non-space and be non-empty.
fn closing(chars: &[char], from: usize, marker: &[char]) -> Option<usize> {
    if chars.get(from).is_none_or(|c| c.is_whitespace()) {
        return None;
    }
    let mut search = from;
    while let Some(end) = find(chars, search, marker) {
        if end > from && !chars[end - 1].is_whitespace() {
            return Some(end);
        }
        search = end + 1;
    }
    None
}

/// What an emphasis marker does to the run it encloses.
type Apply = fn(&Run) -> Run;

/// The emphasis marker starting at `i`, with what it does to a run.
fn marker_at(chars: &[char], i: usize) -> Option<(&'static [char], Apply)> {
    const BOLD_ITALIC: &[char] = &['*', '*', '*'];
    const BOLD: &[char] = &['*', '*'];
    const ITALIC: &[char] = &['*'];
    const STRIKE: &[char] = &['~', '~'];
    let starts = |m: &[char]| chars[i..].starts_with(m);
    if starts(BOLD_ITALIC) {
        Some((BOLD_ITALIC, |s| Run {
            bold: true,
            italic: true,
            ..s.with_text(String::new())
        }))
    } else if starts(BOLD) {
        Some((BOLD, |s| Run {
            bold: true,
            ..s.with_text(String::new())
        }))
    } else if starts(ITALIC) {
        Some((ITALIC, |s| Run {
            italic: true,
            ..s.with_text(String::new())
        }))
    } else if starts(STRIKE) {
        Some((STRIKE, |s| Run {
            strike: true,
            ..s.with_text(String::new())
        }))
    } else {
        None
    }
}

/// The position of `pat` at or after `from`.
fn find(chars: &[char], from: usize, pat: &[char]) -> Option<usize> {
    chars
        .get(from..)?
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| from + p)
}

/// A `[anchor](dest)` at `i`: the index of `]` and of the closing `)`.
/// Brackets inside the anchor and parentheses inside the destination
/// balance, as in CommonMark, so `[[ 1 ]](#note)` is one link whose text is
/// `[ 1 ]` and `[ [a](u) ]` is a link inside plain brackets.
fn link_at(chars: &[char], i: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut anchor_end = None;
    for (k, &c) in chars.iter().enumerate().skip(i + 1) {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => {
                anchor_end = Some(k);
                break;
            }
            ']' => depth -= 1,
            _ => {}
        }
    }
    let anchor_end = anchor_end?;
    if chars.get(anchor_end + 1) != Some(&'(') {
        return None;
    }
    let mut depth = 0usize;
    for (k, &c) in chars.iter().enumerate().skip(anchor_end + 2) {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some((anchor_end, k)),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn flush(plain: &mut String, style: &Run, out: &mut Vec<Run>) {
    if !plain.is_empty() {
        out.push(style.with_text(std::mem::take(plain)));
    }
}

/// Decode an HTML entity at the start of `chars`: the character and the
/// length consumed.
fn entity(chars: &[char]) -> Option<(char, usize)> {
    let semi = chars.iter().take(12).position(|&c| c == ';')?;
    let name: String = chars[1..semi].iter().collect();
    let decoded = match name.as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let code = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                name.strip_prefix('#')?.parse().ok()?
            };
            char::from_u32(code)?
        }
    };
    Some((decoded, semi + 1))
}

fn unescape_entities(s: &str) -> String {
    decode(s, false)
}

/// A link destination as the URI it means. docling writes one with its
/// entities and its Markdown escapes, `Albert\_Einstein` for
/// `Albert_Einstein`, and CommonMark decodes both there.
fn decode_destination(s: &str) -> String {
    decode(s, true)
}

fn decode(s: &str, backslashes: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if backslashes && escape_at(&chars, i) {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] == '&'
            && let Some((decoded, len)) = entity(&chars[i..])
        {
            out.push(decoded);
            i += len;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caption_annotation_covers_every_run_it_does_not_already_link() {
        let runs = caption_runs(
            "plain **bold** [own](https://b.org/)",
            Some("https://a.org/"),
        );
        let links: Vec<Option<&str>> = runs.iter().map(|r| r.href.as_deref()).collect();
        // The annotation reaches the plain and the bold run; the caption's own
        // link keeps its target rather than being overwritten by it.
        assert_eq!(
            links,
            vec![
                Some("https://a.org/"),
                Some("https://a.org/"),
                Some("https://a.org/"),
                Some("https://b.org/"),
            ]
        );
        // Without an annotation the text's own markup is all there is.
        assert_eq!(caption_runs("plain", None)[0].href, None);
    }

    fn plain(t: &str) -> Run {
        Run {
            text: t.into(),
            ..Default::default()
        }
    }

    #[test]
    fn markers_become_runs_and_spacing_survives() {
        let runs = from_markdown("Hello **bold** and *it* and ~~gone~~.");
        assert_eq!(
            runs,
            vec![
                plain("Hello "),
                Run {
                    bold: true,
                    ..plain("bold")
                },
                plain(" and "),
                Run {
                    italic: true,
                    ..plain("it")
                },
                plain(" and "),
                Run {
                    strike: true,
                    ..plain("gone")
                },
                plain("."),
            ]
        );
    }

    #[test]
    fn markers_nest() {
        let runs = from_markdown("***both*** and **bold *and italic* end**");
        assert_eq!(
            runs,
            vec![
                Run {
                    bold: true,
                    italic: true,
                    ..plain("both")
                },
                plain(" and "),
                Run {
                    bold: true,
                    ..plain("bold ")
                },
                Run {
                    bold: true,
                    italic: true,
                    ..plain("and italic")
                },
                Run {
                    bold: true,
                    ..plain(" end")
                },
            ]
        );
    }

    #[test]
    fn an_image_reference_is_its_text_and_a_link_beside_it_is_a_link() {
        let runs = from_markdown("![a *box*](img/x.png) and ![x] or [y](z)");
        assert_eq!(
            runs,
            vec![
                plain("![a *box*](img/x.png) and ![x] or "),
                Run {
                    href: Some("z".into()),
                    ..plain("y")
                },
            ]
        );
    }

    #[test]
    fn links_carry_their_target_and_may_be_formatted() {
        let runs = from_markdown("See [the **spec** (v1)](https://x.org/a_(b)) now");
        assert_eq!(
            runs,
            vec![
                plain("See "),
                Run {
                    href: Some("https://x.org/a_(b)".into()),
                    ..plain("the ")
                },
                Run {
                    href: Some("https://x.org/a_(b)".into()),
                    bold: true,
                    ..plain("spec")
                },
                Run {
                    href: Some("https://x.org/a_(b)".into()),
                    ..plain(" (v1)")
                },
                plain(" now"),
            ]
        );
    }

    #[test]
    fn a_backslash_docling_did_not_write_is_text() {
        for text in [
            r"C:\{temp\}",
            r"\\srv\share",
            r"repo\.git",
            r"\[x\]",
            r"\#1",
        ] {
            assert_eq!(from_markdown(text), vec![plain(text)]);
        }
    }

    #[test]
    fn a_link_survives_markdown_that_does_not_align() {
        let runs = [InlineRun {
            text: "*see* it".into(),
            hyperlink: Some("https://x.org/".into()),
            ..InlineRun::default()
        }];
        let merged = from_group("[*see* it](https://x.org/)", &runs, false);
        assert_eq!(merged[0].text, "*see* it");
        assert_eq!(merged[0].href.as_deref(), Some("https://x.org/"));
    }

    #[test]
    fn a_paragraph_break_between_trimmed_runs_stays_one() {
        let bold = InlineRun {
            text: "b".into(),
            bold: true,
            ..InlineRun::default()
        };
        let after = InlineRun {
            text: "after".into(),
            ..InlineRun::default()
        };
        for (markdown, gap) in [
            ("**b**\n\nafter", "\n\n"),
            ("**b**  \nafter", "\n"),
            ("**b**  after", " "),
        ] {
            let text: String = from_group(markdown, &[bold.clone(), after.clone()], false)
                .iter()
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(text, format!("b{gap}after"), "{markdown:?}");
        }
    }

    #[test]
    fn escapes_and_entities_decode_and_code_is_literal() {
        let runs = from_markdown(r"a\_b &amp; `x &lt; *y*` \*not bold\*");
        assert_eq!(
            runs,
            vec![
                plain("a_b & "),
                Run {
                    code: true,
                    ..plain("x < *y*")
                },
                plain(" *not bold*"),
            ]
        );
    }

    #[test]
    fn a_destination_is_decoded() {
        let runs = from_markdown("[edit](/w?title=Duck&amp;action=edit)");
        assert_eq!(runs[0].href.as_deref(), Some("/w?title=Duck&action=edit"));
    }

    /// Catches a destination written with its Markdown escapes still in it,
    /// which a reader returns percent-encoded as `Albert%5C_Einstein`.
    #[test]
    fn a_destination_drops_its_escapes() {
        let runs = from_markdown(r"[$$E=mc^2$$](https://en.wikipedia.org/wiki/Albert\_Einstein)");
        assert_eq!(
            runs[0].href.as_deref(),
            Some("https://en.wikipedia.org/wiki/Albert_Einstein")
        );
    }

    #[test]
    fn brackets_inside_an_anchor_balance() {
        let runs = from_markdown("see [[ 1 ]](#n) and [ [a](u) ]");
        let shape: Vec<(&str, Option<&str>)> = runs
            .iter()
            .map(|r| (r.text.as_str(), r.href.as_deref()))
            .collect();
        assert_eq!(
            shape,
            vec![
                ("see ", None),
                ("[ 1 ]", Some("#n")),
                (" and [ ", None),
                ("a", Some("u")),
                (" ]", None),
            ]
        );
    }

    #[test]
    fn unmatched_markers_stay_literal() {
        assert_eq!(from_markdown("2 * 3 ** 4"), vec![plain("2 * 3 ** 4")]);
        assert_eq!(from_markdown("a [b] (c)"), vec![plain("a [b] (c)")]);
        assert_eq!(from_markdown("**"), vec![plain("**")]);
        assert_eq!(from_markdown("a ** b**"), vec![plain("a ** b**")]);
    }

    #[test]
    fn inline_runs_convert_with_script() {
        let runs = from_inline_runs(&[InlineRun {
            text: "2".into(),
            script: Script::Super,
            ..Default::default()
        }]);
        assert_eq!(
            runs,
            vec![Run {
                script: Position::Super,
                ..plain("2")
            }]
        );
    }
}

/// The runs of a node that carries both structured runs and the Markdown
/// text docling built from them.
///
/// The runs are the text: exact characters and the underline and script
/// that have no Markdown marker. The Markdown is where the hyperlinks of
/// every reader are, since only some put them on the runs, and where the
/// spacing between runs is when a reader trims its runs: the DOCX reader hands back `Some`,
/// `italic`, `bold` and the Markdown `Some *italic* **bold**`, while the ODF
/// reader keeps `Some `, `italic`, ` bold`. The Markdown's own spacing is
/// docling's, with a space at every run boundary, so it is consulted only
/// for a paragraph whose runs have no edge whitespace at all. The two sides
/// are aligned character by character with whitespace set aside; link targets
/// are copied onto the runs, and between two trimmed runs goes what [`gap`]
/// makes of the Markdown's whitespace there, so a line or paragraph break
/// between runs stays one. A space between two links, or
/// between a link and plain text, is linked only when both sides are. A
/// formula, and code the Markdown has as written, are the same characters on
/// both sides, delimiters aside, so neither is read as Markdown. If the two
/// sides do not align, the runs are used as they are.
/// Of a `joined` group, one space between two runs is docling's.
fn from_group(md_text: &str, runs: &[InlineRun], joined: bool) -> Vec<Run> {
    let structured = from_inline_runs(runs);
    let (md_text, verbatim) = set_verbatim_aside(md_text, runs);
    let mut verbatim = verbatim.into_iter();
    let scanned = from_markdown(&md_text);
    // Each non-whitespace character of the Markdown: its link, and the
    // whitespace that follows it.
    let mut marks: Vec<(char, Option<&str>, String)> = Vec::new();
    for run in &scanned {
        for c in run.text.chars() {
            if c.is_whitespace() {
                if let Some(last) = marks.last_mut() {
                    last.2.push(c);
                }
            } else {
                let set_aside = (c == VERBATIM).then(|| verbatim.next()).flatten();
                let mut own = [0; 4];
                let text = set_aside.unwrap_or_else(|| c.encode_utf8(&mut own));
                marks.extend(
                    text.chars()
                        .filter(|c| !c.is_whitespace())
                        .map(|c| (c, run.href.as_deref(), String::new())),
                );
            }
        }
    }
    let aligned = structured
        .iter()
        .flat_map(|r| r.text.chars().filter(|c| !c.is_whitespace()))
        .eq(marks.iter().map(|mark| mark.0));
    if !aligned {
        return structured;
    }
    // A reader that keeps spacing in its runs leaves whitespace at some
    // run's edge; one that trims them never does. Only the second needs
    // spaces put back, and only where the Markdown has one.
    let trimmed = structured.len() > 1
        && structured.iter().all(|r| {
            !r.text.starts_with(char::is_whitespace) && !r.text.ends_with(char::is_whitespace)
        });
    let mut out: Vec<Run> = Vec::new();
    let mut at = 0;
    // The link of the previous character, across run boundaries.
    let mut prev: Option<&str> = None;
    for run in structured {
        let gap = (trimmed && at > 0 && !run.text.starts_with(char::is_whitespace))
            .then(|| {
                let space = marks[at - 1].2.as_str();
                gap(if joined {
                    space.strip_prefix(' ').unwrap_or(space)
                } else {
                    space
                })
            })
            .flatten()
            .filter(|_| {
                out.last()
                    .is_some_and(|last: &Run| !last.text.ends_with(char::is_whitespace))
            });
        if let Some(gap) = gap {
            let next = marks.get(at).and_then(|mark| mark.1);
            let href = if prev == next { prev } else { None };
            out.push(Run {
                href: href.map(str::to_string),
                ..Run::default()
            });
            out.last_mut().expect("just pushed").text.push_str(&gap);
        }
        let mut piece = String::new();
        let mut current: Option<Option<&str>> = None;
        for c in run.text.chars() {
            let href = if c.is_whitespace() {
                let next = marks.get(at).and_then(|mark| mark.1);
                if prev == next { prev } else { None }
            } else {
                at += 1;
                marks[at - 1].1
            };
            if current.is_some_and(|cur| cur != href) {
                push_piece(&mut out, &run, &mut piece, current.flatten());
            }
            current = Some(href);
            prev = href;
            piece.push(c);
        }
        push_piece(&mut out, &run, &mut piece, current.flatten());
    }
    out
}

/// Stands for a verbatim run in the Markdown: a noncharacter, which no text
/// has.
const VERBATIM: char = '\u{FFFF}';

/// The Markdown with [`VERBATIM`] for each formula it has as `$...$` and each
/// code run it has between backticks, and the text of those runs.
fn set_verbatim_aside<'a>(md_text: &str, runs: &'a [InlineRun]) -> (String, Vec<&'a str>) {
    let mut out = String::new();
    let mut verbatim = Vec::new();
    let mut rest = md_text;
    for run in runs.iter().filter(|run| run.formula || run.code) {
        let text = run.text.trim();
        let delimiter = if run.formula { '$' } else { '`' };
        if let Some((before, after)) = rest.split_once(&format!("{delimiter}{text}{delimiter}")) {
            out.push_str(before);
            out.push(VERBATIM);
            verbatim.push(text);
            rest = after;
        }
    }
    out.push_str(rest);
    (out, verbatim)
}

/// What goes between two trimmed runs for the whitespace the Markdown has
/// there: its line breaks when it has any, else one space or tab.
fn gap(space: &str) -> Option<String> {
    match space.matches('\n').count() {
        0 => space.chars().next().map(String::from),
        breaks => Some("\n".repeat(breaks)),
    }
}

fn push_piece(out: &mut Vec<Run>, run: &Run, piece: &mut String, href: Option<&str>) {
    if piece.is_empty() {
        return;
    }
    out.push(Run {
        href: href.map(str::to_string),
        ..run.with_text(std::mem::take(piece))
    });
}

#[cfg(test)]
mod group_tests {
    use super::*;

    #[test]
    fn code_and_formulas_are_not_read_as_markdown() {
        let run = |text: &str, code, formula| InlineRun {
            text: text.into(),
            code,
            formula,
            ..Default::default()
        };
        let runs = [
            run("If", false, false),
            run("a &lt; *b*", true, false),
            run("then", false, false),
            run("x_{1}", false, true),
            run(".", false, false),
        ];
        let merged = from_group("If `a &lt; *b*` then $x_{1}$.", &runs, false);
        let text: String = merged.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "If a &lt; *b* then x_{1}.");
    }

    #[test]
    fn links_come_from_the_text_and_underline_from_the_runs() {
        let runs = vec![
            InlineRun {
                text: "See ".into(),
                ..Default::default()
            },
            InlineRun {
                text: "the spec".into(),
                underline: true,
                ..Default::default()
            },
            InlineRun {
                text: " now".into(),
                ..Default::default()
            },
        ];
        let merged = from_group("See [the spec](https://x.org/) now", &runs, false);
        assert_eq!(
            merged,
            vec![
                Run {
                    text: "See ".into(),
                    ..Default::default()
                },
                Run {
                    text: "the spec".into(),
                    underline: true,
                    href: Some("https://x.org/".into()),
                    ..Default::default()
                },
                Run {
                    text: " now".into(),
                    ..Default::default()
                },
            ]
        );
    }

    #[test]
    fn trimmed_runs_get_their_spaces_back_from_the_markdown() {
        let runs = vec![
            InlineRun {
                text: "Some".into(),
                ..Default::default()
            },
            InlineRun {
                text: "italic".into(),
                italic: true,
                ..Default::default()
            },
            InlineRun {
                text: "bold".into(),
                bold: true,
                ..Default::default()
            },
            InlineRun {
                text: "underline".into(),
                underline: true,
                ..Default::default()
            },
        ];
        let merged = from_group("Some *italic* **bold** underline", &runs, false);
        let text: String = merged.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "Some italic bold underline");
        assert_eq!(merged.len(), 7);
        assert!(merged[1].text == " " && !merged[1].italic);
    }

    #[test]
    fn misaligned_text_falls_back_to_the_runs() {
        let runs = vec![InlineRun {
            text: "other".into(),
            underline: true,
            ..Default::default()
        }];
        let merged = from_group("**bold**", &runs, false);
        assert_eq!(
            merged,
            vec![Run {
                text: "other".into(),
                underline: true,
                ..Default::default()
            }]
        );
    }

    #[test]
    fn a_space_inside_a_link_stays_linked_and_one_beside_it_does_not() {
        let runs = vec![
            InlineRun {
                text: "go ".into(),
                ..Default::default()
            },
            InlineRun {
                text: "there".into(),
                bold: true,
                ..Default::default()
            },
            InlineRun {
                text: " now ".into(),
                ..Default::default()
            },
        ];
        let merged = from_group("go [**there** now](u)", &runs, false);
        let shape: Vec<(&str, Option<&str>)> = merged
            .iter()
            .map(|r| (r.text.as_str(), r.href.as_deref()))
            .collect();
        assert_eq!(
            shape,
            vec![
                ("go ", None),
                ("there", Some("u")),
                (" now", Some("u")),
                (" ", None),
            ]
        );
    }
}
