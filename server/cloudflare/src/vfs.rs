// SPDX-License-Identifier: MIT
//! Single-thread VFS over private host overlays. SQLite MEMORY journals are
//! private to an instance; only the object's atomic publisher makes files live.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::files::File;
use rusqlite::ffi::*;
use std::{
    ffi::{CStr, c_char, c_void},
    ptr,
};
#[repr(C)]
struct Handle {
    base: sqlite3_file,
    file: *mut File,
}
unsafe fn file<'a>(f: *mut sqlite3_file) -> &'a File {
    &*(*(f.cast::<Handle>())).file
}
unsafe extern "C" fn close(f: *mut sqlite3_file) -> i32 {
    let h = &mut *f.cast::<Handle>();
    if !h.file.is_null() {
        drop(Box::from_raw(h.file));
        h.file = ptr::null_mut();
    }
    if !h.base.pMethods.is_null() {
        drop(Box::from_raw(h.base.pMethods.cast_mut()));
        h.base.pMethods = ptr::null();
    }
    SQLITE_OK
}
unsafe extern "C" fn read(f: *mut sqlite3_file, p: *mut c_void, n: i32, off: i64) -> i32 {
    if n < 0 || off < 0 {
        return SQLITE_IOERR_READ;
    }
    let Ok(len) = file(f).len() else {
        return SQLITE_IOERR_FSTAT;
    };
    let count = len.saturating_sub(off as u64).min(n as u64) as usize;
    // At/beyond EOF the host must not receive an out-of-range empty read.
    if count > 0
        && file(f)
            .read_at(off as u64, std::slice::from_raw_parts_mut(p.cast(), count))
            .is_err()
    {
        return SQLITE_IOERR_READ;
    }
    if count == n as usize {
        SQLITE_OK
    } else {
        ptr::write_bytes(p.cast::<u8>().add(count), 0, n as usize - count);
        SQLITE_IOERR_SHORT_READ
    }
}
unsafe extern "C" fn write(f: *mut sqlite3_file, p: *const c_void, n: i32, off: i64) -> i32 {
    if off < 0
        || n < 0
        || (off as u64)
            .checked_add(n as u64)
            .is_none_or(|v| v > crate::COLLECTION_LIMIT)
    {
        return SQLITE_FULL;
    }
    match file(f).write_at(off as u64, std::slice::from_raw_parts(p.cast(), n as usize)) {
        Ok(()) => SQLITE_OK,
        Err(_) => SQLITE_FULL,
    }
}
unsafe extern "C" fn truncate(f: *mut sqlite3_file, len: i64) -> i32 {
    if !(0..=crate::COLLECTION_LIMIT as i64).contains(&len) {
        return SQLITE_FULL;
    }
    match file(f).truncate(len as u32) {
        Ok(()) => SQLITE_OK,
        Err(_) => SQLITE_IOERR_TRUNCATE,
    }
}
unsafe extern "C" fn size(f: *mut sqlite3_file, p: *mut i64) -> i32 {
    match file(f).len() {
        Ok(n) => {
            *p = n as i64;
            SQLITE_OK
        }
        Err(_) => SQLITE_IOERR_FSTAT,
    }
}
unsafe extern "C" fn okay(_: *mut sqlite3_file) -> i32 {
    SQLITE_OK
}
unsafe extern "C" fn lock(_: *mut sqlite3_file, _: i32) -> i32 {
    SQLITE_OK
}
unsafe extern "C" fn reserved(_: *mut sqlite3_file, p: *mut i32) -> i32 {
    *p = 0;
    SQLITE_OK
}
unsafe extern "C" fn control(_: *mut sqlite3_file, _: i32, _: *mut c_void) -> i32 {
    SQLITE_NOTFOUND
}
unsafe extern "C" fn sector(_: *mut sqlite3_file) -> i32 {
    4096
}
unsafe extern "C" fn open(
    _: *mut sqlite3_vfs,
    name: sqlite3_filename,
    f: *mut sqlite3_file,
    flags: i32,
    out: *mut i32,
) -> i32 {
    (*f).pMethods = ptr::null();
    if name.is_null() || flags & SQLITE_OPEN_MAIN_DB == 0 {
        return SQLITE_CANTOPEN;
    }
    let Ok(name) = CStr::from_ptr(name).to_str() else {
        return SQLITE_CANTOPEN;
    };
    if name != "metadata" && !name.starts_with("collection-") {
        return SQLITE_CANTOPEN;
    }
    let Ok(file) = File::open(name) else {
        return SQLITE_CANTOPEN;
    };
    let mut methods: sqlite3_io_methods = std::mem::zeroed();
    methods.iVersion = 1;
    methods.xClose = Some(close);
    methods.xRead = Some(read);
    methods.xWrite = Some(write);
    methods.xTruncate = Some(truncate);
    methods.xSync = Some(lock);
    methods.xFileSize = Some(size);
    methods.xLock = Some(lock);
    methods.xUnlock = Some(lock);
    methods.xCheckReservedLock = Some(reserved);
    methods.xFileControl = Some(control);
    methods.xSectorSize = Some(sector);
    methods.xDeviceCharacteristics = Some(okay);
    ptr::write(
        f.cast::<Handle>(),
        Handle {
            base: sqlite3_file {
                pMethods: Box::into_raw(Box::new(methods)),
            },
            file: Box::into_raw(Box::new(file)),
        },
    );
    if !out.is_null() {
        *out = flags;
    }
    SQLITE_OK
}
unsafe extern "C" fn access(
    _: *mut sqlite3_vfs,
    name: *const c_char,
    _: i32,
    out: *mut i32,
) -> i32 {
    *out = if name.is_null() {
        0
    } else {
        CStr::from_ptr(name)
            .to_str()
            .ok()
            .and_then(|n| File::open(n).ok())
            .is_some() as i32
    };
    SQLITE_OK
}
unsafe extern "C" fn delete(_: *mut sqlite3_vfs, _: *const c_char, _: i32) -> i32 {
    SQLITE_IOERR_DELETE
}
unsafe extern "C" fn fullpath(
    _: *mut sqlite3_vfs,
    name: *const c_char,
    n: i32,
    out: *mut c_char,
) -> i32 {
    if name.is_null() || n <= 0 {
        return SQLITE_CANTOPEN;
    }
    let bytes = CStr::from_ptr(name).to_bytes_with_nul();
    if bytes.len() > n as usize {
        return SQLITE_CANTOPEN;
    }
    ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, bytes.len());
    SQLITE_OK
}
pub(crate) unsafe fn install() -> crate::Result<()> {
    let rc = sqlite3_initialize();
    if rc != SQLITE_OK {
        return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rc), None).into());
    }
    let original = sqlite3_vfs_find(ptr::null());
    if original.is_null() {
        return Err(crate::Error::new("storage_unavailable"));
    }
    let mut vfs: sqlite3_vfs = ptr::read(original);
    vfs.zName = c"meguri-blocks".as_ptr();
    vfs.pNext = ptr::null_mut();
    vfs.szOsFile = std::mem::size_of::<Handle>() as i32;
    vfs.xOpen = Some(open);
    vfs.xAccess = Some(access);
    vfs.xDelete = Some(delete);
    vfs.xFullPathname = Some(fullpath);
    let rc = sqlite3_vfs_register(Box::into_raw(Box::new(vfs)), 1);
    if rc != SQLITE_OK {
        return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rc), None).into());
    }
    Ok(())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_sqlite_wasm_host_epoch_timestamp_in_ms(p: *mut i64) -> i32 {
    *p = crate::files::now();
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_sqlite_wasm_host_fill_entropy(p: *mut u8, n: usize) -> i32 {
    let out = std::slice::from_raw_parts_mut(p, n);
    for block in out.chunks_mut(32) {
        block.copy_from_slice(&crate::files::random::<32>()[..block.len()]);
    }
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_sqlite_wasm_host_random(p: *mut u8, n: usize) -> usize {
    rust_sqlite_wasm_host_fill_entropy(p, n);
    n
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_sqlite_wasm_host_sleep(_: u64, _: u32) {}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_sqlite_wasm_host_localtime(_: i64, _: *mut i32) -> i32 {
    1
}
