//! Embeds the icon and the manifest.
//!
//! `tauri.conf.json` cannot hold comments, so the reasons for its choices are here:
//! - There is no window in it: `src/window.rs` makes the window, because its size, its colors and its folder
//!   are only known when the program runs.
//! - `withGlobalTauri` lets the plain scripts in `ui/` call the program without a bundler.
//! - `csp`: nothing comes from the internet. `ipc:` and `http://ipc.localhost` carry the calls and
//!   `http://icon.localhost` the icons of programs (`src/icons.rs`).

fn main() {
    tauri_build::build();
}
