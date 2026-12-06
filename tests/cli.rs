//! CLI-level integration tests: extract/template output guards, the
//! HTML sanitizer on a hostile spec, and the bare-filename spec bug.
//! These spawn the real binary via env!("CARGO_BIN_EXE_ebookit").

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ebookit"))
}

fn run(args: &[&str]) -> (i32, String) {
    let out = Command::new(bin())
        .args(args)
        .output()
        .expect("spawn ebookit");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), s)
}

fn write_spec(dir: &Path, chapters_md: &[(&str, &str)]) -> PathBuf {
    let mut chapters_json = String::new();
    for (i, (title, md)) in chapters_md.iter().enumerate() {
        if i > 0 {
            chapters_json.push_str(",\n");
        }
        let md_esc = serde_json::to_string(md).unwrap();
        chapters_json.push_str(&format!(
            "{{\"title\": {}, \"markdown\": {}}}",
            serde_json::to_string(title).unwrap(),
            md_esc
        ));
    }
    let spec = format!(
        "{{\"title\": \"Test Book\", \"language\": \"en\", \"chapters\": [{chapters_json}]}}"
    );
    let spec_path = dir.join("spec.json");
    fs::write(&spec_path, spec).unwrap();
    spec_path
}

fn build_book(dir: &Path) -> PathBuf {
    let spec_path = write_spec(dir, &[("Ch1", "# Ch1\n\nHello world.\n")]);
    let out = dir.join("book.epub");
    let (code, msg) = run(&[
        "build",
        spec_path.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "build failed: {msg}");
    out
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ebookit-it-{name}"));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn extract_output_equal_to_input_is_refused() {
    let dir = tmpdir("extract-clobber");
    let book = build_book(&dir);
    let before = fs::read(&book).unwrap();
    let (code, msg) = run(&[
        "extract",
        book.to_str().unwrap(),
        "--output",
        book.to_str().unwrap(),
    ]);
    assert_ne!(code, 0, "extract --output == input must fail: {msg}");
    assert_eq!(fs::read(&book).unwrap(), before, "input EPUB was clobbered");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extract_output_symlink_is_refused() {
    let dir = tmpdir("extract-symlink");
    let book = build_book(&dir);
    let victim = dir.join("victim.txt");
    fs::write(&victim, "VICTIM").unwrap();
    let link = dir.join("out.txt");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let (code, msg) = run(&[
        "extract",
        book.to_str().unwrap(),
        "--output",
        link.to_str().unwrap(),
    ]);
    assert_ne!(code, 0, "extract --output to a symlink must fail: {msg}");
    assert_eq!(
        fs::read(&victim).unwrap(),
        b"VICTIM",
        "symlink target was clobbered"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn template_refuses_to_overwrite_without_force() {
    let dir = tmpdir("template-overwrite");
    let tpl = dir.join("tpldir");
    fs::create_dir_all(&tpl).unwrap();
    fs::write(
        tpl.join("chapter-01.md"),
        "MY PRECIOUS CHAPTER - DO NOT DELETE",
    )
    .unwrap();
    fs::write(tpl.join("sample-book.json"), "{\"title\":\"Mine\"}").unwrap();
    let (code, msg) = run(&["template", "--output", tpl.to_str().unwrap()]);
    assert_ne!(code, 0, "template must refuse to overwrite: {msg}");
    assert_eq!(
        fs::read_to_string(tpl.join("chapter-01.md")).unwrap(),
        "MY PRECIOUS CHAPTER - DO NOT DELETE"
    );
    assert_eq!(
        fs::read_to_string(tpl.join("sample-book.json")).unwrap(),
        "{\"title\":\"Mine\"}"
    );
    // With --force it overwrites.
    let (code, msg) = run(&["template", "--output", tpl.to_str().unwrap(), "--force"]);
    assert_eq!(code, 0, "template --force failed: {msg}");
    assert!(fs::read_to_string(tpl.join("chapter-01.md"))
        .unwrap()
        .contains("Chapter One"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_sanitizes_active_content() {
    let dir = tmpdir("sanitize");
    let hostile = r#"<script>alert(document.domain)</script><img src="https://evil.example/t.png" onerror="alert(1)"/><a href="javascript:alert(2)">click</a><iframe src="https://evil.example/"></iframe><p>Real text</p>"#;
    let spec = format!(
        "{{\"title\": \"Hostile\", \"language\": \"en\", \"css\": \"@import url('https://evil.example/track.css'); p {{ color: red; }}\", \"chapters\": [{{\"title\": \"Ch1\", \"html\": {}}}]}}",
        serde_json::to_string(hostile).unwrap()
    );
    let spec_path = dir.join("spec.json");
    fs::write(&spec_path, spec).unwrap();
    let out = dir.join("book.epub");
    let (code, msg) = run(&[
        "build",
        spec_path.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "build failed: {msg}");
    // Unzip the chapter and check the payloads are gone.
    let f = fs::File::open(&out).unwrap();
    let mut zip = zip::ZipArchive::new(f).unwrap();
    let mut chapter = String::new();
    {
        let mut entry = zip.by_name("OEBPS/chapter-001.xhtml").unwrap();
        use std::io::Read;
        entry.read_to_string(&mut chapter).unwrap();
    }
    assert!(!chapter.contains("<script"), "script survived: {chapter}");
    assert!(!chapter.contains("onerror"), "onerror survived: {chapter}");
    assert!(
        !chapter.contains("javascript:"),
        "javascript: survived: {chapter}"
    );
    assert!(!chapter.contains("<iframe"), "iframe survived: {chapter}");
    assert!(
        !chapter.contains("evil.example"),
        "evil.example survived: {chapter}"
    );
    assert!(
        chapter.contains("Real text"),
        "real content lost: {chapter}"
    );
    assert!(chapter.contains(">click</a>"), "link text lost: {chapter}");
    // The stylesheet must also be clean.
    let mut css = String::new();
    {
        let mut entry = zip.by_name("OEBPS/style.css").unwrap();
        use std::io::Read;
        entry.read_to_string(&mut css).unwrap();
    }
    assert!(!css.contains("evil.example"), "css payload survived: {css}");
    assert!(css.contains("color: red"), "css rule lost: {css}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_with_bare_filename_spec_works() {
    let dir = tmpdir("bare-spec");
    let spec_path = write_spec(&dir, &[("Ch1", "# Ch1\n\nBare.\n")]);
    // Run from inside the dir with a bare filename.
    let out = Command::new(bin())
        .arg("build")
        .arg("spec.json")
        .arg("--output")
        .arg("book.epub")
        .current_dir(&dir)
        .output()
        .expect("spawn ebookit");
    assert!(
        out.status.success(),
        "bare-filename build failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("book.epub").exists());
    let _ = fs::remove_dir_all(&dir);
    let _ = spec_path;
}

#[test]
fn metadata_set_rejects_control_chars() {
    let dir = tmpdir("meta-control");
    let book = build_book(&dir);
    let out = dir.join("renamed.epub");
    let (code, _msg) = run(&[
        "metadata",
        book.to_str().unwrap(),
        "--set",
        "title=Bad\u{0001}Title",
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_ne!(code, 0, "metadata --set with a control char must fail");
    assert!(!out.exists(), "output was written despite the bad title");
    let _ = fs::remove_dir_all(&dir);
}
