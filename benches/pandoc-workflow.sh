#!/bin/sh
# Hand-written Pandoc workflow for the sample book — the baseline for
# ebookit's token-saving benchmark. This is what an agent has to write
# by hand (script + metadata file + EPUBCheck run) when it does NOT
# have ebookit. Tokens are counted as characters / 4 over this file
# plus metadata.yaml (see benches/metadata.yaml).
set -eu

BOOK="The Rust CLI Handbook"
AUTHOR="CreatorOps Studio"
LANG="en"
OUT="book.epub"

# 1. Metadata file (kept in sync with the script by hand).
cat > metadata.yaml <<'YAML'
---
title: "The Rust CLI Handbook"
author: "CreatorOps Studio"
lang: en
description: "A sample book about building small, fast command-line tools in Rust. Built with ebookit from Markdown."
identifier: "urn:uuid:00000000-0000-0000-0000-000000000000"
date: "2026-12-06"
toc: true
toc-depth: 2
epub-chapter-level: 1
...
YAML

# 2. One pandoc call per chapter is not enough: pandoc needs the
# whole book in one invocation, in order, with the metadata file.
pandoc \
  --from markdown \
  --to epub3 \
  --metadata-file metadata.yaml \
  --toc \
  --toc-depth 2 \
  --epub-chapter-level 1 \
  --epub-metadata metadata.xml \
  --output "$OUT" \
  examples/chapter-01.md \
  examples/chapter-02.md \
  examples/chapter-03.md \
  examples/chapter-04.md \
  examples/chapter-05.md

# 3. Pandoc does not validate the EPUB it writes, so check it.
# (epubcheck is a separate Java download; java -jar epubcheck.jar.)
if command -v epubcheck >/dev/null 2>&1; then
  epubcheck "$OUT"
else
  echo "epubcheck not installed — validation skipped (install it from https://github.com/w3c/epubcheck)"
fi

# 4. Read the metadata back out again for the report.
pandoc --from epub --to plain "$OUT" | head -c 2000
echo
echo "Built $OUT"
