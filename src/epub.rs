//! EPUB 3 reading and writing (zip packaging, OPF, nav, validation of the
//! XML parts). No network, no external tools: the zip is built and read
//! with the `zip` crate, the XML with `quick-xml`.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::md::{html_fragment_to_xhtml, markdown_to_xhtml_body, wrap_xhtml};
use crate::sanitize::{sanitize_css, sanitize_html_fragment};
use crate::spec::{BookSpec, ChapterSource};
use crate::util::{
    check_output_path, entry_name_safe, now_iso8601, read_file_capped, xml_escape, MAX_ENTRY_BYTES,
    MAX_EPUB_BYTES, MAX_EPUB_ENTRIES,
};

pub const MIMETYPE: &str = "application/epub+zip";
pub const CONTAINER_PATH: &str = "META-INF/container.xml";
pub const OPF_PATH: &str = "OEBPS/content.opf";
pub const NAV_PATH: &str = "OEBPS/nav.xhtml";
pub const CSS_PATH: &str = "OEBPS/style.css";

pub const DEFAULT_CSS: &str = "body { font-family: serif; line-height: 1.5; margin: 5%; }\nh1, h2, h3 { line-height: 1.2; }\nimg { max-width: 100%; }\ncode { font-family: monospace; }\npre { white-space: pre-wrap; }\n";

// ---------------------------------------------------------------------------
// XML well-formedness
// ---------------------------------------------------------------------------

/// Is `s` well-formed XML with exactly one root element? Uses quick-xml
/// with end-tag checking. External entities are never resolved (quick-xml
/// does not fetch them). Rejected outright: any `<!ENTITY` declaration,
/// more than one `<!DOCTYPE`, a DOCTYPE with an internal subset (`[`) or
/// a `SYSTEM`/`PUBLIC` identifier, and any raw character illegal in
/// XML 1.0 (control characters such as 0x01/0x7F). Comments are stripped
/// before the DOCTYPE/ENTITY scan so a mention inside a comment is not
/// mistaken for a declaration.
pub fn is_well_formed_xml(s: &str) -> bool {
    // XML 1.0 Char production: reject raw control bytes first.
    if s.chars().any(|c| !crate::util::is_valid_xml_char(c)) {
        return false;
    }
    let stripped = strip_xml_comments(s);
    let lower = stripped.to_ascii_lowercase();
    if lower.matches("<!entity").count() > 0 {
        return false;
    }
    let doctype_count = lower.matches("<!doctype").count();
    if doctype_count > 1 {
        return false;
    }
    if doctype_count == 1 {
        let start = lower.find("<!doctype").unwrap();
        let rest = &lower[start..];
        // Find the end of the DOCTYPE declaration: a '>' at bracket
        // depth 0, honouring quotes inside an internal subset.
        let mut depth: i32 = 0;
        let mut quote: Option<u8> = None;
        let mut end: Option<usize> = None;
        for (i, b) in rest.bytes().enumerate() {
            match quote {
                Some(q) => {
                    if b == q {
                        quote = None;
                    }
                }
                None => match b {
                    b'"' | b'\'' => quote = Some(b),
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    b'>' if depth == 0 => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                },
            }
        }
        let decl = match end {
            Some(e) => &rest[..=e],
            None => return false, // unterminated DOCTYPE
        };
        if decl.contains('[') || decl.contains("system") || decl.contains("public") {
            return false;
        }
    }
    let mut reader = Reader::from_str(s);
    reader.config_mut().check_end_names = true;
    reader.config_mut().trim_text(false);
    let mut depth: i32 = 0;
    let mut roots = 0;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(_)) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            Ok(Event::Empty(_)) => {
                if depth == 0 {
                    roots += 1;
                }
            }
            Ok(Event::End(_)) => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return false,
        }
        buf.clear();
    }
    depth == 0 && roots == 1
}

/// Remove `<!-- ... -->` comment spans from `s` (used before the
/// DOCTYPE/ENTITY scan so commented-out declarations are ignored).
fn strip_xml_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start + 4..].find("-->") {
            Some(end) => rest = &rest[start + 4 + end + 3..],
            None => {
                // Unterminated comment: drop the rest.
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// OPF model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct OpfItem {
    pub id: String,
    pub href: String,
    pub media_type: String,
    pub properties: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Opf {
    pub title: Option<String>,
    pub creator: Option<String>,
    pub language: Option<String>,
    pub identifier: Option<String>,
    pub description: Option<String>,
    pub modified: Option<String>,
    pub items: Vec<OpfItem>,
    pub spine: Vec<String>,
}

/// Decode a `&name;` general entity reference (quick-xml emits these as
/// their own events, separate from the surrounding text).
fn general_ref_text(e: &quick_xml::events::BytesRef) -> String {
    let name = String::from_utf8_lossy(e.as_ref());
    let full = format!("&{name};");
    quick_xml::escape::unescape(&full)
        .map(|c| c.into_owned())
        .unwrap_or(full)
}

/// Append text to the currently-open metadata field (quick-xml splits
/// text at entity references, so accumulation is required).
fn push_field_text(opf: &mut Opf, field: &str, text: &str) {
    let slot = match field {
        "title" => &mut opf.title,
        "creator" => &mut opf.creator,
        "language" => &mut opf.language,
        "identifier" => &mut opf.identifier,
        "description" => &mut opf.description,
        "modified" => &mut opf.modified,
        _ => return,
    };
    match slot {
        Some(existing) => existing.push_str(text),
        None => *slot = Some(text.to_string()),
    }
}

/// Parse an OPF package document into its metadata, manifest and spine.
pub fn parse_opf(xml: &str) -> Result<Opf, String> {
    if !is_well_formed_xml(xml) {
        return Err("content.opf is not well-formed XML".to_string());
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut opf = Opf::default();
    let mut buf = Vec::new();
    let mut in_metadata = false;
    let mut in_manifest = false;
    let mut in_spine = false;
    let mut current_text_field: Option<String> = None;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                match name.as_str() {
                    "metadata" => in_metadata = true,
                    "manifest" => in_manifest = true,
                    "spine" => in_spine = true,
                    "title" | "creator" | "language" | "identifier" | "description"
                        if in_metadata =>
                    {
                        // Keep the FIRST value only: multiple dc:title
                        // elements are legal (different languages), but
                        // concatenating them produces garbage. A later
                        // element's text is ignored.
                        let already = match name.as_str() {
                            "title" => opf.title.is_some(),
                            "creator" => opf.creator.is_some(),
                            "language" => opf.language.is_some(),
                            "identifier" => opf.identifier.is_some(),
                            "description" => opf.description.is_some(),
                            _ => false,
                        };
                        if !already {
                            current_text_field = Some(name);
                        }
                    }
                    "meta" if in_metadata => {
                        let mut property = None;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"property" {
                                property = Some(
                                    attr.unescape_value()
                                        .map_err(|e| e.to_string())?
                                        .into_owned(),
                                );
                            }
                        }
                        if property.as_deref() == Some("dcterms:modified") && opf.modified.is_none()
                        {
                            current_text_field = Some("modified".to_string());
                        }
                    }
                    "item" if in_manifest => {
                        let mut item = OpfItem::default();
                        for attr in e.attributes().flatten() {
                            let v = attr
                                .unescape_value()
                                .map_err(|e| e.to_string())?
                                .into_owned();
                            match attr.key.as_ref() {
                                b"id" => item.id = v,
                                b"href" => item.href = v,
                                b"media-type" => item.media_type = v,
                                b"properties" => item.properties = Some(v),
                                _ => {}
                            }
                        }
                        opf.items.push(item);
                    }
                    "itemref" if in_spine => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"idref" {
                                opf.spine.push(
                                    attr.unescape_value()
                                        .map_err(|e| e.to_string())?
                                        .into_owned(),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if name == "item" && in_manifest {
                    let mut item = OpfItem::default();
                    for attr in e.attributes().flatten() {
                        let v = attr
                            .unescape_value()
                            .map_err(|e| e.to_string())?
                            .into_owned();
                        match attr.key.as_ref() {
                            b"id" => item.id = v,
                            b"href" => item.href = v,
                            b"media-type" => item.media_type = v,
                            b"properties" => item.properties = Some(v),
                            _ => {}
                        }
                    }
                    opf.items.push(item);
                } else if name == "itemref" && in_spine {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"idref" {
                            opf.spine.push(
                                attr.unescape_value()
                                    .map_err(|e| e.to_string())?
                                    .into_owned(),
                            );
                        }
                    }
                } else if name == "meta" && in_metadata {
                    let mut property = None;
                    let mut content = None;
                    for attr in e.attributes().flatten() {
                        let v = attr
                            .unescape_value()
                            .map_err(|e| e.to_string())?
                            .into_owned();
                        match attr.key.as_ref() {
                            b"property" => property = Some(v),
                            b"content" => content = Some(v),
                            _ => {}
                        }
                    }
                    if property.as_deref() == Some("dcterms:modified") {
                        if let Some(c) = content {
                            opf.modified = Some(c);
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(field) = &current_text_field {
                    let raw = e
                        .xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| e.to_string())?;
                    let text = quick_xml::escape::unescape(&raw)
                        .map_err(|e| e.to_string())?
                        .into_owned();
                    // quick-xml splits text at entity references, so
                    // accumulate across Text events instead of overwriting.
                    push_field_text(&mut opf, field, &text);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(field) = &current_text_field {
                    let text = general_ref_text(&e);
                    push_field_text(&mut opf, field, &text);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                match name.as_str() {
                    "metadata" => in_metadata = false,
                    "manifest" => in_manifest = false,
                    "spine" => in_spine = false,
                    "title" | "creator" | "language" | "identifier" | "description" | "meta" => {
                        // Trim only the finished value: trimming per Text
                        // chunk would eat the spaces around entity refs.
                        let slot = match name.as_str() {
                            "title" => &mut opf.title,
                            "creator" => &mut opf.creator,
                            "language" => &mut opf.language,
                            "identifier" => &mut opf.identifier,
                            "description" => &mut opf.description,
                            "meta" => &mut opf.modified,
                            _ => unreachable!(),
                        };
                        if let Some(v) = slot.take() {
                            *slot = Some(v.trim().to_string());
                        }
                        current_text_field = None;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("content.opf parse error: {e}")),
        }
        buf.clear();
    }
    Ok(opf)
}

/// Parse META-INF/container.xml and return the OPF full-path.
pub fn parse_container(xml: &str) -> Result<String, String> {
    if !is_well_formed_xml(xml) {
        return Err("container.xml is not well-formed XML".to_string());
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"rootfile" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"full-path" {
                            return attr
                                .unescape_value()
                                .map(|v| v.into_owned())
                                .map_err(|e| e.to_string());
                        }
                    }
                    return Err("container.xml rootfile has no full-path".to_string());
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("container.xml parse error: {e}")),
        }
        buf.clear();
    }
    Err("container.xml has no rootfile".to_string())
}

// ---------------------------------------------------------------------------
// EPUB reader
// ---------------------------------------------------------------------------

pub struct Epub {
    path: std::path::PathBuf,
    names: Vec<String>,
    /// Actual decompressed bytes read so far across `read_entry` calls.
    /// The central-directory sizes are only a first-pass check — a lying
    /// archive can declare 100 bytes for a 200 MiB entry, so the real
    /// cap is enforced on bytes actually read.
    actual_total: std::cell::Cell<u64>,
}

/// Number of central-directory records from the zip end-of-central-
/// directory (EOCD) record. Returns None when the EOCD cannot be
/// found (the zip reader will then fail with its own error).
/// This is the duplicate detector: zip 2.x silently collapses
/// duplicate central-directory names into one entry (keeping the
/// last copy), so `archive.len()` alone cannot see duplicates — but
/// the EOCD count is the true record count. A mismatch means the
/// archive has duplicate entry names.
fn eocd_entry_count(file: &mut File) -> Option<usize> {
    let len = file.metadata().ok()?.len();
    if len < 22 {
        return None;
    }
    let tail_len = std::cmp::min(len, 65_557) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail).ok()?;
    // Scan backwards for PK\x05\x06; verify the comment length so a
    // signature inside an archive comment is not mistaken for the EOCD.
    for i in (0..tail.len().saturating_sub(21)).rev() {
        if &tail[i..i + 4] != b"PK\x05\x06" {
            continue;
        }
        let comment_len = u16::from_le_bytes(tail[i + 20..i + 22].try_into().ok()?) as usize;
        if i + 22 + comment_len != tail.len() {
            continue;
        }
        let count = u16::from_le_bytes(tail[i + 10..i + 12].try_into().ok()?) as usize;
        return Some(count);
    }
    None
}

impl Epub {
    /// Open an EPUB, enforcing the entry-count and total-size caps from the
    /// central directory before reading any entry content. Duplicate entry
    /// names are rejected outright: they are ambiguous by construction
    /// (by-name lookup would silently pick one copy).
    pub fn open(path: &Path) -> Result<Epub, String> {
        let mut file =
            File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let eocd_count = eocd_entry_count(&mut file);
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("{} is not a readable zip: {e}", path.display()))?;
        // The EOCD count is the true central-directory record count.
        // zip 2.x collapses duplicate names (keeping the last copy),
        // so a mismatch here is the duplicate-entry signal.
        if let Some(n) = eocd_count {
            if n > MAX_EPUB_ENTRIES {
                return Err(format!(
                    "EPUB has {n} entries, over the {MAX_EPUB_ENTRIES} cap"
                ));
            }
            if n != archive.len() {
                return Err(format!(
                    "EPUB central directory lists {n} entries but only {} are distinct (duplicate entry names)",
                    archive.len()
                ));
            }
        }
        if archive.len() > MAX_EPUB_ENTRIES {
            return Err(format!(
                "EPUB has {} entries, over the {} cap",
                archive.len(),
                MAX_EPUB_ENTRIES
            ));
        }
        let mut total: u64 = 0;
        let mut names = Vec::with_capacity(archive.len());
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("cannot read zip entry {i}: {e}"))?;
            let name = entry.name().to_string();
            if !entry_name_safe(&name) {
                return Err(format!("EPUB entry name {name:?} is unsafe"));
            }
            if !seen.insert(name.clone()) {
                return Err(format!(
                    "EPUB has duplicate entry name {name:?} (ambiguous zip)"
                ));
            }
            total += entry.size();
            if total > MAX_EPUB_BYTES {
                return Err(format!(
                    "EPUB uncompressed size over the {} byte cap",
                    MAX_EPUB_BYTES
                ));
            }
            names.push(name);
        }
        Ok(Epub {
            path: path.to_path_buf(),
            names,
            actual_total: std::cell::Cell::new(0),
        })
    }

    fn fresh_archive(&self) -> Result<zip::ZipArchive<File>, String> {
        let file = File::open(&self.path)
            .map_err(|e| format!("cannot reopen {}: {e}", self.path.display()))?;
        zip::ZipArchive::new(file).map_err(|e| format!("cannot read zip: {e}"))
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// Read one entry, capped. The read is streamed through
    /// `take(MAX_ENTRY_BYTES + 1)` so the cap is enforced on bytes
    /// actually decompressed — a lying central-directory size cannot make
    /// us allocate the full entry. The running total of actual bytes read
    /// is also capped at MAX_EPUB_BYTES.
    pub fn read_entry(&self, name: &str) -> Result<Vec<u8>, String> {
        if !entry_name_safe(name) {
            return Err(format!("entry name {name:?} is unsafe"));
        }
        let mut archive = self.fresh_archive()?;
        let entry = archive
            .by_name(name)
            .map_err(|e| format!("entry {name:?} not found: {e}"))?;
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(format!(
                "entry {name:?} declares {} bytes, over the {} byte cap",
                entry.size(),
                MAX_ENTRY_BYTES
            ));
        }
        let mut buf = Vec::new();
        let mut limited = entry.take(MAX_ENTRY_BYTES + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read entry {name:?}: {e}"))?;
        if buf.len() as u64 > MAX_ENTRY_BYTES {
            return Err(format!(
                "entry {name:?} is over the {} byte cap",
                MAX_ENTRY_BYTES
            ));
        }
        let new_total = self.actual_total.get() + buf.len() as u64;
        if new_total > MAX_EPUB_BYTES {
            return Err(format!(
                "EPUB actual decompressed size over the {} byte cap",
                MAX_EPUB_BYTES
            ));
        }
        self.actual_total.set(new_total);
        Ok(buf)
    }

    /// Read one entry as UTF-8 text.
    pub fn read_entry_text(&self, name: &str) -> Result<String, String> {
        let bytes = self.read_entry(name)?;
        String::from_utf8(bytes).map_err(|_| format!("entry {name:?} is not valid UTF-8"))
    }

    /// Is the mimetype entry first in the zip and stored (uncompressed)?
    /// EPUB readers require this; it also makes the file identifiable by
    /// magic bytes.
    pub fn mimetype_first_and_stored(&self) -> Result<bool, String> {
        let mut archive = self.fresh_archive()?;
        let entry = archive
            .by_index(0)
            .map_err(|e| format!("cannot read first zip entry: {e}"))?;
        Ok(entry.name() == "mimetype" && entry.compression() == zip::CompressionMethod::Stored)
    }
}

// ---------------------------------------------------------------------------
// EPUB builder
// ---------------------------------------------------------------------------

pub struct BuildReport {
    pub title: String,
    pub chapters: usize,
    pub output_bytes: u64,
    pub identifier: String,
}

fn container_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n  <rootfiles>\n    <rootfile full-path=\"{OPF_PATH}\" media-type=\"application/oebps-package+xml\"/>\n  </rootfiles>\n</container>\n"
    )
}

fn nav_xhtml(title: &str, lang: &str, chapters: &[ChapterSource]) -> String {
    let mut items = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        items.push_str(&format!(
            "      <li><a href=\"chapter-{:03}.xhtml\">{}</a></li>\n",
            i + 1,
            xml_escape(&ch.title)
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head><title>{title}</title></head>\n<body>\n  <nav epub:type=\"toc\" id=\"toc\">\n    <h1>{title}</h1>\n    <ol>\n{items}    </ol>\n  </nav>\n</body>\n</html>\n",
        title = xml_escape(title),
    )
}

fn opf_xml(
    title: &str,
    creator: Option<&str>,
    language: &str,
    identifier: &str,
    description: Option<&str>,
    modified: &str,
    chapters: &[ChapterSource],
) -> String {
    let mut meta = String::new();
    meta.push_str(&format!(
        "    <dc:identifier id=\"bookid\">{}</dc:identifier>\n",
        xml_escape(identifier)
    ));
    meta.push_str(&format!("    <dc:title>{}</dc:title>\n", xml_escape(title)));
    meta.push_str(&format!(
        "    <dc:language>{}</dc:language>\n",
        xml_escape(language)
    ));
    if let Some(c) = creator {
        meta.push_str(&format!("    <dc:creator>{}</dc:creator>\n", xml_escape(c)));
    }
    if let Some(d) = description {
        meta.push_str(&format!(
            "    <dc:description>{}</dc:description>\n",
            xml_escape(d)
        ));
    }
    meta.push_str(&format!(
        "    <meta property=\"dcterms:modified\">{}</meta>\n",
        xml_escape(modified)
    ));
    let mut manifest = String::new();
    manifest.push_str(
        "    <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n",
    );
    manifest.push_str("    <item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n");
    for i in 0..chapters.len() {
        manifest.push_str(&format!(
            "    <item id=\"chap{:03}\" href=\"chapter-{:03}.xhtml\" media-type=\"application/xhtml+xml\"/>\n",
            i + 1,
            i + 1
        ));
    }
    let mut spine = String::new();
    for i in 0..chapters.len() {
        spine.push_str(&format!("    <itemref idref=\"chap{:03}\"/>\n", i + 1));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" unique-identifier=\"bookid\" version=\"3.0\">\n  <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n{meta}  </metadata>\n  <manifest>\n{manifest}  </manifest>\n  <spine>\n{spine}  </spine>\n</package>\n"
    )
}

/// Build an EPUB 3 from a spec. `spec_dir` is where `file:` chapters
/// resolve. `inputs` are the files that must never be clobbered by the
/// output (the spec file and its chapter files). The output path is
/// guarded (no symlink/hardlink/same-file).
pub fn build_epub(
    spec: &BookSpec,
    spec_dir: &Path,
    output: &Path,
    inputs: &[PathBuf],
) -> Result<BuildReport, String> {
    spec.validate_shape()?;
    let chapters = spec.resolve_chapters(spec_dir)?;
    let input_refs: Vec<&Path> = inputs.iter().map(|p| p.as_path()).collect();
    check_output_path(output, &input_refs)?;
    let identifier = spec
        .identifier
        .clone()
        .unwrap_or_else(|| format!("urn:uuid:{}", uuid::Uuid::new_v4()));
    let modified = now_iso8601();
    let css = sanitize_css(spec.css.as_deref().unwrap_or(DEFAULT_CSS));

    // Render chapter documents (sanitized: no active content, no remote
    // auto-fetch, no javascript: URLs — see sanitize.rs for the policy).
    let mut docs: Vec<(String, String)> = Vec::with_capacity(chapters.len());
    for (i, ch) in chapters.iter().enumerate() {
        let body = if ch.is_markdown {
            markdown_to_xhtml_body(&ch.text)
        } else {
            html_fragment_to_xhtml(&ch.text)
        };
        let body = sanitize_html_fragment(&body)
            .map_err(|e| format!("chapter {} ({:?}): {e}", i + 1, ch.title))?;
        let doc = wrap_xhtml(&ch.title, &spec.language, &body, Some("style.css"));
        if !is_well_formed_xml(&doc) {
            return Err(format!(
                "chapter {} ({:?}) did not render to well-formed XHTML",
                i + 1,
                ch.title
            ));
        }
        docs.push((format!("chapter-{:03}.xhtml", i + 1), doc));
    }
    let nav = nav_xhtml(&spec.title, &spec.language, &chapters);
    if !is_well_formed_xml(&nav) {
        return Err("generated nav.xhtml is not well-formed XML".to_string());
    }
    let opf = opf_xml(
        &spec.title,
        spec.author.as_deref(),
        &spec.language,
        &identifier,
        spec.description.as_deref(),
        &modified,
        &chapters,
    );
    if !is_well_formed_xml(&opf) {
        return Err("generated content.opf is not well-formed XML".to_string());
    }

    let file =
        File::create(output).map_err(|e| format!("cannot create {}: {e}", output.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    // The mimetype MUST be first and stored — readers rely on it.
    zip.start_file("mimetype", stored)
        .map_err(|e| e.to_string())?;
    zip.write_all(MIMETYPE.as_bytes())
        .map_err(|e| e.to_string())?;
    zip.start_file(CONTAINER_PATH, deflated)
        .map_err(|e| e.to_string())?;
    zip.write_all(container_xml().as_bytes())
        .map_err(|e| e.to_string())?;
    zip.start_file(OPF_PATH, deflated)
        .map_err(|e| e.to_string())?;
    zip.write_all(opf.as_bytes()).map_err(|e| e.to_string())?;
    zip.start_file(NAV_PATH, deflated)
        .map_err(|e| e.to_string())?;
    zip.write_all(nav.as_bytes()).map_err(|e| e.to_string())?;
    zip.start_file(CSS_PATH, deflated)
        .map_err(|e| e.to_string())?;
    zip.write_all(css.as_bytes()).map_err(|e| e.to_string())?;
    for (name, doc) in &docs {
        zip.start_file(format!("OEBPS/{name}"), deflated)
            .map_err(|e| e.to_string())?;
        zip.write_all(doc.as_bytes()).map_err(|e| e.to_string())?;
    }
    let zip = zip.finish().map_err(|e| e.to_string())?;
    let output_bytes = zip.metadata().map_err(|e| e.to_string())?.len();
    Ok(BuildReport {
        title: spec.title.clone(),
        chapters: chapters.len(),
        output_bytes,
        identifier,
    })
}

/// Read a spec JSON file (capped at 1 MiB) and parse it.
pub fn read_spec(path: &Path) -> Result<BookSpec, String> {
    let bytes = read_file_capped(path, crate::util::MAX_SPEC_BYTES)
        .map_err(|e| format!("cannot read spec {}: {e}", path.display()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("spec {} is not valid UTF-8", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("spec {} is not valid JSON: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Chapter;

    fn test_spec() -> BookSpec {
        BookSpec {
            title: "A Test Book".into(),
            author: Some("A U Thor".into()),
            language: "en".into(),
            identifier: Some("urn:uuid:12345678-1234-1234-1234-123456789012".into()),
            description: Some("A book for tests.".into()),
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
                    markdown: None,
                    html: Some("<p>Raw <em>html</em> chapter.</p>".into()),
                },
            ],
        }
    }

    #[test]
    fn build_and_reopen_roundtrip() {
        let dir = std::env::temp_dir().join("ebookit-test-build");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("book.epub");
        let spec = test_spec();
        let report = build_epub(&spec, &dir, &out, &[]).expect("build failed");
        assert_eq!(report.chapters, 2);
        assert!(report.output_bytes > 500);

        let epub = Epub::open(&out).expect("reopen failed");
        assert!(epub.mimetype_first_and_stored().unwrap());
        assert!(epub.contains(CONTAINER_PATH));
        assert!(epub.contains(OPF_PATH));
        assert!(epub.contains(NAV_PATH));
        assert!(epub.contains("OEBPS/chapter-001.xhtml"));
        assert_eq!(epub.read_entry("mimetype").unwrap(), MIMETYPE.as_bytes());
        let opf_text = epub.read_entry_text(OPF_PATH).unwrap();
        let opf = parse_opf(&opf_text).unwrap();
        assert_eq!(opf.title.as_deref(), Some("A Test Book"));
        assert_eq!(opf.creator.as_deref(), Some("A U Thor"));
        assert_eq!(opf.language.as_deref(), Some("en"));
        assert_eq!(opf.spine.len(), 2);
        let container = epub.read_entry_text(CONTAINER_PATH).unwrap();
        assert_eq!(parse_container(&container).unwrap(), OPF_PATH);
        let ch1 = epub.read_entry_text("OEBPS/chapter-001.xhtml").unwrap();
        assert!(ch1.contains("<h1>One</h1>"));
        assert!(ch1.contains("<strong>world</strong>"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn well_formed_rejects_bad_xml() {
        assert!(!is_well_formed_xml("<a><b></a></b>"));
        assert!(!is_well_formed_xml("<a/><b/>"));
        assert!(!is_well_formed_xml(
            "<a><!DOCTYPE foo [<!ENTITY x \"y\">]></a>"
        ));
        assert!(is_well_formed_xml("<a><b/></a>"));
        // A second DOCTYPE with an internal subset, trailing the root.
        assert!(!is_well_formed_xml(
            "<!DOCTYPE html><html><body><p>x</p></body></html><!DOCTYPE foo [ <!ENTITY lol \"LOL\"> ]>"
        ));
        // An internal subset smuggled inside the body.
        assert!(!is_well_formed_xml(
            "<html><body><p>x</p><!DOCTYPE foo [ <!ENTITY lol \"LOL\"> ]></body></html>"
        ));
        // Any ENTITY declaration, anywhere, is rejected.
        assert!(!is_well_formed_xml(
            "<html><body><p>&lol;</p><!ENTITY lol \"x\"></body></html>"
        ));
        // A plain DOCTYPE is fine, and so is an ENTITY mentioned in a comment.
        assert!(is_well_formed_xml(
            "<!DOCTYPE html><html><body><p>x</p></body></html>"
        ));
        assert!(is_well_formed_xml(
            "<html><body><!-- <!ENTITY lol \"x\"> --><p>x</p></body></html>"
        ));
        // Raw control characters are not valid XML 1.0.
        assert!(!is_well_formed_xml("<a>Bad\u{1}Title</a>"));
        assert!(!is_well_formed_xml("<a>Bad\u{7f}Title</a>"));
        assert!(is_well_formed_xml("<a>tab\there</a>"));
    }

    /// Build an EPUB whose chapter-001 central-directory size lies
    /// (declares 100 bytes for a ~21 MiB entry) and assert the read is
    /// refused by the cap instead of decompressing the whole entry.
    /// The fixture zip is built directly (not via build_epub, whose input
    /// caps would refuse a 21 MiB chapter first).
    #[test]
    fn lying_central_directory_size_is_refused() {
        let dir = std::env::temp_dir().join("ebookit-test-lie");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lie.epub");
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            use std::io::Write;
            w.start_file("mimetype", stored).unwrap();
            w.write_all(b"application/epub+zip").unwrap();
            w.start_file("META-INF/container.xml", deflated).unwrap();
            w.write_all(
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n  <rootfiles>\n    <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\n  </rootfiles>\n</container>\n",
            )
            .unwrap();
            w.start_file("OEBPS/chapter-001.xhtml", deflated).unwrap();
            // 21 MiB of 'A' — over the 20 MiB entry cap, but deflates small.
            let big = vec![b'A'; 21 * 1024 * 1024];
            w.write_all(&big).unwrap();
            w.finish().unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        // Patch the central-directory uncompressed size of chapter-001 to 100.
        let mut patched = false;
        let mut i = 0;
        while i + 4 <= bytes.len() {
            if &bytes[i..i + 4] == b"PK\x01\x02" {
                let name_len = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
                let name_start = i + 46;
                let name_end = name_start + name_len;
                if name_end <= bytes.len()
                    && &bytes[name_start..name_end] == b"OEBPS/chapter-001.xhtml"
                {
                    bytes[i + 24..i + 28].copy_from_slice(&100u32.to_le_bytes());
                    patched = true;
                    break;
                }
            }
            i += 1;
        }
        assert!(patched, "central directory entry not found");
        std::fs::write(&path, &bytes).unwrap();
        // open() trusts declared sizes (100 bytes) and passes…
        let epub = Epub::open(&path).expect("open should pass the declared-size check");
        // …but reading the entry must fail on the cap, not allocate 21 MiB.
        let err = epub.read_entry("OEBPS/chapter-001.xhtml").unwrap_err();
        assert!(
            err.contains("over the") && err.contains("byte cap"),
            "unexpected error: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_entry_names_are_rejected() {
        let dir = std::env::temp_dir().join("ebookit-test-dup");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dup.epub");
        {
            // The zip crate's writer refuses a second entry with the
            // same name, so build "a.txt" + "b.txt" (same-length names)
            // and patch the central directory so both read as "a.txt".
            let f = std::fs::File::create(&path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            w.start_file("mimetype", opts).unwrap();
            use std::io::Write;
            w.write_all(b"application/epub+zip").unwrap();
            w.start_file("a.txt", opts).unwrap();
            w.write_all(b"first").unwrap();
            w.start_file("b.txt", opts).unwrap();
            w.write_all(b"second").unwrap();
            w.finish().unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        // EOCD: last 22 bytes; central-directory offset at +16.
        let eocd = bytes.len() - 22;
        assert_eq!(&bytes[eocd..eocd + 4], b"PK\x05\x06");
        let cd_off = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        // In the central directory, the second entry's name ("b.txt")
        // follows the first ("a.txt"); rename it to "a.txt".
        let cd = &mut bytes[cd_off..eocd];
        let first = cd
            .windows(5)
            .position(|w| w == b"a.txt")
            .expect("a.txt in central directory");
        let second = cd[first + 5..]
            .windows(5)
            .position(|w| w == b"b.txt")
            .expect("b.txt in central directory")
            + first
            + 5;
        cd[second..second + 5].copy_from_slice(b"a.txt");
        std::fs::write(&path, &bytes).unwrap();
        let err = match Epub::open(&path) {
            Ok(_) => panic!("duplicate-entry EPUB was accepted"),
            Err(e) => e,
        };
        assert!(err.contains("duplicate"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
