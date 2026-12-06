//! ebookit — build, validate, read and extract EPUB 3 e-books from one
//! offline Rust binary. No DRM removal, no MOBI/KF8, no network.

mod bench;
mod epub;
mod extract;
mod mcp;
mod md;
mod metadata;
mod sanitize;
mod spec;
mod util;
mod validate;

use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::bench::{print_bench, run_bench};
use crate::epub::{build_epub, read_spec};
use crate::extract::extract_text;
use crate::metadata::{read_metadata, set_metadata};
use crate::util::{esc, write_stdout, MAX_EXTRACT_CHARS};
use crate::validate::validate_epub;

#[derive(Parser)]
#[command(
    name = "ebookit",
    version,
    about = "Build, validate and convert EPUB 3 e-books — offline, in Rust, for AI agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build an EPUB 3 from a book spec JSON file.
    Build {
        /// Path to the book spec JSON.
        spec: PathBuf,
        /// Output EPUB path.
        #[arg(short, long)]
        output: PathBuf,
        /// Print machine-readable JSON instead of human text.
        #[arg(long)]
        json: bool,
    },
    /// Validate an EPUB structurally (NOT official EPUBCheck).
    Validate {
        /// Path to the EPUB file.
        epub: PathBuf,
        /// Print machine-readable JSON instead of human text.
        #[arg(long)]
        json: bool,
    },
    /// Read EPUB metadata, or set fields with --set (needs --output).
    Metadata {
        /// Path to the EPUB file.
        epub: PathBuf,
        /// Set a field: title, creator, language, identifier, description.
        /// Repeatable. Requires --output.
        #[arg(long, value_name = "FIELD=VALUE")]
        set: Vec<String>,
        /// Output EPUB path for the rewritten file.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Print machine-readable JSON instead of human text.
        #[arg(long)]
        json: bool,
    },
    /// Extract plain text from an EPUB's spine documents, in order.
    Extract {
        /// Path to the EPUB file.
        epub: PathBuf,
        /// Output text file (default: stdout).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Maximum characters to extract (default 1000000).
        #[arg(long, default_value_t = MAX_EXTRACT_CHARS)]
        max_chars: usize,
        /// Print machine-readable JSON (per-chapter array) instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Benchmark: build the sample book 3 times, report timings.
    Bench {
        /// Print machine-readable JSON instead of human text.
        #[arg(long)]
        json: bool,
    },
    /// Run the MCP server on stdio.
    Mcp,
    /// Write a sample book spec JSON (and sample chapters) to a directory.
    Template {
        /// Directory to write the sample into (created if needed).
        #[arg(short, long, default_value = "sample-book")]
        output: PathBuf,
        /// Overwrite existing sample files (without this, existing files
        /// are left untouched and the command fails).
        #[arg(long)]
        force: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Commands::Build { spec, output, json } => cmd_build(&spec, &output, json),
        Commands::Validate { epub, json } => cmd_validate(&epub, json),
        Commands::Metadata {
            epub,
            set,
            output,
            json,
        } => cmd_metadata(&epub, &set, output.as_deref(), json),
        Commands::Extract {
            epub,
            output,
            max_chars,
            json,
        } => cmd_extract(&epub, output.as_deref(), max_chars, json),
        Commands::Bench { json } => cmd_bench(json),
        Commands::Mcp => ExitCode::from(mcp::run_mcp() as u8),
        Commands::Template { output, force } => cmd_template(&output, force),
    }
}

fn cmd_build(spec_path: &Path, output: &Path, json: bool) -> ExitCode {
    let spec = match read_spec(spec_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = spec.validate_shape() {
        eprintln!("error: invalid spec: {e}");
        return ExitCode::from(1);
    }
    let spec_dir = match spec_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."), // bare filename: the spec lives in the cwd
    };
    let mut inputs: Vec<PathBuf> = vec![spec_path.to_path_buf()];
    for ch in &spec.chapters {
        if let Some(f) = &ch.file {
            inputs.push(spec_dir.join(f));
        }
    }
    match build_epub(&spec, spec_dir, output, &inputs) {
        Ok(r) => {
            if json {
                let _ = write_stdout(
                    &serde_json::json!({
                        "output": output.display().to_string(),
                        "title": r.title,
                        "chapters": r.chapters,
                        "bytes": r.output_bytes,
                        "identifier": r.identifier
                    })
                    .to_string(),
                );
            } else {
                let _ = write_stdout(&format!(
                    "wrote {} ({} bytes, {} chapter(s), {})",
                    esc(&output.display().to_string()),
                    r.output_bytes,
                    r.chapters,
                    esc(&r.title)
                ));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_validate(epub: &Path, json: bool) -> ExitCode {
    match validate_epub(epub) {
        Ok(v) => {
            if json {
                let _ = write_stdout(&serde_json::to_string(&v).unwrap_or_default());
            } else if v.valid {
                let _ = write_stdout(&format!(
                    "valid: {} chapter(s), {} entries{}",
                    v.chapters,
                    v.entries,
                    v.title
                        .as_deref()
                        .map(|t| format!(", {:?}", esc(t)))
                        .unwrap_or_default()
                ));
                for w in &v.warnings {
                    let _ = write_stdout(&format!("warning: {}", esc(w)));
                }
            } else {
                for e in &v.errors {
                    let _ = write_stdout(&format!("error: {}", esc(e)));
                }
                for w in &v.warnings {
                    let _ = write_stdout(&format!("warning: {}", esc(w)));
                }
            }
            if v.valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

fn cmd_metadata(epub: &Path, sets: &[String], output: Option<&Path>, json: bool) -> ExitCode {
    if sets.is_empty() {
        match read_metadata(epub) {
            Ok(m) => {
                if json {
                    let _ = write_stdout(&serde_json::to_string(&m).unwrap_or_default());
                } else {
                    let _ = write_stdout(&format!(
                        "title: {}",
                        esc(m.title.as_deref().unwrap_or("(none)"))
                    ));
                    let _ = write_stdout(&format!(
                        "creator: {}",
                        esc(m.creator.as_deref().unwrap_or("(none)"))
                    ));
                    let _ = write_stdout(&format!(
                        "language: {}",
                        esc(m.language.as_deref().unwrap_or("(none)"))
                    ));
                    let _ = write_stdout(&format!(
                        "identifier: {}",
                        esc(m.identifier.as_deref().unwrap_or("(none)"))
                    ));
                    if let Some(d) = &m.description {
                        let _ = write_stdout(&format!("description: {}", esc(d)));
                    }
                    if let Some(mo) = &m.modified {
                        let _ = write_stdout(&format!("modified: {}", esc(mo)));
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        }
    } else {
        let out = match output {
            Some(o) => o,
            None => {
                eprintln!(
                    "error: --set needs --output (the input file is never rewritten in place)"
                );
                return ExitCode::from(2);
            }
        };
        let mut parsed: Vec<(String, String)> = Vec::new();
        for s in sets {
            match s.split_once('=') {
                Some((k, v)) if !k.is_empty() => {
                    parsed.push((k.to_string(), v.to_string()));
                }
                _ => {
                    eprintln!("error: --set must look like FIELD=VALUE (got {s:?})");
                    return ExitCode::from(2);
                }
            }
        }
        match set_metadata(epub, out, &parsed) {
            Ok(m) => {
                if json {
                    let _ = write_stdout(&serde_json::to_string(&m).unwrap_or_default());
                } else {
                    let _ = write_stdout(&format!(
                        "wrote {} (title: {})",
                        esc(&out.display().to_string()),
                        esc(m.title.as_deref().unwrap_or("(none)"))
                    ));
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        }
    }
}

fn cmd_extract(epub: &Path, output: Option<&Path>, max_chars: usize, json: bool) -> ExitCode {
    match extract_text(epub, max_chars) {
        Ok((chapters, total, truncated)) => {
            if json {
                let arr: Vec<serde_json::Value> = chapters
                    .iter()
                    .map(|c| serde_json::json!({"title": c.title, "text": c.text}))
                    .collect();
                let _ = write_stdout(
                    &serde_json::json!({
                        "chapters": arr,
                        "total_chars": total,
                        "truncated": truncated
                    })
                    .to_string(),
                );
            } else {
                let mut text = String::new();
                for c in &chapters {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&c.text);
                    text.push('\n');
                }
                match output {
                    Some(p) => {
                        if let Err(e) = crate::util::check_output_path(p, &[epub]) {
                            eprintln!("error: refusing to write {}: {e}", p.display());
                            return ExitCode::from(2);
                        }
                        if let Err(e) = std::fs::write(p, &text) {
                            eprintln!("error: cannot write {}: {e}", p.display());
                            return ExitCode::from(2);
                        }
                        let _ = write_stdout(&format!(
                            "wrote {} ({} chars, {} chapter(s){})",
                            esc(&p.display().to_string()),
                            total,
                            chapters.len(),
                            if truncated { ", truncated at cap" } else { "" }
                        ));
                    }
                    None => {
                        let _ = write_stdout(&text);
                        if truncated {
                            eprintln!("note: output truncated at the {max_chars} char cap");
                        }
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

fn cmd_bench(json: bool) -> ExitCode {
    match run_bench() {
        Ok(r) => {
            print_bench(&r, json);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

const SAMPLE_SPEC: &str = r#"{
  "title": "A Sample Book",
  "author": "CreatorOps Studio",
  "language": "en",
  "description": "A small sample book built by ebookit.",
  "chapters": [
    { "title": "Chapter One", "file": "chapter-01.md" },
    { "title": "Chapter Two", "file": "chapter-02.md" }
  ]
}
"#;

const SAMPLE_CH1: &str = r#"# Chapter One

This is the first chapter of a sample book built by **ebookit**.

- One offline binary
- No Python, no Java, no upload
- Markdown in, valid EPUB 3 out

> A quote to show blockquotes work.
"#;

const SAMPLE_CH2: &str = r#"# Chapter Two

The second chapter shows a table and some code:

| Tool | Language | Offline |
|------|----------|---------|
| ebookit | Rust | yes |
| Pandoc | Haskell | yes |
| Calibre | Python | yes |

Inline `code` and a [link](https://creatorops-studio.com) work too.
"#;

fn cmd_template(output: &Path, force: bool) -> ExitCode {
    if let Err(e) = std::fs::create_dir_all(output) {
        eprintln!("error: cannot create {}: {e}", output.display());
        return ExitCode::from(2);
    }
    for (name, content) in [
        ("sample-book.json", SAMPLE_SPEC),
        ("chapter-01.md", SAMPLE_CH1),
        ("chapter-02.md", SAMPLE_CH2),
    ] {
        let p = output.join(name);
        if p.exists() && !force {
            eprintln!(
                "error: {} already exists — refusing to overwrite (pass --force to replace it)",
                p.display()
            );
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(&p, content) {
            eprintln!("error: cannot write {}: {e}", p.display());
            return ExitCode::from(2);
        }
    }
    let _ = write_stdout(&format!(
        "wrote sample book to {} (run: ebookit build {}/sample-book.json --output book.epub)",
        esc(&output.display().to_string()),
        esc(&output.display().to_string())
    ));
    ExitCode::SUCCESS
}
