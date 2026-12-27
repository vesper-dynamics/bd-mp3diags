//! Headless CLI for scanning, inspecting, and losslessly cleaning MP3 collections.

use bd_mp3_core::batch::{
    ScanEvent, clean_paths_parallel, collect_mp3_paths, spawn_directory_scan,
};
use bd_mp3_core::cleaner::{CleanOptions, apply_clean, plan_clean};
use bd_mp3_core::model::IssueFlags;
use bd_mp3_core::scanner::scan_file;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
bd-mp3diags-cli — pure-Rust MP3 structural scanner and lossless cleaner

USAGE:
  bd-mp3diags-cli scan <PATH> [--issues-only] [--json]
  bd-mp3diags-cli inspect <FILE> [--json]
  bd-mp3diags-cli clean <PATH> [--dry-run | --apply] [--no-backup] [--no-rebuild-vbr]
  bd-mp3diags-cli strip-tags <PATH> [--dry-run | --apply] [--no-backup]
  (clean and strip-tags preview by default; only --apply writes files)
  bd-mp3diags-cli --help";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let result = match args[0].as_str() {
        "scan" => cmd_scan(&args[1..]),
        "inspect" => cmd_inspect(&args[1..]),
        "clean" => cmd_clean(&args[1..], false),
        "strip-tags" => cmd_clean(&args[1..], true),
        other => Err(format!("Unknown subcommand: {other}\n\n{USAGE}")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("bd-mp3diags-cli: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_scan(args: &[String]) -> Result<(), String> {
    let mut path: Option<PathBuf> = None;
    let mut issues_only = false;
    let mut as_json = false;

    for arg in args {
        match arg.as_str() {
            "--issues-only" => issues_only = true,
            "--json" => as_json = true,
            _ if arg.starts_with('-') => return Err(format!("Unknown flag: {arg}")),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err(format!("Unexpected argument: {arg}")),
        }
    }

    let root = path.ok_or_else(|| "Missing <PATH> for scan".to_string())?;
    let handle = spawn_directory_scan(root);
    let mut rows = Vec::new();
    while let Ok(ev) = handle.rx.recv() {
        match ev {
            ScanEvent::Discovered { .. } => {}
            ScanEvent::Batch { rows: batch, .. } => rows.extend(batch),
            ScanEvent::Finished { .. } => break,
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));

    let total = rows.len();
    let flagged = rows
        .iter()
        .filter(|r| !r.flags.is_clean() || r.error_text.is_some())
        .count();
    let shown: Vec<_> = rows
        .into_iter()
        .filter(|r| !issues_only || !r.flags.is_clean() || r.error_text.is_some())
        .collect();

    if as_json {
        let out = serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?;
        println!("{out}");
        return Ok(());
    }

    println!(
        "{:<7} {:<4} {:<4} {:<4} {:<5} {:<4} {:<5} {:>9}  FILE",
        "STATUS", "NULL", "JUNK", "VBR", "TRUNC", "TAGS", "AUDIO", "JUNK_B"
    );
    for row in &shown {
        let status = if row.error_text.is_some() {
            "IOERR"
        } else if row.flags.is_clean() {
            "OK"
        } else {
            "ISSUE"
        };
        let mark = |bit: u16| if row.flags.contains(bit) { "X" } else { "-" };
        println!(
            "{:<7} {:<4} {:<4} {:<4} {:<5} {:<4} {:<5} {:>9}  {}",
            status,
            mark(IssueFlags::NULL_STREAM),
            mark(IssueFlags::UNKNOWN_STREAM),
            mark(IssueFlags::VBR_ISSUE),
            mark(IssueFlags::TRUNCATED_FRAME),
            mark(IssueFlags::TAG_ISSUE),
            mark(IssueFlags::AUDIO_ISSUE),
            row.junk_bytes,
            row.path.display(),
        );
    }
    println!("\nScanned {total} MP3 file(s); {flagged} with structural issues.");
    Ok(())
}

fn cmd_inspect(args: &[String]) -> Result<(), String> {
    let mut path: Option<PathBuf> = None;
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            _ if arg.starts_with('-') => return Err(format!("Unknown flag: {arg}")),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err(format!("Unexpected argument: {arg}")),
        }
    }
    let file = path.ok_or_else(|| "Missing <FILE> for inspect".to_string())?;
    let report = scan_file(&file).map_err(|e| e.to_string())?;

    if as_json {
        let out = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        println!("{out}");
        return Ok(());
    }

    println!("File:   {}", report.path.display());
    println!("Size:   {} bytes", report.file_size);
    println!(
        "Audio:  {} · {} frames · {} kbps{} · {} Hz",
        report.audio.format_label,
        report.audio.frame_count,
        report.audio.avg_bitrate_kbps,
        if report.audio.is_vbr { " VBR" } else { " CBR" },
        report.audio.sample_rate_hz,
    );
    println!("\nSegments ({}):", report.segments.len());
    for seg in &report.segments {
        println!(
            "  0x{:08X}..0x{:08X} ({:>10} B)  {}",
            seg.offset,
            seg.end(),
            seg.len,
            seg.label()
        );
    }
    println!("\nDiagnostics ({}):", report.diagnostics.len());
    if report.diagnostics.is_empty() {
        println!("  Clean — no structural issues detected.");
    } else {
        for diag in &report.diagnostics {
            let fix = if diag.fixable { "fixable" } else { "manual" };
            println!("  [{:?} · {fix}] {}", diag.severity, diag.message);
        }
    }
    Ok(())
}

fn cmd_clean(args: &[String], strip_tags: bool) -> Result<(), String> {
    let mut path: Option<PathBuf> = None;
    let mut explicit_preview = false;
    let mut apply = false;
    let mut opts = if strip_tags {
        CleanOptions::strip_tags_only()
    } else {
        CleanOptions::default()
    };

    for arg in args {
        match arg.as_str() {
            "--dry-run" => explicit_preview = true,
            "--apply" => apply = true,
            "--no-backup" => opts.keep_backup = false,
            "--backup" => opts.keep_backup = true,
            "--no-rebuild-vbr" => opts.rebuild_vbr_header = false,
            _ if arg.starts_with('-') => return Err(format!("Unknown flag: {arg}")),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err(format!("Unexpected argument: {arg}")),
        }
    }

    if apply && explicit_preview {
        return Err("Choose either --apply or --dry-run".into());
    }
    let target = path.ok_or_else(|| "Missing <PATH> for clean".to_string())?;
    let files = collect_mp3_paths(&target);
    if files.is_empty() {
        println!("No .mp3 files found at {}", target.display());
        return Ok(());
    }

    if !apply {
        let mut would_modify = 0usize;
        let mut total_bytes = 0u64;
        for file in &files {
            let report = scan_file(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let plan = plan_clean(&report, &opts);
            if plan.will_modify {
                would_modify += 1;
                total_bytes += plan.bytes_removed;
            }
            if !plan.actions.is_empty() || !report.is_clean() {
                println!("{}", file.display());
                for act in &plan.actions {
                    println!("  - {act}");
                }
                for diag in report.diagnostics.iter().filter(|d| !d.fixable) {
                    println!("  - Manual: {}", diag.message);
                }
            }
        }
        println!(
            "\nDry run: {would_modify}/{} file(s) would be cleaned ({total_bytes} bytes removed).",
            files.len()
        );
        return Ok(());
    }

    if files.len() == 1 {
        let res = apply_clean(&files[0], &opts).map_err(|e| e.to_string())?;
        if res.modified {
            println!(
                "Cleaned {}: {} -> {} bytes (clean: {})",
                files[0].display(),
                res.original_size,
                res.new_size,
                res.after_report.is_clean()
            );
        } else {
            if res.after_report.is_clean() {
                println!("No changes needed for {}", files[0].display());
            } else {
                println!(
                    "No automatic changes applied to {}; review remaining diagnostics.",
                    files[0].display()
                );
            }
        }
        return Ok(());
    }

    let summary = clean_paths_parallel(files, opts);
    println!(
        "Cleaned {}/{} file(s); net bytes saved: {}; failed: {}.",
        summary.modified, summary.attempted, summary.bytes_saved, summary.failed
    );
    if summary.failed > 0 {
        return Err("One or more repairs failed".into());
    }
    Ok(())
}
