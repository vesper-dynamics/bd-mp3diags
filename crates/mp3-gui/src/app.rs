//! Root GPUI view wiring toolbar, background collection scan/clean, and spreadsheet grid.

use crate::grid::{render_grid, render_header};
use crate::inspector::render_inspector;
use crate::state::{AppState, format_bytes};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, TextField, action_button, button_variant, color,
    keyboard_group,
    prelude::*,
    ui::{
        Context, Decorations, Entity, FocusHandle, Focusable, KeyDownEvent, MouseButton,
        PathPromptOptions, Render, SharedString, UniformListScrollHandle, Window, deferred, div,
        px,
    },
};
use bd_mp3_core::{ScanEvent, ScanHandle, clean_paths_parallel, scan_file, spawn_directory_scan};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

mod chrome;

/// Root GPUI entity for `bd-mp3diags`.
pub struct Mp3DiagsView {
    /// Headless spreadsheet state machine.
    pub state: AppState,
    focus: FocusHandle,
    path_field: Entity<TextField>,
    search_field: Entity<TextField>,
    scroll_handle: UniformListScrollHandle,
    scan_handle: Option<ScanHandle>,
    more_open: bool,
}

impl Mp3DiagsView {
    /// Create a new root view and start scanning immediately if `initial_dir` was supplied.
    pub fn new(initial_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let requested = initial_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let path_field = cx.new(|cx| {
            TextField::new(
                "Music folder",
                "Enter music folder path…",
                requested.clone(),
                8192,
                cx,
            )
            .unwrap_or_else(|_| {
                TextField::new("Music folder", "Enter music folder path…", "", 8192, cx)
                    .expect("empty valid")
            })
        });
        let search_field = cx.new(|cx| {
            TextField::new("Filter files", "Filter files…", "", 4096, cx).expect("empty valid")
        });
        cx.observe(&path_field, |this, _, cx| {
            this.state.pending_repair = None;
            cx.notify();
        })
        .detach();
        cx.observe(&search_field, |this, field, cx| {
            let query = field.read(cx).text().to_owned();
            if query != this.state.search_query {
                this.state.search_query = query;
                this.state.rebuild_visible();
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            state: AppState::new(None),
            focus,
            path_field,
            search_field,
            scroll_handle: UniformListScrollHandle::new(),
            scan_handle: None,
            more_open: false,
        };
        if initial_dir.is_some() && !this.path_field.read(cx).text().is_empty() {
            this.start_scan(cx);
        }
        this
    }

    /// Open a native OS folder picker dialog and immediately scan the chosen directory.
    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select music folder to scan".into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(selected))) = paths.await
                && let Some(dir) = selected.first()
            {
                let chosen = dir.display().to_string();
                let _ = weak.update(cx, |this, cx| {
                    let accepted = this
                        .path_field
                        .update(cx, |field, cx| field.set_text(chosen, cx))
                        .is_ok();
                    if accepted {
                        this.start_scan(cx);
                    } else {
                        this.state.status_message =
                            "Selected path cannot be represented in a single-line field.".into();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Start a bounded parallel scan of `self.state.root_path`.
    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.state.cleaning {
            return;
        }
        let requested = self.path_field.read(cx).text().to_owned();
        if requested.is_empty() {
            self.state.status_message = "Enter a music directory path first.".into();
            cx.notify();
            return;
        }
        self.state.root_path = requested;
        self.scan_current(cx);
    }

    fn scan_current(&mut self, cx: &mut Context<Self>) {
        let trimmed = self.state.root_path.clone();
        if trimmed.is_empty() {
            self.state.status_message = "Enter a music directory path first.".to_string();
            cx.notify();
            return;
        }
        if let Some(prev) = self.scan_handle.take() {
            prev.cancel();
        }
        self.state.begin_scan();
        let handle = spawn_directory_scan(PathBuf::from(trimmed));
        self.scan_handle = Some(handle);
        cx.notify();

        // Poll streaming scan batches on a lightweight async timer without blocking the UI thread.
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let keep_going = weak
                    .update(cx, |this, cx| this.drain_scan_events(cx))
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn drain_scan_events(&mut self, cx: &mut Context<Self>) -> bool {
        let mut finished = false;
        let mut changed = false;

        if let Some(ref handle) = self.scan_handle {
            while let Ok(ev) = handle.rx.try_recv() {
                changed = true;
                match ev {
                    ScanEvent::Discovered { total } => {
                        self.state.scan_total = total;
                        self.state.status_message = format!("Scanning 0 / {total} MP3 files...");
                    }
                    ScanEvent::Batch {
                        rows,
                        scanned,
                        total,
                    } => {
                        self.state.push_batch(rows, scanned, total);
                    }
                    ScanEvent::Finished { cancelled, .. } => {
                        self.state.finish_scan(cancelled);
                        finished = true;
                    }
                }
            }
        } else {
            return false;
        }

        if finished {
            self.scan_handle = None;
        }
        if changed {
            cx.notify();
        }
        !finished
    }

    /// Select a spreadsheet row and load its full binary segment report on demand.
    pub fn select_row(&mut self, row_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.state.pending_repair = None;
        self.state.selected_row = Some(row_idx);
        if let Some(row) = self.state.rows.get(row_idx) {
            self.state.selected_report = scan_file(&row.path).ok();
        }
        cx.notify();
    }

    /// Preview a repair of the selected file without writing.
    pub fn clean_selected(&mut self, cx: &mut Context<Self>) {
        self.state.preview_repair(true);
        cx.notify();
    }

    /// Preview only the visible fixable rows without writing.
    pub fn clean_all_flagged(&mut self, cx: &mut Context<Self>) {
        self.state.preview_repair(false);
        cx.notify();
    }

    /// Preview removal of recognized file-level tags from the selected file.
    pub fn strip_selected_tags(&mut self, cx: &mut Context<Self>) {
        self.state.preview_strip_tags();
        cx.notify();
    }

    /// Explicit Apply consumes the preview and only writes to the frozen paths.
    pub fn apply_repair(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.state.take_repair() else {
            return;
        };
        let targets = pending.paths;
        let count = targets.len();
        let opts = pending.options;
        self.state.cleaning = true;
        self.state.status_message = format!("Cleaning {count} flagged MP3 files...");
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let summary = clean_paths_parallel(targets, opts);
            let _ = tx.send(summary);
        });

        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if let Ok(summary) = rx.try_recv() {
                    let _ = weak.update(cx, |this, cx| {
                        this.state.cleaning = false;
                        this.state.status_message = format!(
                            "Cleaned {}/{} files · saved {} · {} failed. Rescanning...",
                            summary.modified,
                            summary.attempted,
                            format_bytes(summary.bytes_saved.max(0) as u64),
                            summary.failed
                        );
                        this.scan_current(cx);
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.more_open {
            self.more_open = false;
            self.focus.focus(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let path_focused = self.path_field.read(cx).focus_handle(cx).is_focused(window);
        let search_focused = self
            .search_field
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if path_focused || search_focused {
            // Native text entry and IME own field keys; only an unmodified
            // Enter in the path field explicitly starts a read-only scan.
            if key == "enter"
                && path_focused
                && !event.keystroke.modifiers.modified()
                && !self.path_field.read(cx).is_composing()
            {
                self.start_scan(cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if key == "escape" {
                self.state.pending_repair = None;
                self.focus.focus(window, cx);
                cx.notify();
            }
            return;
        }
        match key {
            "escape" => {
                self.state.pending_repair = None;
                cx.notify();
            }
            "up" | "k" => {
                if let Some(idx) = self.state.move_selection(-1) {
                    self.select_row(idx, window, cx);
                }
            }
            "down" | "j" => {
                if let Some(idx) = self.state.move_selection(1) {
                    self.select_row(idx, window, cx);
                }
            }
            "pageup" => {
                if let Some(idx) = self.state.move_selection(-20) {
                    self.select_row(idx, window, cx);
                }
            }
            "pagedown" => {
                if let Some(idx) = self.state.move_selection(20) {
                    self.select_row(idx, window, cx);
                }
            }
            _ => {}
        }
    }
}

impl Render for Mp3DiagsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible_count = self.state.visible.len();
        let busy = self.state.scanning || self.state.cleaning;
        let wide = window.viewport_size().width >= bd_gui::scale_font(px(1160.));
        let floating = matches!(window.window_decorations(), Decorations::Client { .. })
            && !window.is_maximized()
            && !window.is_fullscreen();

        keyboard_group(div().relative())
            .when(floating, |d| d.rounded_xl().overflow_hidden())
            .id("bd-mp3diags-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            // Titlebar (draggable with native window controls)
            .child(self.chrome(window, cx, wide))
            .when(!wide, |d| {
                d.child(
                    div().id("compact-actions").overflow_x_scroll().child(
                        self.scan_controls(cx)
                            .min_w(bd_gui::scale_font(px(860.)))
                            .px_2()
                            .py_1(),
                    ),
                )
            })
            .when(self.more_open, |d| {
                d.child(deferred(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(bd_gui::HEADER_HEIGHT + 1.))
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, _, w, cx| {
                                v.more_open = false;
                                v.focus.focus(w, cx);
                                cx.notify();
                            }),
                        ),
                ))
                .child(deferred(self.more(window, cx)).with_priority(1))
            })
            .when_some(self.state.pending_repair.as_ref(), |d, pending| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(color(Role::Raised))
                        .child(div().flex_1().text_size(px(12.)).child(format!(
                            "Repair preview: {} Backup: {}.",
                            pending.summary,
                            if pending.options.keep_backup {
                                "ON"
                            } else {
                                "OFF"
                            }
                        )))
                        .child(action_button(
                            "apply-prepared",
                            format!("Apply to {} file(s)", pending.paths.len()),
                            ButtonVariant::Danger,
                            ActionAvailability::Ready,
                            cx.listener(|this, _, _, cx| this.apply_repair(cx)),
                        ))
                        .child(
                            button_variant("cancel-prepared", "Cancel", ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.pending_repair = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            // Spreadsheet header
            .when(!self.state.rows.is_empty(), |d| {
                d.child(render_header(self.state.sort_col, self.state.sort_dir, cx))
            })
            // Virtualized spreadsheet body; the empty inspector no longer occupies the screen.
            .child(
                div()
                    .min_h(px(0.))
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .when(visible_count > 0, |d| {
                        d.child(render_grid(visible_count, &self.scroll_handle, cx))
                    })
                    .when(visible_count == 0, |d| {
                        d.flex()
                            .items_center()
                            .justify_center()
                            .text_color(color(Role::Muted))
                            .child(if self.state.scanning {
                                "Scanning…"
                            } else if self.state.rows.is_empty() {
                                "Choose a music folder to scan."
                            } else {
                                "No matching files."
                            })
                    }),
            )
            .when(self.state.selected_report.is_some(), |d| {
                d.child(render_inspector(
                    self.state.selected_report.as_ref(),
                    &self.state.clean_opts,
                    busy,
                    cx,
                ))
            })
            // Status footer
            .child(
                div()
                    .h(px(26.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(bd_gui::canvas_bg())
                    .border_t_1()
                    .border_color(color(Role::Border).opacity(0.48))
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(SharedString::from(self.state.status_message.clone())),
                    )
                    .when(!self.state.rows.is_empty(), |d| {
                        d.child(format!(
                            "{visible_count} of {} · {} with issues",
                            self.state.rows.len(),
                            self.state.flagged_count()
                        ))
                    }),
            )
            .children(bd_gui::resize_grips(window))
    }
}
