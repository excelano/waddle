//! Every document of docling.rs's test corpus written as a PDF: the pages show
//! the words of the package that was laid out, but for those with a character
//! a warning says no font has, and veraPDF passes each PDF
//! that says it is PDF/UA. Skipped without the corpus or `pdftotext`, and
//! veraPDF is asked only where it is installed.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

#[allow(dead_code)]
#[path = "../../waddle-core/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{FORMATS, corpus, in_parallel, sources, unseen_words};
use docling::{DocumentConverter, SourceDocument};
use waddle_core::{Reason, Target, odp, odt};
use waddle_pdf::{Error, Options};

struct Written {
    pdf: PathBuf,
    says_pdf_ua: bool,
    problems: Vec<String>,
}

fn written(dir: &Path, format: &str, path: &Path) -> Option<Written> {
    let name = format!("{format}-{}", path.file_name()?.to_string_lossy());
    let source = SourceDocument::from_file(path).ok()?;
    let doc = DocumentConverter::new().convert(source).ok()?.document;
    let out = match waddle_pdf::write(&doc, &Options::default()) {
        Ok(out) => out,
        Err(Error::Empty) => return None,
        Err(e) => {
            return Some(Written {
                pdf: PathBuf::new(),
                says_pdf_ua: false,
                problems: vec![format!("{name}: {e}")],
            });
        }
    };
    let short = |reason: &Reason| matches!(reason, Reason::Undescribed | Reason::NoGlyph(_));
    let falls_short = out.warnings.iter().any(|w| short(&w.reason));
    let says_pdf_ua = out.bytes.windows(12).any(|w| w == b"pdfuaid:part");
    let mut problems = Vec::new();
    if says_pdf_ua == falls_short {
        problems.push(format!(
            "{name}: PDF/UA {says_pdf_ua}, with the warnings {:?}",
            out.warnings
        ));
    }
    let pdf = dir.join(format!("{name}.pdf"));
    std::fs::write(&pdf, &out.bytes).expect("temp PDF");
    let full = |reason: &Reason| matches!(reason, Reason::TooFull(_));
    if !out.warnings.iter().any(|w| full(&w.reason)) {
        let (target, package) = if odp::is_deck(&doc) {
            (Target::Odp, odp::write_for_layout(&doc))
        } else {
            (Target::Odt, odt::write(&doc))
        };
        let laid_out = dir.join(format!("{name}.{target}"));
        std::fs::write(&laid_out, package.expect("the package").bytes).expect("temp package");
        let warned = |c| {
            let mut warnings = out.warnings.iter();
            warnings.any(|w| matches!(w.reason, Reason::NoGlyph(g) if g == c))
        };
        let mut unseen = unseen_words(target, &laid_out, &pdf);
        unseen.retain(|word| !word.chars().any(warned));
        if !unseen.is_empty() {
            problems.push(format!(
                "{name}: {} words not shown: {:?}",
                unseen.len(),
                &unseen[..unseen.len().min(5)]
            ));
        }
    }
    Some(Written {
        pdf,
        says_pdf_ua,
        problems,
    })
}

#[test]
fn corpus_pdfs_show_everything_and_conform() {
    let Some(dirs) = corpus() else {
        eprintln!("no docling.rs corpus; skipping (WADDLE_CORPUS or ~/clones/docling.rs)");
        return;
    };
    if Command::new("pdftotext").arg("-v").output().is_err() {
        eprintln!("pdftotext not installed; skipping the PDFs of the corpus");
        return;
    }
    let dir = std::env::temp_dir().join(format!("waddle-pdfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let paths: Vec<(&str, PathBuf)> = FORMATS
        .iter()
        .flat_map(|&format| sources(&dirs, format).into_iter().map(move |p| (format, p)))
        .collect();
    let pdfs: Vec<Written> = in_parallel(&paths, |(format, path)| written(&dir, format, path))
        .into_iter()
        .flatten()
        .collect();
    let mut problems: Vec<String> = pdfs.iter().flat_map(|p| p.problems.clone()).collect();
    let claims: Vec<&PathBuf> = pdfs
        .iter()
        .filter(|p| p.says_pdf_ua)
        .map(|p| &p.pdf)
        .collect();
    match Command::new("verapdf")
        .args(["--flavour", "ua1", "--format", "text"])
        .args(&claims)
        .output()
    {
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stdout);
            let passed = said.lines().filter(|l| l.starts_with("PASS")).count();
            if passed != claims.len() {
                problems.push(format!("veraPDF passed {passed} of {}", claims.len()));
                problems.extend(
                    said.lines()
                        .filter(|l| !l.starts_with("PASS"))
                        .map(str::to_string),
                );
            }
        }
        Err(_) => eprintln!("veraPDF not installed; no PDF is checked against PDF/UA"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "{} PDFs, {} of them PDF/UA, {} problems",
        pdfs.len(),
        claims.len(),
        problems.len()
    );
    assert!(!pdfs.is_empty(), "docling read none of the corpus");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
