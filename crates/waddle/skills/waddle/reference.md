# waddle reference

The flag surface and the details. The binary (`waddle --help`) and the
[README](https://github.com/excelano/waddle/blob/main/README.md) are authoritative; a
flag here that `waddle --help` does not list means the installed copy predates it.

## Invocation

```sh
waddle <INPUT> --to <FORMAT> [-o PATH] [--lang TAG] [--dry-run] [--strict] [--color MODE]
waddle --install-skill | --uninstall-skill
```

| Flag | Effect |
|---|---|
| `<INPUT>` | a `.dclg`, `.dclx` or docling JSON file; `-` reads standard input |
| `--to <FORMAT>` | `odt`, `docx`, `ods`, `odp`, `xlsx`, `pptx` or `pdf`, required |
| `-o, --output <PATH>` | a file to write, or an existing directory to write into; the default is beside the input with the target's extension; required with `-` |
| `--lang <TAG>` | the language the document is in, such as `de`, `de-DE` or `zh-Hant-TW`; without it none is declared, except that a PDF says `en-US` and a line on stderr says so; an XLSX has no place for one |
| `--dry-run` | print `would write PATH` and the warnings; write nothing |
| `--strict` | refuse to write, exit 1, if any node would be dropped or degraded |
| `--color auto\|always\|never` | color on stderr; `auto` needs a terminal and no `NO_COLOR`; `always` overrides `NO_COLOR` |
| `--install-skill`, `--uninstall-skill` | write or remove this skill under `~/.claude/skills/waddle/` |
| `-h`, `-V` | help, version |

## Input detection

The first bytes decide: `PK` is the DocLang archive (a zip), a `{` after optional
whitespace is docling JSON, a `<` is bare DocLang. A UTF-8 byte-order mark is skipped.
Anything else is exit 1 with `is not DocLang, a DocLang archive or docling JSON`, and so
is JSON whose `schema_name` is not `DoclingDocument`. The
extension is never consulted, so a misnamed file still converts.

## Output path

Beside the input by default, same stem, the target's extension. `-o` naming an existing
directory writes inside it, named by the input's stem, or `waddle.<ext>` for standard
input. `-o` naming anything else is the file path, taken as given, except that a name
ending in another format waddle writes, `-o report.odt` with `--to docx`, is refused with
exit 2. A taken name is
numbered: `name (1).ext`, `name (2).ext`, the first free one. The path written is the
only thing on stdout.

## Warnings

One line per distinct warning, with a count when it occurred more than once, under a
first line that says how many nodes were, or under `--dry-run` and `--strict` would be,
dropped or degraded:

```
waddle: 3 nodes dropped or degraded:
  furniture: dropped, on the furniture layer (2)
  picture: written as a placeholder
```

The node names are DocLang's: `paragraph`, `list_item`, `picture`, `furniture`,
`comment_section`, `page_furniture`, and beside them `slide` for one of an ODP or a PPTX and
`page_header` and `page_footer`. The reasons are: `dropped, on the <layer> layer`
for content on the furniture, notes or invisible layer; `dropped, not supported by this
target` for a node the release has no construct for; `written as a placeholder` for a
picture without bytes; `written without its recording` for a track whose audio or video is
not in the package; and `slide N: too full, its end runs off the bottom` for a slide with
more on it than fits at the smallest text size.

Asset problems are reported the same way: `N picture sources in the input and M pictures
in the document; pictures are left as placeholders` when the count does not pair, and
`picture N: <reason>` when one source cannot be read, is not an image format, or names a
path outside the input's directory.

## Exit codes

`0` success, including a dry run and a run with warnings. `1` bad input: unreadable,
unrecognized, JSON that is not docling's, unreadable by docling, unwritable destination, or `--strict` refused.
`2` bad command line: unknown flag, missing `--to`, `-` without `-o`, an `-o` name
that ends in another format.

## What each target keeps

ODT and DOCX: title and headings (docling's level 1 is the document title, level N is the
target's heading N-1, which is the convention both docling readers use), paragraphs with
bold, italic, underline, strikethrough, sub and superscript, inline code and links, nested
numbered and bulleted lists with their start numbers, tables with column and row spans and
a header band, pictures with their bytes or a placeholder, captions before their object,
code blocks, checkboxes, page breaks, key-value regions as two-column tables, charts as
their data table or a placeholder.

ODT only: a checkbox is a glyph prefix; inline code is a monospace span.

DOCX only: a checkbox is a `w14:checkbox` content control; a blank paragraph is kept as
one; a link inside a table cell is preceded by an empty underlined run, which is what
keeps docling's DOCX reader from flattening the cell and losing the link.

ODT and DOCX get a page header, a page footer and the reviewer comments, each comment on
its paragraph, when the document says what they are: docling's JSON does and DocLang does
not. A source with several headers gives its first. Nothing else on the furniture, notes or
invisible layers is written, and a formula is its LaTeX source as code, not an equation.

ODS and XLSX: one sheet per table, chart with data, or key-value region, named for its
caption where there is one; every other node is dropped and reported, since a spreadsheet
has no cell for a heading, a paragraph or a picture. A cell is plain text: formatting is
dropped, and a link is its text with the address after it in parentheses. Spans are not written, and table
footnotes are not either. XLSX caps a sheet name at 31 characters, and a document with no
table gets one empty sheet, because Excel refuses a workbook with none.

ODP and PPTX: a deck that docling read, straight from JSON, keeps its slides, without the
ones hidden in PowerPoint. In any other document a level 1 heading starts a slide and
becomes its title, a page break starts a slide with no title, and a document with neither is
one slide. Deeper headings, text, lists,
tables and pictures go on the slide in order, one under another, and a full slide gets
smaller text, down to 10 pt; a
block nested in a table cell is written as its text. A slide is 16:9; a PPTX from a deck
that docling read has that deck's size.

PDF: the ODT laid out on Letter pages, or the ODP with a page for each slide when docling
read a deck, in the fonts the machine has. Merged table cells and header rows are tagged on
slides too. The title is the first level 1 heading, then the document's name, then the
file's. It is PDF/UA-1 unless a warning says `no alt text, so the PDF is not PDF/UA` or
`no installed font has <character>`, which is drawn as a box. A document with nothing in it
is exit 1.

## The library

```rust
let out = waddle_core::odt::write(&doc)?;   // or docx, ods, odp, xlsx, pptx
let out = waddle_core::odt::write_in(&doc, Some(&"de-DE".parse()?))?;   // not xlsx
std::fs::write("report.odt", &out.bytes)?;
for warning in &out.warnings { eprintln!("{warning}"); }
```

```rust
let options = waddle_pdf::Options { language: Some("de".parse()?), title: None };
let out = waddle_pdf::write(&doc, &options)?;
```

`waddle_core` re-exports `docling_core`, so a caller uses the model version the crate was
built against. `Output { bytes, warnings }`; `Warning { node, reason }` with
`Reason::{Layer(&str), Unsupported, Placeholder, Recording, TooFull(usize), Undescribed, NoGlyph(char)}`; `Target::{Odt, Docx, Ods, Odp, Xlsx, Pptx}` with
`extension()` and `media_type()`.
