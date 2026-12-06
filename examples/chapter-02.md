# One Binary, No Runtime

The strongest promise a CLI can make is: *copy this one file and run
it.* No Python interpreter, no Java runtime, no Node modules, no
`pip install` step that fails on a fresh machine.

Rust gives you that by default. A release build with `strip = true`,
`lto = "fat"` and `codegen-units = 1` produces a single static
binary, usually a few megabytes, that runs anywhere the OS matches.

That matters twice over for e-books. The classic tools in this space
are:

1. **Calibre** — the gold standard, free, but a full desktop suite
   with a Python runtime and a GUI.
2. **Pandoc** — free, scriptable, but a Haskell binary with a long
   list of flags and a separate metadata file to keep in sync.
3. **Sigil** — a fine EPUB editor, but an editor, not a pipeline step.

None of them is wrong. They are just not *one command from one JSON
spec*. That is the gap this book's tool fills — and the gap is
honest: if you already have Calibre installed, you do not need a new
tool. If you are an agent that needs an EPUB in one shot, you do.
