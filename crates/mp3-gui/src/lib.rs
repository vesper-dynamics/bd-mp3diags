//! Native GPUI spreadsheet desktop application for `bd-mp3diags`.

pub mod app;
pub mod grid;
pub mod inspector;
pub mod state;
pub mod tooltip;

use bd_gui::ui::{App, AppContext};
use std::path::PathBuf;

/// Launch the `bd-mp3diags` GPUI desktop window, optionally scanning `initial_dir` on startup.
pub fn run(initial_dir: Option<PathBuf>) {
    bd_gui::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        bd_gui::start_theme_sync(cx);
        let mut options = bd_gui::AppWindowSpec::standard("org.babydragon.mp3diags")
            .expect("valid app ID")
            .options(cx, None);
        bd_gui::apply_transparent_background(&mut options);
        let dir = initial_dir.clone();
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title("MP3 Diags");
            cx.new(|cx| app::Mp3DiagsView::new(dir, window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(_) => {
                cx.update(|cx| cx.activate(true));
            }
            Err(error) => {
                eprintln!("Cannot open bd-mp3diags: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
