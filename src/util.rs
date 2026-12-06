//! Shared helpers: terminal escaping, capped file reads, output-path guards,
//! and a small UTC timestamp formatter (no chrono dependency).

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path};

/// Maximum bytes for a book spec JSON file.
pub const MAX_SPEC_BYTES: u64 = 1_048_576; // 1 MiB
/// Maximum bytes for one Markdown/HTML chapter file.
pub const MAX_CHAPTER_BYTES: u64 = 2_097_152; // 2 MiB
/// Maximum total bytes of chapter input for one book.
pub const MAX_BOOK_INPUT_BYTES: u64 = 20_971_520; // 20 MiB
/// Maximum number of chapters in one book.
pub const MAX_CHAPTERS: usize = 200;
/// Maximum bytes for one EPUB entry read into memory.
pub const MAX_ENTRY_BYTES: u64 = 20_971_520; // 20 MiB
/// Maximum total uncompressed bytes of an EPUB.
pub const MAX_EPUB_BYTES: u64 = 104_857_600; // 100 MiB
/// Maximum entries in an EPUB zip.
pub const MAX_EPUB_ENTRIES: usize = 10_000;
/// Maximum characters of extracted text (default).
pub const MAX_EXTRACT_CHARS: usize = 1_000_000;

/// Escape a string for safe terminal display: control characters, raw ANSI
/// ESC, and bidi / invisible Unicode (Cf, Zl, Zp, tag chars) become
/// `\u{XXXX}` escapes. Everything else passes through unchanged.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let cp = c as u32;
        let invisible = matches!(c, '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}')
            || (0x200b..=0x200f).contains(&cp)
            || (0x202a..=0x202e).contains(&cp)
            || (0x2060..=0x206f).contains(&cp)
            || (0xfeff..=0xfeff).contains(&cp)
            || (0xfff9..=0xfffb).contains(&cp)
            || (0xe0000..=0xe007f).contains(&cp)
            || c.is_control();
        if invisible {
            out.push_str(&format!("\\u{{{cp:04x}}}"));
        } else {
            out.push(c);
        }
    }
    out
}

/// Read a whole file, refusing it when it is larger than `cap` bytes.
/// The length is checked before reading, and the read itself is capped
/// with `take(cap + 1)` so a file whose reported length is 0 (devices,
/// procfs, pipes) cannot be read unboundedly: /dev/zero hits the cap
/// and errors, /dev/null reads as empty. No non-regular-file rejection
/// is needed — the cap bounds every read regardless of reported length.
pub fn read_file_capped(path: &Path, cap: u64) -> io::Result<Vec<u8>> {
    let f = File::open(path)?;
    let md = f.metadata()?;
    if md.len() > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file {} is {} bytes, over the {} byte cap",
                path.display(),
                md.len(),
                cap
            ),
        ));
    }
    let mut buf = Vec::with_capacity(md.len() as usize);
    let mut limited = f.take(cap + 1);
    limited.read_to_end(&mut buf)?;
    if buf.len() as u64 > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file {} grew past the {} byte cap while reading",
                path.display(),
                cap
            ),
        ));
    }
    Ok(buf)
}

/// Check an output path before writing. Refuses: a symlink, a hardlink
/// (nlink > 1), a path that is one of the inputs (same file), and a
/// directory. Returns the canonicalised output path on success.
pub fn check_output_path(output: &Path, inputs: &[&Path]) -> Result<(), String> {
    if output.is_symlink() {
        return Err(format!(
            "refusing to write to symlinked output {}",
            esc(&output.display().to_string())
        ));
    }
    if output.exists() {
        let md = std::fs::metadata(output).map_err(|e| e.to_string())?;
        if md.is_dir() {
            return Err(format!(
                "output {} is a directory",
                esc(&output.display().to_string())
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if md.nlink() > 1 {
                return Err(format!(
                    "refusing to truncate hardlinked file {}",
                    esc(&output.display().to_string())
                ));
            }
        }
    }
    let out_canon = std::fs::canonicalize(output).unwrap_or_else(|_| {
        let parent = output.parent().unwrap_or_else(|| Path::new("."));
        let abs_parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        abs_parent.join(output.file_name().unwrap_or_default())
    });
    for input in inputs {
        if let Ok(in_canon) = std::fs::canonicalize(input) {
            if in_canon == out_canon {
                return Err(format!(
                    "output {} is the same file as input {}",
                    esc(&output.display().to_string()),
                    esc(&input.display().to_string())
                ));
            }
        }
    }
    Ok(())
}

/// Is this zip entry name safe to read? Rejects absolute paths and any
/// `..` component (path traversal out of the EPUB).
pub fn entry_name_safe(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    let p = Path::new(name);
    for comp in p.components() {
        if matches!(comp, Component::ParentDir) {
            return false;
        }
    }
    true
}

/// Write a line to stdout without panicking on a broken pipe (e.g. the
/// caller closed the pipe). Returns false when the write failed.
pub fn write_stdout(s: &str) -> bool {
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    match writeln!(lock, "{s}") {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(_) => false,
    }
}

/// Current UTC time as ISO 8601 (`2026-12-06T03:24:00Z`), computed from
/// the Unix epoch without a date library (civil-from-days algorithm).
pub fn now_iso8601() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Is `c` a valid XML 1.0 `Char`? (0x9 | 0xA | 0xD | 0x20-0xD7FF |
/// 0xE000-0xFFFD | 0x10000-0x10FFFF). Control characters such as 0x01
/// and 0x7F are NOT valid in XML 1.0 text.
pub fn is_valid_xml_char(c: char) -> bool {
    let cp = c as u32;
    cp == 0x9
        || cp == 0xA
        || cp == 0xD
        || (0x20..=0x7E).contains(&cp)
        || (0x80..=0xD7FF).contains(&cp)
        || (0xE000..=0xFFFD).contains(&cp)
        || (0x10000..=0x10FFFF).contains(&cp)
}

/// Does `s` contain a character that is illegal in XML 1.0?
pub fn has_invalid_xml_char(s: &str) -> bool {
    s.chars().any(|c| !is_valid_xml_char(c))
}

/// Escape text for inclusion in XML element content / attribute values.
/// Characters illegal in XML 1.0 are stripped (they must never reach
/// generated XML; callers that accept user input reject them first —
/// see `validate_shape` and `set_metadata`).
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !is_valid_xml_char(c) {
            continue;
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_replaces_control_and_bidi() {
        assert_eq!(
            esc("a\x1b[31mEVIL\u{2066}b"),
            "a\\u{001b}[31mEVIL\\u{2066}b"
        );
        assert_eq!(esc("plain"), "plain");
    }

    #[test]
    fn now_iso8601_shape() {
        let t = now_iso8601();
        assert_eq!(t.len(), 20);
        assert!(t.ends_with('Z'));
        assert_eq!(&t[4..5], "-");
    }

    #[test]
    fn entry_name_safe_rejects_traversal() {
        assert!(!entry_name_safe("../evil"));
        assert!(!entry_name_safe("/abs"));
        assert!(!entry_name_safe("OEBPS/../../evil"));
        assert!(entry_name_safe("OEBPS/content.opf"));
    }

    #[test]
    fn xml_escape_roundtrip() {
        assert_eq!(
            xml_escape("a & <b> \"q\""),
            "a &amp; &lt;b&gt; &quot;q&quot;"
        );
    }

    #[test]
    fn xml_escape_strips_control_chars() {
        assert_eq!(xml_escape("Bad\u{1}Title\u{7f}"), "BadTitle");
        assert!(has_invalid_xml_char("a\u{1}b"));
        assert!(!has_invalid_xml_char("a\tb\nc"));
    }

    #[test]
    fn read_file_capped_rejects_devices() {
        // /dev/zero reports length 0 but reads forever; the capped reader
        // must refuse it immediately instead of growing unboundedly.
        assert!(read_file_capped(Path::new("/dev/zero"), 1024).is_err());
        assert!(read_file_capped(Path::new("/dev/null"), 1024).is_ok());
    }
}
