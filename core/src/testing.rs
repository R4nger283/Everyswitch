//! Helpers for the unit tests.

use std::cell::Cell;

use crate::lang::Language;

thread_local! {
    /// The language of this test only; the tests run side by side.
    pub static LANGUAGE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn in_turkish<T>(work: impl FnOnce() -> T) -> T {
    LANGUAGE.set(Some(Language::Turkish));
    let result = work();
    LANGUAGE.set(None);
    result
}
