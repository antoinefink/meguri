// SPDX-License-Identifier: MIT
//! Compiled only for the offline diagnostic Wasm, never the production module.
//! Do not format error values: SQLite/IO/JSON errors may contain private bytes.
use std::panic::Location;

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    fn debug_site(ptr: *const u8, len: usize);
}

fn emit(message: String) {
    unsafe { debug_site(message.as_ptr(), message.len()) }
}

pub(crate) fn install() {
    // One instance, one thread; do not retain or print panic payloads.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            if let Some(site) = info.location() {
                emit(format!(
                    "panic file={}:{}:{}",
                    site.file(),
                    site.line(),
                    site.column()
                ));
            } else {
                emit("panic location=unknown".into());
            }
        }))
    });
}

#[track_caller]
pub(crate) fn sqlite(error: &rusqlite::Error) {
    use rusqlite::Error::*;
    let site = Location::caller();
    let (kind, extended) = match error {
        SqliteFailure(code, _) => ("sqlite_failure", code.extended_code),
        SqlInputError { error: code, .. } => ("sql_input_error", code.extended_code),
        QueryReturnedNoRows => ("query_returned_no_rows", 0),
        InvalidColumnType(..) => ("invalid_column_type", 0),
        InvalidColumnIndex(..) => ("invalid_column_index", 0),
        InvalidColumnName(..) => ("invalid_column_name", 0),
        InvalidParameterName(..) => ("invalid_parameter_name", 0),
        InvalidParameterCount(..) => ("invalid_parameter_count", 0),
        IntegralValueOutOfRange(..) => ("integral_value_out_of_range", 0),
        FromSqlConversionFailure(..) => ("from_sql_conversion_failure", 0),
        ToSqlConversionFailure(..) => ("to_sql_conversion_failure", 0),
        ExecuteReturnedResults => ("execute_returned_results", 0),
        InvalidQuery => ("invalid_query", 0),
        _ => ("other", 0),
    };
    emit(format!(
        "sqlite site={}:{} kind={kind} extended={extended}",
        site.line(),
        site.column()
    ));
}

#[track_caller]
pub(crate) fn io(error: &std::io::Error) {
    let site = Location::caller();
    // ErrorKind is a standard enum, not the inner Display/Debug payload.
    emit(format!(
        "io site={}:{} kind={:?} os={}",
        site.line(),
        site.column(),
        error.kind(),
        error.raw_os_error().unwrap_or(0)
    ));
}

#[track_caller]
pub(crate) fn json(error: &serde_json::Error) {
    let site = Location::caller();
    emit(format!(
        "json site={}:{} kind={:?}",
        site.line(),
        site.column(),
        error.classify()
    ));
}

pub(crate) fn failure(command: u32, error: &crate::Error) {
    emit(format!(
        "opcode={command} status={} code={}",
        error.status(),
        error.code
    ));
}
