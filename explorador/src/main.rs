//! SharkFiles: Kyo's own file explorer, a companion of SharkCustom. This file has
//! the window and its messages; `app.rs` has the state and `paint.rs` the drawing.
//! Windows' own explorer stays as it is; `default.rs` only changes what opens folders.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod batch;
mod field;
mod icons;
mod log;
mod model;
mod scan;
mod settings;
#[allow(dead_code)] // shared with SharkCustom, which uses all of it
#[path = "../../src/theme.rs"]
mod theme;
mod zips;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod check;
#[cfg(windows)]
mod default;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../src/gfx.rs"]
mod gfx;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod kit;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod ops;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
#[path = "../../src/wallpaper.rs"]
mod wallpaper;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod worker;

fn main() {
    #[cfg(windows)]
    window::main();
}
