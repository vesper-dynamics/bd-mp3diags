//! Native GPUI spreadsheet desktop application for `bd-mp3diags`.

pub mod app;
pub mod grid;
pub mod inspector;
pub mod state;
pub mod tooltip;

use std::path::PathBuf;

/// Launch the `bd-mp3diags` GPUI desktop window, optionally scanning `initial_dir` on startup.
pub fn run(initial_dir: Option<PathBuf>) {
    bd_gui::run_standard_window(
        "org.babydragon.mp3diags",
        "MP3 Diags",
        true,
        move |window, cx| app::Mp3DiagsView::new(initial_dir, window, cx),
    );
}
