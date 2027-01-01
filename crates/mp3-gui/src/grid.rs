//! Virtualized spreadsheet header and row rendering for large MP3 collections.

use crate::app::Mp3DiagsView;
use crate::state::{SortColumn, SortDir, format_bytes, format_duration, row_status_label};
use crate::tooltip::{
    TIP_AUDIO, TIP_JUNK, TIP_NULL, TIP_TAGS, TIP_TRUNC, TIP_VBR, TipCopy, tip_view,
};
use bd_gui::{
    Role, color,
    prelude::*,
    ui::{
        Context, Div, FontWeight, SharedString, Stateful, UniformListScrollHandle, div, px,
        uniform_list,
    },
};
use bd_mp3_core::{FileRow, IssueFlags};

/// Render the spreadsheet header row with clickable sort columns.
pub fn render_header(
    sort_col: SortColumn,
    sort_dir: SortDir,
    cx: &mut Context<Mp3DiagsView>,
) -> Div {
    let arrow = |col: SortColumn| -> &'static str {
        if sort_col != col {
            ""
        } else if sort_dir == SortDir::Asc {
            " ▲"
        } else {
            " ▼"
        }
    };

    div()
        .flex()
        .items_center()
        .w_full()
        .h(px(30.))
        .px_3()
        .bg(color(Role::Raised))
        .border_b_1()
        .border_color(color(Role::Border).opacity(0.48))
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(Role::Muted))
        .child(sort_header_cell(
            "hdr-status",
            format!("Status{}", arrow(SortColumn::Status)),
            78.,
            SortColumn::Status,
            cx,
        ))
        .child(
            sort_header_cell(
                "hdr-file",
                format!("File{}", arrow(SortColumn::FileName)),
                260.,
                SortColumn::FileName,
                cx,
            )
            .flex_1(),
        )
        .child(sort_header_cell(
            "hdr-folder",
            format!("Folder{}", arrow(SortColumn::Folder)),
            180.,
            SortColumn::Folder,
            cx,
        ))
        .child(fixed_header_cell("hdr-null", "Null", 46., TIP_NULL))
        .child(fixed_header_cell("hdr-junk-col", "Junk", 46., TIP_JUNK))
        .child(fixed_header_cell("hdr-vbr", "VBR", 44., TIP_VBR))
        .child(fixed_header_cell("hdr-trunc", "Trunc", 50., TIP_TRUNC))
        .child(fixed_header_cell("hdr-tags", "Tags", 46., TIP_TAGS))
        .child(fixed_header_cell("hdr-audio", "Audio", 50., TIP_AUDIO))
        .child(sort_header_cell(
            "hdr-junk",
            format!("Removable{}", arrow(SortColumn::JunkBytes)),
            92.,
            SortColumn::JunkBytes,
            cx,
        ))
        .child(sort_header_cell(
            "hdr-bitrate",
            format!("Bitrate{}", arrow(SortColumn::Bitrate)),
            86.,
            SortColumn::Bitrate,
            cx,
        ))
        .child(sort_header_cell(
            "hdr-dur",
            format!("Time{}", arrow(SortColumn::Duration)),
            64.,
            SortColumn::Duration,
            cx,
        ))
}

/// Render the virtualized spreadsheet body using `gpui::uniform_list`.
pub fn render_grid(
    row_count: usize,
    scroll_handle: &UniformListScrollHandle,
    cx: &mut Context<Mp3DiagsView>,
) -> impl IntoElement {
    let view = cx.entity().clone();
    uniform_list("mp3-spreadsheet", row_count, move |range, _window, cx| {
        let entity = view.read(cx);
        let state = &entity.state;
        range
            .map(|vis_idx| {
                let row_idx = state.visible[vis_idx];
                let row = &state.rows[row_idx];
                let selected = state.selected_row == Some(row_idx);
                let striped = vis_idx % 2 == 1;
                let view_click = view.clone();

                render_row(vis_idx, row, selected, striped).on_click(move |_, window, cx| {
                    view_click.update(cx, |this, cx| {
                        this.select_row(row_idx, window, cx);
                    });
                })
            })
            .collect()
    })
    .track_scroll(scroll_handle)
    .size_full()
}

fn render_row(vis_idx: usize, row: &FileRow, selected: bool, striped: bool) -> Stateful<Div> {
    let status = row_status_label(row);
    let status_color = match status {
        "OK" | "CLEANED" => color(Role::Success),
        "WARN" => color(Role::Alert),
        _ => color(Role::Error),
    };

    let bg = if selected {
        color(Role::Focus)
    } else if striped {
        color(Role::Raised)
    } else {
        bd_gui::canvas_bg()
    };

    let bitrate_text = if row.avg_bitrate_kbps > 0 {
        format!(
            "{}k{}",
            row.avg_bitrate_kbps,
            if row.is_vbr { " VBR" } else { "" }
        )
    } else {
        "—".to_string()
    };

    div()
        .id(("mp3-row", vis_idx))
        .flex()
        .items_center()
        .w_full()
        .h(px(28.))
        .px_3()
        .bg(bg)
        .border_b_1()
        .border_color(color(Role::Border).opacity(0.48))
        .cursor_pointer()
        .text_size(px(12.5))
        .text_color(color(Role::Body))
        .hover(|d| d.bg(color(Role::Hover)))
        // Status
        .child(
            div()
                .w(px(78.))
                .flex_none()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(status_color)
                .child(status),
        )
        // File name
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .pr_2()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(SharedString::from(row.file_name.clone())),
        )
        // Folder
        .child(
            div()
                .w(px(180.))
                .flex_none()
                .pr_2()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(color(Role::Muted))
                .child(SharedString::from(row.folder.clone())),
        )
        // Issue flag cells (with hover tooltips on flagged cells)
        .child(flag_cell(
            vis_idx,
            0,
            row.flags.contains(IssueFlags::NULL_STREAM),
            true,
            46.,
            TIP_NULL,
        ))
        .child(flag_cell(
            vis_idx,
            1,
            row.flags.contains(IssueFlags::UNKNOWN_STREAM),
            true,
            46.,
            TIP_JUNK,
        ))
        .child(flag_cell(
            vis_idx,
            2,
            row.flags.contains(IssueFlags::VBR_ISSUE),
            false,
            44.,
            TIP_VBR,
        ))
        .child(flag_cell(
            vis_idx,
            3,
            row.flags.contains(IssueFlags::TRUNCATED_FRAME),
            true,
            50.,
            TIP_TRUNC,
        ))
        .child(flag_cell(
            vis_idx,
            4,
            row.flags.contains(IssueFlags::TAG_ISSUE),
            false,
            46.,
            TIP_TAGS,
        ))
        .child(flag_cell(
            vis_idx,
            5,
            row.flags.contains(IssueFlags::AUDIO_ISSUE),
            false,
            50.,
            TIP_AUDIO,
        ))
        // Removable bytes
        .child(
            div()
                .w(px(92.))
                .flex_none()
                .text_color(if row.junk_bytes > 0 {
                    color(Role::Error)
                } else {
                    color(Role::Muted)
                })
                .child(if row.junk_bytes > 0 {
                    format_bytes(row.junk_bytes)
                } else {
                    "—".to_string()
                }),
        )
        // Bitrate
        .child(
            div()
                .w(px(86.))
                .flex_none()
                .text_color(color(Role::Muted))
                .child(bitrate_text),
        )
        // Duration
        .child(
            div()
                .w(px(64.))
                .flex_none()
                .text_color(color(Role::Muted))
                .child(format_duration(row.duration_ms)),
        )
}

fn flag_cell(
    vis_idx: usize,
    col_idx: usize,
    present: bool,
    is_error: bool,
    width: f32,
    tip: TipCopy,
) -> Stateful<Div> {
    let (glyph, ink) = if !present {
        ("·", color(Role::Muted))
    } else if is_error {
        ("●", color(Role::Error))
    } else {
        ("●", color(Role::Alert))
    };

    div()
        .id(("flag-cell", vis_idx * 8 + col_idx))
        .w(px(width))
        .flex_none()
        .flex()
        .justify_center()
        .text_color(ink)
        .font_weight(FontWeight::BOLD)
        .when(present, |d| d.tooltip(move |_, cx| tip_view(tip, cx)))
        .child(glyph)
}

fn fixed_header_cell(
    id: &'static str,
    label: &'static str,
    width: f32,
    tip: TipCopy,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .flex_none()
        .flex()
        .justify_center()
        .hover(|d| d.text_color(color(Role::Body)))
        .tooltip(move |_, cx| tip_view(tip, cx))
        .child(label)
}

fn sort_header_cell(
    id: &'static str,
    label: String,
    width: f32,
    col: SortColumn,
    cx: &mut Context<Mp3DiagsView>,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .flex_none()
        .cursor_pointer()
        .hover(|d| d.text_color(color(Role::Body)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.toggle_sort(col);
            cx.notify();
        }))
        .child(label)
}
