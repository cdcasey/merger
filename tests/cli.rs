//! The binary's exit codes and its promise never to touch MERGED.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use tempfile::TempDir;

const MARKERS: &str = "<<<<<<< ours\nl\n=======\nr\n>>>>>>> theirs\n";

/// A directory holding `base`, `local`, `remote` and a conflicted `merged`.
fn inputs() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("base", "b\n"),
        ("local", "l\n"),
        ("remote", "r\n"),
        ("merged", MARKERS),
    ] {
        fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

/// Run merger in `dir`, checking that `merged` keeps its text and time.
fn merger(dir: &Path, args: &[&str]) -> Output {
    let merged = dir.join("merged");
    let modified = || fs::metadata(&merged).unwrap().modified().unwrap();
    let before = modified();
    let output = Command::new(env!("CARGO_BIN_EXE_merger"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(fs::read_to_string(&merged).unwrap(), MARKERS);
    assert_eq!(modified(), before);
    output
}

#[track_caller]
fn assert_error(output: &Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn bad_usage_is_an_error() {
    let dir = inputs();
    assert_error(&merger(dir.path(), &["base", "local", "remote"]), "Usage");
    let mixed = ["base", "local", "remote", "merged", "--base", "base"];
    assert_error(&merger(dir.path(), &mixed), "cannot be used with");
}

#[test]
fn unreadable_inputs_are_errors() {
    let dir = inputs();
    let missing = merger(dir.path(), &["base", "nowhere", "remote", "merged"]);
    assert_error(&missing, "cannot read nowhere");
    fs::create_dir(dir.path().join("folder")).unwrap();
    let folder = merger(dir.path(), &["folder", "local", "remote", "merged"]);
    assert_error(&folder, "cannot read folder");
}

#[test]
fn binary_and_non_utf8_inputs_are_errors() {
    for bytes in [&b"a\0b\n"[..], b"caf\xe9\n"] {
        for name in ["base", "local", "remote"] {
            let dir = inputs();
            fs::write(dir.path().join(name), bytes).unwrap();
            let output = merger(dir.path(), &["base", "local", "remote", "merged"]);
            assert_error(&output, &format!("{name} is not UTF-8 text"));
        }
    }
}
