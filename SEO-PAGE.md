# SEO page content — ebookit (for https://creatorops-studio.com/products/ebookit)
# Prepared by the free-round builder. The SEO team adds this page to the
# website AFTER the repo is live. Do not publish before the repo exists.

## Page meta
- Slug: /products/ebookit
- Title: ebookit — Free Open-Source EPUB Builder & Converter CLI for AI Agents | CreatorOps Studio
- Meta description: Build a valid EPUB 3 e-book from one JSON spec — Markdown/HTML in, validated EPUB out, with a free offline Rust CLI. MCP server for Claude Code, Cursor & Codex. No cloud, no API key. MIT licensed.
- Keywords: epub builder cli, markdown to epub, epub converter cli, calibre alternative, epub validator cli, epub metadata cli, mcp ebook, claude code epub
- Canonical: https://creatorops-studio.com/products/ebookit
- Repo: https://github.com/creatorops-studio/ebookit

## JSON-LD (SoftwareApplication)
```json
{
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  "name": "ebookit",
  "applicationCategory": "DeveloperApplication",
  "operatingSystem": "Windows, macOS, Linux",
  "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
  "license": "https://opensource.org/licenses/MIT",
  "programmingLanguage": "Rust",
  "url": "https://creatorops-studio.com/products/ebookit",
  "downloadUrl": "https://github.com/creatorops-studio/ebookit",
  "softwareVersion": "0.1.0",
  "description": "Free open-source EPUB 3 builder & converter CLI for AI agents — Markdown/HTML to a valid EPUB 3 in one command, with validation, metadata and text extraction. Offline, in Rust. MCP server included."
}
```

## H1
ebookit — Free Open-Source EPUB Builder & Converter CLI for AI Agents

## Intro (answers the search query in the first paragraph — OPTIMIZED hook, use verbatim)
ebookit — Calibre for AI Agents: Build a valid EPUB 3 e-book from one JSON spec. Skip hand-written Pandoc scripts and metadata files — get a validated e-book in one command with 3.3x fewer tokens. Offline, fast, and free.

## H2 sections
### One JSON spec, one e-book
`ebookit build book.json --output book.epub` turns a spec — title, author, language, chapters as Markdown files, inline Markdown or HTML fragments — into a valid EPUB 3: mimetype first and stored, container, OPF with metadata, nav TOC, stylesheet, and one XHTML document per chapter. `ebookit template --output sample-book` writes a starter spec with two chapters so you can try it in a minute.

### Validate, read and set metadata, extract text
`ebookit validate` checks the structure (mimetype, container, OPF metadata, manifest, spine, well-formed XML) and reports encrypted/DRM content instead of touching it. `ebookit metadata` reads title, creator, language, identifier and description; `--set title=... --output out.epub` rewrites the metadata while copying every other entry verbatim. `ebookit extract` pulls the plain text back out in reading order.

### Built for AI agents first
MCP server with four tools (`build_epub`, `validate_epub`, `epub_metadata`, `extract_text`). An agent that wants the same book without ebookit hand-writes a Pandoc build script plus a metadata YAML file and an EPUBCheck run (433 tokens); ebookit does the same job from a 132-token spec plus one command — 3.3x fewer tokens, measured (tokens ≈ chars/4, see the repo README for the full benchmark and the reproduction files).

### Honest about the limits
No DRM removal, ever (DMCA §1201) — encrypted EPUBs are reported, never stripped. No MOBI/KF8 (Amazon's format, KindleGen discontinued). No PDF reflow, no cover image in v1. Validation is a local structural check, not official EPUBCheck certification. If you already have Calibre installed, you do not need ebookit — it is for agents and pipelines that want one offline binary.

### Free, offline, MIT
Single static binary (2.8 MB), no cloud, no account. No Python runtime, no Java, no upload. Free core is the whole builder; Pro (coming later, $10–29/month) adds presets, brand kits and a Cloud API.

## FAQ (for the page + AI search)
- **Is ebookit really free?** Yes — MIT licensed, free core forever. Pro is a separate paid tier for presets/brand-kits/API features.
- **Does it work offline?** Yes. 100% local; no network calls at all in the free build.
- **How fast is it?** ~5 ms to build the 5-chapter sample book, ~3 ms cold start, ~4.4 MiB peak RSS, measured (mean of 3 runs). The README publishes the full benchmark table.
- **Does it replace Calibre?** No — Calibre is the gold standard and free, with a full library manager and editor. ebookit is one offline binary for agents that want an EPUB from one JSON spec with no install beyond the binary.
- **Can it remove DRM?** No, and it never will. Removing DRM is illegal under DMCA §1201. Encrypted EPUBs are reported by `validate` and left alone.
- **What formats does it output?** EPUB 3 only (`.epub`), plus plain-text extraction. No MOBI/KF8, no PDF.
- **How do I use it with Claude Code?** Add the MCP server block from the repo README to your MCP config; the agent gets `build_epub`, `validate_epub`, `epub_metadata`, `extract_text`.

## Screenshots / media to capture for the page
- Terminal: `template` + `build` + `validate` on the sample book (5 chapters, 6,720 B EPUB).
- Terminal: `metadata` output and `metadata --set` rewrite.
- Terminal: `bench` output (3.3x tokens, build/RSS table).
- The demo GIF from the repo (template → build → validate → metadata → extract).
