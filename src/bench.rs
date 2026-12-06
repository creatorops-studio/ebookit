//! `ebookit bench`: build the sample book 3 times and report timings,
//! cold start, peak RSS and token saving vs the hand-written Pandoc
//! workflow in benches/pandoc-workflow.sh.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::epub::{build_epub, read_spec};
use crate::util::write_stdout;

pub struct BenchResult {
    pub build_ms: Vec<f64>,
    pub cold_start_ms: Vec<f64>,
    pub peak_rss_kib: u64,
    pub binary_bytes: u64,
    pub spec_tokens: usize,
    pub baseline_tokens: usize,
    pub token_saving: f64,
    pub sample_bytes: u64,
}

fn peak_rss_kib() -> u64 {
    #[cfg(unix)]
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
            return usage.ru_maxrss as u64; // Linux reports KiB
        }
    }
    0
}

fn cold_start_ms() -> Vec<f64> {
    let exe = std::env::current_exe().unwrap_or_else(|_| Path::new("ebookit").to_path_buf());
    let mut out = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let _ = std::process::Command::new(&exe)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        out.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    out
}

/// Run the benchmark against the sample book in `examples/`.
/// Returns the result; the caller prints it.
pub fn run_bench() -> Result<BenchResult, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()));
    let _ = exe_dir;
    // The sample book lives next to the source tree; when installed, the
    // caller passes its path. Here we look relative to the current dir
    // first, then relative to the executable.
    let spec_path = find_sample_spec()?;
    let spec = read_spec(&spec_path)?;
    let spec_dir = match spec_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."), // bare filename: the spec lives in the cwd
    };
    let out = std::env::temp_dir().join("ebookit-bench-book.epub");
    let mut build_ms = Vec::new();
    let mut sample_bytes = 0u64;
    for _ in 0..3 {
        let t = Instant::now();
        let report = build_epub(&spec, &spec_dir, &out, &[spec_path.clone()])?;
        build_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        sample_bytes = report.output_bytes;
    }
    let _ = std::fs::remove_file(&out);

    // Token saving: the spec JSON + one command vs the hand-written
    // Pandoc workflow (build script + metadata YAML + EPUBCheck run).
    let spec_text = std::fs::read_to_string(&spec_path).unwrap_or_default();
    let baseline = std::fs::read_to_string(find_baseline()?).unwrap_or_default();
    let spec_tokens =
        (spec_text.len() + "ebookit build sample-book.json --output book.epub".len()) / 4;
    let baseline_tokens = baseline.len() / 4;
    let token_saving = if spec_tokens > 0 {
        baseline_tokens as f64 / spec_tokens as f64
    } else {
        0.0
    };

    let binary_bytes = std::env::current_exe()
        .ok()
        .and_then(|e| std::fs::metadata(e).ok().map(|m| m.len()))
        .unwrap_or(0);

    Ok(BenchResult {
        build_ms,
        cold_start_ms: cold_start_ms(),
        peak_rss_kib: peak_rss_kib(),
        binary_bytes,
        spec_tokens,
        baseline_tokens,
        token_saving,
        sample_bytes,
    })
}

fn find_sample_spec() -> Result<std::path::PathBuf, String> {
    for cand in [
        "examples/sample-book.json",
        "ebookit/examples/sample-book.json",
    ] {
        let p = Path::new(cand);
        if p.exists() {
            return Ok(p.to_path_buf());
        }
    }
    // Relative to the executable: ../../examples/sample-book.json
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent().and_then(|p| p.parent()) {
            let p = parent.join("examples/sample-book.json");
            if p.exists() {
                return Ok(p);
            }
        }
    }
    Err("sample book not found (run from the repo root)".to_string())
}

fn find_baseline() -> Result<std::path::PathBuf, String> {
    for cand in ["benches/pandoc-workflow.sh"] {
        let p = Path::new(cand);
        if p.exists() {
            return Ok(p.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent().and_then(|p| p.parent()) {
            let p = parent.join("benches/pandoc-workflow.sh");
            if p.exists() {
                return Ok(p);
            }
        }
    }
    Err("baseline workflow not found (run from the repo root)".to_string())
}

pub fn print_bench(r: &BenchResult, as_json: bool) {
    if as_json {
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let _ = write_stdout(
            &serde_json::json!({
                "build_ms_mean": mean(&r.build_ms),
                "build_ms_runs": r.build_ms,
                "cold_start_ms_mean": mean(&r.cold_start_ms),
                "peak_rss_kib": r.peak_rss_kib,
                "binary_bytes": r.binary_bytes,
                "sample_epub_bytes": r.sample_bytes,
                "spec_tokens": r.spec_tokens,
                "baseline_tokens": r.baseline_tokens,
                "token_saving": r.token_saving,
            })
            .to_string(),
        );
        return;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let _ = write_stdout(&format!(
        "build (sample book, 3 runs): {:.1} ms mean ({})",
        mean(&r.build_ms),
        r.build_ms
            .iter()
            .map(|v| format!("{v:.1}"))
            .collect::<Vec<_>>()
            .join(" / ")
    ));
    let _ = write_stdout(&format!(
        "cold start (--version, 3 runs): {:.1} ms mean",
        mean(&r.cold_start_ms)
    ));
    let _ = write_stdout(&format!("peak RSS: {} KiB", r.peak_rss_kib));
    let _ = write_stdout(&format!("binary: {} B", r.binary_bytes));
    let _ = write_stdout(&format!("sample EPUB: {} B", r.sample_bytes));
    let _ = write_stdout(&format!(
        "token saving: {:.1}x ({} tokens vs {} baseline tokens)",
        r.token_saving, r.spec_tokens, r.baseline_tokens
    ));
}
