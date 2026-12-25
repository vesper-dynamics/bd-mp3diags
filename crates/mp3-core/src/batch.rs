//! Bounded parallel scanner and cleaner designed for large MP3 collections (50,000+ files).

use crate::cleaner::{CleanOptions, apply_clean};
use crate::model::{FileRow, IssueFlags};
use crate::scanner::scan_file;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Streaming progress event emitted by [`spawn_directory_scan`].
#[derive(Debug, Clone)]
pub enum ScanEvent {
    /// Discovery finished; total `.mp3` files queued for scanning.
    Discovered {
        /// Total `.mp3` files found under the root directory.
        total: usize,
    },
    /// A batch of scanned [`FileRow`]s is ready to append to the spreadsheet.
    Batch {
        /// Newly scanned rows.
        rows: Vec<FileRow>,
        /// Cumulative files scanned so far.
        scanned: usize,
        /// Total discovered files.
        total: usize,
    },
    /// Scan completed (or stopped early if `cancelled` is `true`).
    Finished {
        /// Total files scanned.
        scanned: usize,
        /// Whether the scan was cancelled before completion.
        cancelled: bool,
    },
}

/// Handle to a running background directory scan.
pub struct ScanHandle {
    /// Receiver for streaming [`ScanEvent`] updates.
    pub rx: mpsc::Receiver<ScanEvent>,
    cancel: Arc<AtomicBool>,
}

impl ScanHandle {
    /// Request cooperative cancellation of the background scan.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Summary returned by [`clean_paths_parallel`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchCleanSummary {
    /// Number of files attempted.
    pub attempted: usize,
    /// Number of files actually modified on disk.
    pub modified: usize,
    /// Total bytes removed (net size reduction).
    pub bytes_saved: i64,
    /// Number of files that failed with an I/O or validation error.
    pub failed: usize,
}

/// Recursively collect all `.mp3` files under `root` (or `root` itself if it is a file).
#[must_use]
pub fn collect_mp3_paths(root: &Path) -> Vec<PathBuf> {
    if root.is_file() {
        return vec![root.to_path_buf()];
    }
    let mut results = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut subdirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                subdirs.push(path);
            } else if ft.is_file() && is_mp3_extension(&path) {
                results.push(path);
            }
        }
        subdirs.sort();
        for sub in subdirs.into_iter().rev() {
            stack.push(sub);
        }
    }

    results.sort();
    results
}

/// Spawn a bounded parallel directory scan returning streaming [`ScanEvent`] batches.
#[must_use]
pub fn spawn_directory_scan(root: PathBuf) -> ScanHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = Arc::clone(&cancel);

    thread::spawn(move || {
        let paths = collect_mp3_paths(&root);
        let total = paths.len();
        if tx.send(ScanEvent::Discovered { total }).is_err() {
            return;
        }
        if total == 0 {
            let _ = tx.send(ScanEvent::Finished {
                scanned: 0,
                cancelled: false,
            });
            return;
        }

        let workers = thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(4)
            .clamp(1, 16)
            .min(total);

        let queue = Arc::new(Mutex::new(VecDeque::from(paths)));
        let scanned_count = Arc::new(AtomicUsize::new(0));
        let root_arc = Arc::new(root);

        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let done = Arc::clone(&scanned_count);
            let cancel_flag = Arc::clone(&cancel_bg);
            let tx_worker = tx.clone();
            let root_ref = Arc::clone(&root_arc);

            handles.push(thread::spawn(move || {
                let mut local_batch = Vec::with_capacity(64);
                loop {
                    if cancel_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let next_path = {
                        let Ok(mut guard) = q.lock() else {
                            break;
                        };
                        guard.pop_front()
                    };
                    let Some(path) = next_path else {
                        break;
                    };

                    let row = scan_to_row(&root_ref, &path);
                    local_batch.push(row);
                    let cur = done.fetch_add(1, Ordering::Relaxed) + 1;

                    if local_batch.len() >= 64 {
                        let rows = std::mem::take(&mut local_batch);
                        if tx_worker
                            .send(ScanEvent::Batch {
                                rows,
                                scanned: cur,
                                total,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                if !local_batch.is_empty() {
                    let cur = done.load(Ordering::Relaxed);
                    let _ = tx_worker.send(ScanEvent::Batch {
                        rows: local_batch,
                        scanned: cur,
                        total,
                    });
                }
            }));
        }

        for h in handles {
            let _ = h.join();
        }

        let _ = tx.send(ScanEvent::Finished {
            scanned: scanned_count.load(Ordering::Relaxed),
            cancelled: cancel_bg.load(Ordering::Relaxed),
        });
    });

    ScanHandle { rx, cancel }
}

/// Clean a list of MP3 paths in parallel using a bounded worker pool.
#[must_use]
pub fn clean_paths_parallel(paths: Vec<PathBuf>, opts: CleanOptions) -> BatchCleanSummary {
    if paths.is_empty() {
        return BatchCleanSummary::default();
    }
    let attempted = paths.len();
    let workers = thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, 8)
        .min(attempted);

    let queue = Arc::new(Mutex::new(VecDeque::from(paths)));
    let summary = Arc::new(Mutex::new(BatchCleanSummary {
        attempted,
        ..Default::default()
    }));

    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let q = Arc::clone(&queue);
        let sum = Arc::clone(&summary);
        handles.push(thread::spawn(move || {
            loop {
                let next_path = {
                    let Ok(mut guard) = q.lock() else {
                        break;
                    };
                    guard.pop_front()
                };
                let Some(path) = next_path else {
                    break;
                };
                match apply_clean(&path, &opts) {
                    Ok(res) => {
                        if let Ok(mut s) = sum.lock()
                            && res.modified
                        {
                            s.modified += 1;
                            s.bytes_saved += res.original_size as i64 - res.new_size as i64;
                        }
                    }
                    Err(_) => {
                        if let Ok(mut s) = sum.lock() {
                            s.failed += 1;
                        }
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    Arc::try_unwrap(summary)
        .map(|m| m.into_inner().unwrap_or_default())
        .unwrap_or_default()
}

fn scan_to_row(root: &Path, path: &Path) -> FileRow {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("<unknown>")
        .to_string();
    let folder = path
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    match scan_file(path) {
        Ok(report) => report.to_row(file_name, folder),
        Err(err) => FileRow {
            path: path.to_path_buf(),
            file_name,
            folder,
            file_size: 0,
            flags: IssueFlags::empty(),
            issue_count: 1,
            fixable_count: 0,
            max_severity: Some(crate::model::Severity::Error),
            junk_bytes: 0,
            avg_bitrate_kbps: 0,
            is_vbr: false,
            duration_ms: 0,
            error_text: Some(err.to_string()),
            cleaned: false,
        },
    }
}

fn is_mp3_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
}
