//! Structural EPUB 3 validation (local checks only — this is NOT
//! official EPUBCheck certification, and the README says so).

use serde::Serialize;
use std::path::Path;

use crate::epub::{is_well_formed_xml, parse_container, parse_opf, Epub, MIMETYPE};

#[derive(Debug, Clone, Serialize)]
pub struct Validation {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub title: Option<String>,
    pub chapters: usize,
    pub entries: usize,
}

/// Validate an EPUB file. Exit-code contract (mirrored in main.rs):
/// Ok(Validation) with valid=true → exit 0; valid=false → exit 1;
/// Err (unreadable) → exit 2.
pub fn validate_epub(path: &Path) -> Result<Validation, String> {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let epub = Epub::open(path)?;
    let entries = epub.names().len();

    // 1. mimetype: first entry, stored, exact content.
    match epub.mimetype_first_and_stored() {
        Ok(true) => {}
        Ok(false) => errors
            .push("mimetype must be the first zip entry and stored (uncompressed)".to_string()),
        Err(e) => errors.push(format!("cannot check mimetype entry: {e}")),
    }
    match epub.read_entry("mimetype") {
        Ok(b) if b == MIMETYPE.as_bytes() => {}
        Ok(_) => errors.push("mimetype content is not \"application/epub+zip\"".to_string()),
        Err(e) => errors.push(format!("cannot read mimetype: {e}")),
    }

    // 2. container.xml → OPF path.
    let mut opf_path: Option<String> = None;
    match epub.read_entry_text("META-INF/container.xml") {
        Ok(xml) => match parse_container(&xml) {
            Ok(p) => opf_path = Some(p),
            Err(e) => errors.push(format!("container.xml: {e}")),
        },
        Err(e) => errors.push(format!("container.xml: {e}")),
    }

    // 3. DRM / encryption marker: reported, never stripped.
    if epub.contains("META-INF/encryption.xml") {
        warnings.push(
            "META-INF/encryption.xml is present: this EPUB contains encrypted \
             (DRM) content. ebookit reports it and never removes it."
                .to_string(),
        );
    }

    // 4. OPF: metadata, manifest, spine.
    let mut title: Option<String> = None;
    let mut chapters = 0usize;
    if let Some(ref opf_name) = opf_path {
        match epub.read_entry_text(opf_name) {
            Ok(xml) => match parse_opf(&xml) {
                Ok(opf) => {
                    title = opf.title.clone();
                    if opf.title.as_deref().unwrap_or("").trim().is_empty() {
                        errors.push("OPF metadata has no dc:title".to_string());
                    }
                    if opf.language.as_deref().unwrap_or("").trim().is_empty() {
                        errors.push("OPF metadata has no dc:language".to_string());
                    }
                    if opf.identifier.as_deref().unwrap_or("").trim().is_empty() {
                        errors.push("OPF metadata has no dc:identifier".to_string());
                    }
                    if !opf.items.iter().any(|i| {
                        i.properties
                            .as_deref()
                            .unwrap_or("")
                            .split_whitespace()
                            .any(|p| p == "nav")
                    }) {
                        errors.push(
                            "OPF manifest has no nav document (EPUB 3 requires one)".to_string(),
                        );
                    }
                    for item in &opf.items {
                        let href = item.href.trim_start_matches('/');
                        // Manifest hrefs resolve relative to the OPF directory.
                        let opf_dir = opf_name
                            .rsplit_once('/')
                            .map(|(d, _)| d.to_string())
                            .unwrap_or_default();
                        let full = if opf_dir.is_empty() {
                            href.to_string()
                        } else {
                            format!("{opf_dir}/{href}")
                        };
                        if !epub.contains(&full) {
                            errors.push(format!(
                                "manifest item {:?} points to missing file {:?}",
                                item.id, full
                            ));
                        }
                    }
                    for idref in &opf.spine {
                        match opf.items.iter().find(|i| &i.id == idref) {
                            None => errors
                                .push(format!("spine itemref {idref:?} is not in the manifest")),
                            Some(item) if item.media_type != "application/xhtml+xml" => {
                                errors.push(format!(
                                    "spine itemref {idref:?} points at {:?} (media-type {:?}, not application/xhtml+xml)",
                                    item.href, item.media_type
                                ));
                            }
                            Some(_) => {}
                        }
                    }
                    if opf.spine.is_empty() {
                        errors.push("OPF spine is empty".to_string());
                    }
                    chapters = opf.spine.len();
                    // 5. Every spine XHTML document must be well-formed XML.
                    let opf_dir = opf_name
                        .rsplit_once('/')
                        .map(|(d, _)| d.to_string())
                        .unwrap_or_default();
                    for idref in &opf.spine {
                        if let Some(item) = opf.items.iter().find(|i| &i.id == idref) {
                            let full = if opf_dir.is_empty() {
                                item.href.clone()
                            } else {
                                format!("{}/{}", opf_dir, item.href)
                            };
                            match epub.read_entry_text(&full) {
                                Ok(doc) => {
                                    if !is_well_formed_xml(&doc) {
                                        errors.push(format!(
                                            "spine document {full:?} is not well-formed XML"
                                        ));
                                    }
                                }
                                Err(e) => errors.push(format!("cannot read {full:?}: {e}")),
                            }
                        }
                    }
                }
                Err(e) => errors.push(format!("content.opf: {e}")),
            },
            Err(e) => errors.push(format!("cannot read OPF {opf_name:?}: {e}")),
        }
    }

    let valid = errors.is_empty();
    Ok(Validation {
        valid,
        errors,
        warnings,
        title,
        chapters,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::build_epub;
    use crate::spec::{BookSpec, Chapter};

    fn build_sample(dir: &Path) -> std::path::PathBuf {
        let spec = BookSpec {
            title: "Valid Book".into(),
            author: Some("A U Thor".into()),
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
        let out = dir.join("valid.epub");
        build_epub(&spec, dir, &out, &[]).unwrap();
        out
    }

    #[test]
    fn own_output_validates() {
        let dir = std::env::temp_dir().join("ebookit-test-validate");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = build_sample(&dir);
        let v = validate_epub(&out).unwrap();
        assert!(v.valid, "errors: {:?}", v.errors);
        assert_eq!(v.chapters, 1);
        assert_eq!(v.title.as_deref(), Some("Valid Book"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spine_pointing_at_non_xhtml_is_invalid() {
        // A spine itemref resolving to an SVG (or CSS) is not a readable
        // book: validate must reject it.
        let dir = std::env::temp_dir().join("ebookit-test-svgspine");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = build_sample(&dir);
        let src = Epub::open(&out).unwrap();
        let bad = dir.join("svgspine.epub");
        {
            let f = std::fs::File::create(&bad).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for name in src.names() {
                let mut bytes = src.read_entry(name).unwrap();
                if name == "OEBPS/content.opf" {
                    let opf = String::from_utf8(bytes).unwrap();
                    // Retarget the chapter manifest item to an SVG.
                    let opf = opf.replace(
                        "media-type=\"application/xhtml+xml\"",
                        "media-type=\"image/svg+xml\"",
                    );
                    let opf = opf.replace("chapter-001.xhtml", "pic.svg");
                    bytes = opf.into_bytes();
                }
                if name == "OEBPS/chapter-001.xhtml" {
                    // Replace the chapter entry with an SVG file.
                    continue;
                }
                let opts = if name == "mimetype" { stored } else { deflated };
                w.start_file(name, opts).unwrap();
                use std::io::Write;
                w.write_all(&bytes).unwrap();
            }
            // Add the SVG the manifest now points at.
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            w.start_file("OEBPS/pic.svg", deflated).unwrap();
            use std::io::Write;
            w.write_all(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>")
                .unwrap();
            w.finish().unwrap();
        }
        let v = validate_epub(&bad).unwrap();
        assert!(!v.valid, "svg-spine EPUB was accepted");
        assert!(
            v.errors.iter().any(|e| e.contains("application/xhtml+xml")),
            "errors: {:?}",
            v.errors
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_mimetype_is_invalid() {
        let dir = std::env::temp_dir().join("ebookit-test-broken");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = build_sample(&dir);
        // Re-zip with the mimetype deflated (wrong): build a fresh zip
        // where the mimetype is compressed.
        let src = Epub::open(&out).unwrap();
        let bad = dir.join("bad.epub");
        {
            let f = std::fs::File::create(&bad).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for name in src.names() {
                let bytes = src.read_entry(name).unwrap();
                w.start_file(name, deflated).unwrap();
                use std::io::Write;
                w.write_all(&bytes).unwrap();
            }
            w.finish().unwrap();
        }
        let v = validate_epub(&bad).unwrap();
        assert!(!v.valid);
        assert!(v.errors.iter().any(|e| e.contains("mimetype")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
