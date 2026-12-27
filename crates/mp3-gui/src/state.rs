//! Pure, headless state machine for the `bd-mp3diags` spreadsheet UI.

use bd_mp3_core::{CleanOptions, FileReport, FileRow};
use std::path::PathBuf;

/// Row visibility filter in the spreadsheet toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    /// Show every scanned MP3 file.
    All,
    /// Show only files with one or more structural issues.
    IssuesOnly,
    /// Show only clean files (or files already cleaned).
    CleanOnly,
}

/// Active sort column for the spreadsheet grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    /// Status / severity / issue count.
    Status,
    /// File name.
    FileName,
    /// Relative folder path.
    Folder,
    /// Removable junk bytes.
    JunkBytes,
    /// Average bitrate.
    Bitrate,
    /// Duration.
    Duration,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    /// Ascending order.
    Asc,
    /// Descending order.
    Desc,
}

/// An explicit, frozen repair target set and options awaiting Apply.
#[derive(Debug, Clone)]
pub struct PendingRepair {
    /// Exact paths selected for repair.
    pub paths: Vec<PathBuf>,
    /// Options as shown at preview time.
    pub options: CleanOptions,
    /// Human-readable repair summary.
    pub summary: String,
    config_at_preview: CleanOptions,
}

/// Complete headless state for the spreadsheet, filter/sort index, and selected-file inspector.
#[derive(Debug, Clone)]
pub struct AppState {
    /// Current target folder path text.
    pub root_path: String,
    /// All scanned rows (compact representation for 50k+ collections).
    pub rows: Vec<FileRow>,
    /// Indices into `rows` matching the active filter, search query, and sort order.
    pub visible: Vec<usize>,
    /// Currently selected row index inside `rows`.
    pub selected_row: Option<usize>,
    /// Full on-demand report for the selected file.
    pub selected_report: Option<FileReport>,
    /// Active visibility filter.
    pub filter: FilterMode,
    /// Case-insensitive substring filter over file name and folder.
    pub search_query: String,
    /// Active sort column.
    pub sort_col: SortColumn,
    /// Active sort direction.
    pub sort_dir: SortDir,
    /// Cleaner options applied when cleaning single or batch files.
    pub clean_opts: CleanOptions,
    /// Read-only pending repair preview; no writes until explicitly consumed.
    pub pending_repair: Option<PendingRepair>,
    /// Whether a background directory scan is currently running.
    pub scanning: bool,
    /// Discovered files in current scan.
    pub scan_total: usize,
    /// Scanned files so far in current scan.
    pub scan_done: usize,
    /// Whether a background batch clean is running.
    pub cleaning: bool,
    /// Status bar banner message.
    pub status_message: String,
    /// Active Baby Dragon desktop theme.
    pub theme: bd_gui::DesktopTheme,
}

impl AppState {
    /// Create initial application state for an optional starting folder.
    #[must_use]
    pub fn new(initial_dir: Option<PathBuf>) -> Self {
        let root_path = initial_dir
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        Self {
            root_path,
            rows: Vec::new(),
            visible: Vec::new(),
            selected_row: None,
            selected_report: None,
            filter: FilterMode::All,
            search_query: String::new(),
            sort_col: SortColumn::Status,
            sort_dir: SortDir::Desc,
            clean_opts: CleanOptions::default(),
            pending_repair: None,
            scanning: false,
            scan_total: 0,
            scan_done: 0,
            cleaning: false,
            status_message: "Enter a music directory path and click Scan.".to_string(),
            theme: bd_gui::DesktopTheme::Vesper,
        }
    }

    /// Reset rows for a fresh scan.
    pub fn begin_scan(&mut self) {
        self.pending_repair = None;
        self.rows.clear();
        self.visible.clear();
        self.selected_row = None;
        self.selected_report = None;
        self.scanning = true;
        self.scan_total = 0;
        self.scan_done = 0;
        self.status_message = format!("Discovering MP3 files in {}...", self.root_path);
    }

    /// Append a batch of scanned rows without re-sorting the whole table on every batch.
    pub fn push_batch(&mut self, batch: Vec<FileRow>, scanned: usize, total: usize) {
        let start_idx = self.rows.len();
        let needle = self.search_query.trim().to_ascii_lowercase();
        for (offset, row) in batch.iter().enumerate() {
            if self.row_matches_filter(row, &needle) {
                self.visible.push(start_idx + offset);
            }
        }
        self.rows.extend(batch);
        self.scan_done = scanned;
        self.scan_total = total;
        self.status_message = format!("Scanning {scanned} / {total} MP3 files...");
    }

    fn row_matches_filter(&self, row: &FileRow, needle: &str) -> bool {
        let passes_filter = match self.filter {
            FilterMode::All => true,
            FilterMode::IssuesOnly => !row.flags.is_clean() || row.error_text.is_some(),
            FilterMode::CleanOnly => row.flags.is_clean() && row.error_text.is_none(),
        };
        if !passes_filter {
            return false;
        }
        if needle.is_empty() {
            return true;
        }
        row.file_name.to_ascii_lowercase().contains(needle)
            || row.folder.to_ascii_lowercase().contains(needle)
    }

    /// Mark the active scan finished.
    pub fn finish_scan(&mut self, cancelled: bool) {
        self.scanning = false;
        self.rebuild_visible();
        let issues = self.flagged_count();
        self.status_message = if cancelled {
            format!(
                "Scan cancelled at {} files ({issues} with issues).",
                self.rows.len()
            )
        } else {
            format!(
                "Scanned {} MP3 file(s) · {issues} with issues · {} removable.",
                self.rows.len(),
                format_bytes(self.total_junk_bytes())
            )
        };
    }

    /// Count of rows that currently have at least one structural issue.
    #[must_use]
    pub fn flagged_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| !r.flags.is_clean() || r.error_text.is_some())
            .count()
    }

    /// Total removable junk bytes across all scanned rows.
    #[must_use]
    pub fn total_junk_bytes(&self) -> u64 {
        self.rows.iter().map(|r| r.junk_bytes).sum()
    }

    /// Toggle sort column (flips direction if already active).
    pub fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_dir = match self.sort_dir {
                SortDir::Asc => SortDir::Desc,
                SortDir::Desc => SortDir::Asc,
            };
        } else {
            self.sort_col = col;
            self.sort_dir = match col {
                SortColumn::Status | SortColumn::JunkBytes | SortColumn::Bitrate => SortDir::Desc,
                SortColumn::FileName | SortColumn::Folder | SortColumn::Duration => SortDir::Asc,
            };
        }
        self.rebuild_visible();
    }

    /// Set the active visibility filter and recompute visible rows.
    pub fn set_filter(&mut self, filter: FilterMode) {
        self.filter = filter;
        self.rebuild_visible();
    }

    /// Recompute `self.visible` according to filter, search query, and sort settings.
    pub fn rebuild_visible(&mut self) {
        self.pending_repair = None;
        let needle = self.search_query.trim().to_ascii_lowercase();
        let mut indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                let passes_filter = match self.filter {
                    FilterMode::All => true,
                    FilterMode::IssuesOnly => !row.flags.is_clean() || row.error_text.is_some(),
                    FilterMode::CleanOnly => row.flags.is_clean() && row.error_text.is_none(),
                };
                if !passes_filter {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                row.file_name.to_ascii_lowercase().contains(&needle)
                    || row.folder.to_ascii_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect();

        let rows = &self.rows;
        let col = self.sort_col;
        let dir = self.sort_dir;
        indices.sort_by(|&a, &b| {
            let ra = &rows[a];
            let rb = &rows[b];
            let ord = match col {
                SortColumn::Status => ra
                    .issue_count
                    .cmp(&rb.issue_count)
                    .then_with(|| ra.junk_bytes.cmp(&rb.junk_bytes))
                    .then_with(|| ra.file_name.cmp(&rb.file_name)),
                SortColumn::FileName => ra.file_name.cmp(&rb.file_name),
                SortColumn::Folder => ra
                    .folder
                    .cmp(&rb.folder)
                    .then_with(|| ra.file_name.cmp(&rb.file_name)),
                SortColumn::JunkBytes => ra.junk_bytes.cmp(&rb.junk_bytes),
                SortColumn::Bitrate => ra.avg_bitrate_kbps.cmp(&rb.avg_bitrate_kbps),
                SortColumn::Duration => ra.duration_ms.cmp(&rb.duration_ms),
            };
            match dir {
                SortDir::Asc => ord,
                SortDir::Desc => ord.reverse(),
            }
        });

        self.visible = indices;
    }

    /// Move selection up or down by `delta` visible rows.
    pub fn move_selection(&mut self, delta: isize) -> Option<usize> {
        self.pending_repair = None;
        if self.visible.is_empty() {
            self.selected_row = None;
            return None;
        }
        let current_vis = self
            .selected_row
            .and_then(|r| self.visible.iter().position(|&idx| idx == r))
            .unwrap_or(0);
        let next_vis =
            (current_vis as isize + delta).clamp(0, (self.visible.len() - 1) as isize) as usize;
        let row_idx = self.visible[next_vis];
        self.selected_row = Some(row_idx);
        Some(row_idx)
    }

    /// Number of rows eligible for automatic cleanup.
    #[must_use]
    pub fn fixable_count(&self) -> usize {
        self.visible
            .iter()
            .filter(|&&i| self.rows[i].fixable_count > 0 && self.rows[i].error_text.is_none())
            .count()
    }

    /// Return all paths with fixable issues for batch cleaning.
    #[must_use]
    pub fn fixable_paths(&self) -> Vec<PathBuf> {
        self.visible
            .iter()
            .map(|&i| &self.rows[i])
            .filter(|r| r.fixable_count > 0 && r.error_text.is_none())
            .map(|r| r.path.clone())
            .collect()
    }

    /// Preview exactly the selected report or the currently visible fixable rows.
    pub fn preview_repair(&mut self, selected_only: bool) {
        self.pending_repair = None;
        if self.scanning || self.cleaning {
            return;
        }
        let (paths, summary) = if selected_only {
            let Some(report) = &self.selected_report else {
                return;
            };
            let plan = bd_mp3_core::plan_clean(report, &self.clean_opts);
            if !plan.will_modify {
                return;
            }
            (
                vec![report.path.clone()],
                format!("{}: {}", report.path.display(), plan.actions.join("; ")),
            )
        } else {
            let paths = self.fixable_paths();
            let summary = format!(
                "{} visible fixable files in {}. Only verified structural repairs will be attempted.",
                paths.len(),
                self.root_path
            );
            (paths, summary)
        };
        if !paths.is_empty() {
            self.pending_repair = Some(PendingRepair {
                paths,
                options: self.clean_opts,
                summary,
                config_at_preview: self.clean_opts,
            });
        }
    }

    /// Preview explicit tag stripping for the selected file, even if it is clean.
    pub fn preview_strip_tags(&mut self) {
        self.pending_repair = None;
        if self.scanning || self.cleaning {
            return;
        }
        let Some(report) = &self.selected_report else {
            return;
        };
        let options = CleanOptions {
            keep_backup: self.clean_opts.keep_backup,
            ..CleanOptions::strip_tags_only()
        };
        let plan = bd_mp3_core::plan_clean(report, &options);
        if plan.will_modify {
            self.pending_repair = Some(PendingRepair {
                paths: vec![report.path.clone()],
                options,
                summary: format!(
                    "Strip tags from {}: {}",
                    report.path.display(),
                    plan.actions.join("; ")
                ),
                config_at_preview: self.clean_opts,
            });
        }
    }

    /// Consume an approved preview once; changed settings are never applied silently.
    pub fn take_repair(&mut self) -> Option<PendingRepair> {
        let pending = self.pending_repair.take()?;
        (!self.scanning && !self.cleaning && pending.config_at_preview == self.clean_opts)
            .then_some(pending)
    }

    /// Update one row in place after cleaning it.
    pub fn update_row_after_clean(&mut self, row_idx: usize, report: FileReport) {
        if let Some(existing) = self.rows.get_mut(row_idx) {
            let name = existing.file_name.clone();
            let folder = existing.folder.clone();
            let mut updated = report.to_row(name, folder);
            updated.cleaned = true;
            *existing = updated;
        }
        if self.selected_row == Some(row_idx) {
            self.selected_report = Some(report);
        }
        self.rebuild_visible();
    }

    /// Cycle through Baby Dragon desktop themes.
    pub fn cycle_theme(&mut self) -> bd_gui::DesktopTheme {
        self.theme = match self.theme {
            bd_gui::DesktopTheme::Vesper => bd_gui::DesktopTheme::Obsidian,
            bd_gui::DesktopTheme::Obsidian => bd_gui::DesktopTheme::Dawn,
            bd_gui::DesktopTheme::Dawn => bd_gui::DesktopTheme::Vesper,
        };
        self.theme
    }
}

/// Format a byte count into a compact human-readable label.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        return format!("{:.1} KiB", bytes as f64 / 1024.0);
    }
    format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// Format milliseconds as `M:SS`.
#[must_use]
pub fn format_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins}:{secs:02}")
}

/// Short spreadsheet status label for a [`FileRow`].
#[must_use]
pub fn row_status_label(row: &FileRow) -> &'static str {
    if row.error_text.is_some() {
        "IO ERR"
    } else if row.cleaned && row.flags.is_clean() {
        "CLEANED"
    } else if row.flags.is_clean() {
        "OK"
    } else if row.max_severity == Some(bd_mp3_core::Severity::Error) {
        "ERROR"
    } else {
        "WARN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bd_mp3_core::{IssueFlags, IssueKind};

    fn sample_row(name: &str, folder: &str, junk: u64, issue: Option<IssueKind>) -> FileRow {
        let mut flags = IssueFlags::empty();
        if let Some(k) = issue {
            flags.insert(k);
        }
        FileRow {
            path: PathBuf::from(format!("/music/{folder}/{name}")),
            file_name: name.to_string(),
            folder: folder.to_string(),
            file_size: 4_000_000,
            flags,
            issue_count: u16::from(issue.is_some()),
            fixable_count: u16::from(issue.is_some()),
            max_severity: None,
            junk_bytes: junk,
            avg_bitrate_kbps: 192,
            is_vbr: false,
            duration_ms: 185_000,
            error_text: None,
            cleaned: false,
        }
    }

    #[test]
    fn repair_preview_freezes_visible_targets_and_requires_explicit_apply() {
        let mut state = AppState::new(None);
        state.push_batch(
            vec![
                sample_row("a.mp3", "first", 64, Some(IssueKind::NullStream)),
                sample_row("b.mp3", "second", 64, Some(IssueKind::NullStream)),
                sample_row("c.mp3", "first", 0, None),
            ],
            3,
            3,
        );
        state.finish_scan(false);
        assert!(state.take_repair().is_none());
        state.search_query = "first".into();
        state.rebuild_visible();
        state.preview_repair(false);
        assert_eq!(
            state.pending_repair.as_ref().unwrap().paths,
            [PathBuf::from("/music/first/a.mp3")]
        );
        assert!(state.pending_repair.as_ref().unwrap().options.keep_backup);
        let pending = state.take_repair().unwrap();
        assert_eq!(pending.paths.len(), 1);
        assert!(state.take_repair().is_none());
        state.preview_repair(false);
        state.search_query = "second".into();
        state.rebuild_visible();
        assert!(state.take_repair().is_none());
        state.preview_repair(false);
        state.clean_opts.keep_backup = false;
        assert!(state.take_repair().is_none());
    }

    #[test]
    fn filters_and_sorts_rows_predictably() {
        let mut state = AppState::new(None);
        state.push_batch(
            vec![
                sample_row("clean.mp3", "album_a", 0, None),
                sample_row(
                    "dirty_small.mp3",
                    "album_b",
                    64,
                    Some(IssueKind::NullStream),
                ),
                sample_row(
                    "dirty_big.mp3",
                    "album_a",
                    4096,
                    Some(IssueKind::UnknownStream),
                ),
            ],
            3,
            3,
        );
        state.finish_scan(false);

        assert_eq!(state.visible.len(), 3);
        assert_eq!(state.rows[state.visible[0]].file_name, "dirty_big.mp3");

        state.set_filter(FilterMode::IssuesOnly);
        assert_eq!(state.visible.len(), 2);

        state.search_query = "album_b".to_string();
        state.rebuild_visible();
        assert_eq!(state.visible.len(), 1);
        assert_eq!(state.rows[state.visible[0]].file_name, "dirty_small.mp3");
    }

    #[test]
    fn formatting_helpers_handle_boundaries() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_duration(185_000), "3:05");
    }
}
