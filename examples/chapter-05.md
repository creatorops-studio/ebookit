# Shipping It

A free core earns trust by being exactly what it says on the cover:
open source, offline, and honest about its limits. The limits of
this tool, stated plainly:

- **No DRM removal.** Ever. Removing DRM is illegal under DMCA
  §1201, and a tool that did it would not be a tool you could trust.
  Encrypted EPUBs are reported, never stripped.
- **No MOBI/KF8.** Amazon's format, KindleGen discontinued. EPUB 3
  is the open standard; it is the only output.
- **No PDF reflow.** Turning a fixed-layout PDF into a reflowable
  EPUB is a different product. This one builds EPUBs from Markdown
  and HTML.
- **Local validation only.** The validator checks structure —
  mimetype first and stored, container, OPF, manifest, spine,
  well-formed XML. That is not EPUBCheck certification, and the
  tool never claims it is.

What ships is a single static binary, an MCP server for agents, and
a README that tells you the numbers before you install it. The Pro
tier — presets, brand kits, a Cloud API — comes later, after the
free tools have earned their stars.

*The end.*
