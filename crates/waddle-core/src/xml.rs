//! Escaping for the XML the writers push as text.
//!
//! docling-core's own serialisers build their output as strings, and so do
//! these: the vocabulary of each package is fixed and small, and an escape
//! function is the whole of what a writer library would add.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

/// Escape character data.
pub fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escape an attribute value, for use inside double quotes.
pub fn attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(c),
        }
    }
    out
}

/// Character data with ODF's whitespace rules: a newline is a line
/// break, a tab is a tab, and a run of spaces, or any space at the start
/// of a line, is counted in `text:s` because the format collapses it
/// otherwise.
pub fn odf_text(out: &mut String, s: &str, at_start: &mut bool) {
    let mut spaces = 0usize;
    for c in s.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        odf_spaces(out, spaces, *at_start);
        spaces = 0;
        match c {
            '\n' => {
                out.push_str("<text:line-break/>");
                *at_start = true;
            }
            '\t' => {
                out.push_str("<text:tab/>");
                *at_start = false;
            }
            _ => {
                out.push_str(&text(&c.to_string()));
                *at_start = false;
            }
        }
    }
    odf_spaces(out, spaces, *at_start);
    if spaces > 0 {
        *at_start = false;
    }
}

fn odf_spaces(out: &mut String, count: usize, at_start: bool) {
    if count == 0 {
        return;
    }
    if at_start {
        out.push_str(&format!("<text:s text:c=\"{count}\"/>"));
    } else {
        out.push(' ');
        if count > 1 {
            out.push_str(&format!("<text:s text:c=\"{}\"/>", count - 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_what_xml_needs() {
        assert_eq!(text("a < b & c > d"), "a &lt; b &amp; c &gt; d");
        assert_eq!(attr("say \"hi\"\n"), "say &quot;hi&quot;&#10;");
    }
}
