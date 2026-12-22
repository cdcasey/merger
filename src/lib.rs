//! merger: a desktop three-way merge tool.

pub mod alignment;
pub mod cli;
pub mod merge;
pub mod source;
pub mod ui;

use std::{ffi::OsString, process::ExitCode};

use gpui_kit::{AnyWindowHandle, App};

use crate::{cli::MergePaths, source::Sources};

/// Bad arguments, unreadable inputs or no window; clap exits so too.
pub const EXIT_ERROR: u8 = 2;
/// The merge is unresolved. Nothing can be resolved yet, so this is how every
/// view ends, and Git keeps the file marked as conflicted.
pub const EXIT_UNRESOLVED: u8 = 1;

/// Run the program. `on_open` is called with the merge window once it is open.
///
/// Does not return on platforms whose event loop ends the process; it exits
/// with the same codes there.
pub fn run(
    args: impl IntoIterator<Item = OsString>,
    on_open: impl FnOnce(AnyWindowHandle, &mut App) + 'static,
) -> ExitCode {
    let paths = MergePaths::parse(args).unwrap_or_else(|error| error.exit());
    let sources = match Sources::load(&paths) {
        Ok(sources) => sources,
        Err(error) => {
            eprintln!("merger: {error}");
            return ExitCode::from(EXIT_ERROR);
        }
    };
    ui::run(paths, sources, on_open);
    ExitCode::from(EXIT_UNRESOLVED)
}
