//! Windows layer: read-only access to another process's memory.
//!
//! Access rights requested: `PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION`
//! and nothing else, so the handle cannot write memory, create threads,
//! change protections or debug. The calls used are `CreateToolhelp32Snapshot`
//! / `Process32FirstW` / `Process32NextW` (find the process), `OpenProcess`,
//! `GetProcessTimes`, `VirtualQueryEx` (list regions) and
//! `ReadProcessMemory`.

use std::ffi::c_void;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE,
    VirtualQueryEx,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use crate::Region;

/// Process id of the first process whose executable name equals `exe`
/// (case-insensitive), e.g. `"Darkest.exe"`.
pub fn find_process(exe: &str) -> Option<u32> {
    // SAFETY: the snapshot handle is closed on every path; the entry has
    // its size set as the API requires.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            if name.eq_ignore_ascii_case(exe) {
                found = Some(e.th32ProcessID);
                break;
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

/// A read-only handle to a process.
#[derive(Debug)]
pub struct ReadOnlyProcess {
    handle: HANDLE,
    pub pid: u32,
}

impl Drop for ReadOnlyProcess {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

fn filetime_to_system(ft: FILETIME) -> Option<SystemTime> {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    // 100 ns ticks since 1601-01-01; the Unix epoch is 11644473600 s later.
    let secs = ticks / 10_000_000;
    let unix = secs.checked_sub(11_644_473_600)?;
    Some(UNIX_EPOCH + Duration::from_secs(unix) + Duration::from_nanos((ticks % 10_000_000) * 100))
}

impl ReadOnlyProcess {
    /// Opens `pid` with read and limited-query rights only.
    pub fn open(pid: u32) -> Option<ReadOnlyProcess> {
        // SAFETY: plain API call; a null handle is checked.
        let handle =
            unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then_some(ReadOnlyProcess { handle, pid })
    }

    /// When the process started.
    pub fn start_time(&self) -> Option<SystemTime> {
        let z = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut c, mut e, mut k, mut u) = (z, z, z, z);
        // SAFETY: out-params are valid FILETIMEs on our stack.
        let ok = unsafe { GetProcessTimes(self.handle, &mut c, &mut e, &mut k, &mut u) };
        if ok == 0 {
            return None;
        }
        filetime_to_system(c)
    }

    /// Reads `len` bytes at `addr`; `None` if not readable.
    pub fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        let mut got = 0usize;
        // SAFETY: `buf` has `len` writable bytes; the call only reads the
        // target and writes into our buffer.
        let ok = unsafe {
            ReadProcessMemory(
                self.handle,
                addr as *const c_void,
                buf.as_mut_ptr().cast(),
                len,
                &mut got,
            )
        };
        (ok != 0 && got == len).then_some(buf)
    }

    /// Copies every committed, private, read-write region (the heap, where
    /// game objects live), up to `cap` bytes in total.
    pub fn snapshot(&self, cap: usize) -> Vec<Region> {
        let mut out = Vec::new();
        let mut total = 0usize;
        let mut addr: usize = 0;
        loop {
            // SAFETY: an all-zero MEMORY_BASIC_INFORMATION is a valid value.
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: `mbi` is a valid out-param of the right size.
            let n = unsafe {
                VirtualQueryEx(
                    self.handle,
                    addr as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if n == 0 {
                break;
            }
            let base = mbi.BaseAddress as usize;
            let size = mbi.RegionSize;
            let readable = mbi.State == MEM_COMMIT
                && mbi.Type == MEM_PRIVATE
                && mbi.Protect & PAGE_READWRITE != 0
                && mbi.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0;
            if readable && size <= 256 << 20 {
                if total + size > cap {
                    break;
                }
                if let Some(bytes) = self.read(base as u64, size) {
                    total += size;
                    out.push(Region {
                        base: base as u64,
                        bytes,
                    });
                }
            }
            match base.checked_add(size) {
                Some(next) if next > addr => addr = next,
                _ => break,
            }
        }
        out
    }
}
