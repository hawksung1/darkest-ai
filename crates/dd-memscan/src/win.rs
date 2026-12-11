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
    GetCurrentThread, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, QueryFullProcessImageNameW,
    SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
};

use crate::Region;

/// Process ids of every process whose executable file name is
/// `Darkest.exe` (case-insensitive). Only a candidate list: the caller
/// checks each one's full image path ([`find_dd1`]).
fn darkest_pids() -> Vec<u32> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed on every path; the entry has
    // its size set as the API requires.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            if name.eq_ignore_ascii_case(crate::DD1_EXE_REL[crate::DD1_EXE_REL.len() - 1]) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Why [`find_dd1`] found no process to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    NotRunning,
    /// More than one process is DD1 at the install path: refused.
    Ambiguous(usize),
}

/// Opens the one running process whose full image path is DD1's executable
/// inside `game_dir` (the detected Steam install). Every other process,
/// including ones merely named `Darkest.exe`, is never read (review
/// 2026-12-12 B-2).
pub fn find_dd1(game_dir: &str) -> Result<ReadOnlyProcess, FindError> {
    let mut hits: Vec<ReadOnlyProcess> = darkest_pids()
        .into_iter()
        .filter_map(ReadOnlyProcess::open_unchecked)
        .filter(|p| {
            p.image_path()
                .is_some_and(|i| crate::is_dd1_image(&i, game_dir))
        })
        .collect();
    match hits.len() {
        0 => Err(FindError::NotRunning),
        1 => Ok(hits.remove(0)),
        n => Err(FindError::Ambiguous(n)),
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
    /// Opens `pid` with read and limited-query rights only. Private: use
    /// [`find_dd1`], which checks the image path before any read.
    fn open_unchecked(pid: u32) -> Option<ReadOnlyProcess> {
        // SAFETY: plain API call; a null handle is checked.
        let handle =
            unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then_some(ReadOnlyProcess { handle, pid })
    }

    /// Full Win32 image path of the process.
    pub fn image_path(&self) -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` holds `len` u16s; the call writes at most that many.
        let ok = unsafe {
            QueryFullProcessImageNameW(self.handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
        };
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }

    /// Whether the process has exited (`STILL_ACTIVE` = 259 otherwise).
    pub fn exited(&self) -> bool {
        let mut code = 0u32;
        // SAFETY: out-param on our stack.
        let ok = unsafe { GetExitCodeProcess(self.handle, &mut code) };
        ok == 0 || code != 259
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

    /// Walks every committed, private, read-write region in `chunk`-byte
    /// pieces (each read `overlap` bytes longer, so a pattern across a chunk
    /// border is still seen) into one reused buffer, calling `f` with each
    /// piece and the length that belongs to it (the rest is overlap). Runs
    /// in background mode (lower CPU, I/O and memory priority), sleeps 1 ms
    /// between chunks, stops after `cap` bytes or `max_time` (review
    /// 2026-12-12 M-1). Returns the bytes walked.
    pub fn walk_heap(
        &self,
        cap: usize,
        chunk: usize,
        overlap: usize,
        max_time: Duration,
        mut f: impl FnMut(&Region, usize),
    ) -> usize {
        let mut total = 0usize;
        let start = std::time::Instant::now();
        let chunk = chunk.clamp(64 << 10, 16 << 20) & !3;
        // SAFETY: affects only the calling thread; undone below.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let mut addr: usize = 0;
        'regions: loop {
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
            if readable {
                let mut off = 0usize;
                while off < size {
                    if total >= cap || start.elapsed() >= max_time {
                        break 'regions;
                    }
                    let len = chunk.min(size - off);
                    let with_overlap = (len + overlap).min(size - off);
                    if let Some(bytes) = self.read((base + off) as u64, with_overlap) {
                        f(
                            &Region {
                                base: (base + off) as u64,
                                bytes,
                            },
                            len,
                        );
                        total += len;
                    }
                    off += len;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            match base.checked_add(size) {
                Some(next) if next > addr => addr = next,
                _ => break,
            }
        }
        // SAFETY: as above.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        }
        total
    }

    /// Streamed value scan for each of `values` (see [`Self::walk_heap`]).
    /// Returns (candidates per value, bytes scanned).
    pub fn scan_f32_streaming(
        &self,
        values: &[Option<f32>],
        tol: f32,
        cap: usize,
        chunk: usize,
        max_time: Duration,
    ) -> (Vec<Vec<u64>>, usize) {
        let mut out: Vec<Vec<u64>> = vec![Vec::new(); values.len()];
        let total = self.walk_heap(cap, chunk, 0, max_time, |r, _| {
            let r = std::slice::from_ref(r);
            for (i, v) in values.iter().enumerate() {
                if let Some(v) = v {
                    out[i].extend(crate::scan_f32(r, *v, tol));
                }
            }
        });
        (out, total)
    }

    /// Streamed search for several signatures in **one** heap walk
    /// (targeted re-find without a value scan). Returns (hits per pattern,
    /// bytes scanned).
    pub fn find_patterns_streaming(
        &self,
        ps: &[crate::Pattern],
        cap: usize,
        max_time: Duration,
    ) -> (Vec<Vec<u64>>, usize) {
        let mut hits = vec![Vec::new(); ps.len()];
        let overlap = ps
            .iter()
            .map(|p| p.0.len())
            .max()
            .unwrap_or(1)
            .saturating_sub(1);
        let total = self.walk_heap(cap, 2 << 20, overlap, max_time, |r, own| {
            for (i, p) in ps.iter().enumerate() {
                for h in crate::find_pattern(std::slice::from_ref(r), p) {
                    if h < r.base + own as u64 {
                        hits[i].push(h);
                    }
                }
            }
        });
        (hits, total)
    }

    /// The `before + 4 + after` bytes around `addr`, read fresh, as a
    /// [`Region`] (for a signature; no snapshot is kept).
    pub fn around(&self, addr: u64, before: usize, after: usize) -> Option<Vec<Region>> {
        let base = addr.checked_sub(before as u64)?;
        let bytes = self.read(base, before + 4 + after)?;
        Some(vec![Region { base, bytes }])
    }
}
