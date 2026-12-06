//! The book spec: one JSON file describing the book to build.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::util::{MAX_CHAPTERS, MAX_CHAPTER_BYTES};

/// One book, as described by a JSON spec file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookSpec {
    /// Book title (required, 1..=500 chars).
    pub title: String,
    /// Author / dc:creator (optional).
    #[serde(default)]
    pub author: Option<String>,
    /// BCP 47 language tag, e.g. "en" (default "en").
    #[serde(default = "default_language")]
    pub language: String,
    /// dc:identifier; a `urn:uuid:` is generated when absent.
    #[serde(default)]
    pub identifier: Option<String>,
    /// Short description / dc:description (optional).
    #[serde(default)]
    pub description: Option<String>,
    /// Custom CSS text (optional). When absent, a small default stylesheet
    /// is used. A `css_file` on a chapter is not supported in v1.
    #[serde(default)]
    pub css: Option<String>,
    /// Chapters, in reading order (1..=200).
    pub chapters: Vec<Chapter>,
}

/// One chapter. Exactly one of `file`, `markdown`, `html` must be set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    /// Chapter title, used in the TOC and as the XHTML `<title>`.
    pub title: String,
    /// Path to a Markdown file, relative to the spec file's directory.
    #[serde(default)]
    pub file: Option<String>,
    /// Inline Markdown text.
    #[serde(default)]
    pub markdown: Option<String>,
    /// Inline HTML fragment (already HTML, not Markdown).
    #[serde(default)]
    pub html: Option<String>,
}

fn default_language() -> String {
    "en".to_string()
}

impl BookSpec {
    /// Validate the spec's shape (not the file contents).
    pub fn validate_shape(&self) -> Result<(), String> {
        let title = self.title.trim();
        if title.is_empty() || self.title.chars().count() > 500 {
            return Err("title must be 1..=500 characters".to_string());
        }
        if crate::util::has_invalid_xml_char(&self.title) {
            return Err(
                "title contains characters illegal in XML 1.0 (control characters)".to_string(),
            );
        }
        if !valid_language(&self.language) {
            return Err(format!(
                "language {:?} is not a valid BCP 47 tag (e.g. \"en\", \"fr\", \"de\")",
                self.language
            ));
        }
        if let Some(a) = &self.author {
            if a.chars().count() > 500 {
                return Err("author must be <= 500 characters".to_string());
            }
            if crate::util::has_invalid_xml_char(a) {
                return Err(
                    "author contains characters illegal in XML 1.0 (control characters)"
                        .to_string(),
                );
            }
        }
        if let Some(d) = &self.description {
            if d.chars().count() > 5_000 {
                return Err("description must be <= 5000 characters".to_string());
            }
            if crate::util::has_invalid_xml_char(d) {
                return Err(
                    "description contains characters illegal in XML 1.0 (control characters)"
                        .to_string(),
                );
            }
        }
        if let Some(css) = &self.css {
            if css.len() > 100_000 {
                return Err("css must be <= 100000 bytes".to_string());
            }
        }
        if self.chapters.is_empty() || self.chapters.len() > MAX_CHAPTERS {
            return Err(format!("chapters must be 1..={}", MAX_CHAPTERS));
        }
        for (i, ch) in self.chapters.iter().enumerate() {
            if ch.title.trim().is_empty() || ch.title.chars().count() > 500 {
                return Err(format!(
                    "chapter {} title must be 1..=500 characters",
                    i + 1
                ));
            }
            if crate::util::has_invalid_xml_char(&ch.title) {
                return Err(format!(
                    "chapter {} title contains characters illegal in XML 1.0 (control characters)",
                    i + 1
                ));
            }
            let n = ch.file.is_some() as u8 + ch.markdown.is_some() as u8 + ch.html.is_some() as u8;
            if n != 1 {
                return Err(format!(
                    "chapter {} ({:?}) must set exactly one of file/markdown/html",
                    i + 1,
                    ch.title
                ));
            }
        }
        Ok(())
    }
}

/// Minimal BCP 47 check: 1..=8 subtags of 2..=8 ASCII alphanumerics,
/// joined by `-`. This rejects garbage without pretending to be a full
/// language registry.
pub fn valid_language(tag: &str) -> bool {
    if tag.is_empty() || tag.len() > 35 {
        return false;
    }
    let parts: Vec<&str> = tag.split('-').collect();
    if parts.is_empty() || parts.len() > 8 {
        return false;
    }
    parts
        .iter()
        .all(|p| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// A chapter's resolved source text (Markdown or HTML) plus its origin.
pub struct ChapterSource {
    pub title: String,
    /// True when the source is Markdown (convert), false when it is already
    /// an HTML fragment (use as-is, after the void-tag pass).
    pub is_markdown: bool,
    pub text: String,
}

impl BookSpec {
    /// Resolve every chapter to its source text. `spec_dir` is the
    /// directory the spec file lives in; `file:` chapters resolve under it
    /// and may not escape it. Caps the total input size.
    pub fn resolve_chapters(&self, spec_dir: &Path) -> Result<Vec<ChapterSource>, String> {
        let spec_canon = std::fs::canonicalize(spec_dir)
            .map_err(|e| format!("cannot resolve spec directory: {e}"))?;
        let mut total: u64 = 0;
        let mut out = Vec::with_capacity(self.chapters.len());
        for (i, ch) in self.chapters.iter().enumerate() {
            let src = if let Some(f) = &ch.file {
                let joined = spec_dir.join(f);
                let canon = std::fs::canonicalize(&joined)
                    .map_err(|e| format!("chapter {} file {:?} cannot be read: {e}", i + 1, f))?;
                if !canon.starts_with(&spec_canon) {
                    return Err(format!(
                        "chapter {} file {:?} escapes the spec directory",
                        i + 1,
                        f
                    ));
                }
                let bytes = crate::util::read_file_capped(&canon, MAX_CHAPTER_BYTES)
                    .map_err(|e| format!("chapter {} file {:?}: {e}", i + 1, f))?;
                total += bytes.len() as u64;
                if total > crate::util::MAX_BOOK_INPUT_BYTES {
                    return Err(format!(
                        "total chapter input over the {} byte cap",
                        crate::util::MAX_BOOK_INPUT_BYTES
                    ));
                }
                let text = String::from_utf8(bytes)
                    .map_err(|_| format!("chapter {} file {:?} is not valid UTF-8", i + 1, f))?;
                ChapterSource {
                    title: ch.title.clone(),
                    is_markdown: true,
                    text,
                }
            } else if let Some(md) = &ch.markdown {
                total += md.len() as u64;
                if total > crate::util::MAX_BOOK_INPUT_BYTES {
                    return Err(format!(
                        "total chapter input over the {} byte cap",
                        crate::util::MAX_BOOK_INPUT_BYTES
                    ));
                }
                ChapterSource {
                    title: ch.title.clone(),
                    is_markdown: true,
                    text: md.clone(),
                }
            } else if let Some(html) = &ch.html {
                total += html.len() as u64;
                if total > crate::util::MAX_BOOK_INPUT_BYTES {
                    return Err(format!(
                        "total chapter input over the {} byte cap",
                        crate::util::MAX_BOOK_INPUT_BYTES
                    ));
                }
                ChapterSource {
                    title: ch.title.clone(),
                    is_markdown: false,
                    text: html.clone(),
                }
            } else {
                return Err(format!("chapter {} has no source", i + 1));
            };
            out.push(src);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(chapters: Vec<Chapter>) -> BookSpec {
        BookSpec {
            title: "Test".into(),
            author: Some("A U Thor".into()),
            language: "en".into(),
            identifier: None,
            description: None,
            css: None,
            chapters,
        }
    }

    #[test]
    fn shape_ok() {
        let s = spec(vec![Chapter {
            title: "One".into(),
            file: None,
            markdown: Some("# Hi\n".into()),
            html: None,
        }]);
        assert!(s.validate_shape().is_ok());
    }

    #[test]
    fn shape_rejects_two_sources() {
        let s = spec(vec![Chapter {
            title: "One".into(),
            file: Some("a.md".into()),
            markdown: Some("# Hi\n".into()),
            html: None,
        }]);
        assert!(s.validate_shape().is_err());
    }

    #[test]
    fn shape_rejects_bad_language() {
        let mut s = spec(vec![Chapter {
            title: "One".into(),
            file: None,
            markdown: Some("x".into()),
            html: None,
        }]);
        s.language = "not a tag!!".into();
        assert!(s.validate_shape().is_err());
        s.language = "en-US".into();
        assert!(s.validate_shape().is_ok());
    }

    #[test]
    fn shape_rejects_zero_chapters() {
        let s = spec(vec![]);
        assert!(s.validate_shape().is_err());
    }

    #[test]
    fn shape_rejects_xml_illegal_control_chars() {
        let mut s = spec(vec![Chapter {
            title: "One".into(),
            file: None,
            markdown: Some("x".into()),
            html: None,
        }]);
        s.title = "Bad\u{0001}Title".into();
        assert!(s.validate_shape().is_err());
        s.title = "Good Title".into();
        s.author = Some("Auth\u{007f}or".into());
        assert!(s.validate_shape().is_err());
        s.author = Some("Author".into());
        s.chapters[0].title = "Ch\u{0001}".into();
        assert!(s.validate_shape().is_err());
        s.chapters[0].title = "One".into();
        assert!(s.validate_shape().is_ok());
    }
}
