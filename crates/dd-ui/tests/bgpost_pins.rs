//! Source pins for the one file that hands a window message to the OS
//! (security review B1). They run on every OS (CI's Linux job too), unlike
//! the Windows-only code they read. The same facts are checked by grep guards
//! in `.github/workflows/ci.yml`; either one failing turns the build red.
//!
//! The API name is written with `concat!` so that this file itself does not
//! contain the token the CI guard looks for.

const BGPOST: &str = include_str!("../src/win32/bgpost.rs");
const BGMSG: &str = include_str!("../src/bgmsg.rs");
const LIB: &str = include_str!("../src/lib.rs");
const WIN32: &str = include_str!("../src/win32.rs");

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// The part of a source file before its unit-test module.
fn prod(s: &str) -> String {
    let s = norm(s);
    match s.find("#[cfg(test)]") {
        Some(i) => s[..i].to_owned(),
        None => s,
    }
}

/// Identifier-like words of `s`.
fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

fn post_name() -> String {
    concat!("Post", "Message").to_owned()
}

#[test]
fn bgpost_has_exactly_one_posting_call_and_it_is_the_wide_variant() {
    let src = norm(BGPOST);
    let name = post_name();
    let toks: Vec<&str> = words(&src)
        .into_iter()
        .filter(|w| w.starts_with(&name))
        .collect();
    // The import and the one call.
    assert_eq!(toks, vec![format!("{name}W"), format!("{name}W")]);
    let calls: Vec<&str> = src
        .lines()
        .filter(|l| l.contains(&format!("{name}W(")))
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].contains(&format!("{name}W(h, m.code(), m.wparam(), lparam)")),
        "the call must take its number and flags from the ProbeMessage: {}",
        calls[0]
    );
}

#[test]
fn bgpost_has_no_cast_alias_local_message_or_message_constant() {
    let src = norm(BGPOST);
    assert!(
        !words(&src).contains(&"as"),
        "no `as` (cast or import alias) in bgpost.rs"
    );
    for bad in ["let msg", "let mut msg", "let f ", "let func"] {
        assert!(!src.contains(bad), "{bad}");
    }
    assert!(!src.contains("WM_"), "no message constant in bgpost.rs");
}

#[test]
fn the_poster_is_private_and_has_a_private_field() {
    let p = prod(BGPOST);
    assert!(
        p.contains("\nstruct Win32Poster(());"),
        "private, private field"
    );
    assert!(!p.contains("pub struct Win32Poster"));
    assert!(!p.contains("pub(crate) struct Win32Poster"));
    assert!(!p.contains("pub(super) struct Win32Poster"));
    // Built in exactly one place, inside the entry point.
    assert_eq!(p.matches("Win32Poster(())").count(), 2); // the definition and the use
}

#[test]
fn the_only_public_function_is_the_permit_taking_entry_point() {
    let p = prod(BGPOST);
    let pubs: Vec<&str> = p
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("pub "))
        .collect();
    assert_eq!(
        pubs,
        vec![
            "pub const ERR_WINDOW_CHANGED: u32 = 0xFFFF_0001;",
            "pub fn send_with_permit(",
        ]
    );
    assert!(p.contains("permit: BgPermit,"));
    assert!(!p.contains("pub use"));
}

#[test]
fn the_core_poster_trait_is_crate_private_sealed_and_takes_a_probe_message() {
    let p = prod(BGMSG);
    assert!(p.contains("pub(crate) trait Poster: sealed::Sealed"));
    assert!(p.contains("pub(crate) mod sealed {"));
    assert!(p.contains("fn post(&mut self, window: &BgWindow, m: ProbeMessage, lparam: isize)"));
    assert!(!p.contains("pub trait Poster"));
    // The raw-number form of the old trait is gone.
    assert!(!p.contains("msg: u32, wparam: usize"));
    // The core's send is crate-private; only the permit entry point is public.
    assert!(p.contains("pub(crate) fn send("));
    assert!(!p.contains("pub fn send("));
}

#[test]
fn nothing_of_the_poster_path_is_re_exported() {
    // A `pub use` statement is everything up to the next semicolon.
    for (name, src) in [
        ("lib.rs", LIB),
        ("win32.rs", WIN32),
        ("bgmsg.rs", BGMSG),
        ("bgpost.rs", BGPOST),
    ] {
        let s = norm(src);
        let mut rest = s.as_str();
        while let Some(i) = rest.find("pub use") {
            let tail = &rest[i..];
            let end = tail.find(';').unwrap_or(tail.len());
            let stmt = &tail[..end];
            for w in words(stmt) {
                assert!(
                    !matches!(
                        w,
                        "bgpost" | "bgmsg" | "Win32Poster" | "send_with_permit" | "Poster"
                    ),
                    "{name}: re-export mentions {w}: {stmt}"
                );
            }
            rest = &tail[end..];
        }
    }
}

#[test]
fn the_console_handler_is_held_for_the_whole_script() {
    let p = prod(BGPOST);
    // Installed before the send, removed after it (the guard's drop), and the
    // witness is wrapped so a stop request refuses the next message.
    let i = p
        .find("CtrlGuard::install()")
        .expect("installs the handler");
    let j = p
        .find("crate::bgmsg::send(")
        .expect("sends through the core");
    assert!(i < j);
    assert!(p.contains("StopGuarded {"));
    assert!(p.contains("console_handler_not_installed"));
}
