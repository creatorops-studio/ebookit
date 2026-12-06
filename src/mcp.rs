//! MCP server on stdio (JSON-RPC 2.0, one JSON object per line).
//!
//! Tools: `build_epub`, `validate_epub`, `epub_metadata`, `extract_text`.
//! Lines are capped at 1 MiB; an overlong line is drained before the error
//! is reported, so the stream stays in sync. All user-controlled strings
//! in responses go through the same escaping rules as the CLI.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::epub::build_epub;
use crate::extract::extract_text;
use crate::metadata::read_metadata;
use crate::spec::BookSpec;
use crate::util::{esc, MAX_EXTRACT_CHARS};
use crate::validate::validate_epub;

pub const MAX_MCP_LINE_BYTES: usize = 1_048_576; // 1 MiB

/// Tool table: (name, description, inputSchema). Built at runtime
/// because `json!` is not a const expression.
fn tools() -> Vec<(&'static str, &'static str, Value)> {
    vec![
    (
        "build_epub",
        "Build a valid EPUB 3 from a book spec (JSON object). Args: {spec: object, output: string}. Chapters use inline markdown/html, or file: paths relative to the working directory.",
        json!({
            "type": "object",
            "properties": {
                "spec": {"type": "object", "description": "Book spec: title, author, language, chapters[]"},
                "output": {"type": "string", "description": "Output EPUB path"}
            },
            "required": ["spec", "output"]
        }),
    ),
    (
        "validate_epub",
        "Validate an EPUB file structurally (NOT official EPUBCheck). Args: {path: string}.",
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Path to the EPUB file"}
            },
            "required": ["path"]
        }),
    ),
    (
        "epub_metadata",
        "Read EPUB metadata. Args: {path: string}. To set fields, use the CLI: ebookit metadata --set title=... --output out.epub book.epub.",
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Path to the EPUB file"}
            },
            "required": ["path"]
        }),
    ),
    (
        "extract_text",
        "Extract plain text from an EPUB's spine documents in reading order. Args: {path: string, max_chars?: number}.",
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Path to the EPUB file"},
                "max_chars": {"type": "integer", "minimum": 0, "description": "Maximum characters to extract (default 1000000)"}
            },
            "required": ["path"]
        }),
    ),
    ]
}

pub fn run_mcp() -> i32 {
    let stdin = std::io::stdin();
    let mut lock = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    loop {
        match read_request_line(&mut lock) {
            Ok(LineRead::Eof) => return 0,
            Ok(LineRead::Overlong) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {"code": -32700, "message": "line over the 1 MiB cap"}
                });
                let _ = writeln!(out, "{}", resp);
                let _ = out.flush();
            }
            Ok(LineRead::Line(bytes)) => {
                let text = String::from_utf8_lossy(&bytes);
                if let Some(resp) = handle_request(&text) {
                    let _ = writeln!(out, "{}", resp);
                    let _ = out.flush();
                }
            }
            Err(_) => return 0,
        }
    }
}

/// One line read from the MCP client, enforcing the cap *while* reading.
pub enum LineRead {
    /// A complete line (including its trailing newline, if any).
    Line(Vec<u8>),
    /// A line longer than the cap: the excess was discarded, not retained.
    Overlong,
    /// End of input.
    Eof,
}

/// Read one request line with a hard cap. Reads via `fill_buf`/`consume`
/// in bounded chunks and never retains more than the cap plus one fill
/// buffer, so a newline-free 2 GiB line cannot exhaust memory. A partial
/// final line (EOF without newline) is returned as a Line.
pub fn read_request_line<R: BufRead>(reader: &mut R) -> std::io::Result<LineRead> {
    let mut line: Vec<u8> = Vec::new();
    let mut overlong = false;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            if line.is_empty() && !overlong {
                return Ok(LineRead::Eof);
            }
            if overlong {
                return Ok(LineRead::Overlong);
            }
            return Ok(LineRead::Line(std::mem::take(&mut line)));
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => {
                let take = pos + 1;
                if overlong {
                    reader.consume(take);
                    return Ok(LineRead::Overlong);
                }
                if line.len() + take > MAX_MCP_LINE_BYTES {
                    reader.consume(take);
                    return Ok(LineRead::Overlong);
                }
                line.extend_from_slice(&buf[..take]);
                reader.consume(take);
                return Ok(LineRead::Line(line));
            }
            None => {
                let avail = buf.len();
                if overlong {
                    // Already over the cap: discard, retain nothing.
                    reader.consume(avail);
                } else if line.len() + avail > MAX_MCP_LINE_BYTES {
                    overlong = true;
                    line.clear();
                    reader.consume(avail);
                } else {
                    line.extend_from_slice(buf);
                    reader.consume(avail);
                }
            }
        }
    }
}

fn handle_request(text: &str) -> Option<String> {
    let req: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => {
            return Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}})
                    .to_string(),
            );
        }
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    match method {
        "initialize" => Some(
            json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ebookit", "version": "0.1.0"}
                }
            })
            .to_string(),
        ),
        "notifications/initialized" | "notifications/cancelled" => None,
        "ping" => Some(json!({"jsonrpc":"2.0","id":id,"result":{}}).to_string()),
        "tools/list" => {
            let tools: Vec<Value> = tools()
                .iter()
                .map(|(name, desc, schema)| {
                    json!({
                        "name": name,
                        "description": desc,
                        "inputSchema": schema
                    })
                })
                .collect();
            Some(json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools}}).to_string())
        }
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (text, is_error) = call_tool(name, &args);
            Some(
                json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": {
                        "content": [{"type": "text", "text": text}],
                        "isError": is_error
                    }
                })
                .to_string(),
            )
        }
        _ => Some(
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"method not found"}})
                .to_string(),
        ),
    }
}

fn tool_error(msg: String) -> (String, bool) {
    (json!({"error": esc(&msg)}).to_string(), true)
}

fn call_tool(name: &str, args: &Value) -> (String, bool) {
    match name {
        "build_epub" => {
            let spec_value = match args.get("spec") {
                Some(v) => v.clone(),
                None => return tool_error("build_epub needs a spec object".to_string()),
            };
            let output = match args.get("output").and_then(|o| o.as_str()) {
                Some(o) if !o.is_empty() => o.to_string(),
                _ => return tool_error("build_epub needs an output path".to_string()),
            };
            let spec: BookSpec = match serde_json::from_value(spec_value) {
                Ok(s) => s,
                Err(e) => return tool_error(format!("invalid spec: {e}")),
            };
            if let Err(e) = spec.validate_shape() {
                return tool_error(e);
            }
            // File chapters resolve under the current working directory.
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let inputs: Vec<PathBuf> = spec
                .chapters
                .iter()
                .filter_map(|c| c.file.as_ref().map(|f| cwd.join(f)))
                .collect();
            match build_epub(&spec, &cwd, Path::new(&output), &inputs) {
                Ok(r) => (
                    json!({
                        "output": output,
                        "title": r.title,
                        "chapters": r.chapters,
                        "bytes": r.output_bytes,
                        "identifier": r.identifier
                    })
                    .to_string(),
                    false,
                ),
                Err(e) => tool_error(e),
            }
        }
        "validate_epub" => {
            let path = match args.get("path").and_then(|p| p.as_str()) {
                Some(p) if !p.is_empty() => p,
                _ => return tool_error("validate_epub needs a path".to_string()),
            };
            match validate_epub(Path::new(path)) {
                Ok(v) => (serde_json::to_string(&v).unwrap_or_default(), false),
                Err(e) => tool_error(e),
            }
        }
        "epub_metadata" => {
            let path = match args.get("path").and_then(|p| p.as_str()) {
                Some(p) if !p.is_empty() => p,
                _ => return tool_error("epub_metadata needs a path".to_string()),
            };
            match read_metadata(Path::new(path)) {
                Ok(m) => (serde_json::to_string(&m).unwrap_or_default(), false),
                Err(e) => tool_error(e),
            }
        }
        "extract_text" => {
            let path = match args.get("path").and_then(|p| p.as_str()) {
                Some(p) if !p.is_empty() => p,
                _ => return tool_error("extract_text needs a path".to_string()),
            };
            // max_chars must be a non-negative integer when present; a
            // wrong type (string, float, negative, huge) is an error, not
            // a silent fallback to the default — an agent asking for 500
            // chars must not get the full 1M-char extraction.
            let max_chars = match args.get("max_chars") {
                None => MAX_EXTRACT_CHARS,
                Some(v) => match v.as_u64() {
                    Some(n) => (n as usize).min(MAX_EXTRACT_CHARS * 10),
                    None => {
                        return tool_error(format!(
                            "max_chars must be a non-negative integer, got {v}"
                        ))
                    }
                },
            };
            match extract_text(Path::new(path), max_chars) {
                Ok((chapters, total, truncated)) => (
                    json!({
                        "chapters": chapters.iter().map(|c| json!({"title": c.title, "text": c.text})).collect::<Vec<_>>(),
                        "total_chars": total,
                        "truncated": truncated
                    })
                    .to_string(),
                    false,
                ),
                Err(e) => tool_error(e),
            }
        }
        _ => tool_error(format!("unknown tool {name:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_has_four_tools() {
        assert_eq!(tools().len(), 4);
    }

    #[test]
    fn initialize_and_list_roundtrip() {
        let init = handle_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
        )
        .unwrap();
        assert!(init.contains("ebookit"));
        let list = handle_request(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        assert!(list.contains("build_epub"));
        assert!(list.contains("extract_text"));
    }

    #[test]
    fn unknown_tool_is_error() {
        let (text, is_error) = call_tool("nope", &json!({}));
        assert!(is_error);
        assert!(text.contains("unknown tool"));
    }

    #[test]
    fn max_chars_wrong_type_is_error() {
        let dir = std::env::temp_dir().join("ebookit-test-mcp-maxchars");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("mcp.epub");
        let spec = json!({
            "title": "T",
            "language": "en",
            "chapters": [{"title": "C1", "markdown": "# C1\n\nHello world, this is some text.\n"}]
        });
        let (_, err) = call_tool(
            "build_epub",
            &json!({"spec": spec, "output": out.to_string_lossy()}),
        );
        assert!(!err);
        for bad in [
            json!("500"),
            json!(2.5),
            json!(-5),
            json!(1e20), // too large for u64: parses as f64
        ] {
            let (text, is_error) = call_tool(
                "extract_text",
                &json!({"path": out.to_string_lossy(), "max_chars": bad}),
            );
            assert!(is_error, "max_chars={bad} should be an error, got: {text}");
        }
        // A numeric cap is honoured.
        let (text, is_error) = call_tool(
            "extract_text",
            &json!({"path": out.to_string_lossy(), "max_chars": 5}),
        );
        assert!(!is_error, "{text}");
        assert!(text.contains("\"truncated\":true"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlong_line_is_capped_without_retaining() {
        use std::io::Cursor;
        // A 5 MiB newline-free line: the reader must report Overlong
        // without ever holding the 5 MiB.
        let big = vec![b'x'; 5 * 1024 * 1024];
        let mut cursor = Cursor::new(big);
        let read = read_request_line(&mut cursor).unwrap();
        assert!(matches!(read, LineRead::Overlong));
        // The stream stays in sync: a following newline + ping is read.
        let mut cursor2 =
            Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n".to_vec());
        let read2 = read_request_line(&mut cursor2).unwrap();
        assert!(matches!(read2, LineRead::Line(_)));
    }

    #[test]
    fn normal_line_reads_fine() {
        use std::io::Cursor;
        let mut cursor = Cursor::new(b"hello\nworld".to_vec());
        let first = read_request_line(&mut cursor).unwrap();
        assert!(matches!(first, LineRead::Line(ref b) if b == b"hello\n"));
        let second = read_request_line(&mut cursor).unwrap();
        assert!(matches!(second, LineRead::Line(ref b) if b == b"world"));
        let third = read_request_line(&mut cursor).unwrap();
        assert!(matches!(third, LineRead::Eof));
    }

    #[test]
    fn build_epub_tool_end_to_end() {
        let dir = std::env::temp_dir().join("ebookit-test-mcp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("mcp.epub");
        let args = json!({
            "spec": {
                "title": "MCP Book",
                "language": "en",
                "chapters": [{"title": "C1", "markdown": "# C1\n\nHi.\n"}]
            },
            "output": out.to_string_lossy()
        });
        let (text, is_error) = call_tool("build_epub", &args);
        assert!(!is_error, "{text}");
        assert!(text.contains("MCP Book"));
        let (vtext, verr) = call_tool("validate_epub", &json!({"path": out.to_string_lossy()}));
        assert!(!verr, "{vtext}");
        assert!(vtext.contains("\"valid\":true"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
