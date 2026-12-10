//! The crate must stay read-only by construction: this test scans the sources in
//! `src/` for file-system, registry and process APIs that mutate state, and for
//! direct use of `std::fs` outside the one module (`fsio`) that is allowed to
//! touch the file system (and only reads).
//!
//! It is a tripwire for review, not a proof: a determined author could evade a
//! text scan. Its job is to make an accidental write path fail CI.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Source with comment-only lines removed (docs may name the forbidden APIs).
fn code_of(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

const FORBIDDEN_EVERYWHERE: &[&str] = &[
    "fs::write",
    "File::create",
    "File::create_new",
    "create_new(",
    ".write(true)",
    ".append(true)",
    ".truncate(true)",
    "remove_file",
    "remove_dir",
    "fs::rename",
    "fs::copy",
    "hard_link",
    "symlink",
    "create_dir",
    "set_permissions",
    "set_len",
    "RegSetValue",
    "RegCreateKey",
    "RegDeleteKey",
    "RegDeleteValue",
    "RegSetKey",
    "KEY_WRITE",
    "KEY_ALL_ACCESS",
    "KEY_SET_VALUE",
    "process::Command",
    "Command::new",
    // The vendored decoder can encode; the product code must not.
    "write_to_bin",
    "write_to_json",
    "try_from_json",
];

#[test]
fn no_mutating_api_appears_in_src() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() >= 15, "scan found only {} files", files.len());

    let mut violations = Vec::new();
    for file in &files {
        let code = code_of(file);
        for token in FORBIDDEN_EVERYWHERE {
            if code.contains(token) {
                violations.push(format!("{}: `{token}`", file.display()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "mutating APIs found:\n{}",
        violations.join("\n")
    );
}

#[test]
fn only_fsio_touches_std_fs_and_it_never_opens_for_writing() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    for file in &files {
        let code = code_of(file);
        let name = file.file_name().unwrap().to_str().unwrap();
        // `fsio::` is the wrapper; anything else spelled `fs::` is raw std::fs.
        let without_wrapper = code.replace("fsio::", "");
        if name == "fsio.rs" {
            assert!(
                code.contains("OpenOptions::new().read(true)"),
                "fsio must open read-only"
            );
            assert!(!code.contains(".write("), "fsio must not write");
            continue;
        }
        assert!(
            !without_wrapper.contains("fs::") && !code.contains("OpenOptions"),
            "{} uses the file system directly; go through fsio",
            file.display()
        );
    }
}

#[test]
fn the_guard_refuses_writes_and_nothing_re_enables_them() {
    use dd_save::{FsOp, ensure_read_only};
    for op in [
        FsOp::Create,
        FsOp::Write,
        FsOp::Truncate,
        FsOp::Delete,
        FsOp::Rename,
        FsOp::CreateDir,
        FsOp::SetAttributes,
    ] {
        assert!(ensure_read_only(op).is_err(), "{op:?}");
    }
    // The guard has no configuration: the source must not contain a switch.
    let fsio =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fsio.rs")).unwrap();
    assert!(!fsio.contains("allow_write") && !fsio.contains("static mut"));
}

#[test]
fn reading_a_save_does_not_change_it() {
    // Read-only in practice: bytes and modification time are unchanged after a
    // decode through the public API, on a scratch copy.
    let dir = std::env::temp_dir().join(format!("dd-save-ro-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("persist.roster.json");
    let original = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/upstream/profile1/persist.roster.json");
    fs::copy(original, &copy).unwrap();
    let before = (
        fs::read(&copy).unwrap(),
        fs::metadata(&copy).unwrap().modified().unwrap(),
    );
    dd_save::Document::read(&copy).unwrap();
    let after = (
        fs::read(&copy).unwrap(),
        fs::metadata(&copy).unwrap().modified().unwrap(),
    );
    assert_eq!(before, after);
    fs::remove_dir_all(&dir).unwrap();
}
