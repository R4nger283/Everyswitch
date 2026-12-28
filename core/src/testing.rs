//! Helpers for the unit tests.

use std::cell::Cell;

use crate::lang::Language;

thread_local! {
    /// The language of this test only; the tests run side by side.
    pub static LANGUAGE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn in_language<T>(language: Language, work: impl FnOnce() -> T) -> T {
    let before = LANGUAGE.replace(Some(language));
    let result = work();
    LANGUAGE.set(before);
    result
}
