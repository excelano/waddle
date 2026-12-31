//! The language a caller says a document is in, which the model does not say.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::fmt;
use std::str::FromStr;

/// A language tag: a language, and the script and the region where given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Language {
    /// `fo:language` and its companions, for a `style:text-properties`.
    pub(crate) fn odf_attributes(&self) -> String {
        let script = self
            .script
            .as_ref()
            .map_or_else(String::new, |script| format!(" fo:script=\"{script}\""));
        format!(
            " fo:language=\"{}\"{script} fo:country=\"{}\"",
            self.language,
            self.region.as_deref().unwrap_or("none")
        )
    }

    /// The default style of one family, which says the language and no more.
    pub(crate) fn odf_default_style(&self, family: &str) -> String {
        format!(
            "<style:default-style style:family=\"{family}\"><style:text-properties{}/></style:default-style>",
            self.odf_attributes()
        )
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.language)?;
        for part in [&self.script, &self.region].into_iter().flatten() {
            write!(f, "-{part}")?;
        }
        Ok(())
    }
}

/// The error for text that is not a language tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotALanguage(pub String);

impl fmt::Display for NotALanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a language tag; expected one such as de, de-DE or zh-Hant-TW",
            self.0
        )
    }
}

impl std::error::Error for NotALanguage {}

impl FromStr for Language {
    type Err = NotALanguage;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let letters = |part: &str| part.bytes().all(|b| b.is_ascii_alphabetic());
        let mut parts = s.split('-').peekable();
        let language = parts
            .next()
            .filter(|part| matches!(part.len(), 2 | 3) && letters(part))
            .map(str::to_ascii_lowercase);
        let script = parts
            .next_if(|part| part.len() == 4 && letters(part))
            .map(|part| part[..1].to_ascii_uppercase() + &part[1..].to_ascii_lowercase());
        let region = parts
            .next_if(|part| {
                part.len() == 2 && letters(part)
                    || part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())
            })
            .map(str::to_ascii_uppercase);
        match (language, parts.next()) {
            (Some(language), None) => Ok(Self {
                language,
                script,
                region,
            }),
            _ => Err(NotALanguage(s.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_read_in_any_case_and_written_in_its_own() {
        for (given, written) in [
            ("de", "de"),
            ("DE-de", "de-DE"),
            ("zh-hant-tw", "zh-Hant-TW"),
            ("es-419", "es-419"),
        ] {
            assert_eq!(given.parse::<Language>().unwrap().to_string(), written);
        }
    }

    #[test]
    fn what_is_not_a_tag_is_refused_with_the_form() {
        for given in ["", "german", "de_DE", "de-", "de-DE-x", "d"] {
            let error = given.parse::<Language>().unwrap_err().to_string();
            assert!(error.contains("expected one such as de"), "{error}");
        }
    }
}
