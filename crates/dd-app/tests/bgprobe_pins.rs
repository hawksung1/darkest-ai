//! Source pins for the background-input diagnostic (`dd-bgprobe`). They run
//! on every OS, unlike the Windows-only runner they read (security review B1,
//! A3, A10). Written with `concat!` where a name would trip a CI grep guard.

const WIN: &str = include_str!("../src/bgprobe_win.rs");
const BIN: &str = include_str!("../src/bin/dd-bgprobe.rs");
const MAIN: &str = include_str!("../src/main.rs");
const CARGO: &str = include_str!("../Cargo.toml");
const CI: &str = include_str!("../../../.github/workflows/ci.yml");
const PACKAGE: &str = include_str!("../../../scripts/package-windows.ps1");
const EN: &str = dd_ui::i18n::EN_FTL;
const KO: &str = dd_ui::i18n::KO_FTL;

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

fn prod(s: &str) -> String {
    let s = norm(s);
    match s.find("#[cfg(test)]") {
        Some(i) => s[..i].to_owned(),
        None => s,
    }
}

#[test]
fn the_runner_sends_only_through_the_permit_entry_point() {
    let p = prod(WIN);
    assert_eq!(p.matches("send_with_permit(").count(), 1, "one send call");
    assert!(p.contains("let sent = send_with_permit(permit, &mut witness);"));
    for banned in [
        concat!("Post", "Message"),
        "Poster",
        "Win32Poster",
        "bgmsg::send",
        ".post(",
        "sealed",
        concat!("Set", "CursorPos"),
        concat!("Send", "Input"),
        concat!("mouse", "_event"),
    ] {
        assert!(
            !p.contains(banned),
            "bgprobe_win.rs must not contain {banned}"
        );
    }
    // The permit is made from the hardware press, in one place.
    assert_eq!(p.matches("BgPermit::from_press(").count(), 1);
}

#[test]
fn other_slots_are_listed_only_before_the_trial_expires() {
    let p = prod(WIN);
    assert_eq!(p.matches("slot_quiet::other_slots_quiet(").count(), 1);
    assert!(p.contains(
        "now_ms() < BG_PROBE_EXPIRES_MS\n        && root.is_some_and(|r| crate::slot_quiet::other_slots_quiet("
    ));
}

#[test]
fn the_probe_is_not_part_of_the_advisor_or_the_release() {
    let main = norm(MAIN);
    for w in ["bgprobe", "bgmsg", "bgpost", "bg-probe"] {
        assert!(
            !main.contains(w),
            "dd-advisor's main.rs must not mention {w}"
        );
    }
    // Its own binary target.
    assert!(norm(CARGO).contains("name = \"dd-bgprobe\"\npath = \"src/bin/dd-bgprobe.rs\""));
    // Not in the zip: the packaging script lists the shipped tools explicitly.
    let pk = norm(PACKAGE);
    let line = pk
        .lines()
        .find(|l| l.contains("foreach ($b in"))
        .expect("tool list");
    assert!(!line.contains("bgprobe"), "{line}");
    // Its own CI artifact, separate from windows-tools and the zip.
    let ci = norm(CI);
    assert!(ci.contains("name: windows-bgprobe"));
    let tools = ci
        .split("name: windows-tools")
        .nth(1)
        .and_then(|t| t.split("uses: actions/upload-artifact").next())
        .expect("windows-tools block");
    assert!(!tools.contains("bgprobe"));
}

#[test]
fn the_binary_calls_the_runner_once_after_the_output_folder_guard() {
    let b = prod(BIN);
    assert_eq!(b.matches("bgprobe_win::run(").count(), 1);
    let guard = b.find("check_out_dir(").expect("output folder guard");
    let run = b.find("bgprobe_win::run(").unwrap();
    assert!(guard < run);
}

/// Every `"bgprobe-..."` literal in the runner and the binary.
fn used_keys() -> Vec<String> {
    let mut keys = Vec::new();
    for src in [WIN, BIN] {
        let mut rest = src;
        while let Some(i) = rest.find("\"bgprobe-") {
            let tail = &rest[i + 1..];
            let end = tail.find('"').expect("closing quote");
            keys.push(tail[..end].to_owned());
            rest = &tail[end..];
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

fn catalog_keys(ftl: &str) -> Vec<String> {
    ftl.lines()
        .filter_map(|l| l.split_once(" = "))
        .map(|(k, _)| k.trim().to_owned())
        .filter(|k| k.starts_with("bgprobe-"))
        .collect()
}

#[test]
fn every_probe_message_is_a_catalog_key_in_both_languages_and_none_is_unused() {
    let used = used_keys();
    assert!(used.len() >= 15, "{used:?}");
    let en = catalog_keys(EN);
    let ko = catalog_keys(KO);
    for k in &used {
        assert!(en.contains(k), "missing in en: {k}");
        assert!(ko.contains(k), "missing in ko: {k}");
    }
    for k in &en {
        assert!(used.contains(k), "unused English key {k}");
    }
    let mut en_sorted = en.clone();
    let mut ko_sorted = ko.clone();
    en_sorted.sort();
    ko_sorted.sort();
    assert_eq!(en_sorted, ko_sorted);
    // The runner prints nothing that is not a catalog message.
    let p = prod(WIN);
    assert!(!p.contains("eprintln!(\"bg-probe"));
    assert_eq!(p.matches("eprintln!").count(), 1, "only `say` prints");
}

/// SHA-256 of the code of `bgpost.rs` (every line outside comments, blank
/// lines dropped, each line trimmed, each followed by a newline) as reviewed
/// by security. Any change of that file changes this value, here and in
/// `.github/workflows/ci.yml` (the guard computes the same with `sed`,
/// `grep` and `sha256sum`).
const BGPOST_CODE_SHA256: &str = "f7c9dbb2254772fd02ebb5087a1d121ed889f26ba7cbeda1f50469c55ed1edc4";
const BGPOST: &str = include_str!("../../dd-ui/src/win32/bgpost.rs");

#[test]
fn the_exact_code_of_the_poster_file_is_pinned() {
    // Security review (B1, shadowing): the token guards cannot see a local
    // type with its own `code()`, a `let m = ...` or any other statement in
    // front of the one call; the whole code is pinned instead.
    let mut text = String::new();
    for l in norm(BGPOST).lines() {
        let l = l.trim();
        if !l.is_empty() && !l.starts_with("//") {
            text.push_str(l);
            text.push('\n');
        }
    }
    let got = dd_app::bgprobe::sha256_hex(text.as_bytes());
    assert_eq!(
        got, BGPOST_CODE_SHA256,
        "bgpost.rs changed: it needs a new security review; then update the hash here and in ci.yml"
    );
    // The CI guard pins the same value.
    assert!(
        norm(CI).contains(BGPOST_CODE_SHA256),
        "ci.yml must pin the same hash"
    );
}
