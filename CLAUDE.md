# CLAUDE.md

A DoclingDocument in, an office package or a PDF out. docling.rs reads many formats into a
`DoclingDocument` and writes Markdown, JSON, DocLang and LaTeX from it; nothing in that
tree writes an office format, and this is the writer. `crates/waddle-core` is the library —
it takes a `docling_core::DoclingDocument` and returns the bytes of an OpenDocument or Office Open XML package
with the warnings raised on the way, depends on `docling-core` and on nothing else of
docling's, and is `forbid(unsafe_code)`. `crates/waddle-pdf` hands its ODT or ODP to `odox-pdf`, which lays it out (`DESIGN.md` §11). `crates/waddle` is the CLI. docling.rs's own
office *readers* are the authority on which XML constructs map to which node, and so on
what a writer must emit; `DESIGN.md` is the authority on this crate, §5 being the mapping
and §6 what cannot round-trip.

## Commands

    cargo build --workspace
    cargo test --workspace     # the corpus tests skip without a docling.rs checkout
    cargo clippy --workspace --all-targets -- -D warnings   # must be silent
    cargo fmt --check
    cargo run -p waddle -- FILE --to odt
    cargo update -p docling-core && cargo test --workspace   # after a docling.rs release

`WADDLE_DUMP=dir` keeps every package a test writes, named by the test, for opening in
Writer by hand. The corpus tests also convert every package in LibreOffice and check what
its pages show, when `soffice` and `pdftotext` are installed, and `waddle-pdf`'s puts
every PDF that says it is PDF/UA through `verapdf`. The round-trip corpus is `crates/docling/tests/data` in a checkout of docling.rs, with a
format's sources in that directory, in the mirror at the repository root, or both; the
tests look for the checkout at `~/clones/docling.rs` or wherever `WADDLE_CORPUS` points.
It moves several times a week, so pull before reading it. The build
directory is the shared one in `~/.cargo/config.toml`. Releases: the apps in excelano/shipping, run from this directory.

## Rules

**No node is dropped without a word.** `Node` is `#[non_exhaustive]`, so the compiler
does not report a variant docling.rs adds. Where a writer takes a node first (`node` in
DOCX, ODT and `sheet.rs`, `flatten` in `slides/`) every variant is named and the wildcard arm
warns; a wildcard arm that does nothing belongs only behind one of those. The test in
`node.rs` fails on a variant `node::kind` does not name, and then each of them decides it. The library depends on `docling-core`
alone and not on `docling`, which is the binary's for reading input; a change that adds a C
dependency, or a crate that fails on `wasm32-unknown-unknown`, to `waddle-core` is David's
decision (`~/notes/pure_rust_preference.md`). **The writer emits what the reader
recognizes** — read the docling.rs reader for that format and emit the construct it keys
on, the style ids, the outline levels, the numbering formats. The test is the round trip,
Markdown equality the floor and DocLang equality the target, and where the reader does not
look (§6) the diff is listed by name in the test rather than tolerated in general. **Level
1 is the title**: both office readers map a document title to heading level 1 and Word's
Heading 1 or ODF outline-level 1 to level 2, and the writer does the inverse, so a heading
that reads back one level deeper than it went in is this rule broken. **Never overwrite** —
the binary numbers a taken name and the library writes nothing to disk at all. **Warnings
are not failures**: a run that dropped a furniture-layer paragraph exits 0 and says so on
stderr, and `--strict` is the caller asking for refusal. Exit codes are the fleet's, 0, 1
for bad input, 2 for a bad command line (`~/notes/agent_cli_conventions.md`).
