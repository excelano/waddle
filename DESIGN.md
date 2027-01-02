# waddle — design

What the crate is and what it commits to. `CLAUDE.md` is the short guide; this
is the authority. Every claim about docling.rs below is about the clone at
`~/clones/docling.rs`, and file references are to that tree; it moves several
times a week, so check a claim against it rather than against this file's age.

## 1. What this repository is

A DoclingDocument in, an office package out. docling.rs converts DOCX, PPTX,
XLSX, ODT, ODS, ODP, PDF, HTML, EPUB and many other formats into a
`DoclingDocument` and exports it as Markdown, docling JSON, DocLang, a
DocLang archive or LaTeX. Nothing in that tree writes an office format:
its complete writer inventory is the CLI's `--to` list, and the only
`zip::ZipWriter` outside test helpers is the one that packs a `.dclx`. The
demand exists but is faint; the one trace upstream is docling#2243 on the
Python project, a user who translated a DOCX through the JSON export and
asked how to get back to DOCX, which was left unanswered and marked stale.
The practical route today is DocLang to Markdown to Pandoc, which drops the
structure DocLang carries and adds a Haskell binary to a Rust pipeline.

waddle is that missing writer: offline, one workspace of three
crates under `github.com/excelano`, MIT to match docling.rs.

`waddle-core` is the library. It depends on `docling-core` for the model and
on nothing else that is docling's. It writes an OpenDocument or Office Open
XML package from a `DoclingDocument` and returns the bytes. No CLI, no
window, no ML, no reader.

`waddle-pdf` writes a PDF, by laying out the package `waddle-core` writes (§11).

`waddle` is the binary. It reads a DocLang file, a DocLang archive or a
docling JSON file through docling.rs's own readers, hands the document to
the libraries, and writes one package or PDF. It follows the fleet's agent-facing CLI
contract in `~/notes/agent_cli_conventions.md`: three exit codes, `-` for
stdin, color only on a terminal, a first line of error text that names the
correction. It never overwrites, and it says what it will drop before it
writes.

Duckling depends on `waddle-core` and offers its targets in its output
picker. Duckling's principle that it adds no conversion logic of its
own holds, because the conversion is this crate's. Segler is the sibling on
the other side: convert with Duckling, review and correct with Segler,
publish with waddle.

**The name.** The crate, the binary and the presented name are all lowercase
`waddle`, as for the rest of the CLI fleet; it is what a duckling does.

**A separate crate, not a fork and not a pull request.** docling.rs scopes
itself to parity with Python docling, which has no writer, and its readers
ignore what they do not recognize by design. A writer is a different kind of
artifact from a reader. Keeping docling-core as this library's only docling
dependency is what would make the capability cheap for upstream to accept.

## 2. What is being written

`DoclingDocument` (`crates/docling-core/src/document.rs`) is a struct with a
public `nodes: Vec<Node>` and a handful of document-level fields: name, two
Markdown flags, a `links` list only the PDF pipeline fills, and an optional
confidence report. `Node` is an enum. The variants that
carry content are heading with a level, paragraph, checkbox item, list item
with ordering, level, number and marker, code with an optional language,
table, picture with an optional caption, optional bytes and an optional
description, formula, chart, caption, labeled text, group, form field region,
inline group, text dump, page furniture, furniture text, page break and page
info, and a track item, a media transcript holding its caption, its cover
picture, references to its recordings and its cues. The rest are wrappers:
furniture, located, commented, track (one cue's timing), comment section and
DocLang-only, each holding an inner node or an index.

The model is semantic and flat. It carries no styles, page geometry,
numbering definitions, themes, sections, fonts, or headers and footers as
such. A table is a dense grid of strings with an optional structure overlay
for spans and header bands, and `Table::derive_cells()` synthesises anchor
cells with row and column spans from that overlay; the declarative readers
never fill `cells` themselves. Inline formatting lives on `InlineRun`: bold,
italic, underline, strike, sub or superscript, inline code, inline formula.
A hyperlink is deliberately not on a run; it survives only on a list item,
on a picture caption, or as `[text](url)` inside a paragraph's or a
heading's Markdown string. Every text target writes that Markdown as a
hyperlink.

Consequence: the writers are not the docling.rs readers run backwards. They
are fresh serializers from a semantic model, the same category as
docling-core's Markdown and LaTeX exports, targeting a zipped XML package
instead of a text file. Output is deliberately plain, the document you would
get from a well-structured Markdown file opened in Writer or Word with a
stock style sheet. Fidelity to the source document's appearance is out of
scope because there is nothing in the model to recover it from.

The docling.rs readers for the same formats (`crates/docling/src/backend/`
`odf.rs`, `docx.rs`, `pptx.rs`, `xlsx.rs`) are the specification for which
XML constructs map to which node variants. The writer emits the constructs
the reader recognizes, so that reading the output back yields the same
nodes. §6 records where that is impossible because the reader does not look.

## 3. Dependencies

**`waddle-core` depends on `docling-core` and on nothing else of docling's.**
The readers are the
binary's concern: Duckling already holds a `DoclingDocument` and needs no
reader, and a library whose only docling dependency is the model crate is
the one upstream could adopt. `docling-core` carries `serde_json` and `sha2`
and nothing platform-specific; it has no `cfg(target_arch)` gate anywhere
and CI checks the declarative converters on `wasm32-unknown-unknown` on
every push (`.github/workflows/ci.yml`, the job named *wasm32*).

The binary takes `docling` with `default-features = false`, which leaves
the pure-Rust declarative converters. The DocLang and docling-JSON readers
are declared without feature gates (`backend/mod.rs`), and the converter's
dispatch to them is likewise ungated; the public path is
`DocumentConverter::new().convert(SourceDocument::from_file(path)?)?.document`
with the format sniffed from content and extension. That dependency set
has no `-sys` crate, no pdfium, no ONNX Runtime and no oniguruma. It does
compile one file of assembly: docling takes `stacker`, which gives a deeply
nested document more stack, and its `psm` switches stacks in assembly built
with `cc`. So the binary needs a C toolchain to build and ships nothing
beside itself. `waddle-core` depends on none of this and stays pure Rust: a
change that adds a C dependency to it is a decision to take with David, not a
cargo add (`~/notes/pure_rust_preference.md`).

`resvg`, the SVG renderer docling.rs itself uses, draws the PNG a DOCX
picture carries in front of an SVG (§5), behind the `svg-fallback` feature,
which is on by default. It is taken at docling.rs's version with `text` and
`system-fonts` alone, so it draws labels in the system's fonts and carries no
memory-mapped fonts, compressed SVG or raster decoders; it is pure Rust and
`waddle-core` still builds for `wasm32-unknown-unknown` with it. A caller that
wants no renderer turns the feature off, and an SVG picture is then written
as it came.

`zip` assembles the package, without its default features, which pull
zstd, xz and bzip2, and with the zlib-rs deflate backend, which is Rust.
ODF requires the `mimetype` entry first and stored uncompressed, which
`zip` supports per entry.

**The XML is pushed as strings.** docling-core's own serializers build their
output as strings, the vocabulary of each package is fixed and small, and what
an XML writer library would add over that is an escape function, which is ten
lines in `xml.rs`. The static parts, `styles.xml` and the manifest, are
files included at compile time and edited as XML.

**Keeping up with docling.rs.** It releases several times a week and has
changed the document model inside a minor release. The writers read the flat
node list, `DoclingDocument::nodes()`, which is what docling's own Markdown,
LaTeX and Typst writers read. docling-core documents its item tree as the
public model and hides the node list from its docs, and says there that the
list may change without notice. The list is still the right input here: it has
the explicit page breaks, which the tree has no item for, and it holds inline
runs, list markers and rich cells already resolved per source format, by rules
a tree walk here would have to repeat. `Node` is `#[non_exhaustive]`, so a new
variant does not fail the build. Two rules follow. Each writer names every
variant where it takes a node first and warns about an unknown one, and a test
reads docling-core's source and fails on a variant `node::kind` does not name.
And `ci.yml` carries a weekly job that lifts both docling requirements to
the newest 2.x release and runs `cargo update -p docling -p docling-core`
before building, then opens an issue when that build breaks; it does not run
on a push, because a push cannot change what upstream released. The two
crates release in lockstep from one repository, so they move together.

Both requirements are held to one minor series with `~`. `cargo install`
resolves dependencies afresh rather than from the lockfile, so a caret
requirement lets an install pick up a minor release that adds a `Node`
variant, and the install fails where the pinned build passes. The pin only
moves forward, and only after the writers handle what the new series adds.

## 4. Inputs, and what the readers leave behind

The CLI's inputs are docling.rs's three lossless serializations: bare
DocLang (`.dclg`), the DocLang archive (`.dclx`, an OPC zip with
`document.xml`, optional `pages/N.png` and `assets/`), and docling JSON.
All three are read by docling.rs and reach waddle as a `DoclingDocument`.
Three facts about those readers shape the binary.

**Picture bytes do not come back.** The DocLang reader's `parse_picture`
reads the caption, the chart class and the layer and, by its own doc
comment, does not re-import the `<src>` payload; the JSON reader takes a
`data:` URI or a local file it may read and leaves the rest. The ODF reader returns `image: None` for any picture inside
the package. Only the DOCX, PPTX, HTML and XLSX readers and the PDF pipeline
populate `PictureImage`. So a `DoclingDocument` that arrives through the
CLI can have captions and placeholders and no pixels, while one that arrives
through Duckling has the bytes because Duckling converted the original.

**The binary resolves picture assets itself.** After docling's
reader has produced the document, the CLI reads the picture sources from
the input in document order and pairs them with the picture nodes by
ordinal. For DocLang that is the `<src uri>` of every `<picture>` and every
track's `<frame>`, for JSON it is the body walked through its references with
groups and tracks entered and furniture skipped, which is the walk the JSON
reader makes. A track takes one place more, for its cover, in either format
and whether or not it has one, because the node does not say. A `data:` URI
decodes in place, an `assets/` path resolves beside a bare `.dclg` or as an
entry inside a `.dclx`, and a path that leaves the input's directory is
refused, because the input names its assets and not the file system. The
bytes are asked what they are: the image format and size come from the
data, not from the name. Pairing by ordinal is the weak point, and it holds
because the reader emits pictures in document order; when the two counts
differ nothing is paired and the run says so, and every picture is a
placeholder. This is a workaround for an upstream gap: `DoclangBackend`
does not read `<src>`. None of this is the library's. It writes the bytes a `Picture`
carries and a placeholder when it carries none.

**Inline formatting arrives as Markdown markers.** The DocLang reader
flattens `<bold>` to `**`, `<italic>` to `*`, `<strikethrough>` to `~~`,
`<code>` to backticks, and a link to `[text](url)`; underline, subscript and
superscript flatten to plain text with no marker at all, and it constructs
no `InlineRun`. The DOCX, ODF, HTML and JATS readers do construct runs,
wrapped in `Node::InlineGroup { runs, md_text }`; a paragraph with a single
plain run collapses to `Node::Paragraph`. The Markdown and PPTX readers
construct none.

**A scanner of docling's dialect, and the runs are the text.** A general
Markdown parser is the wrong tool: a paragraph string is inline by definition,
and a parser reads block structure, raw HTML and entities into it. So
`inline.rs` is a scanner of the dialect docling emits and nothing more: `***`, `**`, `*`, `~~`, backticks,
`[text](url)`, the two backslash escapes docling writes, `\_` and `\*`, and the HTML entities docling writes for
`&`, `<` and `>`, with CommonMark's rule that a marker opens against
non-space and closes after it, so that `2 * 3 ** 4` stays arithmetic. An
image reference, `![alt](src)`, is one the reader could not resolve and left in
the paragraph as text, so it is written as that text rather than as a `!`
before a link.

A node that carries structured runs also carries the Markdown docling built
from them, and each side knows something the other does not. The runs have
the exact characters and the underline and script that have no marker; the
Markdown has the hyperlinks of every reader, where only some name them on the
runs. The readers trim every run and keep the source's own spacing in the
Markdown, so that "the runs are the text" glues words together. So the runs are the text,
link targets are copied onto them aligned character by character with
whitespace set aside, and only for a paragraph whose runs carry no edge
whitespace at all is the Markdown's space, or its line breaks, put between two
runs where it has any. A formula, and code the Markdown has as written, are the
same characters on both sides and are not read as Markdown first. The PPTX
reader keeps its runs' spaces without setting the tree's `inline_whitespace`, so
docling joins them with a space more, which comes off again. A list item, a heading
and a table cell have no runs, only `$...$` in their Markdown, so there the item tree says
which of them are formulas and which are prices. A space
between two runs is linked only when both sides are. Brackets inside a link's anchor balance, as CommonMark has them, because
Wikipedia writes its citation marks as `[[ 1 ]](#note)`.

**Segler's DOM is the second front end, if ever.** `segler-core` is the
fleet's lossless DocLang reader and would return the underline, links and
picture sources that docling's reader drops. Taking it would mean a second
input model beside `DoclingDocument` and would sever the Duckling path. It is
the answer if the DocLang path ever needs more than docling's reader gives and
upstream will not take the fixes.

## 5. Node to target mapping

Heading levels follow docling's convention, which both office readers
share: level 1 is the document title and level N above 1 is the target's
heading N-1. The ODF reader maps a `Title`-styled paragraph to level 1,
a `Subtitle` to level 2, and `text:h` at `outline-level` L to L+1. The DOCX
reader maps a `Title` style to level 1 and both the `Heading1` style name
and `w:outlineLvl` 0 to level 2. A writer that emitted `Heading 1` for
level 1 would read back one level deeper than it went in.

A page break with nothing written after it, only further breaks and page
geometry, is not written in any target: it has no page to start and would
end the document on an empty page or slide. The DocLang reader leaves one
after a paragraph threaded across a page boundary, which it joins into a
single paragraph ahead of the break.

### ODT

| Node | ODT |
|---|---|
| Heading level 1 | `text:p` with the `Title` paragraph style |
| Heading level N > 1 | `text:h text:outline-level="N-1"` with `Heading_20_N-1` |
| Paragraph, InlineGroup, ListText | `text:p`; runs as `text:span` on automatic text styles; `text:a xlink:href` for links; `text:line-break`, `text:tab`, `text:s` for whitespace |
| ScriptText | a `text:p` of its runs, a superscript or subscript run as a `text:span` with `style:text-position`, a run's link as `text:a`; a footnote marked this way is a paragraph, as LabeledText is |
| ListItem | nested `text:list` / `text:list-item`, rebuilt from the flat level sequence, every element naming a generated `text:list-style` whose levels say numbered or bullet and where numbering starts, since the reader reads the kind from the element's own style and the start from the level; a new element opens where the model says a list begins or the kind changes; a level deeper than one below its parent nests one deeper, which is where the reader would put it; numbered levels show the enclosing numbers (`1.1.`) in Writer through `text:display-levels`, as far out as there are no bullets, which the reader does not read |
| CheckboxItem | `text:p` prefixed `☐ ` or `☑ `; ODF text has no checkbox and the reader detects none |
| Code | one `text:p` in the `Preformatted_20_Text` style, lines as `text:line-break`, so the block returns as one paragraph with its newlines rather than one paragraph per line; the `pretty` form when the pipeline made one; the reader has no code detection, see §6 |
| Table | `table:table` with `table:table-column` per column, its width from `measure.rs`, `table:table-header-rows` around the leading rows the structure marks as header, spans from `derive_cells()` as `table:number-columns-spanned` / `-rows-spanned` with `table:covered-table-cell` under them; a cell with rich blocks holds them as body nodes; a plain cell is `office:value-type="string"`, which the reader reads flat, and a cell with any span or link is left untyped, which the reader reads as rich and so keeps its runs and links; header cells in the `Table_20_Heading` paragraph style, bold on the style rather than a span so it does not return as `**bold**` |
| Table footnotes | one `text:p` each after the table, which is where docling's Markdown prints them; they return as paragraphs, not as the table's |
| Picture | the caption first, under the caption's hyperlink annotation where it has one, then `draw:frame` anchored as character in its own `text:p` with `draw:image xlink:href="Pictures/…"` and the bytes in the package, sized at the display size the source recorded where the reader kept one, else from the pixels at 96 dpi, and capped at the text width; a node without bytes gets a small gray PNG, because a frame with no image part reads back as nothing and a real part returns a picture node, and is reported as a placeholder; a description whose provenance is `alt_text` is the frame's `svg:title`, where the reader reads an author's alt text, and one of any other provenance is not written, because it would return claiming to be one |
| Chart | with data, its caption then its table; without, a placeholder picture |
| Formula | the LaTeX source as a `text:p` in the code style; no MathML |
| Caption | a standalone caption, one no picture or table claimed: a `text:p` in the `Caption` style, the caption's hyperlink annotation applied to every run that carries no link of its own, which is the link docling's Markdown wraps the whole caption in; an empty one is no paragraph, as it is no line in Markdown |
| LabeledText | the paragraph docling-core's `labeled_as_paragraph` makes of it, `[text](uri)` when it carries a link; one with a level, a PDF heading a link covers, is that heading; the label, a PDF footnote's, does not return, since neither reader assigns one |
| FieldRegion | a two-column table of key and value |
| TextDump | paragraphs split on blank lines |
| PageBreak | an empty `text:p` in an automatic style with `fo:break-before="page"`; the reader drops an empty paragraph, so a break does not return; one with nothing written after it is not written (above) |
| Group | transparent, unless it is on a layer of its own; see "Beside the body" |
| TrackItem | the caption as a paragraph, the cover as a picture, then the cues, which is what docling's Markdown writes; a cue's times and speaker are not written, as they are not there; a recording it holds is not written and is reported |
| Located, Prov, Commented, Track, DoclangOnly | the inner node |
| Furniture, CommentSection | the page header, the page footer and the comments; see "Beside the body" |
| FurnitureText, PageFurniture, PageInfo | dropped |
| KeyValueGraph | dropped with a warning; only docling's JSON carries the graph and no office format has a construct for it |
| PictureChildren | dropped without a warning; the text inside a PDF picture is JSON-only in every serializer docling.rs has, and the picture itself is written |
| Anchor | `text:bookmark text:name` at the start of the next paragraph with text, which is where docling's JSON builder hands an anchor; one with no text after it is dropped. The anchors of a list item or a table cell are bookmarks in that item or cell. A link to `#id` is a `text:a` like any other, and the bookmark is what it lands on in Writer. Every heading carries a bookmark named with the Pandoc identifier of its text, as in DOCX |

### DOCX

On the same reader-first rule as ODT; where a row says the same as ODT's it is
not repeated.

| Node | DOCX |
|---|---|
| Heading level 1 | `w:pStyle w:val="Title"` |
| Heading level N > 1 | `w:pStyle w:val="HeadingN-1"`, up to `Heading9`, with `styles.xml` naming it `heading N-1` and carrying `w:outlineLvl w:val="N-2"`; the reader reads all three and they agree |
| Paragraph, InlineGroup, ListText | `w:p`; runs as `w:r` with `w:rPr` (`w:b`, `w:i`, `w:u`, `w:strike`, `w:vertAlign`, Consolas `w:rFonts` for code); newlines as `w:br`, tabs as the character; links as `w:hyperlink r:id` with one relationship per distinct target and the `Hyperlink` character style, which the reader does not resolve, and a link to `#id` as `w:hyperlink w:anchor` with no relationship, which the reader resolves through the bookmark of that name; a blank paragraph is written as an empty `w:p`, because the reader returns one as an empty text node and that is how Word keeps a blank line |
| ListItem | `w:numPr` with `w:ilvl` for the level and a `w:numId`; numbered or bullet is decided in `numbering.xml` by the level's `w:numFmt`, the only signal the reader uses; one definition per distinct vector of levels and one `w:num` per list, since the reader counts per `w:num`, with a `w:startOverride` per numbered level, since Word and LibreOffice count per definition and restart only there; a new `w:num` opens where the model says a list begins, where the kind changes, or where the count breaks, because the DOCX reader does not mark every first item and a jump in the number is the other sign of a new list; docling numbers every item 1 when its marker is a letter or a roman numeral, and there the list's first marker coming round again is the sign; a nested list uses the enclosing `w:num` where its definition has the same level |
| CheckboxItem | a `w:sdt` with `w14:checkbox` and `w14:checked` holding the glyph, then the text; the reader detects the control and strips the glyph |
| Code | one `w:p` per line in the `SourceCode` style on Consolas, blank lines as empty paragraphs; the reader keys on that style id and on the font, joins consecutive code paragraphs into one block, and skips a blank line, so blank lines inside a block do not return |
| Table | `w:tbl` in the `TableGrid` style with a `w:tblGrid`, its widths from `measure.rs` as in ODT; from `derive_cells()`, `w:gridSpan` on an anchor with no cell for the positions it covers, and `w:vMerge w:val="restart"` on an anchor with a `w:vMerge` cell under it for every row it covers; `w:tblHeader` on the leading header rows for Word's sake, though the reader ignores it; header cells in the `TableHead` paragraph style, bold on the style rather than a run; a cell with rich blocks holds them, with a paragraph after a nested table because Word requires one; a cell whose text has a link gets an empty underlined run before the link, because the reader keeps a cell's links only when it finds run formatting and looks only at the paragraph's direct runs, never inside a hyperlink; two tables back to back get an empty paragraph between them, judged on what was written, and the body ends in one, because Word joins adjacent tables and wants a paragraph last; a table or a picture in a cell is no wider than the cell, as in ODT, because Word and LibreOffice cut off what is |
| Picture | the caption first, under the caption's hyperlink annotation as in ODT, then `w:drawing` with an inline `a:blip r:embed` and the bytes under `word/media/` with the extension the media type names, since the reader names the type from the extension; an SVG picture is a PNG drawn from it at twice 96 dpi for its size on the page, as the blip every reader draws, with the SVG attached through Word's `asvg:svgBlip` extension, which Word 2016 and later draw instead, and the reader, which cannot measure an SVG, reads the PNG; a node without bytes gets the gray PNG; a description whose provenance is `alt_text` is the `descr` of `wp:docPr`, where the reader reads an author's alt text, and no other description is written, as in ODT |
| ScriptText, table footnotes, Chart, Formula, Caption, LabeledText, FieldRegion, TextDump, Group, TrackItem and the wrappers | as for ODT, except that an empty DocLang-only paragraph is not written: it is the text the reader leaves after a table for each multi-run paragraph in its cells, and written as a blank `w:p` it would return as a visible one |
| PageBreak | `w:br w:type="page"` in its own paragraph; the reader returns it as an empty text node; one with nothing written after it is not written (above) |
| Anchor | `w:bookmarkStart w:name` and `w:bookmarkEnd` at the start of the next paragraph with text, as for ODT; the reader names the destination after the bookmark, or after the heading's text when the paragraph is a heading. Every heading also carries a bookmark named with the Pandoc identifier of its text, numbered `-1`, `-2` on a repeat as Pandoc does, so a link to a heading's generated identifier resolves; an identifier over 40 characters, where Word cuts a name, is shortened with a hash of itself in the bookmark and in the links alike |

Style names avoid `heading`, `title` and `code` except where they mean it:
the reader reads a style called `TableHeading` as a heading. The stock
sheet is Times New Roman, Arial for headings and Consolas for code, the
faces Liberation's are metric copies of, so the two targets set the same
document the same way on each target's own application.

Captions go before their table or picture, which is where docling's
Markdown puts them. Both packages carry a stock style sheet written by
waddle: the heading family, Title, Subtitle, Caption, the code, list and
table paragraph styles, and a body font; list styles are generated per
document because their levels depend on it. Nothing is inherited from any
template.

### Beside the body

ODT and DOCX have a place for a page header, a page footer and a reviewer
comment, and `margin.rs` finds them. The node list has their text only: a
header and a footer are both a furniture paragraph, and a comment does not name
the paragraph it is about. docling's item tree has both facts, a `page header`
or `page footer` group and each item's `comments`, so those two are read from
the tree and the content from the nodes. A header read from docling's JSON has
no node and is built from the tree.

| Content | ODT | DOCX |
|---|---|---|
| Page header and footer | `style:header` and `style:footer` in the master page of `styles.xml`, with the automatic styles they use | `word/header1.xml` and `word/footer1.xml`, each with its own relationships, named by the section as `default` |
| Comment | `office:annotation` with `dc:creator`, `dc:date` and `meta:creator-initials`, at the end of the paragraph it is on; over several paragraphs, at the start of the first and named, with an `office:annotation-end` at the end of the last | `word/comments.xml`, with a range from the first run of the first paragraph it is on to the last run of the last |

docling gives a comment as one line, `[author: Name (initials), time: date]:
text`, which is taken apart into the attributes the formats have. A paragraph
and its comment are matched by the paragraph's letters and which of the
paragraphs with those letters it is. A comment on a table, a picture or
nothing docling could name goes in an empty paragraph after the content, so
that it is in the file. Speaker notes and the text docling takes from a
drawing's markup are on the notes layer too and are not comments; they are
dropped and reported.

A document gets one header and one footer, the first of each. Where the source
has several, for the first page or for even pages, docling returns them without
saying which is which, and the rest are reported as dropped. ODP, ODS, XLSX and
PPTX have a place for neither and report every one. A header or footer that is in the
tree alone is reported as `page_header` or `page_footer`. DocLang puts no name
on a header and does not link a comment, so from a `.dclg` or `.dclx` both are
dropped and reported.

### ODS

A spreadsheet holds cells, so this target writes the tabular nodes and reports
every other one as dropped. One `table:table` per node, named for the caption
where there is one and `Sheet<n>` where there is not, with the name sanitized:
ODF forbids `[ ] * ? : / \` in a sheet name and requires it to be unique in the
document, so a forbidden character becomes a space and a collision takes a
numeric suffix.

| Node | ODS |
|---|---|
| Table | one sheet, a plain rectangular grid of `table:table-cell` in `office:value-type="string"`, each the text of its cell without its Markdown, a link as its text with the address after it in parentheses; short rows padded to the widest, because a ragged row leaves a hole the reader parts on; the leading header rows in a bold cell style, for the reader's sake rather than the round trip's; the footnotes are not written, since a row under the grid would read back as data |
| Chart | with data, its table as a sheet; without, dropped and reported |
| FieldRegion | a sheet of its keys and values, as it is a table in every other target |
| Group, TrackItem, Located, Prov, Commented, Track, DoclangOnly | transparent, as elsewhere |
| PageInfo | dropped without a warning, as in ODT |
| Everything else | dropped and reported: a spreadsheet has no cell for a heading, a paragraph, a list item, a picture, a formula or a page break |

Spans are deliberately not written. The reader returns every table with
`structure: None`, so a `table:number-columns-spanned` could not come back, and
a `covered-table-cell` counts as content to its flood fill and would only
distort the region it finds.

### XLSX

The same walk as ODS, shared in `sheet.rs` so the two cannot drift: the tabular
nodes become worksheets and every other node is reported as dropped. What
differs is the package — `[Content_Types].xml`, `_rels/.rels`,
`xl/workbook.xml` with its rels, and one `xl/worksheets/sheet<n>.xml` per
sheet. Cells carry their text inline (`t="inlineStr"`), so there is no shared
string table and no part to keep in step with one.

| Node | XLSX |
|---|---|
| Table, Chart with data, FieldRegion | one worksheet, cells as inline strings at their own `A1` references, short rows padded to the widest |
| PageInfo | dropped without a warning, as in ODS |
| Everything else | dropped and reported, as in ODS |

Two differences from ODS are worth having. Excel caps a sheet name at 31
characters where ODF allows 127, and Excel refuses a workbook with no sheet at
all, so a document with no table gets one empty sheet rather than none.

And the sheet name survives here. `backend/xlsx.rs` wraps each sheet in a
`Group` labeled `sheet` and named for it, so a caption written as a sheet name
comes back as that group's name — where the ODS reader does not read the name
at all. The writer reads it back off the group when one is there, which is what
makes a second trip land where the first did: without it the returned tables
carry no caption and the sheet would be renamed `Sheet<n>`.

### Slides

ODP and PPTX share `slides/`, which reads the document into slides, each with a
title and the frames under it. The two writers have only the XML.

In a deck that docling read, **each slide is a slide again**. docling's node list
has a `PageInfo` before the first node with a place on a slide and a `PageBreak`
after the slide's content, from the second slide on. A paragraph of several
formats has no place, so the item tree says which slide it is on. The tree has a `chapter` group named `slide-<n>` for
each, which is what tells a deck from any other document with pages. A slide
with nothing on it has its `PageInfo` after all the others, so slides are put in
the order of their numbers. A slide that is hidden in PowerPoint has its group
on the invisible layer, and is dropped and reported as everything on that layer
is. docling's JSON keeps all of this and DocLang does not.

In any other document **a level 1 heading starts a slide and becomes its title,
a `PageBreak` starts a slide with no title, and a document with neither is one
slide.** A heading right after a `PageBreak` is the title of the slide the break
starts. It agrees with the rule that level 1 is the document title: a document
has one, and a document that is a deck has one per slide. The ODF reader returns
a deck in this form: `walk_presentation` gives every `<draw:page>` a level 1
heading, from a frame with `presentation:class="title"` where there is one and
from the page's `draw:name` where there is not, and it never emits a
`PageBreak`.

The model has no geometry, and a frame without a position is drawn in the
corner, so `slides/layout.rs` gives each one a place: the title at the top and
the frames under it at the slide's full width, in document order. A slide too
full at the largest text size gets smaller text, down to about half, and
pictures share the height that is left. A slide too full at the smallest runs
off the bottom and raises a warning with its number: a second slide would be one
the document did not have. Text is measured by an estimate of each character's
width, in `measure.rs`, since the crate has no font, and the corpus is how it was
calibrated. A table's columns get room for their longest word by the same
estimate, here and in ODT and DOCX, and share what is left by how much text they
have; a word breaks only in a table too wide for the page. LibreOffice makes a
frame higher when its text is, so an estimate too low is an overlap and one too
high a gap.

### ODP

A slide is LibreOffice's own 16:9 page, and its text is 18 pt or smaller.

| Node | ODP |
|---|---|
| Heading, level 1, and a LabeledText with that level | the slide, and a `draw:frame` with `presentation:class="title"` holding its text |
| Heading, level 2 and deeper | `text:h` in the slide's text box at one outline level shallower, the inverse of the reader |
| Runs of text, in any of these | `text:span` and `text:a` as in ODT, written by the same `odt/span.rs` |
| Paragraph, InlineGroup, ScriptText, ListText, CheckboxItem, Code, Formula, Caption, LabeledText, TextDump | `text:p` in the slide's text box; a checkbox keeps its `[x]` marker as text, and code one paragraph per line with its spaces and tabs as in ODT |
| ListItem | nested `text:list` with a generated `text:list-style`, as in ODT |
| Table, Chart with data, FieldRegion | `table:table` in a `draw:frame` of its own, the caption in a text box before it and a table's footnotes in one after it |
| Picture, Chart without data | `draw:image` in a frame of its own, sized as in ODT, the caption before it; a node without bytes gets the gray PNG; the author's description in `svg:title` |
| PageBreak | the slide boundary outside a deck, and no element of its own; one with nothing written after it starts no slide |
| Group, TrackItem, Located, Prov, Commented, Track, DoclangOnly | transparent, resolved before the split so a wrapper cannot become a slide boundary |
| PageInfo | dropped without a warning, as in ODT |

Text and blocks cannot share a frame: the reader takes a frame's tables and
images from its *descendants* and its text from a `draw:text-box`, so a table
nested in a table cell would be hoisted out of the cell and counted twice. A
block nested in a cell is written as its text instead, and the nested node does
not come back.

### PPTX

The slide has the size of the deck docling read, or PowerPoint's own 16:9 size,
and the layout is scaled to its width. The writer places every shape itself. The
package has the one master, layout and theme that PowerPoint needs to open it.

| Node | PPTX |
|---|---|
| Heading, level 1, and a LabeledText with that level | the slide, and a `p:sp` with `p:ph type="title"` holding its text |
| Heading, level 2 and deeper | a bold paragraph, larger than the text |
| Runs of text, in any of these | `a:r` with its properties in `a:rPr`, and a link as `a:hlinkClick`; a slide has no place for a link into the document, so one is its text |
| Paragraph and the other nodes that are text | `a:p` in a text box, as in ODP |
| ListItem | `a:p` with `lvl` and a bullet in `a:buChar` or a number in `a:buAutoNum`, the start of the list in `startAt` |
| Table, Chart with data, FieldRegion | `a:tbl` in a `p:graphicFrame`, with `gridSpan`, `rowSpan`, `hMerge` and `vMerge`, and `firstRow` for a header; the caption and the footnotes as in ODP |
| Picture, Chart without data | `p:pic`, with the author's description in `descr`; an SVG has a PNG in front of it as in DOCX |

PowerPoint numbers every numbered paragraph of a text box in one count until
another paragraph interrupts it, so a list that starts again right after another
starts a text box of its own. The reader ends a list there too.

## 6. Round trip, and what cannot round-trip

The conformance test is a round trip through docling.rs's readers: build a
`DoclingDocument`, write the package, read it back with
`DocumentConverter` as `InputFormat::Odt` or `InputFormat::Docx`, and
compare. docling.rs's own `dclx_roundtrip.rs` compares the two Markdown
exports. waddle's harness makes three comparisons, weakest to strongest. The Markdown
exports agree
once whitespace is set aside, and no closer, because the ODF reader rebuilds
a paragraph's Markdown from its runs with docling's own spacing. The
structured runs come back with their text and formatting, which is where
underline and superscript are checked. And a second trip is a fixed point:
what the reader produced, written and read again, is equal node for node.
The fixed point is the test that catches a writer quietly changing a
document, and it caught the first one. When LibreOffice is installed the
harness also opens every package in headless Writer and converts it to
PDF, the cheapest proof that it loads without a repair prompt; CI installs
Writer for that job, and a machine without it skips the check and says so.

**The corpus test checks properties, not golden files.** Every document in
docling.rs's own corpus for the Markdown, DOCX, ODF, HTML, PPTX and XLSX
formats is read by docling, written to each target, read back, and checked
for three properties chosen to survive the diffs above: every piece of body
text in the source is in the result, comparing letters, digits and where the
spaces are, and taking a cell's blocks in place of its flat text; tables and pictures are
as many as they were; and a second trip is a fixed point.
Golden files would have carried docling's reader output, which changes
several times a week for reasons that are not this crate's, and every
change would have been noise here. The properties hold across all of the
corpus; a document that fails one names itself, and the corpus found the
glued words, the bracketed citation marks and the chart without data on
its first run. The corpus is a clone on David's machine and the test skips
without it.

A second corpus test looks at the pages, since a package can hold a text
and not show it. It converts every package in LibreOffice and checks that
each word of an ODT, DOCX, ODP or PPTX is on its pages, that a numbered list has
the same numbers in all of them, that no frame on a slide overlaps another,
and that a slide runs off the bottom exactly when a warning says so. A deck
with such a warning is not checked for its words. ODS and XLSX are only
converted. It needs `soffice` and `pdftotext` and skips, saying so, without
them.

Some diffs are inherent because the reader does not look, and the test
suite lists them by name rather than tolerating diffs in general. From the
readers:

The DOCX reader gives a `Caption`-styled paragraph to the table after it. No
office reader gives a picture its caption, and the ODF reader gives none to a
table: those come back as a paragraph, in ODT in the italics of the style.

The XLSX reader gives each sheet a `PageInfo`, wraps the sheet in a `Group`
labeled `sheet`, wraps each table in a `Prov`, and trails a `PageBreak` after
every sheet but the first. This writer reproduces none of that structure — it
writes sheets — so a workbook read back carries it and a workbook written from
that reads back the same way, which is what the fixed point asks. The sheet
name is the one piece of it the writer does read, off the group.

The two spreadsheet readers do not detect regions alike. The corpus
documents ODS parts into the wrong number of tables all pass as XLSX, so the
named diffs below are ODS's rather than the family's.

A slide with no title of its own is given one by the reader, from the page's
`draw:name`, so an untitled slide returns carrying a level 1 heading the
document did not have. It is the one place a target adds content rather than
losing it, and it is the reader's doing: `walk_presentation` names every page
that has no visible title. A block nested in a
table cell returns as text rather than as the table it was; a picture there is
dropped and reported. docling's Markdown has `<!-- image -->` where a cell has a
picture. No text target writes it. A sheet does, since the cell would otherwise
be a hole its reader parts the table on.

The PPTX reader returns a link in a table cell, and one to a bare fragment, as
its text, and a tab between two formats in its Markdown and not in its runs. A
heading that is not a slide's title returns as a paragraph, and a table with no
text in it does not return. It gives every shape its place, and the text of a
slide is measured without its formatting on the second trip, so the corpus test
compares a PPTX without places. The text of a cell is not escaped, so an entity
that a cell shows as text becomes its character on the second trip; the corpus
test names the document.

The ODS reader rebuilds a table by flood-filling the non-empty cells of a
sheet and emitting one table per connected region, always with
`structure: None`. Three things follow, and the corpus test names the
documents each one bites. A header band does not survive, nor does a span. The
sheet name is not read at all, so a caption written as one does not come back.
And a table whose filled cells are not 4-connected returns as several tables,
while one with no filled cells at all does not return: a spreadsheet has no way
to say that an empty table was there.

Neither reader reads `w:tblHeader` or `table:table-header-rows`; the header
band is always row 0 and only row 0. A table whose structure marks two
header rows loses the second.

The ODF reader has no code detection and no checkbox detection, so a
`Code` node written to ODT returns as paragraphs and a `CheckboxItem` as a
paragraph beginning with a box character. The DOCX reader recovers both.

Underline, subscript and superscript survive the DOCX and ODF readers as
runs and are lost by the DocLang reader, so they hold through an
office round trip and not through a DocLang one.

The ODF reader resolves a link's character style like any span's, so the
stock `Internet link` style carries color and no underline; an underline
there would read back as an underlined run. Inline code is a monospace
span that the reader has no field for, so it returns as plain text.

Headings and list items return as flat Markdown with no runs, so underline,
sub and superscript in them are lost, and a multilevel marker such as
`1.1.` returns as `1.` because the reader composes the marker from the
level's prefix and suffix. The writer collapses runs of spaces in headings
and list items before writing, so a doubled space in the source does not
survive the first trip and the second trip equals it. Where a
run without a marker sits in such a text, the second trip merges it into
its neighbor and the space count around it changes; the corpus test
compares with whitespace made uniform for that reason and no other.

A page break returns from neither reader: it is an empty paragraph, and both
drop it. The DOCX reader returns every other blank paragraph as an empty text
node. The DocLang reader gives a page break only between elements that have a
`<location>`, so a DocLang document without positions is written without its
breaks.

The DOCX reader has diffs of its own, all read from `docx.rs`. A one-cell
table is unwrapped into its content by design, so
it does not return as a table; the corpus test does not count one for that
target. Consecutive code blocks merge into one and blank lines inside a
block are lost. A nested numbered list returns with docling's multilevel
marker, `1.1.`, and the ordered form in the DocLang-only overlay, which is
what the writer takes on the next trip. A second-level item with no first-level
item before it returns at the first level, and the next trip writes it there;
the corpus test names the document. Underline and script survive in
runs, so a paragraph keeps them, but every run comes back trimmed and the
spacing lives in the Markdown, which is why §4's merge exists. A paragraph
set wholly in the code font with a code-like character in it is read as a
code block, so a paragraph that is one inline code span returns as code.
docling writes an `&` in a link target as an entity, so the scanner decodes
the entities in a destination and writes the character. A hyperlink to a bare fragment, `#section-2`, keeps its target when the
document holds what it names, an anchor or a heading whose Pandoc identifier
it is: the writer writes the link as `w:anchor` and a bookmark for each
anchor and each heading, and the reader resolves a `w:anchor` only to a
bookmark the document holds. A link to an anchor on a heading comes back as a
link to the heading's own identifier, and one to a code block resolves but the
block returns without its anchor. Any other fragment link comes back as its text,
and the corpus test compares a DOCX trip with those destinations removed from
the source. A heading or title
returns as plain text, as docling's `paragraph.text` gives it, so every link in
one comes back as its text alone, and the corpus test removes a heading's link
destinations before comparing it. Header rows beyond
the first are lost as in ODT. A multi-run paragraph in a rich cell returns
as one cell block per run, and the reader leaves an empty DocLang-only text
after the table for each such paragraph; written again, the blocks are
single-run paragraphs and the second trip carries no such text. Every cell is
the same on both trips, and the corpus test names the document this bites.

docling renders a DOCX's DrawingML shapes and text boxes as SVG pictures.
The ODF reader, following docling's `_odf_image_can_be_bitmap`, takes no
`image/svg+xml` frame as a picture, so ODT and ODP write the SVG as it came
and it does not return; the corpus test counts no SVG picture for those
targets. The DOCX reader cannot measure an SVG, and returns the PNG the
writer puts in front of it (§5), so an SVG picture returns from DOCX as a PNG
and the corpus test checks that every picture returns with data. Built
without `svg-fallback`, the DOCX writer embeds the SVG alone and the reader
returns a picture without data; written again, that is the placeholder, so the
corpus test compares a DOCX placeholder as no data.

The model has no language, so a package declares one only where the caller names
it, with `--lang` or `write_in`, and otherwise the application that opens it uses
its own. ODF has it in the default style, DOCX in the default run properties and
PPTX on each run. XLSX has no place for it.

A picture's alt text returns from an ODT twice: on the picture, and as text of
the paragraph the picture is in, which is how docling's ODF reader reads any ODT.
Each further trip adds it once more. A slide's picture is in no paragraph, so
ODP is not affected.

A list text, the paragraph the AsciiDoc reader hangs in a list, returns as a
paragraph. DocLang reads it as one, so the DocLang is unchanged; docling's
Markdown prints it as one more line of its list and prints the paragraph after
the list, so the Markdown differs.

Everything on the furniture, notes and invisible layers is dropped on the way
out, apart from the header, the footer and the comments that ODT and DOCX take
(§5). The ODF reader records a comment over several paragraphs on the first of
them.

The writer reports each of these as a warning naming the node and the
reason, and `--strict` turns any of them into a refusal.

## 7. The packages

**ODT.** One `content.xml`, a small `styles.xml`, `META-INF/manifest.xml`,
`mimetype` stored first, `Pictures/` when there are bytes.

**DOCX.** `[Content_Types].xml`, `_rels/.rels`, `word/document.xml`,
`word/_rels/document.xml.rels`, `word/styles.xml`, `word/numbering.xml`,
`word/media/`. The package plumbing is ODT's; the XML is not.

**ODS and XLSX**, only for tables: one sheet per `Table`, `Chart` with data or
`FieldRegion`, the caption or a generated name as the sheet name, header rows
bold in ODS. The node walk is shared in `sheet.rs` and only the package and its
XML differ, which is what that file exists to keep true. §5 has the mapping and
§6 what a sheet cannot give back.

**ODP.** ODT's parts, with the slides in `content.xml`.

**PPTX.** `[Content_Types].xml`, `_rels/.rels`, `ppt/presentation.xml`, one
`ppt/slides/slide<n>.xml` per slide, a slide master, a slide layout and a theme,
a relationship part for each of them but the theme, and `ppt/media/`.
`pptx/parts.rs` has all but the slides. LibreOffice opens a package without a
master and PowerPoint does not, so a conversion there is no evidence for
PowerPoint.

## 8. The binary

    waddle input.dclg --to odt              # writes input.odt beside the source
    waddle input.json --to docx -o out/     # into a folder
    waddle - --to odt -o report.odt         # from stdin, to a named file
    waddle input.dclg --to odt --dry-run    # lists what would be written and dropped
    waddle input.dclg --to odt --strict     # refuse rather than drop

Input format is told from the first bytes, not the extension: a zip is the
archive, a brace is JSON, an angle bracket is DocLang. Output never
overwrites: `report.odt` present means `report (1).odt`, the rule
Duckling's library implements. `-o` names a file, or an existing directory
to write into; standard input has nowhere to write beside, so `-o` is
required with `-` and its absence is a command-line error. Exit 0 on
success, and a run that dropped nodes with warnings is a success, as is a
dry run; exit 1 when the input cannot be read or, under `--strict`, cannot
be represented; exit 2 when the command line is wrong. Warnings go to
stderr as one line per distinct warning with a count, under a first line
that says how many nodes and whether they were or would be dropped, so a
document with forty placeholder pictures says so once. `--color
auto|always|never` with `NO_COLOR` honored, nothing on stdout but the path
written. The contract is the fleet's and `--help` states it.

## 9. Non-goals

Reproducing the look of the original document. Editing or merging existing
office files; input is a `DoclingDocument`, output is a new package.
Reading office formats, which is docling.rs's job. A window, which is
Duckling's.

## 10. Duckling integration

Duckling depends on `waddle-core` at a version whose `docling-core`
unifies with its own `docling`'s. Its output picker offers ODT and DOCX
for any queue, ODS for a queue that is all XLSX, XLSX for one that is all
ODS, and ODP for one that is all PPTX. The queue accepts DocLang and
JSON through docling.rs, so input is unchanged. Pictures invert: the bytes
go into the package rather than beside the file, and Duckling's own asset
pairing is not involved because the `DoclingDocument` it holds already
carries them. Duckling composes docling.rs and waddle and adds no
conversion logic of its own.

## 11. PDF

A document is written as ODT, a deck docling read as ODP, and `odox-pdf`, the
export of the Odox applications, lays that package out and tags it. The model
has no page geometry and neither writer invents one, so the page is the
package's: Letter, or the 16:9 slide. A page of the PDF can end elsewhere than
the same ODT's in Writer.

**A slide's tables differ from the ODP.** Docling's ODP reader returns no merged
cell, so `odp::write` repeats the text in every cell it covers. The PDF is read by
people, and `odp::write_for_layout` writes the merged cell and marks the header
rows.

**The file says PDF/UA-1 only when it conforms.** A picture without alt text and
a character no installed font has each make an ordinary tagged PDF and a warning;
the picture stays a Figure, where a checker finds it, and is never marked as
decoration. `--strict` refuses either. PDF/UA has to name a language and the
model has none, so the PDF says `en-US` unless the caller names one, and the
binary says on stderr that it did. That note is no warning, and `--strict`
does not refuse for it. The title is the first level 1 heading, then the
document's name, then the one the caller gives.

`waddle-pdf` and the binary need the Rust `odox-pdf` does, which is newer than
`waddle-core`'s floor. The fonts are read from the machine, so `waddle-pdf` is
not for the browser, where `waddle-core` alone goes.

The corpus test lays out every document, looks for each word of the package on
the pages with `pdftotext`, and asks veraPDF about every PDF that says PDF/UA-1.
