# Parsing Input Safely

Every file a tool reads is untrusted input, even when it came from
the user five minutes ago. A book spec is JSON; a chapter is
Markdown; an EPUB is a zip full of XML. Each format has its own way
to hurt you:

- **JSON** can nest 10,000 levels deep and blow the stack.
- **Markdown** can carry raw HTML, including `<script>` tags and
  links to `javascript:` URLs.
- **Zip** can lie about sizes, hide `../` paths, and expand a 1 KB
  file into gigabytes (the classic zip bomb).
- **XML** can carry entity expansions and external DTD references.

The defences are boring and they work:

- Cap every size before you read: spec 1 MiB, chapter 2 MiB, EPUB
  entry 20 MiB, EPUB total 100 MiB.
- Cap every count: 200 chapters, 10,000 zip entries.
- Reject `..` in zip entry names, and never follow a symlink to
  write an output.
- Never resolve an external entity. Never expand one you did not
  define. Check the XML is well-formed with a real parser instead of
  a regular expression.

```rust
// The shape of every guard in this codebase:
let bytes = read_file_capped(path, MAX_CHAPTER_BYTES)?;
let text = String::from_utf8(bytes)?; // reject non-UTF-8, don't guess
```

A tool that refuses a hostile file with a clear error is not being
picky. It is doing its job.
