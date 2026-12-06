# Security policy

## Reporting a vulnerability

Do not open a public issue. Email the maintainer via the contact listed on
https://creatorops-studio.com and describe the issue, the affected
version, and steps to reproduce. We will acknowledge within 5 business days.

## Scope notes

- This tool reads a book spec (JSON) and Markdown/HTML chapters you point
  it at, and writes one EPUB (or text file) you name. It never uploads
  anything anywhere: the free build makes zero network calls.
- It never executes code from a spec, a chapter or an EPUB: specs are
  parsed as data only, Markdown is converted to XHTML, EPUB XML is
  parsed with a real parser that never resolves external entities.
- It never strips DRM. An EPUB containing `META-INF/encryption.xml` is
  reported by `validate` and never modified to remove it (DMCA §1201).
- It never writes MOBI/KF8. EPUB 3 is the only output format.
- It never writes to the spec or the chapter files (read-only by design).
  `--output` writes only the file you name, after checking the path is
  not a symlink, not a hardlink, and not an input file itself.
- Sizes are capped: spec 1 MiB, chapter file 2 MiB, total book input
  20 MiB, 1–200 chapters; EPUB entries ≤ 10,000, total ≤ 100 MiB,
  entry ≤ 20 MiB; extracted text ≤ 1,000,000 chars by default.
  A hostile file is refused with a clear error instead of exhausting
  memory or disk. Declared zip entry sizes are never trusted:
  entries are streamed through a 20 MiB cap and a 100 MiB cumulative
  cap, and duplicate entry names are rejected.
- Chapter HTML/CSS is sanitized before it is written into the EPUB
  (see README, "Security"): active content, event handlers,
  `javascript:` URLs and remote auto-fetch sources are removed.
  Remote `https:` links in `<a href>` are kept — they are
  user-initiated, not auto-fetched, and standard EPUB practice.
