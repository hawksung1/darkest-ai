//! Windows registry reader for Steam's install folder and signed-in account.
//!
//! Read-only by construction: only `RegOpenKeyExW` with `KEY_READ`,
//! `RegQueryValueExW` and `RegCloseKey` are used (the source-scan test in
//! `tests/read_only_by_construction.rs` forbids the registry write APIs).
//! Uses `windows-sys` (raw bindings) rather than the `windows` crate: see the
//! root `Cargo.toml` comment.
//!
//! Status: type-checked against `windows-sys` 0.61 on Linux only; never built
//! for or run on Windows in the sandbox (the Windows std is unavailable there).
//! The first `windows-latest` CI run or a run on the user's PC verifies it.

use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};

use super::locate::RegistrySource;

/// The real Windows registry.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsRegistry;

impl RegistrySource for WindowsRegistry {
    fn steam_path(&self) -> Option<PathBuf> {
        let per_user = read_string(
            HKEY_CURRENT_USER,
            "Software\\Valve\\Steam",
            "SteamPath",
            KEY_READ,
        );
        let machine = || {
            read_string(
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Valve\\Steam",
                "InstallPath",
                KEY_READ | KEY_WOW64_32KEY,
            )
        };
        let raw = per_user.or_else(machine)?;
        // Steam writes forward slashes here (`c:/program files (x86)/steam`).
        Some(PathBuf::from(raw.replace('/', "\\")))
    }

    fn active_user(&self) -> Option<u32> {
        read_dword(
            HKEY_CURRENT_USER,
            "Software\\Valve\\Steam\\ActiveProcess",
            "ActiveUser",
        )
    }
}

/// NUL-terminated UTF-16 for the `W` APIs.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn open(root: HKEY, subkey: &str, access: u32) -> Option<Key> {
        let subkey = wide(subkey);
        let mut handle: HKEY = ptr::null_mut();
        // SAFETY: `subkey` is NUL-terminated and outlives the call; `handle` is a
        // valid out pointer.
        let status = unsafe { RegOpenKeyExW(root, subkey.as_ptr(), 0, access, &mut handle) };
        (status == ERROR_SUCCESS).then_some(Key(handle))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `RegOpenKeyExW` and is closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// The raw bytes of a value whose type is one of `expected`.
fn query(key: &Key, name: &str, expected: &[u32]) -> Option<Vec<u8>> {
    let name = wide(name);
    let mut kind: u32 = 0;
    let mut len: u32 = 0;
    // SAFETY: the first call only asks for the type and the required size; all
    // pointers are valid for the call (a null data pointer is allowed).
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            ptr::null(),
            &mut kind,
            ptr::null_mut(),
            &mut len,
        )
    };
    if status != ERROR_SUCCESS || !expected.contains(&kind) || len == 0 || len > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` has `len` writable bytes and `len` is passed by pointer.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            ptr::null(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    buf.truncate(len as usize);
    Some(buf)
}

fn read_string(root: HKEY, subkey: &str, name: &str, access: u32) -> Option<String> {
    let key = Key::open(root, subkey, access)?;
    let bytes = query(&key, name, &[REG_SZ, REG_EXPAND_SZ])?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .take_while(|&u| u != 0)
        .collect();
    // Lossy on purpose: an unpaired surrogate in a Steam path is not worth failing for.
    let text = String::from_utf16_lossy(&units);
    (!text.is_empty()).then_some(text)
}

fn read_dword(root: HKEY, subkey: &str, name: &str) -> Option<u32> {
    let key = Key::open(root, subkey, KEY_READ)?;
    let bytes = query(&key, name, &[REG_DWORD])?;
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}
