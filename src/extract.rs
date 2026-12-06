//! Plain-text extraction from an EPUB's spine documents, in reading
//! order. Script/style content is skipped; text is joined with newlines
//! and capped.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::path::Path;

use crate::epub::{parse_container, parse_opf, Epub};

pub struct ExtractedChapter {
    pub title: String,
    pub text: String,
}

/// Extract plain text from every spine document, in spine order.
/// Returns (chapters, total_chars). `max_chars` caps the total output;
/// extraction stops at the cap and notes it in `truncated`.
pub fn extract_text(
    path: &Path,
    max_chars: usize,
) -> Result<(Vec<ExtractedChapter>, usize, bool), String> {
    let epub = Epub::open(path)?;
    let container = epub.read_entry_text("META-INF/container.xml")?;
    let opf_path = parse_container(&container)?;
    let opf_text = epub.read_entry_text(&opf_path)?;
    let opf = parse_opf(&opf_text)?;
    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default();
    let mut chapters = Vec::new();
    let mut total = 0usize;
    let mut truncated = false;
    for idref in &opf.spine {
        let Some(item) = opf.items.iter().find(|i| &i.id == idref) else {
            continue;
        };
        let full = if opf_dir.is_empty() {
            item.href.clone()
        } else {
            format!("{}/{}", opf_dir, item.href)
        };
        let doc = epub.read_entry_text(&full)?;
        let text = xhtml_to_text(&doc);
        let title = xhtml_title(&doc).unwrap_or_else(|| item.id.clone());
        total += text.chars().count();
        if total > max_chars {
            truncated = true;
            let remaining = max_chars.saturating_sub(total - text.chars().count());
            let cut: String = text.chars().take(remaining).collect();
            chapters.push(ExtractedChapter {
                title: title.clone(),
                text: cut,
            });
            break;
        }
        chapters.push(ExtractedChapter { title, text });
    }
    Ok((chapters, total, truncated))
}

/// The `<title>` of an XHTML document, if it has one.
pub fn xhtml_title(doc: &str) -> Option<String> {
    let mut reader = Reader::from_str(doc);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_title = false;
    let mut acc = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if is_tag(&e.local_name(), b"title") => in_title = true,
            Ok(Event::Text(e)) if in_title => {
                // quick-xml splits text at entity references: accumulate.
                if let Ok(raw) = e.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                    if let Ok(t) = quick_xml::escape::unescape(&raw) {
                        acc.push_str(&t);
                    }
                }
            }
            Ok(Event::GeneralRef(e)) if in_title => {
                let name = String::from_utf8_lossy(e.as_ref());
                let full = format!("&{name};");
                let decoded = quick_xml::escape::unescape(&full)
                    .map(|c| c.into_owned())
                    .unwrap_or(full);
                acc.push_str(&decoded);
            }
            Ok(Event::End(e)) if is_tag(&e.local_name(), b"title") => {
                let t = acc.trim().to_string();
                return if t.is_empty() { None } else { Some(t) };
            }
            Ok(Event::Eof) => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
        buf.clear();
    }
}

/// Case-insensitive tag-name match (quick-xml preserves source case).
fn is_tag(name: &quick_xml::name::LocalName<'_>, tag: &[u8]) -> bool {
    name.as_ref().eq_ignore_ascii_case(tag)
}

/// Block-level tags that get a newline boundary in extracted text.
fn is_block_tag(name: &quick_xml::name::LocalName<'_>) -> bool {
    matches!(
        name.as_ref(),
        b"p" | b"P"
            | b"h1"
            | b"H1"
            | b"h2"
            | b"H2"
            | b"h3"
            | b"H3"
            | b"h4"
            | b"H4"
            | b"h5"
            | b"H5"
            | b"h6"
            | b"H6"
            | b"li"
            | b"LI"
            | b"tr"
            | b"TR"
            | b"div"
            | b"DIV"
            | b"section"
            | b"SECTION"
            | b"blockquote"
            | b"BLOCKQUOTE"
            | b"pre"
            | b"PRE"
    )
}

/// Strip an XHTML document down to its visible text. `<script>`,
/// `<style>` and `<head>` contents are skipped; block boundaries become
/// newlines. Tag names are matched case-insensitively: EPUB XHTML is
/// XML (lowercase by convention), but a hostile file can use `<SCRIPT>`
/// to smuggle hidden content past a byte-exact check.
pub fn xhtml_to_text(doc: &str) -> String {
    let mut reader = Reader::from_str(doc);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut buf = Vec::new();
    let mut skip_depth: i32 = 0;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.local_name();
                if is_tag(&name, b"script") || is_tag(&name, b"style") || is_tag(&name, b"head") {
                    skip_depth += 1;
                } else if skip_depth == 0 && is_block_tag(&name) {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name();
                if is_tag(&name, b"script") || is_tag(&name, b"style") || is_tag(&name, b"head") {
                    skip_depth -= 1;
                } else if skip_depth == 0 && is_block_tag(&name) {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if skip_depth == 0 {
                    if let Ok(raw) = e.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                        if let Ok(t) = quick_xml::escape::unescape(&raw) {
                            out.push_str(&t);
                        }
                    }
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if skip_depth == 0 {
                    let name = String::from_utf8_lossy(e.as_ref());
                    let full = format!("&{name};");
                    let decoded = quick_xml::escape::unescape(&full)
                        .map(|c| c.into_owned())
                        .unwrap_or(full);
                    out.push_str(&decoded);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    // Collapse 3+ newlines into 2, trim trailing whitespace per line.
    let mut cleaned = String::with_capacity(out.len());
    let mut blank_run = 0;
    for line in out.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                cleaned.push('\n');
            }
        } else {
            blank_run = 0;
            cleaned.push_str(line);
            cleaned.push('\n');
        }
    }
    cleaned.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::build_epub;
    use crate::spec::{BookSpec, Chapter};
    use crate::util::MAX_EXTRACT_CHARS;

    #[test]
    fn text_extraction_roundtrip() {
        let dir = std::env::temp_dir().join("ebookit-test-extract");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let spec = BookSpec {
            title: "Extract Me".into(),
            author: None,
            language: "en".into(),
            identifier: None,
            description: None,
            css: None,
            chapters: vec![
                Chapter {
                    title: "One".into(),
                    file: None,
                    markdown: Some("# One\n\nHello **world**.\n".into()),
                    html: None,
                },
                Chapter {
                    title: "Two".into(),
                    file: None,
                    markdown: Some("Second chapter text.\n".into()),
                    html: None,
                },
            ],
        };
        let out = dir.join("book.epub");
        build_epub(&spec, &dir, &out, &[]).unwrap();
        let (chapters, total, truncated) = extract_text(&out, MAX_EXTRACT_CHARS).unwrap();
        assert_eq!(chapters.len(), 2);
        assert!(!truncated);
        assert!(chapters[0].text.contains("Hello world."));
        // The <head><title> must not leak into the text: "One" appears
        // once (the <h1>), not twice (title + h1).
        assert_eq!(chapters[0].text.matches("One").count(), 1);
        assert!(chapters[1].text.contains("Second chapter text."));
        assert!(total > 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn xhtml_to_text_skips_script() {
        let doc =
            "<html><body><p>Keep</p><script>var x = 1;</script><p>Also keep</p></body></html>";
        let t = xhtml_to_text(doc);
        assert!(t.contains("Keep"));
        assert!(t.contains("Also keep"));
        assert!(!t.contains("var x"));
    }

    #[test]
    fn xhtml_to_text_skips_uppercase_hidden_tags() {
        // Uppercase / mixed-case / namespaced hidden tags must be skipped
        // exactly like their lowercase forms.
        let doc = "<html><HEAD><TITLE>SECRET_HEAD_TITLE</TITLE></HEAD><body><p>Visible</p><SCRIPT>SECRET_UPPER_SCRIPT</SCRIPT><STYLE>SECRET_UPPER_STYLE</STYLE><xhtml:script xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">SECRET_NS_SCRIPT</xhtml:script><p>After</p></body></html>";
        let t = xhtml_to_text(doc);
        assert!(t.contains("Visible"));
        assert!(t.contains("After"));
        assert!(!t.contains("SECRET_HEAD_TITLE"), "head title leaked: {t}");
        assert!(
            !t.contains("SECRET_UPPER_SCRIPT"),
            "upper script leaked: {t}"
        );
        assert!(!t.contains("SECRET_UPPER_STYLE"), "upper style leaked: {t}");
        assert!(
            !t.contains("SECRET_NS_SCRIPT"),
            "namespaced script leaked: {t}"
        );
    }
}
