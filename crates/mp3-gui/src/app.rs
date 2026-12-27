//! Root GPUI view wiring toolbar, background collection scan/clean, and spreadsheet grid.

use crate::grid::{render_grid, render_header};
use crate::inspector::render_inspector;
use crate::state::{AppState, FilterMode, format_bytes};
use crate::tooltip::{TipCopy, tip_view};
use bd_gui::{
    ButtonVariant, Role, button_variant, color, drag_spacer, pill, segmented_track, titlebar_shell,
};
use bd_mp3_core::{ScanEvent, ScanHandle, clean_paths_parallel, scan_file, spawn_directory_scan};
use gpui::{
    Context, Decorations, FocusHandle, FontWeight, KeyDownEvent, MouseButton, PathPromptOptions,
    SharedString, UniformListScrollHandle, Window, div, prelude::*, px,
};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// Active text-input target in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveField {
    None,
    Path,
    Search,
}

/// Root GPUI entity for `bd-mp3diags`.
pub struct Mp3DiagsView {
    /// Headless spreadsheet state machine.
    pub state: AppState,
    focus: FocusHandle,
    active_field: ActiveField,
    scroll_handle: UniformListScrollHandle,
    scan_handle: Option<ScanHandle>,
}

impl Mp3DiagsView {
    /// Create a new root view and start scanning immediately if `initial_dir` was supplied.
    pub fn new(initial_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            state: AppState::new(initial_dir.clone()),
            focus,
            active_field: ActiveField::None,
            scroll_handle: UniformListScrollHandle::new(),
            scan_handle: None,
        };
        if initial_dir.is_some() {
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
                    this.active_field = ActiveField::None;
                    this.state.root_path = chosen;
                    this.start_scan(cx);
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
        let trimmed = self.state.root_path.trim().to_string();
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
    pub fn select_row(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        self.active_field = ActiveField::None;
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
                        this.start_scan(cx);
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if self.active_field != ActiveField::None {
            match key {
                "escape" => {
                    self.active_field = ActiveField::None;
                }
                "enter" => {
                    if self.active_field == ActiveField::Path {
                        self.active_field = ActiveField::None;
                        self.start_scan(cx);
                        return;
                    }
                    self.active_field = ActiveField::None;
                }
                "backspace" => match self.active_field {
                    ActiveField::Path => {
                        self.state.pending_repair = None;
                        self.state.root_path.pop();
                    }
                    ActiveField::Search => {
                        self.state.search_query.pop();
                        self.state.rebuild_visible();
                    }
                    ActiveField::None => {}
                },
                _ => {
                    if let Some(ref ch) = event.keystroke.key_char
                        && !event.keystroke.modifiers.control
                        && !event.keystroke.modifiers.platform
                    {
                        match self.active_field {
                            ActiveField::Path => {
                                self.state.pending_repair = None;
                                self.state.root_path.push_str(ch);
                            }
                            ActiveField::Search => {
                                self.state.search_query.push_str(ch);
                                self.state.rebuild_visible();
                            }
                            ActiveField::None => {}
                        }
                    }
                }
            }
            cx.notify();
            return;
        }

        match key {
            "escape" => {
                self.state.pending_repair = None;
                cx.notify();
            }
            "up" | "k" => {
                if let Some(idx) = self.state.move_selection(-1) {
                    self.select_row(idx, cx);
                }
            }
            "down" | "j" => {
                if let Some(idx) = self.state.move_selection(1) {
                    self.select_row(idx, cx);
                }
            }
            "pageup" => {
                if let Some(idx) = self.state.move_selection(-20) {
                    self.select_row(idx, cx);
                }
            }
            "pagedown" => {
                if let Some(idx) = self.state.move_selection(20) {
                    self.select_row(idx, cx);
                }
            }
            _ => {}
        }
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let flagged = self.state.flagged_count();
        let fixable = self.state.fixable_count();
        let total = self.state.rows.len();
        let clean = total.saturating_sub(flagged);
        let busy = self.state.scanning || self.state.cleaning;

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .bg(color(Role::Raised))
            .border_b_1()
            .border_color(color(Role::Border))
            // Path input + Scan button
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .child(
                        div()
                            .id("path-input")
                            .flex_1()
                            .min_w(px(220.))
                            .max_w(px(440.))
                            .px_2()
                            .py(px(4.))
                            .rounded_md()
                            .bg(bd_gui::canvas_bg())
                            .border_1()
                            .border_color(if self.active_field == ActiveField::Path {
                                color(Role::Accent)
                            } else {
                                color(Role::Border)
                            })
                            .text_size(px(12.5))
                            .text_color(if self.state.root_path.is_empty() {
                                color(Role::Muted)
                            } else {
                                color(Role::Body)
                            })
                            .cursor_text()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_field = ActiveField::Path;
                                cx.notify();
                            }))
                            .child(if self.state.root_path.is_empty() {
                                SharedString::from("Click to type music folder path...")
                            } else {
                                SharedString::from(self.state.root_path.clone())
                            }),
                    )
                    .child(
                        button_variant("btn-browse", "Browse…", ButtonVariant::Secondary)
                            .tooltip(|_, cx| {
                                tip_view(
                                    TipCopy {
                                        title: "Choose Music Folder",
                                        body: "Open a native folder picker to select a directory of MP3 files.",
                                        action: "Scanning is 100% read-only and never modifies files.",
                                    },
                                    cx,
                                )
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.choose_folder(cx);
                            })),
                    )
                    .child(
                        button_variant(
                            "btn-scan",
                            if self.state.scanning {
                                "Cancel"
                            } else {
                                "Scan"
                            },
                            ButtonVariant::Primary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.state.scanning {
                                if let Some(h) = this.scan_handle.take() {
                                    h.cancel();
                                }
                                this.state.finish_scan(true);
                                cx.notify();
                            } else {
                                this.start_scan(cx);
                            }
                        })),
                    )
                    // Search box
                    .child(
                        div()
                            .id("search-input")
                            .w(px(180.))
                            .px_2()
                            .py(px(4.))
                            .rounded_md()
                            .bg(bd_gui::canvas_bg())
                            .border_1()
                            .border_color(if self.active_field == ActiveField::Search {
                                color(Role::Accent)
                            } else {
                                color(Role::Border)
                            })
                            .text_size(px(12.5))
                            .text_color(if self.state.search_query.is_empty() {
                                color(Role::Muted)
                            } else {
                                color(Role::Body)
                            })
                            .cursor_text()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_field = ActiveField::Search;
                                cx.notify();
                            }))
                            .child(if self.state.search_query.is_empty() {
                                SharedString::from("Filter files...")
                            } else {
                                SharedString::from(self.state.search_query.clone())
                            }),
                    ),
            )
            // Filter pills + Backup toggle + Clean All
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        segmented_track()
                            .child(
                                pill("flt-all", "All", self.state.filter == FilterMode::All)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.set_filter(FilterMode::All);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                pill(
                                    "flt-issues",
                                    "Issues",
                                    self.state.filter == FilterMode::IssuesOnly,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.set_filter(FilterMode::IssuesOnly);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill(
                                    "flt-clean",
                                    "Clean",
                                    self.state.filter == FilterMode::CleanOnly,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.set_filter(FilterMode::CleanOnly);
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(color(Role::Muted))
                            .child(format!("{flagged} err · {clean} ok")),
                    )
                    .child(
                        button_variant(
                            "btn-backup",
                            if self.state.clean_opts.keep_backup {
                                "Backup: ON"
                            } else {
                                "Backup: OFF"
                            },
                            ButtonVariant::Secondary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.pending_repair = None;
                            this.state.clean_opts.keep_backup = !this.state.clean_opts.keep_backup;
                            cx.notify();
                        })),
                    )
                    .when(fixable > 0 && !busy, |d| {
                        d.child(
                            button_variant(
                                "btn-clean-all",
                                format!("Preview Visible ({fixable})"),
                                ButtonVariant::Danger,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clean_all_flagged(cx);
                            })),
                        )
                    }),
            )
    }
    fn render_titlebar(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let controls = window.window_controls();
        let maximized = window.is_maximized();
        let theme_label = match self.state.theme {
            bd_gui::DesktopTheme::Vesper => "Vesper",
            bd_gui::DesktopTheme::Obsidian => "Obsidian",
            bd_gui::DesktopTheme::Dawn => "Dawn",
        };

        let brand = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h_full()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(Role::Body))
                    .child("bd-mp3diags"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child("MP3 structural scanner & lossless cleaner"),
            )
            .when(client, |d| {
                d.on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(MouseButton::Right, |e, w, _| w.show_window_menu(e.position))
            });

        titlebar_shell()
            .child(brand)
            .child(drag_spacer(client))
            .child(
                pill("btn-theme", theme_label, false).on_click(cx.listener(|this, _, _, cx| {
                    let next = this.state.cycle_theme();
                    bd_gui::set_theme(next);
                    cx.notify();
                })),
            )
            .when(client, |d| {
                d.child(div().mx_1().h(px(14.)).w(px(1.)).bg(color(Role::Border)))
                    .when(controls.minimize, |d| {
                        d.child(
                            button_variant("win-min", "—", ButtonVariant::Ghost)
                                .on_click(|_, w, _| w.minimize_window()),
                        )
                    })
                    .when(controls.maximize, |d| {
                        d.child(
                            button_variant(
                                "win-max",
                                if maximized { "❐" } else { "□" },
                                ButtonVariant::Ghost,
                            )
                            .on_click(|_, w, _| w.zoom_window()),
                        )
                    })
                    .child(
                        button_variant("win-close", "×", ButtonVariant::Ghost)
                            .hover(|s| s.bg(color(Role::Error)).text_color(color(Role::Body)))
                            .on_click(|_, w, _| w.remove_window()),
                    )
            })
    }
}

impl gpui::Render for Mp3DiagsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible_count = self.state.visible.len();
        let busy = self.state.scanning || self.state.cleaning;

        div()
            .id("bd-mp3diags-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            // Titlebar (draggable with native window controls)
            .child(self.render_titlebar(window, cx))
            // Toolbar
            .child(self.render_toolbar(cx))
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
                        .child(
                            button_variant(
                                "apply-prepared",
                                format!("Apply to {} file(s)", pending.paths.len()),
                                ButtonVariant::Danger,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.apply_repair(cx))),
                        )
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
            .child(render_header(self.state.sort_col, self.state.sort_dir, cx))
            // Virtualized spreadsheet body
            .child(div().flex_1().w_full().overflow_hidden().child(render_grid(
                visible_count,
                &self.scroll_handle,
                cx,
            )))
            // Selected-file inspector
            .child(render_inspector(
                self.state.selected_report.as_ref(),
                &self.state.clean_opts,
                busy,
                cx,
            ))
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
                    .border_color(color(Role::Border))
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child(SharedString::from(self.state.status_message.clone()))
                    .child(format!(
                        "Showing {visible_count} / {}",
                        self.state.rows.len()
                    )),
            )
            .children(bd_gui::resize_grips(window))
    }
}
