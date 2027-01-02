//! What the corpus tests of the workspace share: the sources, the words of a
//! package, and the words its pages show.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use waddle_core::Target;

pub const FORMATS: &[&str] = &["md", "doc", "docx", "odf", "html", "pptx", "xlsx"];

/// How many documents, or LibreOffice instances, are worked on at a time.
const WORKERS: usize = 4;

/// Words that are on the page, with letters `pdftotext` returns in another
/// order than they are written in.
const REORDERED_IN_A_PDF: &[&str] = &["ماز\u{650}رونی", "کٲش\u{64f}ر", "မြနမာဘာသာ"];

/// A word with a character few fonts have, `U+20BB7`, which a page shows only
/// where one is installed.
const RARE_CHARACTER: &str = "𠮷野家";

/// The crate's own data directory, and the repository-root mirror beside it.
/// docling.rs 1.50 moved most sources out of the crate into a mirror at the
/// repository root, leaving a `mirror.txt` manifest in their place, so a
/// format's sources are now in either directory or both.
pub fn corpus() -> Option<(PathBuf, PathBuf)> {
    let dir = match std::env::var_os("WADDLE_CORPUS") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?)
            .join("clones/docling.rs/crates/docling/tests/data"),
    };
    if !dir.is_dir() {
        return None;
    }
    // <root>/crates/docling/tests/data upwards four is <root>.
    let mirror = dir
        .ancestors()
        .nth(4)
        .map_or_else(PathBuf::new, |root| root.join("tests").join("data"));
    Some((dir, mirror))
}

/// Every source a format has: the files the crate still carries itself, plus
/// the ones its `mirror.txt` names in the repository-root mirror. The
/// manifest is the authority rather than the mirror's directory listing,
/// because the mirror keeps a rendered `.pdf` beside each source and those
/// are not this suite's to read.
pub fn sources((dir, mirror): &(PathBuf, PathBuf), format: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join(format).join("sources"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    if let Ok(manifest) = std::fs::read_to_string(dir.join(format).join("mirror.txt")) {
        for name in manifest.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let path = mirror.join(format).join("sources").join(name);
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}

/// The letters and digits of a text, with docling's HTML entities decoded
/// first: what survives a trip is the words, not the markers, spacing or
/// escaping around them.
pub fn words(s: &str) -> String {
    spaced_words(s).replace(' ', "")
}

/// [`words`] with one space wherever the text has any.
pub fn spaced_words(s: &str) -> String {
    let kept: String = s
        .replace("[x]", "")
        .replace("[ ]", "")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Each job's result, in no order, with [`WORKERS`] jobs at a time.
pub fn in_parallel<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let take = || {
        std::iter::from_fn(|| jobs.get(next.fetch_add(1, Ordering::Relaxed)))
            .map(&work)
            .collect::<Vec<R>>()
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(take)).collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a check panicked"))
            .collect()
    })
}

pub fn pdf_text(path: &Path, mode: &str) -> String {
    let out = Command::new("pdftotext")
        .arg(mode)
        .arg(path)
        .arg("-")
        .output()
        .expect("pdftotext runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn part(package: &Path, name: &str) -> Option<String> {
    let file = std::fs::File::open(package).expect("the package");
    let mut archive = zip::ZipArchive::new(file).expect("a ZIP package");
    let mut xml = String::new();
    let mut part = archive.by_name(name).ok()?;
    part.read_to_string(&mut xml).expect("UTF-8");
    Some(xml)
}

/// The text a package has for its pages: no comment, no description of a
/// picture and no speaker notes.
pub fn text_of(target: Target, package: &Path) -> String {
    let xml = match target {
        Target::Docx => part(package, "word/document.xml").expect("the document"),
        Target::Pptx => (1..)
            .map_while(|n| part(package, &format!("ppt/slides/slide{n}.xml")))
            .collect(),
        _ => part(package, "content.xml").expect("the content"),
    };
    let mut text = String::new();
    let mut unseen: Option<&str> = None;
    for piece in xml.split('<').skip(1) {
        let (tag, after) = piece.split_once('>').unwrap_or((piece, ""));
        let name = tag.split([' ', '/']).find(|n| !n.is_empty()).unwrap_or("");
        if let Some(outer) = unseen {
            if tag.starts_with('/') && name == outer {
                unseen = None;
                text.push_str(after);
            }
            continue;
        }
        let hidden = [
            "office:annotation",
            "svg:title",
            "svg:desc",
            "presentation:notes",
            "w:instrText",
        ];
        if hidden.contains(&name) && !tag.starts_with('/') && !tag.ends_with('/') {
            unseen = Some(name);
            continue;
        }
        let within_a_word = [
            "text:span",
            "text:a",
            "text:bookmark",
            "w:r",
            "w:t",
            "w:rPr",
        ];
        if name.starts_with("text:") && !within_a_word.contains(&name)
            || ["w:p", "w:br", "w:tab", "a:p", "a:br"].contains(&name)
        {
            text.push(' ');
        }
        text.push_str(after);
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// The words of a package that its pages show less often than it has them. The
/// parts of a hyphenated one count alone, since a page can end between them.
pub fn unseen_words(target: Target, package: &Path, pdf: &Path) -> Vec<String> {
    let shown = words(&pdf_text(pdf, "-raw"));
    let text = spaced_words(&text_of(target, package).replace('-', " "));
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for word in text.split(' ').filter(|w| {
        w.chars().count() > 2 && !REORDERED_IN_A_PDF.contains(w) && *w != RARE_CHARACTER
    }) {
        *counts.entry(word).or_default() += 1;
    }
    let mut unseen: Vec<String> = counts
        .into_iter()
        .filter(|(word, count)| shown.matches(word).count() < *count)
        .map(|(word, _)| word.to_string())
        .collect();
    unseen.sort();
    unseen
}
