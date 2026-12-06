#!/bin/sh
# Demo: template a sample book, build it, validate it, read metadata,
# extract text. Run from the repo root: ./demo/demo.sh
# Requires a release build: cargo build --release (the GIF must show the
# release binary's size and timings, matching the README benchmark table).
BIN="${BIN:-./target/release/ebookit}"
if [ ! -x "$BIN" ]; then
  echo "building first..."
  cargo build --release --quiet
fi
cd "$(dirname "$0")/.."
echo "\$ ebookit template --output /tmp/eb-demo-book"
"$BIN" template --output /tmp/eb-demo-book
echo
echo "\$ ebookit build examples/sample-book.json --output /tmp/eb-demo.epub"
"$BIN" build examples/sample-book.json --output /tmp/eb-demo.epub
echo
echo "\$ ebookit validate /tmp/eb-demo.epub"
"$BIN" validate /tmp/eb-demo.epub
echo
echo "\$ ebookit metadata /tmp/eb-demo.epub"
"$BIN" metadata /tmp/eb-demo.epub
echo
echo "\$ ebookit extract /tmp/eb-demo.epub | head -6"
"$BIN" extract /tmp/eb-demo.epub | head -6
echo
echo "\$ ebookit bench"
"$BIN" bench
