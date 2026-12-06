//! Read and set EPUB metadata (dc:title / dc:creator / dc:language /
//! dc:identifier / dc:description). Setting is a targeted string-level
//! edit of the `<metadata>` block in the OPF — everything else in the
//! file is preserved byte-for-byte, and the result is re-checked as
//! well-formed XML before writing.

use serde::Serialize;
use std::io::Write;
use std::path::Path;

use crate::epub::{is_well_formed_xml, parse_container, parse_opf, Epub};
use crate::util::{check_output_path, now_iso8601, xml_escape};

#[derive(Debug, Clone, Serialize, Default)]
pub struct Metadata {
    pub title: Option<String>,
    pub creator: Option<String>,
    pub language: Option<String>,
    pub identifier: Option<String>,
    pub description: Option<String>,
    pub modified: Option<String>,
}

/// Read the OPF metadata of an EPUB.
pub fn read_metadata(path: &Path) -> Result<Metadata, String> {
    let epub = Epub::open(path)?;
    let container = epub.read_entry_text("META-INF/container.xml")?;
    let opf_path = parse_container(&container)?;
    let opf_text = epub.read_entry_text(&opf_path)?;
    let opf = parse_opf(&opf_text)?;
    Ok(Metadata {
        title: opf.title,
        creator: opf.creator,
        language: opf.language,
        identifier: opf.identifier,
        description: opf.description,
        modified: opf.modified,
    })
}

/// Find the start of an element `<tag` (tag name followed by a
/// boundary: whitespace, `>` or `/`) at or after `from`.
fn find_element_start(opf: &str, tag: &str, from: usize) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut pos = from;
    while let Some(rel) = opf[pos..].find(&needle) {
        let start = pos + rel;
        let after = start + needle.len();
        match opf.as_bytes().get(after) {
            Some(b) if b.is_ascii_whitespace() || *b == b'>' || *b == b'/' => return Some(start),
            _ => pos = after,
        }
    }
    None
}

/// Find the `>` ending the opening tag that starts at `start`,
/// skipping quoted attribute values (a `>` inside quotes is not the end).
fn find_open_tag_end(opf: &str, start: usize) -> Option<usize> {
    let bytes = opf.as_bytes();
    let mut i = start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        match (quote, bytes[i]) {
            (None, b'"') | (None, b'\'') => quote = Some(bytes[i]),
            (Some(q), b) if b == q => quote = None,
            (None, b'>') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Count element starts `<tag` (boundary-checked) in the OPF.
fn count_element_starts(opf: &str, tag: &str) -> usize {
    let mut count = 0;
    let mut pos = 0;
    while let Some(start) = find_element_start(opf, tag, pos) {
        count += 1;
        pos = start + tag.len() + 1;
    }
    count
}

/// Set one metadata field inside the `<metadata>...</metadata>` block.
/// If the element exists — with or without attributes — its inner text
/// is replaced (XML-escaped); a self-closing element is replaced by a
/// paired one. If it is absent, the element is inserted just before
/// `</metadata>`.
fn set_field(opf: &str, tag: &str, value: &str) -> Result<String, String> {
    let escaped = xml_escape(value);
    if let Some(start) = find_element_start(opf, tag, 0) {
        let tag_end = find_open_tag_end(opf, start)
            .ok_or_else(|| format!("OPF has <{tag}> with no closing >"))?;
        if opf.as_bytes()[tag_end - 1] == b'/' {
            // Self-closing: replace the whole element.
            let mut out = String::with_capacity(opf.len());
            out.push_str(&opf[..start]);
            out.push_str(&format!("<{tag}>{escaped}</{tag}>"));
            out.push_str(&opf[tag_end + 1..]);
            return Ok(out);
        }
        let content_start = tag_end + 1;
        let close = format!("</{tag}>");
        if let Some(end_rel) = opf[content_start..].find(&close) {
            let end = content_start + end_rel;
            let mut out = String::with_capacity(opf.len());
            out.push_str(&opf[..content_start]);
            out.push_str(&escaped);
            out.push_str(&opf[end..]);
            return Ok(out);
        }
        return Err(format!("OPF has <{tag}> with no closing tag"));
    }
    let insert_at = opf
        .find("</metadata>")
        .ok_or_else(|| "OPF has no </metadata> closing tag".to_string())?;
    let mut out = String::with_capacity(opf.len() + tag.len() + escaped.len() + 8);
    out.push_str(&opf[..insert_at]);
    out.push_str(&format!("    <{tag}>{escaped}</{tag}>\n"));
    out.push_str(&opf[insert_at..]);
    Ok(out)
}

/// Find a `<meta>` element whose `property` attribute is
/// `dcterms:modified` (any quote style, any attribute order).
/// Returns (element start, open-tag end).
fn find_modified_meta(opf: &str) -> Option<(usize, usize)> {
    let mut pos = 0;
    while let Some(start) = find_element_start(opf, "meta", pos) {
        let tag_end = find_open_tag_end(opf, start)?;
        let tag = &opf[start..=tag_end];
        // Look for property="dcterms:modified" or property='dcterms:modified'.
        let lower = tag.to_ascii_lowercase();
        for quote in ['"', '\''] {
            let needle = format!("property={quote}dcterms:modified{quote}");
            if lower.contains(&needle) {
                return Some((start, tag_end));
            }
        }
        pos = tag_end + 1;
    }
    None
}

/// Set `dcterms:modified` to now (same targeted edit as the dc: fields).
/// Handles an existing element with attributes and the self-closing
/// `<meta property="dcterms:modified" content="…"/>` form.
fn set_modified(opf: &str, now: &str) -> Result<String, String> {
    if let Some((start, tag_end)) = find_modified_meta(opf) {
        if opf.as_bytes()[tag_end - 1] == b'/' {
            // Self-closing: replace the whole element.
            let mut out = String::with_capacity(opf.len());
            out.push_str(&opf[..start]);
            out.push_str(&format!("<meta property=\"dcterms:modified\">{now}</meta>"));
            out.push_str(&opf[tag_end + 1..]);
            return Ok(out);
        }
        let content_start = tag_end + 1;
        if let Some(end_rel) = opf[content_start..].find("</meta>") {
            let end = content_start + end_rel;
            let mut out = String::with_capacity(opf.len());
            out.push_str(&opf[..content_start]);
            out.push_str(now);
            out.push_str(&opf[end..]);
            return Ok(out);
        }
        return Err("OPF has dcterms:modified with no closing tag".to_string());
    }
    let insert_at = opf
        .find("</metadata>")
        .ok_or_else(|| "OPF has no </metadata> closing tag".to_string())?;
    let mut out = String::with_capacity(opf.len() + now.len() + 48);
    out.push_str(&opf[..insert_at]);
    out.push_str(&format!(
        "    <meta property=\"dcterms:modified\">{now}</meta>\n"
    ));
    out.push_str(&opf[insert_at..]);
    Ok(out)
}

/// Rewrite an EPUB with new metadata values, writing to `output` (which
/// must not be the input file). All other entries are copied verbatim,
/// preserving the mimetype-first-stored layout.
pub fn set_metadata(
    input: &Path,
    output: &Path,
    sets: &[(String, String)],
) -> Result<Metadata, String> {
    check_output_path(output, &[input])?;
    let epub = Epub::open(input)?;
    let container = epub.read_entry_text("META-INF/container.xml")?;
    let opf_path = parse_container(&container)?;
    let mut opf_text = epub.read_entry_text(&opf_path)?;
    for (key, value) in sets {
        if crate::util::has_invalid_xml_char(value) {
            return Err(format!(
                "metadata value for {key:?} contains characters illegal in XML 1.0 (control characters)"
            ));
        }
        let tag = match key.as_str() {
            "title" => "dc:title",
            "creator" => "dc:creator",
            "language" => "dc:language",
            "identifier" => "dc:identifier",
            "description" => "dc:description",
            other => {
                return Err(format!(
                    "unknown metadata field {other:?} (allowed: title, creator, language, identifier, description)"
                ))
            }
        };
        opf_text = set_field(&opf_text, tag, value)?;
    }
    opf_text = set_modified(&opf_text, &now_iso8601())?;
    if !is_well_formed_xml(&opf_text) {
        return Err("rewritten OPF is not well-formed XML (aborted, input untouched)".to_string());
    }
    // Post-edit duplicate assertion: exactly one dc:title (if set) and
    // exactly one dcterms:modified — a rewrite must never duplicate.
    for (key, _) in sets {
        let tag = match key.as_str() {
            "title" => "dc:title",
            "creator" => "dc:creator",
            "language" => "dc:language",
            "identifier" => "dc:identifier",
            "description" => "dc:description",
            _ => continue,
        };
        let n = count_element_starts(&opf_text, tag);
        if n != 1 {
            return Err(format!(
                "rewritten OPF has {n} <{tag}> elements (expected exactly 1; aborted, input untouched)"
            ));
        }
    }
    // Exactly one dcterms:modified — a rewrite must never duplicate it.
    {
        let mut count = 0;
        let mut pos = 0;
        while let Some((start, tag_end)) = find_modified_meta(&opf_text[pos..]) {
            count += 1;
            pos += tag_end + 1;
            let _ = start;
        }
        if count != 1 {
            return Err(format!(
                "rewritten OPF has {count} dcterms:modified elements (expected exactly 1; aborted, input untouched)"
            ));
        }
    }
    // Rebuild the zip, copying every entry verbatim except the OPF.
    let file = std::fs::File::create(output)
        .map_err(|e| format!("cannot create {}: {e}", output.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for name in epub.names() {
        let bytes = if name == &opf_path {
            opf_text.as_bytes().to_vec()
        } else {
            epub.read_entry(name)?
        };
        let opts = if name == "mimetype" { stored } else { deflated };
        // Preserve the original entry order (mimetype first, stored).
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    // Sanity: the rewritten file must still parse.
    let meta = read_metadata(output)?;
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::build_epub;
    use crate::spec::{BookSpec, Chapter};
    use crate::validate::validate_epub;

    fn build_sample(dir: &Path) -> std::path::PathBuf {
        let spec = BookSpec {
            title: "Old Title".into(),
            author: Some("Old Author".into()),
            language: "en".into(),
            identifier: None,
            description: None,
            css: None,
            chapters: vec![Chapter {
                title: "Ch1".into(),
                file: None,
                markdown: Some("# Ch1\n\nText.\n".into()),
                html: None,
            }],
        };
        let out = dir.join("book.epub");
        build_epub(&spec, dir, &out, &[]).unwrap();
        out
    }

    #[test]
    fn set_title_roundtrip() {
        let dir = std::env::temp_dir().join("ebookit-test-metadata");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = build_sample(&dir);
        let output = dir.join("renamed.epub");
        let meta = set_metadata(
            &input,
            &output,
            &[("title".to_string(), "New <Title> & Friends".to_string())],
        )
        .unwrap();
        assert_eq!(meta.title.as_deref(), Some("New <Title> & Friends"));
        assert_eq!(meta.creator.as_deref(), Some("Old Author"));
        // The rewritten EPUB still validates.
        let v = validate_epub(&output).unwrap();
        assert!(v.valid, "errors: {:?}", v.errors);
        // The input is untouched.
        assert_eq!(
            read_metadata(&input).unwrap().title.as_deref(),
            Some("Old Title")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_field_replaces_element_with_attributes() {
        // An existing <dc:title> with attributes must be replaced in
        // place, not duplicated.
        let opf = "<package xmlns=\"http://www.idpf.org/2007/opf\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" unique-identifier=\"bookid\" version=\"3.0\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title id=\"main\" xml:lang=\"en\">Old Attributed Title</dc:title><dc:creator>Auth</dc:creator></metadata><manifest></manifest><spine></spine></package>";
        let out = set_field(opf, "dc:title", "NewTitle").unwrap();
        assert_eq!(count_element_starts(&out, "dc:title"), 1, "{out}");
        assert!(
            out.contains("<dc:title id=\"main\" xml:lang=\"en\">NewTitle</dc:title>"),
            "{out}"
        );
        assert!(!out.contains("Old Attributed Title"), "{out}");
        // Round-trip through the real OPF parser: exactly one title.
        let parsed = parse_opf(&out).unwrap();
        assert_eq!(parsed.title.as_deref(), Some("NewTitle"));
    }

    #[test]
    fn set_modified_replaces_self_closing_meta() {
        let opf = "<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata><dc:title>T</dc:title><meta property=\"dcterms:modified\" content=\"2020-01-01T00:00:00Z\"/></metadata><manifest></manifest><spine></spine></package>";
        let out = set_modified(opf, "2026-12-06T00:00:00Z").unwrap();
        assert!(
            out.contains("<meta property=\"dcterms:modified\">2026-12-06T00:00:00Z</meta>"),
            "{out}"
        );
        assert!(!out.contains("2020-01-01"), "{out}");
        assert!(!out.contains("/>"), "{out}");
    }

    #[test]
    fn set_rejects_output_equals_input() {
        let dir = std::env::temp_dir().join("ebookit-test-metadata2");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = build_sample(&dir);
        let err =
            set_metadata(&input, &input, &[("title".to_string(), "X".to_string())]).unwrap_err();
        assert!(err.contains("same file"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
