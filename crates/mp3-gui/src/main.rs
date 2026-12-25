//! Launch the `bd-mp3diags` GPUI spreadsheet desktop application.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "bd-mp3diags [MUSIC_DIRECTORY]";

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1);
    let mut initial_dir: Option<PathBuf> = None;

    for arg in args {
        if arg == "--help" || arg == "-h" {
            println!(
                "{USAGE}\nOpen a native GPUI spreadsheet to scan and losslessly clean MP3 files."
            );
            return ExitCode::SUCCESS;
        }
        if initial_dir.is_none() {
            initial_dir = Some(PathBuf::from(arg));
        } else {
            eprintln!("Usage: {USAGE}");
            return ExitCode::FAILURE;
        }
    }

    bd_mp3diags::run(initial_dir);
    ExitCode::SUCCESS
}
