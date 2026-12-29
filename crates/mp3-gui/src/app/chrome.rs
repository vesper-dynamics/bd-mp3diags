//! One compact scan header and anchored collection actions.
use super::Mp3DiagsView;
use crate::state::FilterMode;
use bd_gui::{
    ActionAvailability, ButtonVariant, HEADER_HEIGHT, Icon, action_button, card, col, drag_spacer,
    header_menu_right, header_window_buttons, icon_button, pill, row, section_label,
    titlebar_shell,
};
use gpui::{Context, Div, IntoElement, Window, div, prelude::*, px};

fn available(ready: bool) -> ActionAvailability {
    if ready {
        ActionAvailability::Ready
    } else {
        ActionAvailability::Disabled
    }
}

impl Mp3DiagsView {
    pub(super) fn chrome(&self, window: &Window, cx: &mut Context<Self>, wide: bool) -> Div {
        let client = matches!(
            window.window_decorations(),
            gpui::Decorations::Client { .. }
        );
        titlebar_shell()
            .child(div().flex_none().px_1().child("MP3 Diags"))
            .when(wide, |d| {
                d.child(self.scan_controls(cx).overflow_hidden())
                    .child(drag_spacer(client).flex_none().w(px(32.)))
            })
            .when(!wide, |d| d.child(drag_spacer(client)))
            .child(
                icon_button("more", Icon::Menu, "Collection actions", self.more_open).on_click(
                    cx.listener(|v, _, _, cx| {
                        v.more_open = !v.more_open;
                        cx.notify();
                    }),
                ),
            )
            .child(header_window_buttons(window, |_, w, _| w.remove_window()))
    }

    pub(super) fn scan_controls(&self, cx: &mut Context<Self>) -> Div {
        row()
            .gap_1()
            .flex_1()
            .min_w(px(0.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.))
                    .child(self.path_field.clone()),
            )
            .child(action_button(
                "btn-browse",
                "Open folder…",
                ButtonVariant::Ghost,
                available(!self.state.cleaning),
                cx.listener(|v, _, _, cx| v.choose_folder(cx)),
            ))
            .child(action_button(
                "btn-scan",
                if self.state.scanning {
                    "Cancel"
                } else {
                    "Scan"
                },
                ButtonVariant::Primary,
                available(!self.state.cleaning),
                cx.listener(|v, _, _, cx| {
                    if v.state.scanning {
                        if let Some(h) = v.scan_handle.take() {
                            h.cancel();
                        }
                        v.state.finish_scan(true);
                        cx.notify();
                    } else {
                        v.start_scan(cx);
                    }
                }),
            ))
            .when(!self.state.rows.is_empty(), |d| {
                d.child(div().w(px(152.)).child(self.search_field.clone()))
                    .children(
                        [
                            ("flt-all", "All", FilterMode::All),
                            ("flt-issues", "Issues", FilterMode::IssuesOnly),
                            ("flt-clean", "Clean", FilterMode::CleanOnly),
                        ]
                        .into_iter()
                        .map(|(id, label, filter)| {
                            pill(id, label, self.state.filter == filter).on_click(cx.listener(
                                move |v, _, _, cx| {
                                    v.state.set_filter(filter);
                                    cx.notify();
                                },
                            ))
                        }),
                    )
            })
    }

    pub(super) fn more(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let idle = !self.state.scanning && !self.state.cleaning;
        let fixable = self.state.fixable_count();
        card()
            .id("collection-actions")
            .absolute()
            .top(px(HEADER_HEIGHT + 1.))
            .right(header_menu_right(window))
            .w(px(255.))
            .max_w((window.viewport_size().width - px(120.)).max(px(150.)))
            .max_h((window.viewport_size().height - px(70.)).max(px(100.)))
            .overflow_y_scroll()
            .occlude()
            .shadow_lg()
            .p_2()
            .child(
                col()
                    .gap_1()
                    .child(section_label("Repair"))
                    .child(action_button(
                        "btn-clean-all",
                        format!("Preview visible files ({fixable})"),
                        ButtonVariant::Ghost,
                        available(fixable > 0 && idle),
                        cx.listener(|v, _, w, cx| {
                            v.more_open = false;
                            v.focus.focus(w, cx);
                            v.clean_all_flagged(cx);
                        }),
                    ))
                    .child(action_button(
                        "btn-backup",
                        if self.state.clean_opts.keep_backup {
                            "Keep backups: On"
                        } else {
                            "Keep backups: Off"
                        },
                        ButtonVariant::Ghost,
                        available(idle),
                        cx.listener(|v, _, _, cx| {
                            if v.state.scanning || v.state.cleaning {
                                return;
                            }
                            v.state.pending_repair = None;
                            v.state.clean_opts.keep_backup = !v.state.clean_opts.keep_backup;
                            cx.notify();
                        }),
                    )),
            )
    }
}
