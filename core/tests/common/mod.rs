//! Shared by the test programs.

use std::path::PathBuf;
use std::sync::Once;

/// Keeps the files of the app away from those of the user, in a fresh folder for each test program.
pub fn own_data_folder() -> PathBuf {
    static ONCE: Once = Once::new();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
    ONCE.call_once(|| {
        let _ = std::fs::remove_dir_all(&folder);
        everyswitch_core::storage::use_folder(&folder);
    });
    assert_eq!(everyswitch_core::storage::folder(), folder);
    folder
}
