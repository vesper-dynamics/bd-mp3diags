//! Native GPUI spreadsheet desktop application for `bd-mp3diags`.

pub mod app;
pub mod grid;
pub mod inspector;
pub mod state;
pub mod tooltip;

use std::path::PathBuf;

/// Launch the `bd-mp3diags` GPUI desktop window, optionally scanning `initial_dir` on startup.
pub fn run(initial_dir: Option<PathBuf>) {
    let spec = bd_gui::AppWindowSpec::standard("org.babydragon.mp3diags")
        .expect("valid application ID")
        .with_title("MP3 Diags")
        .with_transparent(true);
    bd_gui::RuntimeApp::new().run_window(spec, move |window, cx| {
        app::Mp3DiagsView::new(initial_dir, window, cx)
    });
}
