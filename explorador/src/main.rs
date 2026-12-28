//! SharkFiles: Kyo's own file explorer, a companion of SharkCustom. This file has
//! the window and its messages; `app.rs` has the state and `paint.rs` the drawing.
//! It never touches Windows' own explorer: it is one more app.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod field;
mod icons;
mod log;
mod model;
mod settings;
#[allow(dead_code)] // shared with SharkCustom, which uses all of it
#[path = "../../src/theme.rs"]
mod theme;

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
mod kit;
#[cfg(windows)]
mod ops;
#[cfg(windows)]
mod paint;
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
