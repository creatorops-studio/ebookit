# Reddit drafts — ebookit (DRAFTS ONLY, never post without permission)
# Post ONLY after the repo is live (GitHub flag lifted) and main chat says go.
# r/opensource: LATER post (after the combined first-3-tools post has aged
# + community contributions in between, keeping self-promo <10%).
# r/rust: weekly-thread comment only (no standalone showcase — the tool is
# <4 months old and Rule 7 forbids showcase posts for it).
# Other subs (ebooks, self-publishing, writing) were NOT checked — do NOT
# draft or post there until their live rules are read.

## r/opensource — LATER post (flair: Promotional, Rule 2 <10% self-promo, Rule 4 MIT LICENSE ✓, Rule 6 participate in discussion)
Title: ebookit — build a valid EPUB 3 from one JSON spec (offline Rust CLI + MCP)

Body:
I built ebookit because every time an AI agent wanted an EPUB it had to hand-write a Pandoc build script, keep a metadata YAML in sync, and run EPUBCheck separately — or install the whole of Calibre.

ebookit is one offline Rust binary: a JSON spec in (title, author, chapters as Markdown files, inline Markdown or HTML), a valid EPUB 3 out — mimetype first and stored, OPF, nav TOC, stylesheet. `validate`, `metadata` (read/set) and `extract` included. MCP server with four tools (`build_epub`, `validate_epub`, `epub_metadata`, `extract_text`).

Honest numbers, measured on a small VM (in the README):
- 3.3x fewer tokens than the hand-written Pandoc workflow (132 vs 433 tokens, chars/4)
- Build the 5-chapter sample book in ~5 ms, cold start ~3 ms, peak RSS ~4.4 MiB
- Single static binary, 2.8 MB, no Python, no Java, no upload

Honest limits: no DRM removal ever (DMCA §1201 — encrypted EPUBs are reported, never stripped), no MOBI/KF8, no PDF reflow, no cover image in v1, and validation is a local structural check, not EPUBCheck certification. Calibre is still the gold standard and free — ebookit is for agents that want one command.

Repo: https://github.com/creatorops-studio/ebookit (MIT, free)
Product page: https://creatorops-studio.com/products/ebookit

## r/rust — weekly "What's Everyone Working on This Week?" thread comment ONLY
One short comment, disclosing "I built this": ebookit, a Rust CLI that builds valid EPUB 3 e-books from one JSON spec (Markdown → XHTML via pulldown-cmark, zip via the zip crate, XML via quick-xml), offline, with an MCP server. 3.3x fewer tokens than the hand-written Pandoc workflow, ~5 ms builds. No DRM removal, no MOBI. MIT.
