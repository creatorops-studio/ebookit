//! Sanitizer for chapter HTML and CSS going into a built EPUB.
//!
//! Policy (documented in SECURITY.md and the README):
//! - Drop active elements wholesale: `script`, `iframe`, `object`,
//!   `embed`, `applet`, `base`, `form`, `meta`, `link`.
//! - Drop `on*` event-handler attributes (`onclick`, `onerror`, …).
//! - Drop URL attributes whose (entity-decoded) value is a dangerous
//!   scheme: `javascript:`, `data:text/html`, `data:text/javascript`,
//!   `data:application/xhtml+xml`, `vbscript:`.
//! - Drop remote `src` (auto-fetched resources: `img`, `audio`, `video`,
//!   `source`, `track`, `embed`, `object`, `iframe`, `poster`,
//!   `background`, `action`, `formaction`) with `http(s):` or `//`.
//! - Keep remote `https:` links in `<a href>` — a link is
//!   user-initiated, not an auto-fetch, and external links are normal
//!   book content. (If you disagree, the drop is one line in
//!   `is_remote_url`'s call site.)
//! - CSS: drop `@import` entirely and replace remote `url(...)` with
//!   `url("")`; inline `style` attributes get the same treatment.
//! - `<style>` element contents are sanitized as CSS, not dropped.

use quick_xml::events::{BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::io::Cursor;

/// Elements removed wholesale (their whole subtree is dropped).
const DROP_ELEMENTS: &[&str] = &[
    "script", "iframe", "object", "embed", "applet", "base", "form", "meta", "link",
];

/// URL attributes that auto-fetch when remote (dropped when remote).
const AUTO_FETCH_ATTRS: &[&str] = &[
    "src",
    "poster",
    "background",
    "action",
    "formaction",
    "data",
    "usemap",
    "cite",
];

/// URL attributes checked for dangerous schemes (dropped when dangerous).
/// `href` is included here for scheme checks but NOT for the remote drop
/// (see the module docs).
const URL_ATTRS: &[&str] = &[
    "href",
    "src",
    "action",
    "formaction",
    "poster",
    "background",
    "data",
    "usemap",
    "cite",
];

const DANGEROUS_SCHEMES: &[&str] = &[
    "javascript:",
    "data:text/html",
    "data:text/javascript",
    "data:application/xhtml+xml",
    "vbscript:",
];

fn decode_attr_value(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    quick_xml::escape::unescape(&s)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| s.into_owned())
}

/// Normalize a URL for scheme checks: trim whitespace/control chars,
/// lowercase, and strip leading C0 controls (browsers skip them).
fn normalize_url(value: &str) -> String {
    value
        .trim_matches(|c: char| c.is_whitespace() || c.is_control())
        .to_ascii_lowercase()
}

fn is_dangerous_url(value: &str) -> bool {
    let n = normalize_url(value);
    DANGEROUS_SCHEMES.iter().any(|s| n.starts_with(s))
}

fn is_remote_url(value: &str) -> bool {
    let n = normalize_url(value);
    n.starts_with("http://") || n.starts_with("https://") || n.starts_with("//")
}

/// Should this attribute be dropped? `name` is the lowercased local name.
fn drop_attribute(name: &str, value: &str) -> bool {
    if name.starts_with("on") && name.len() > 2 {
        return true; // event handler
    }
    if name == "style" {
        return false; // sanitized separately, not dropped
    }
    if URL_ATTRS.contains(&name) {
        if is_dangerous_url(value) {
            return true;
        }
        if AUTO_FETCH_ATTRS.contains(&name) && is_remote_url(value) {
            return true;
        }
    }
    false
}

/// Sanitize a CSS string: drop `@import` statements and replace remote
/// `url(...)` references with `url("")`. `expression(...)` calls are
/// removed (dead IE-era feature, hostile by definition here).
pub fn sanitize_css(css: &str) -> String {
    // 1. Drop @import statements (through the next ';', or to the end).
    let mut no_import = String::with_capacity(css.len());
    let lower = css.to_ascii_lowercase();
    let mut rest = css;
    let mut rest_lower = lower.as_str();
    while let Some(pos) = rest_lower.find("@import") {
        no_import.push_str(&rest[..pos]);
        let after = &rest[pos + 7..];
        match after.find(';') {
            Some(semi) => {
                rest = &after[semi + 1..];
                rest_lower = &rest_lower[pos + 7 + semi + 1..];
            }
            None => {
                rest = "";
                rest_lower = "";
            }
        }
    }
    no_import.push_str(rest);

    // 2. Replace remote url(...) with url("") and drop expression(...).
    let mut out = String::with_capacity(no_import.len());
    let bytes = no_import.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let tail_lower = no_import[i..].to_ascii_lowercase();
        if tail_lower.starts_with("url(") {
            let start = i;
            // Find the matching ')' (no nesting in url()).
            match no_import[i + 4..].find(')') {
                Some(end) => {
                    let inner = &no_import[i + 4..i + 4 + end];
                    let inner = inner.trim().trim_matches(|c| c == '"' || c == '\'');
                    if is_remote_url(inner)
                        || normalize_url(inner).starts_with("javascript:")
                        || normalize_url(inner).starts_with("data:text/html")
                    {
                        out.push_str("url(\"\")");
                    } else {
                        out.push_str(&no_import[start..i + 4 + end + 1]);
                    }
                    i = i + 4 + end + 1;
                }
                None => {
                    out.push_str(&no_import[i..]);
                    break;
                }
            }
        } else if tail_lower.starts_with("expression(") {
            // Skip the balanced-paren call.
            let mut depth = 0i32;
            let mut j = i + 11;
            let mut closed = false;
            while j < bytes.len() {
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            closed = true;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if closed {
                out.push_str("none");
                i = j + 1;
            } else {
                break;
            }
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

/// Sanitize an HTML fragment (the `<body>` content of a chapter).
/// Returns the sanitized fragment. Fails when the fragment is not
/// well-formed XML — EPUB chapters must be XHTML anyway, and the
/// caller reports that as an error.
pub fn sanitize_html_fragment(html: &str) -> Result<String, String> {
    // The fragment is wrapped in a <div> so it parses as one document;
    // the wrapper itself is never written out (depth tracking below).
    let wrapped = format!("<div>{html}</div>");
    let mut reader = Reader::from_str(&wrapped);
    reader.config_mut().check_end_names = true;
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    let mut buf = Vec::new();
    let mut depth: i32 = 0; // element depth; 0 = the wrapper itself
    let mut drop_depth: i32 = 0; // >0 while inside a dropped element
    let mut in_style = false;
    let mut style_text = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    depth = 1; // the wrapper <div>: skip, never written
                    buf.clear();
                    continue;
                }
                depth += 1;
                if drop_depth > 0 {
                    drop_depth += 1;
                    buf.clear();
                    continue;
                }
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if DROP_ELEMENTS.contains(&name.as_str()) {
                    drop_depth = 1;
                    buf.clear();
                    continue;
                }
                if name == "style" {
                    in_style = true;
                    style_text.clear();
                }
                let tag = filter_attributes(&e, false);
                use std::io::Write as _;
                writer
                    .get_mut()
                    .write_all(tag.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 {
                    // Cannot happen: the wrapper is a Start, not Empty.
                    buf.clear();
                    continue;
                }
                if drop_depth > 0 {
                    buf.clear();
                    continue;
                }
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if DROP_ELEMENTS.contains(&name.as_str()) {
                    buf.clear();
                    continue;
                }
                let tag = filter_attributes(&e, true);
                use std::io::Write as _;
                writer
                    .get_mut()
                    .write_all(tag.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::End(e)) => {
                depth -= 1;
                if depth == 0 {
                    // The wrapper's own end tag: skip, never written.
                    buf.clear();
                    continue;
                }
                if drop_depth > 0 {
                    drop_depth -= 1;
                    buf.clear();
                    continue;
                }
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "style" && in_style {
                    in_style = false;
                    let clean = sanitize_css(&style_text);
                    writer
                        .write_event(Event::Text(BytesText::new(&clean)))
                        .map_err(|e| e.to_string())?;
                    style_text.clear();
                }
                writer
                    .write_event(Event::End(e))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Text(e)) => {
                if drop_depth > 0 {
                    buf.clear();
                    continue;
                }
                if in_style {
                    if let Ok(raw) = e.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                        if let Ok(t) = quick_xml::escape::unescape(&raw) {
                            style_text.push_str(&t);
                        }
                    }
                    buf.clear();
                    continue;
                }
                writer
                    .write_event(Event::Text(e))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::GeneralRef(e)) => {
                if drop_depth > 0 || in_style {
                    if in_style {
                        let n = String::from_utf8_lossy(e.as_ref());
                        style_text.push_str(&format!("&{n};"));
                    }
                    buf.clear();
                    continue;
                }
                writer
                    .write_event(Event::GeneralRef(e))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::CData(e)) => {
                if drop_depth > 0 {
                    buf.clear();
                    continue;
                }
                writer
                    .write_event(Event::CData(e))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(format!(
                    "chapter HTML is not well-formed XML (sanitizer): {e}"
                ));
            }
        }
        buf.clear();
    }
    let bytes = writer.into_inner().into_inner();
    String::from_utf8(bytes).map_err(|_| "sanitized HTML is not UTF-8".to_string())
}

/// Rebuild a start/empty element tag as a raw string with its dangerous
/// attributes removed (and `style` attributes CSS-sanitized). The tag is
/// written raw (not via `BytesStart`) because quick-xml's `BytesStart::new`
/// only accepts `&str`/`String` names while parsed names are `&[u8]`.
fn filter_attributes(e: &BytesStart<'_>, empty: bool) -> String {
    let local = e.local_name();
    let name = String::from_utf8_lossy(local.as_ref());
    let mut tag = String::with_capacity(64);
    tag.push('<');
    tag.push_str(&name);
    for attr in e.attributes().flatten() {
        let attr_name =
            String::from_utf8_lossy(attr.key.local_name().as_ref()).to_ascii_lowercase();
        let raw_value = attr.value.as_ref();
        if attr_name == "style" {
            let decoded = decode_attr_value(raw_value);
            let clean = sanitize_css(&decoded);
            tag.push(' ');
            tag.push_str(&String::from_utf8_lossy(attr.key.as_ref()));
            tag.push_str("=\"");
            tag.push_str(&quick_xml::escape::escape(&clean));
            tag.push('"');
            continue;
        }
        let decoded = decode_attr_value(raw_value);
        if drop_attribute(&attr_name, &decoded) {
            continue;
        }
        tag.push(' ');
        tag.push_str(&String::from_utf8_lossy(attr.key.as_ref()));
        tag.push_str("=\"");
        tag.push_str(&String::from_utf8_lossy(raw_value));
        tag.push('"');
    }
    if empty {
        tag.push('/');
    }
    tag.push('>');
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_active_content_and_handlers() {
        let html = "<p>Hi</p><script>alert(document.domain)</script><img src=\"https://evil.example/t.png\" onerror=\"alert(1)\"/><a href=\"javascript:alert(2)\">click</a><iframe src=\"https://evil.example/\"></iframe><p>Bye</p>";
        let out = sanitize_html_fragment(html).unwrap();
        assert!(!out.contains("<script"), "{out}");
        assert!(!out.contains("onerror"), "{out}");
        assert!(!out.contains("javascript:"), "{out}");
        assert!(!out.contains("<iframe"), "{out}");
        assert!(!out.contains("evil.example"), "{out}");
        assert!(out.contains("<p>Hi</p>"), "{out}");
        assert!(out.contains("<p>Bye</p>"), "{out}");
        assert!(out.contains(">click</a>"), "{out}");
    }

    #[test]
    fn keeps_legitimate_links_and_relative_images() {
        let html = "<p>See <a href=\"https://creatorops-studio.com\">the site</a> and <img src=\"cover.png\" alt=\"cover\"/></p>";
        let out = sanitize_html_fragment(html).unwrap();
        assert!(
            out.contains("href=\"https://creatorops-studio.com\""),
            "{out}"
        );
        assert!(out.contains("src=\"cover.png\""), "{out}");
    }

    #[test]
    fn css_sanitizer_drops_import_and_remote_url() {
        let css = "@import url('https://evil.example/track.css');\nbody { background: url(https://evil.example/bg.png); color: red; }\np { background-image: url(\"local.png\"); }";
        let out = sanitize_css(css);
        assert!(!out.contains("@import"), "{out}");
        assert!(!out.contains("evil.example"), "{out}");
        assert!(out.contains("url(\"\")"), "{out}");
        assert!(out.contains("url(\"local.png\")"), "{out}");
        assert!(out.contains("color: red"), "{out}");
    }

    #[test]
    fn style_element_content_is_sanitized_not_dropped() {
        let html =
            "<style>@import 'https://evil.example/x.css'; p { color: blue; }</style><p>Text</p>";
        let out = sanitize_html_fragment(html).unwrap();
        assert!(!out.contains("evil.example"), "{out}");
        assert!(out.contains("color: blue"), "{out}");
        assert!(out.contains("<p>Text</p>"), "{out}");
    }

    #[test]
    fn entity_encoded_javascript_is_caught() {
        let html = "<a href=\"&#106;avascript:alert(1)\">x</a>";
        let out = sanitize_html_fragment(html).unwrap();
        assert!(!out.contains("javascript"), "{out}");
    }
}
