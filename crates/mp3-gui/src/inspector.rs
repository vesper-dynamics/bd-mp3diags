//! Selected-file segment map, diagnostic breakdown, and lossless clean controls.

use crate::app::Mp3DiagsView;
use crate::state::{format_bytes, format_duration};
use crate::tooltip::{tip_for_issue, tip_for_segment, tip_view};
use bd_gui::{ButtonVariant, Icon, Role, button_variant, color, icon_button};
use bd_gui::{
    prelude::*,
    ui::{Context, Div, FontWeight, SharedString, div, px},
};
use bd_mp3_core::{CleanOptions, FileReport, SegmentKind, Severity, plan_clean};

/// Render the bottom inspector drawer for the currently selected MP3 file.
pub fn render_inspector(
    report: Option<&FileReport>,
    opts: &CleanOptions,
    busy: bool,
    cx: &mut Context<Mp3DiagsView>,
) -> Div {
    let Some(report) = report else {
        return div()
            .h(px(196.))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(color(Role::Raised))
            .border_t_1()
            .border_color(color(Role::Border).opacity(0.48))
            .text_size(px(12.5))
            .text_color(color(Role::Muted))
            .child("Select any MP3 row to inspect its binary segments and diagnostics.");
    };

    let plan = plan_clean(report, opts);
    let strip_plan = plan_clean(report, &CleanOptions::strip_tags_only());

    div()
        .h(px(210.))
        .w_full()
        .flex()
        .flex_col()
        .bg(color(Role::Raised))
        .border_t_1()
        .border_color(color(Role::Border).opacity(0.48))
        .px_4()
        .py_2()
        .gap_2()
        // Top line: path, audio metadata, Clean Selected button
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(Role::Body))
                                .truncate()
                                .child(SharedString::from(report.path.display().to_string())),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(Role::Muted))
                                .child(format!(
                                    "{} · {} · {} frames · {} kbps{} · {}",
                                    format_bytes(report.file_size),
                                    report.audio.format_label,
                                    report.audio.frame_count,
                                    report.audio.avg_bitrate_kbps,
                                    if report.audio.is_vbr { " VBR" } else { " CBR" },
                                    format_duration(report.audio.duration_ms),
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .when(strip_plan.will_modify && !busy, |d| {
                            d.child(
                                button_variant(
                                    "strip-tags",
                                    "Preview Strip Tags",
                                    ButtonVariant::Secondary,
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.strip_selected_tags(cx)),
                                ),
                            )
                        })
                        .when(plan.will_modify && !busy, |d| {
                            d.child(
                                button_variant(
                                    "clean-selected",
                                    format!(
                                        "Preview Repair (-{})",
                                        format_bytes(plan.bytes_removed)
                                    ),
                                    ButtonVariant::Primary,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.clean_selected(cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            icon_button(
                                "close-inspector",
                                Icon::Close,
                                "Close file details",
                                false,
                            )
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.state.selected_report = None;
                                v.state.selected_row = None;
                                v.state.pending_repair = None;
                                cx.notify();
                            })),
                        ),
                ),
        )
        // Visual horizontal stream segment pills
        .child(render_segment_strip(report))
        // Diagnostics list
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .id("diagnostics-scroll")
                .overflow_y_scroll()
                .children(if report.diagnostics.is_empty() {
                    vec![
                        div()
                            .id("diag-clean")
                            .text_size(px(12.5))
                            .text_color(color(Role::Success))
                            .child("Clean — no structural issues detected in this file."),
                    ]
                } else {
                    report
                        .diagnostics
                        .iter()
                        .enumerate()
                        .map(|(idx, diag)| {
                            let ink = match diag.severity {
                                Severity::Error => color(Role::Error),
                                Severity::Warning => color(Role::Alert),
                            };
                            let tag = if diag.fixable { "Repairable" } else { "Review" };
                            let tip = tip_for_issue(diag.kind);
                            div()
                                .id(("diag-row", idx))
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(12.))
                                .tooltip(move |_, cx| tip_view(tip, cx))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ink)
                                        .child(format!("[{tag}]")),
                                )
                                .child(
                                    div()
                                        .text_color(color(Role::Body))
                                        .child(SharedString::from(diag.message.clone())),
                                )
                        })
                        .collect()
                }),
        )
}

fn render_segment_strip(report: &FileReport) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .id("segments-scroll")
        .overflow_x_scroll()
        .children(report.segments.iter().enumerate().map(|(idx, seg)| {
            let border_role = match seg.kind {
                SegmentKind::NullStream
                | SegmentKind::UnknownStream
                | SegmentKind::TruncatedFrame
                | SegmentKind::CorruptId3v2 => Role::Error,
                SegmentKind::XingHeader { .. } | SegmentKind::VbriHeader { .. } => Role::Accent,
                SegmentKind::MpegAudio { .. } => Role::Success,
                _ => Role::Border,
            };
            let tip = tip_for_segment(&seg.kind);
            div()
                .id(("seg-pill", idx))
                .px_2()
                .py(px(2.))
                .rounded_lg()
                .bg(bd_gui::canvas_bg())
                .border_1()
                .border_color(color(border_role))
                .text_size(px(11.))
                .text_color(color(Role::Body))
                .tooltip(move |_, cx| tip_view(tip, cx))
                .child(format!("{} ({})", seg.label(), format_bytes(seg.len)))
        }))
}
