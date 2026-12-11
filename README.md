# ebookit — Calibre for AI Agents

> ebookit — Calibre for AI Agents: Build a valid EPUB 3 e-book from one JSON spec. Skip hand-written Pandoc scripts and metadata files — get a validated e-book in one command with 3.3x fewer tokens. Offline, fast, and free.

![demo](demo/demo.gif)

Calibre (free, the gold standard for e-book work) and Pandoc (free) already build e-books, and Sigil edits EPUBs. The gap ebookit fills is **one single offline Rust binary** — no Python, no Java (Calibre needs a full install), no upload, no account — that builds a valid EPUB 3 from one JSON spec, validates it, reads and sets its metadata, and extracts its text. MCP server included, so an agent gets the same four operations without shelling out.

## The honest limits (read this first)

- **No DRM removal, ever.** Removing DRM from an e-book is illegal under DMCA §1201. ebookit only builds new EPUBs from your own Markdown/HTML and reads EPUBs you already own. An EPUB that contains `META-INF/encryption.xml` is reported by `validate` and never touched.
- **No MOBI / KF8.** Amazon's proprietary format; KindleGen is discontinued. EPUB 3 is the open standard and the only output format in v1.
- **No PDF reflow.** Turning a fixed-layout PDF into a reflowable EPUB is a different product. v1 builds EPUBs from Markdown and HTML only.
- **Local validation only.** `validate` checks structure — mimetype first and stored, container, OPF metadata, manifest, spine, well-formed XML. That is **not** EPUBCheck certification, and ebookit never claims it is.
- **No cover image in v1.** Chapters, TOC and CSS are supported; a cover page is a v2 job.
- **Token saving is 3.3x, just over the 3x target.** The spec is short, but so is a hand-written Pandoc script — the saving comes from not writing the script, the metadata file and the validation step by hand. Both numbers are in the repo (`benches/pandoc-workflow.sh`) so anyone can check the arithmetic.

## Install

```sh
cargo install --git https://github.com/creatorops-studio/ebookit
```

Or download the `ebookit` binary from the [v0.1.0 release](https://github.com/creatorops-studio/ebookit/releases/tag/v0.1.0) (Linux x86_64). Single static binary, no runtime dependencies.

## Quickstart (1 minute)

```sh
# 1. Write a sample book spec + chapters
ebookit template --output sample-book
# wrote sample book to sample-book

# 2. Build the EPUB (one command)
ebookit build sample-book/sample-book.json --output book.epub
# wrote book.epub (6720 bytes, 5 chapter(s), The Rust CLI Handbook)

# 3. Validate it (structure only — not EPUBCheck)
ebookit validate book.epub
# valid: 5 chapter(s), 10 entries, "The Rust CLI Handbook"

# 4. Read / set metadata
ebookit metadata book.epub
ebookit metadata --set title="Renamed Book" book.epub --output renamed.epub

# 5. Extract the text back out
ebookit extract book.epub --output book.txt
```

## The spec (one JSON file)

```json
{
  "title": "The Rust CLI Handbook",
  "author": "CreatorOps Studio",
  "language": "en",
  "description": "A sample book about building small, fast command-line tools in Rust.",
  "chapters": [
    { "title": "Why Small Tools", "file": "chapter-01.md" },
    { "title": "One Binary, No Runtime", "markdown": "# One Binary\n\nInline Markdown works too.\n" },
    { "title": "Raw HTML", "html": "<p>An HTML fragment, used as-is.</p>" }
  ]
}
```

Each chapter sets exactly one of `file` (Markdown, relative to the spec file), `markdown` (inline) or `html` (inline fragment). Limits: 1–200 chapters, spec ≤ 1 MiB, chapter file ≤ 2 MiB, total input ≤ 20 MiB.

## Benchmarks

Measured on this VM (1.5 shared CPUs, release binary `ebookit` 2,887,128 B, sha256 `c0218f136514b2471bdc0c9eb2f3f1f96c93d192936592b08d8341309a62c07b`), mean of 3 runs, sample book `examples/sample-book.json` (5 chapters, ~5.5 KB Markdown):

| Metric | Value |
|---|---|
| Build (sample book) | 2.3–4.3 ms mean (runs 4.3 / 3.4 / 2.3) |
| Cold start (`--version`) | 1.7–3.2 ms |
| Peak RSS | 4,176–4,392 KiB (~4.1–4.3 MiB) |
| Binary | 2,887,128 B |
| Sample EPUB | ~6,720 B (6,719–6,721 B across runs) |
| Token saving | **3.3x** (spec 132 tokens vs hand-written Pandoc workflow 433 tokens; tokens ≈ chars/4, see `benches/pandoc-workflow.sh` and `benches/metadata.yaml`) |

The post-audit binary is a little slower than the pre-audit one (build 2.8 ms, cold start 2.1 ms, RSS 4,376 KiB) — the difference is the new HTML/CSS sanitizer, the bounded MCP line reader and the streamed zip entry caps. Re-measured 7/12/2026 after the serde_json 1.0.157 upgrade: build 2.3–4.3 ms, cold start 1.7–3.2 ms, RSS 4,176–4,392 KiB (numbers vary with VM load). Reproduce it with `ebookit bench` (run from the repo root).

## MCP server

```sh
ebookit mcp
```

Four tools: `build_epub`, `validate_epub`, `epub_metadata`, `extract_text`. Add the server block from the repo to your MCP config for Claude Code, Cursor or Codex. Lines are capped at 1 MiB; an overlong line is drained before the error is reported so the stream stays in sync.

## Security

- The binary makes **zero network calls** and never executes code from a spec, a chapter or an EPUB: specs are parsed as data only, Markdown is converted to XHTML, EPUB XML is parsed with a real parser that never resolves external entities.
- Chapter HTML/CSS is sanitized before it is written into the EPUB: `<script>`, `<iframe>`, `<object>`, `<embed>`, `<applet>`, `<base>`, `<form>`, `<meta>` and `<link>` elements are dropped, `on*` event-handler attributes are stripped, `javascript:` / `data:text/html` / `vbscript:` URLs are removed (even when entity-encoded), remote auto-fetch sources (`<img src>`, CSS `@import`, remote `url()`) are removed. Remote `https:` links in `<a href>` are kept — they are user-initiated, not auto-fetched, and standard EPUB practice.
- Caps on every size and count (see "The spec" above, plus EPUB entries ≤ 10,000, total ≤ 100 MiB, entry ≤ 20 MiB), so a hostile file cannot exhaust memory or disk. Declared zip entry sizes are never trusted: entries are streamed through a 20 MiB cap and a 100 MiB cumulative cap, and duplicate entry names are rejected.
- `--output` is refused when it is a symlink, a hardlink, or the same file as an input.
- Terminal output escapes control characters, raw ANSI and bidi/invisible Unicode.
- Full audit report: `~/workspace/security-audits/ebookit/run-1/` (Gate 1 + Gate 2, findings fixed at source with regression tests).

## Contributing

```sh
cargo test            # 46 tests (40 unit + 6 integration), debug + release
cargo fmt --check     # clean
cargo build --release # the shipped binary
```

## License

MIT. The free core is open source forever. Pro (coming later, $10–29/month) adds presets, brand kits and a Cloud API — it is a separate closed-source tier under a Commercial License (`docs/COMMERCIAL-LICENSE.md`, draft).

## Product page

https://creatorops-studio.com/products/ebookit
