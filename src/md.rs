//! Markdown → XHTML for EPUB 3 chapter documents.
//!
//! pulldown-cmark renders HTML; EPUB 3 chapters must be well-formed XML
//! (XHTML), so the HTML is passed through a small void-element closer:
//! `<br>`, `<hr>`, `<img ...>`, `<col ...>`, `<meta ...>`, `<link ...>`
//! and `<input ...>` without a trailing `/` get one. The result is then
//! checked with quick-xml in the tests and in `validate`.

use pulldown_cmark::{html, Options, Parser};

/// Void elements in HTML that must be self-closed in XHTML.
const VOID_TAGS: &[&str] = &["br", "hr", "img", "col", "meta", "link", "input", "wbr"];

/// Convert Markdown text to an XHTML fragment (the `<body>` content).
pub fn markdown_to_xhtml_body(md: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(md, options);
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    close_void_tags(&html_out)
}

/// Pass an HTML fragment through the void-element closer (for `html:`
/// chapter sources, which are already HTML).
pub fn html_fragment_to_xhtml(html_in: &str) -> String {
    close_void_tags(html_in)
}

/// Ensure every void-element start tag in `html` ends with `/>`.
/// Tags already ending in `/>` are left alone; end tags (`</br>`) are
/// left alone; anything else is copied verbatim. This is a small
/// scanner, not a full parser — the output is verified as XML by the
/// caller (see `epub::is_well_formed_xml`).
pub fn close_void_tags(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Find the end of this tag, honouring quoted attribute values.
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            while j < bytes.len() {
                let b = bytes[j];
                match quote {
                    Some(q) => {
                        if b == q {
                            quote = None;
                        }
                    }
                    None => {
                        if b == b'"' || b == b'\'' {
                            quote = Some(b);
                        } else if b == b'>' {
                            break;
                        }
                    }
                }
                j += 1;
            }
            if j >= bytes.len() {
                // Unterminated tag: copy the rest verbatim.
                out.push_str(&html[i..]);
                break;
            }
            let tag = &html[i..=j];
            let inner = &tag[1..tag.len() - 1];
            let name = inner
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_end_tag = inner.trim_start().starts_with('/');
            let self_closed = tag.ends_with("/>");
            if !is_end_tag && VOID_TAGS.contains(&name.as_str()) && !self_closed {
                // `<br>` -> `<br/>`, `<img src="x">` -> `<img src="x"/>`.
                out.push_str(&tag[..tag.len() - 1]);
                out.push_str("/>");
            } else {
                out.push_str(tag);
            }
            i = j + 1;
        } else {
            // Copy through to the next `<`.
            let next = html[i..].find('<').map(|k| i + k).unwrap_or(html.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    out
}

/// Wrap a body fragment in a full EPUB 3 XHTML document.
pub fn wrap_xhtml(title: &str, lang: &str, body: &str, css_href: Option<&str>) -> String {
    let css = css_href
        .map(|h| format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{h}\"/>"))
        .unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head><title>{title}</title>{css}</head>\n<body>\n{body}</body>\n</html>\n",
        title = crate::util::xml_escape(title),
        lang = crate::util::xml_escape(lang),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::is_well_formed_xml;

    #[test]
    fn markdown_basic_is_well_formed_xhtml() {
        let body =
            markdown_to_xhtml_body("# Hello\n\nSome **bold** and *italic* text.\n\n- one\n- two\n");
        let doc = wrap_xhtml("Hello", "en", &body, Some("style.css"));
        assert!(
            is_well_formed_xml(&doc),
            "doc was not well-formed XML:\n{doc}"
        );
        assert!(doc.contains("<h1>Hello</h1>"));
        assert!(doc.contains("<strong>bold</strong>"));
    }

    #[test]
    fn void_tags_closed() {
        assert_eq!(close_void_tags("a<br>b"), "a<br/>b");
        assert_eq!(close_void_tags("<hr>"), "<hr/>");
        assert_eq!(
            close_void_tags("<img src=\"x.png\" alt=\"y\">"),
            "<img src=\"x.png\" alt=\"y\"/>"
        );
        // Already closed: untouched.
        assert_eq!(close_void_tags("<br/>"), "<br/>");
        // End tags: untouched.
        assert_eq!(close_void_tags("</div>"), "</div>");
        // Quoted `>` inside an attribute must not end the tag early.
        assert_eq!(
            close_void_tags("<img src=\"a>b.png\" alt=\"x\">"),
            "<img src=\"a>b.png\" alt=\"x\"/>"
        );
    }

    #[test]
    fn markdown_table_and_code_are_well_formed() {
        let md = "| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nlet x = 1 < 2;\n```\n";
        let body = markdown_to_xhtml_body(md);
        let doc = wrap_xhtml("T", "en", &body, None);
        assert!(
            is_well_formed_xml(&doc),
            "doc was not well-formed XML:\n{doc}"
        );
    }
}
