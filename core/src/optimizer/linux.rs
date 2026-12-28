//! Linux brings no ads, and what the memory could do only root may read.

use std::path::PathBuf;

use super::Finding;

pub fn root() -> PathBuf {
    "/".into()
}

pub fn hardware() -> Vec<Finding> {
    Vec::new()
}

pub fn bloat() -> Vec<Finding> {
    Vec::new()
}
