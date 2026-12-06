# Measuring What Matters

A benchmark is a claim, and a claim needs a reproduction. This book's
tool reports four numbers for every build:

| Metric | What it means |
|--------|---------------|
| Build time | Milliseconds to turn the spec into an EPUB |
| Cold start | Milliseconds from exec to `--version` output |
| Peak RSS | The most memory the process held at once |
| Token saving | Spec tokens vs the hand-written alternative |

Token saving is the one agents care about most. The unit is
`characters / 4`, the usual rough token estimate. The baseline is the
hand-written Pandoc workflow in `benches/pandoc-workflow.sh`: a build
script, a metadata YAML file, and an EPUBCheck run. If the spec plus
one command is shorter than that script, the tool saves tokens — and
the README prints both numbers so anyone can check the arithmetic.

Two rules keep the numbers honest:

1. **Mean of 3 runs.** One run is noise; three runs is a number.
2. **Report the slow parts too.** This tool's EPUB build is fast,
   but the benchmark also reports the binary size and the peak RSS,
   not just the flattering figure.
