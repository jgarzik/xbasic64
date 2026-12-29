//! OS, filesystem, environment, shell, sleep, and CLI argument helpers
//!
//! Covers KILL, NAME ... AS ..., MKDIR, RMDIR, CHDIR, ENVIRON, ENVIRON$,
//! SHELL, SLEEP, and COMMAND$.

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::error::{self, raise};
use crate::{State, Str, alloc_str, sys};
use core::ffi::c_char;

const PATH_CAP: usize = 4096;

/// Process `argc` / `argv` captured on entry to `main`, for `COMMAND$`.
struct Args {
    argc: i32,
    argv: *const *const c_char,
}

static ARGS: State<Args> = State::new(Args {
    argc: 0,
    argv: core::ptr::null(),
});

/// Copy `bytes` into `buf` with a trailing NUL; returns None if empty,
/// too long, or containing an embedded NUL.
fn to_cstr(bytes: &[u8], buf: &mut [u8; PATH_CAP], allow_empty: bool) -> Option<*const c_char> {
    if (!allow_empty && bytes.is_empty()) || bytes.len() >= PATH_CAP || bytes.contains(&0) {
        return None;
    }
    buf[..bytes.len()].copy_from_slice(bytes);
    buf[bytes.len()] = 0;
    Some(buf.as_ptr().cast())
}

fn fs_error(why: sys::OpenFailure, missing_is_path: bool) -> &'static [u8] {
    use sys::OpenFailure::*;
    match why {
        NotFound if missing_is_path => &error::_err_pathnotfound,
        NotFound => &error::_err_notfound,
        PathNotFound => &error::_err_pathnotfound,
        AlreadyExists => &error::_err_fileexists,
        Denied => &error::_err_permission,
        BadName => &error::_err_badname,
        Other => &error::_err_access,
    }
}

unsafe fn cstr_len(mut p: *const c_char) -> usize {
    let mut n = 0usize;
    while unsafe { *p } != 0 {
        n += 1;
        p = unsafe { p.add(1) };
    }
    n
}

export! {
    /// Capture `(argc, argv)` from `main` for `COMMAND$`.
    fn _rt_set_args(argc: i64, argv: i64) {
        let a = unsafe { ARGS.get() };
        a.argc = argc as i32;
        a.argv = argv as *const *const c_char;
    }

    /// COMMAND$: `argv[1..]` joined with single spaces, case preserved.
    fn _rt_command() -> Str {
        let a = unsafe { ARGS.get() };
        if a.argc <= 1 || a.argv.is_null() {
            let p = alloc_str(0);
            return Str { ptr: p, len: 0 };
        }
        let count = a.argc as usize;
        let mut total = 0usize;
        let mut first = true;
        for i in 1..count {
            let arg = unsafe { *a.argv.add(i) };
            if arg.is_null() {
                continue;
            }
            if !first {
                total = total.saturating_add(1);
            }
            first = false;
            total = total.saturating_add(unsafe { cstr_len(arg) });
        }
        let dst = alloc_str(total);
        if dst.is_null() {
            return Str::EMPTY;
        }
        let mut off = 0usize;
        let mut first = true;
        for i in 1..count {
            let arg = unsafe { *a.argv.add(i) };
            if arg.is_null() {
                continue;
            }
            if !first {
                unsafe { *dst.add(off) = b' ' };
                off += 1;
            }
            first = false;
            let len = unsafe { cstr_len(arg) };
            if len > 0 {
                unsafe { core::ptr::copy_nonoverlapping(arg.cast::<u8>(), dst.add(off), len) };
                off += len;
            }
        }
        Str { ptr: dst, len: off }
    }

    /// KILL path$: delete a file.
    fn _rt_kill(p: *const u8, len: i64) {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let Some(cpath) = to_cstr(bytes, &mut buf, false) else {
            raise(&error::_err_badname[..], 0);
            return;
        };
        if let Err(why) = unsafe { sys::remove_file(cpath) } {
            raise(fs_error(why, false), 0);
        }
    }

    /// NAME old$ AS new$: rename or move a file.
    fn _rt_name(op: *const u8, olen: i64, np: *const u8, nlen: i64) {
        let ob = unsafe { Str { ptr: op, len: olen.max(0) as usize }.bytes() };
        let nb = unsafe { Str { ptr: np, len: nlen.max(0) as usize }.bytes() };
        let mut obuf = [0u8; PATH_CAP];
        let mut nbuf = [0u8; PATH_CAP];
        let (Some(cold), Some(cnew)) = (
            to_cstr(ob, &mut obuf, false),
            to_cstr(nb, &mut nbuf, false),
        ) else {
            raise(&error::_err_badname[..], 0);
            return;
        };
        if let Err(why) = unsafe { sys::rename_file(cold, cnew) } {
            raise(fs_error(why, false), 0);
        }
    }

    /// MKDIR path$: create a directory.
    fn _rt_mkdir(p: *const u8, len: i64) {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let Some(cpath) = to_cstr(bytes, &mut buf, false) else {
            raise(&error::_err_badname[..], 0);
            return;
        };
        if let Err(why) = unsafe { sys::create_dir(cpath) } {
            raise(fs_error(why, true), 0);
        }
    }

    /// RMDIR path$: remove an empty directory.
    fn _rt_rmdir(p: *const u8, len: i64) {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let Some(cpath) = to_cstr(bytes, &mut buf, false) else {
            raise(&error::_err_badname[..], 0);
            return;
        };
        if let Err(why) = unsafe { sys::remove_dir(cpath) } {
            raise(fs_error(why, true), 0);
        }
    }

    /// CHDIR path$: change the current working directory.
    fn _rt_chdir(p: *const u8, len: i64) {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let Some(cpath) = to_cstr(bytes, &mut buf, false) else {
            raise(&error::_err_badname[..], 0);
            return;
        };
        if let Err(why) = unsafe { sys::change_dir(cpath) } {
            raise(fs_error(why, true), 0);
        }
    }

    /// ENVIRON$(name$): look up an environment variable, returning "" if unset.
    fn _rt_environ_get(p: *const u8, len: i64) -> Str {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let Some(cname) = to_cstr(bytes, &mut buf, false) else {
            let empty = alloc_str(0);
            return Str { ptr: empty, len: 0 };
        };
        let val = unsafe { sys::getenv(cname) };
        if val.is_null() {
            let empty = alloc_str(0);
            return Str { ptr: empty, len: 0 };
        }
        let vlen = unsafe { cstr_len(val) };
        let dst = alloc_str(vlen);
        if dst.is_null() {
            return Str::EMPTY;
        }
        if vlen > 0 {
            unsafe { core::ptr::copy_nonoverlapping(val.cast::<u8>(), dst, vlen) };
        }
        Str { ptr: dst, len: vlen }
    }

    /// ENVIRON "NAME=VALUE" (or "NAME=" to remove): update the environment.
    fn _rt_environ_set(p: *const u8, len: i64) {
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let Some(eq) = bytes.iter().position(|&b| b == b'=') else {
            raise(&error::_err_domain[..], 0);
            return;
        };
        if eq == 0 || bytes.len() >= PATH_CAP || bytes.contains(&0) {
            raise(&error::_err_domain[..], 0);
            return;
        }
        let mut full = [0u8; PATH_CAP];
        full[..bytes.len()].copy_from_slice(bytes);
        full[bytes.len()] = 0;

        let mut key = [0u8; PATH_CAP];
        key[..eq].copy_from_slice(&bytes[..eq]);
        key[eq] = 0;

        let vbytes = &bytes[eq + 1..];
        let mut val = [0u8; PATH_CAP];
        val[..vbytes.len()].copy_from_slice(vbytes);
        val[vbytes.len()] = 0;

        let ok = unsafe {
            sys::putenv_kv(
                key.as_ptr().cast(),
                val.as_ptr().cast(),
                vbytes.is_empty(),
                full.as_ptr().cast(),
            )
        };
        if !ok {
            raise(&error::_err_domain[..], 0);
        }
    }

    /// SHELL [cmd$]: flush output streams and run a shell command.
    fn _rt_shell(p: *const u8, len: i64) {
        sys::flush_all();
        let bytes = unsafe { Str { ptr: p, len: len.max(0) as usize }.bytes() };
        let mut buf = [0u8; PATH_CAP];
        let cmd = if bytes.is_empty() {
            sys::default_shell()
        } else {
            let Some(c) = to_cstr(bytes, &mut buf, false) else {
                raise(&error::_err_domain[..], 0);
                return;
            };
            c
        };
        if unsafe { sys::system(cmd) } == -1 {
            raise(&error::_err_domain[..], 0);
        }
    }

    /// SLEEP [secs]: pause for `secs` whole seconds, or wait for input when 0.
    fn _rt_sleep(secs: i64) {
        sys::flush_all();
        if secs < 0 {
            raise(&error::_err_domain[..], 0);
            return;
        }
        if secs == 0 {
            // Consume through newline (or EOF) so the pause does not leave a
            // partial line or trailing newline for a subsequent INPUT.
            loop {
                let c = unsafe { sys::fgetc(sys::stdin()) };
                if c < 0 || c == i32::from(b'\n') {
                    break;
                }
            }
        } else {
            sys::sleep_secs(secs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_joins_argv_after_prog_name() {
        let a0 = c"prog".as_ptr();
        let a1 = c"Alpha".as_ptr();
        let a2 = c"--flag".as_ptr();
        let a3 = c"42".as_ptr();
        let argv = [a0, a1, a2, a3];
        unsafe { _rt_set_args(argv.len() as i64, argv.as_ptr() as i64) };
        let s = unsafe { _rt_command() };
        let got = unsafe { core::slice::from_raw_parts(s.ptr, s.len) }.to_vec();
        unsafe { sys::free(s.ptr.cast_mut().cast()) };
        assert_eq!(got, b"Alpha --flag 42");
        unsafe { _rt_set_args(0, 0) };
    }

    #[test]
    fn environ_set_get_and_unset_round_trip() {
        let spec = b"XBASIC64_RT_TEST=hello_world";
        let key = b"XBASIC64_RT_TEST";
        unsafe { _rt_environ_set(spec.as_ptr(), spec.len() as i64) };
        let got = unsafe { _rt_environ_get(key.as_ptr(), key.len() as i64) };
        let bytes = unsafe { core::slice::from_raw_parts(got.ptr, got.len) }.to_vec();
        unsafe { sys::free(got.ptr.cast_mut().cast()) };
        assert_eq!(bytes, b"hello_world");

        let unset = b"XBASIC64_RT_TEST=";
        unsafe { _rt_environ_set(unset.as_ptr(), unset.len() as i64) };
        let got2 = unsafe { _rt_environ_get(key.as_ptr(), key.len() as i64) };
        let len2 = got2.len;
        unsafe { sys::free(got2.ptr.cast_mut().cast()) };
        assert_eq!(len2, 0);
    }

    #[test]
    fn mkdir_kill_name_rmdir_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        let sub_s = sub.to_str().unwrap();
        unsafe { _rt_mkdir(sub_s.as_ptr(), sub_s.len() as i64) };
        assert!(sub.is_dir());

        let f1 = sub.join("a.txt");
        let f2 = sub.join("b.txt");
        std::fs::write(&f1, b"hi").unwrap();
        let f1s = f1.to_str().unwrap();
        let f2s = f2.to_str().unwrap();
        unsafe {
            _rt_name(
                f1s.as_ptr(),
                f1s.len() as i64,
                f2s.as_ptr(),
                f2s.len() as i64,
            )
        };
        assert!(!f1.exists() && f2.exists());

        unsafe { _rt_kill(f2s.as_ptr(), f2s.len() as i64) };
        assert!(!f2.exists());

        unsafe { _rt_rmdir(sub_s.as_ptr(), sub_s.len() as i64) };
        assert!(!sub.exists());
    }
}
