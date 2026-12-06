# Why Small Tools

A small tool does one job, does it well, and gets out of the way.
When an AI agent needs to fill a PDF form, check a subtitle file, or
build an e-book, it does not want a desktop application with a
graphical interface. It wants a command it can run, a file it can
read, and an exit code it can trust.

**Small tools win on three axes:**

- *Start fast.* A cold start under 10 ms means the tool disappears
  into the pipeline instead of dominating it.
- *Stay offline.* No network call means no API key, no account, and
  no surprise outage at 3 a.m.
- *Speak machine.* JSON out, a non-zero exit code on failure, and an
  error message a program can parse.

> The best interface for an agent is no interface at all — just a
> binary and a contract.

This book is about building tools like that in Rust. Each chapter is
short on purpose. The sample text here exists so the benchmark has
something real to chew on, not lorem ipsum.
