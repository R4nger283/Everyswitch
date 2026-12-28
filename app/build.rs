//! Embeds the icon and the manifest.
//!
//! `tauri.conf.json` cannot hold comments, so the reasons for its choices are here:
//! - There is no window in it: `src/window.rs` makes the window, because its size, its colors and its folder
//!   are only known when the program runs.
//! - `withGlobalTauri` lets the plain scripts in `ui/` call the program without a bundler.
//! - `csp`: nothing comes from the internet. `ipc:` carries the calls and `icon:` the icons of programs
//!   (`src/icons.rs`). Windows writes them as `http://ipc.localhost` and `http://icon.localhost`.

fn main() {
    tauri_build::build();
}
