//! Every text of the program has a Turkish translation, and there is none that nobody uses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn files(folder: &Path, kind: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            files(&path, kind, found);
        } else if path.extension().is_some_and(|extension| extension == kind) {
            found.push(path);
        }
    }
}

/// The texts after `start` up to the closing quote, like `t("Volume")` in the window or `t!("Volume")` here.
fn keys(source: &str, start: &str, found: &mut BTreeSet<String>) {
    for (at, _) in source.match_indices(start) {
        let before = source[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            continue;
        }
        let mut key = String::new();
        let mut chars = source[at + start.len()..].chars();
        loop {
            match chars.next().expect("a text without an end") {
                '"' => break,
                '\\' => key.push(chars.next().unwrap()),
                c => key.push(c),
            }
        }
        found.insert(key);
    }
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.match_indices('{').map(|(at, _)| &text[at..at + text[at..].find('}').unwrap_or(0) + 1]).collect()
}

#[test]
fn every_text_is_translated() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut used = BTreeSet::new();
    let mut sources = Vec::new();
    files(&root.join("core/src"), "rs", &mut sources);
    files(&root.join("app/src"), "rs", &mut sources);
    for path in &sources {
        let source = std::fs::read_to_string(path).unwrap();
        // The macro itself is explained with an example.
        if path.ends_with("macros.rs") {
            continue;
        }
        for start in ["t!(\"", "t!(\n"] {
            assert!(start.ends_with('"') || !source.contains(start), "{}: keep the text on the line of t!(", path.display());
        }
        keys(&source, "t!(\"", &mut used);
    }
    let mut scripts = Vec::new();
    files(&root.join("ui"), "js", &mut scripts);
    for path in &scripts {
        keys(&std::fs::read_to_string(path).unwrap(), "t(\"", &mut used);
    }

    let turkish: BTreeMap<String, String> = serde_json::from_str(everyswitch_core::lang::TURKISH_JSON).unwrap();
    let missing: Vec<&String> = used.iter().filter(|key| !turkish.contains_key(*key)).collect();
    let unused: Vec<&String> = turkish.keys().filter(|key| !used.contains(*key)).collect();
    let different: Vec<_> = turkish.iter().filter(|(key, text)| placeholders(key) != placeholders(text)).collect();
    assert!(missing.is_empty(), "not translated: {missing:#?}");
    assert!(different.is_empty(), "other placeholders: {different:#?}");
    assert!(unused.is_empty(), "not used anywhere: {unused:#?}");
}
