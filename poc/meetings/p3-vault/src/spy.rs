//! A pass-through SQLite VFS that records every file SQLite opens or deletes,
//! with its open flags. SQLite unlinks temporary files right after it opens
//! them, so a later search of the disk cannot see them; this log can.

use rusqlite::ffi;
use std::ffi::{c_char, c_int, CStr};
use std::sync::{Mutex, Once};

static INSTALL: Once = Once::new();
static LOG: Mutex<Vec<(String, c_int)>> = Mutex::new(Vec::new());
static mut ORIG: *mut ffi::sqlite3_vfs = std::ptr::null_mut();
static mut SPY: std::mem::MaybeUninit<ffi::sqlite3_vfs> = std::mem::MaybeUninit::uninit();

const TEMP_FLAGS: c_int = ffi::SQLITE_OPEN_TEMP_DB
    | ffi::SQLITE_OPEN_TEMP_JOURNAL
    | ffi::SQLITE_OPEN_TRANSIENT_DB
    | ffi::SQLITE_OPEN_SUBJOURNAL
    | ffi::SQLITE_OPEN_SUPER_JOURNAL
    | ffi::SQLITE_OPEN_DELETEONCLOSE;

unsafe extern "C" fn x_open(
    _vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    let shown = if name.is_null() {
        "<anonymous temp file>".to_string()
    } else {
        CStr::from_ptr(name).to_string_lossy().into_owned()
    };
    LOG.lock().unwrap().push((shown, flags));
    let orig = ORIG;
    ((*orig).xOpen.unwrap())(orig, name, file, flags, out)
}

unsafe extern "C" fn x_delete(_vfs: *mut ffi::sqlite3_vfs, name: *const c_char, sync: c_int) -> c_int {
    let shown = CStr::from_ptr(name).to_string_lossy().into_owned();
    LOG.lock().unwrap().push((format!("delete {shown}"), 0));
    let orig = ORIG;
    ((*orig).xDelete.unwrap())(orig, name, sync)
}

/// Make the spy the default VFS. Call before the first connection opens.
pub fn install() {
    INSTALL.call_once(|| unsafe {
        let orig = ffi::sqlite3_vfs_find(std::ptr::null());
        assert!(!orig.is_null(), "no default VFS");
        ORIG = orig;
        let mut spy: ffi::sqlite3_vfs = std::ptr::read(orig);
        spy.zName = c"p3spy".as_ptr();
        spy.pNext = std::ptr::null_mut();
        spy.xOpen = Some(x_open);
        spy.xDelete = Some(x_delete);
        let slot = std::ptr::addr_of_mut!(SPY);
        (*slot).write(spy);
        let rc = ffi::sqlite3_vfs_register((*slot).as_mut_ptr(), 1);
        assert_eq!(rc, ffi::SQLITE_OK, "register spy VFS");
    });
}

pub fn take() -> Vec<(String, c_int)> {
    std::mem::take(&mut *LOG.lock().unwrap())
}

pub fn is_temp(flags: c_int) -> bool {
    flags & TEMP_FLAGS != 0
}

pub fn describe(flags: c_int) -> String {
    let names = [
        (ffi::SQLITE_OPEN_MAIN_DB, "main-db"),
        (ffi::SQLITE_OPEN_MAIN_JOURNAL, "main-journal"),
        (ffi::SQLITE_OPEN_WAL, "wal"),
        (ffi::SQLITE_OPEN_TEMP_DB, "temp-db"),
        (ffi::SQLITE_OPEN_TEMP_JOURNAL, "temp-journal"),
        (ffi::SQLITE_OPEN_TRANSIENT_DB, "transient-db"),
        (ffi::SQLITE_OPEN_SUBJOURNAL, "subjournal"),
        (ffi::SQLITE_OPEN_SUPER_JOURNAL, "super-journal"),
        (ffi::SQLITE_OPEN_DELETEONCLOSE, "delete-on-close"),
    ];
    let parts: Vec<&str> = names.iter().filter(|(f, _)| flags & f != 0).map(|(_, n)| *n).collect();
    if parts.is_empty() {
        "other".into()
    } else {
        parts.join("|")
    }
}
