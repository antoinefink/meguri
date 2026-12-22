// SPDX-License-Identifier: MIT
//! Byte-only ABI. u64/i64 exports use Wasm BigInt; protocol bytes never enter a
//! JavaScript JSON decoder. Only bounded control strings use UTF-8 conversion.
use crate::{
    Error, Result,
    engine::{Engine, Output},
    files,
};
use std::cell::RefCell;
struct State {
    engine: Engine,
    operator: crate::operator::Session,
    input: Vec<u8>,
    output: Vec<u8>,
    file: Vec<u8>,
    original: u64,
    kind: u32,
    status: u32,
    installed: bool,
    headers: Vec<u8>,
    failed: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            engine: Engine::default(),
            operator: crate::operator::Session::default(),
            input: Vec::new(),
            output: Vec::new(),
            file: Vec::new(),
            original: 0,
            kind: 0,
            status: 200,
            installed: false,
            headers: Vec::new(),
            failed: false,
        }
    }
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
fn fields(input: &[u8]) -> Result<Vec<&str>> {
    let mut at = 0;
    let mut result = Vec::new();
    while at < input.len() {
        if result.len() == 6 || input.len() - at < 4 {
            return Err(crate::invalid());
        }
        let len = u32::from_le_bytes(input[at..at + 4].try_into().map_err(|_| crate::invalid())?)
            as usize;
        at += 4;
        let end = at
            .checked_add(len)
            .filter(|n| *n <= input.len())
            .ok_or_else(crate::invalid)?;
        result.push(std::str::from_utf8(&input[at..end]).map_err(|_| crate::invalid())?);
        at = end;
    }
    Ok(result)
}
#[unsafe(no_mangle)]
pub extern "C" fn input(n: usize) -> *mut u8 {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if n > 16 * 1024 {
            return std::ptr::null_mut();
        }
        s.input.resize(n, 0);
        s.input.as_mut_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    STATE.with(|s| s.borrow().output.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn output_len() -> usize {
    STATE.with(|s| s.borrow().output.len())
}
#[unsafe(no_mangle)]
pub extern "C" fn file() -> *const u8 {
    STATE.with(|s| s.borrow().file.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn file_len() -> usize {
    STATE.with(|s| s.borrow().file.len())
}
#[unsafe(no_mangle)]
pub extern "C" fn identity() -> *const u8 {
    STATE.with(|s| s.borrow().engine.identity.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn identity_len() -> usize {
    STATE.with(|s| s.borrow().engine.identity.len())
}
#[unsafe(no_mangle)]
pub extern "C" fn original_size() -> u64 {
    STATE.with(|s| s.borrow().original)
}
#[unsafe(no_mangle)]
pub extern "C" fn kind() -> u32 {
    STATE.with(|s| s.borrow().kind)
}
#[unsafe(no_mangle)]
pub extern "C" fn headers() -> *const u8 {
    STATE.with(|s| s.borrow().headers.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn headers_len() -> usize {
    STATE.with(|s| s.borrow().headers.len())
}
#[unsafe(no_mangle)]
pub extern "C" fn failed() -> u32 {
    STATE.with(|s| s.borrow().failed as u32)
}
#[unsafe(no_mangle)]
pub extern "C" fn active() -> u32 {
    STATE.with(|s| s.borrow().engine.round.is_some() as u32)
}
#[unsafe(no_mangle)]
pub extern "C" fn op(command: u32) -> u32 {
    #[cfg(feature = "runtime-diagnostics")]
    crate::diagnostics::install();
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.output.clear();
        s.file.clear();
        s.original = 0;
        s.kind = 0;
        s.status = 200;
        s.headers.clear();
        s.failed = false;
        let bytes = std::mem::take(&mut s.input);
        let result = (|| -> Result<Output> {
            if !s.installed {
                unsafe { crate::vfs::install()? };
                s.installed = true;
            }
            let f = fields(&bytes)?;
            match (command, f.as_slice()) {
                (42, []) => {
                    let State {
                        engine, operator, ..
                    } = &mut *s;
                    operator.initialize(engine)
                }
                (40, [envelope]) => {
                    let State {
                        engine, operator, ..
                    } = &mut *s;
                    operator.prepare(engine, envelope)
                }
                (41, []) => {
                    let State {
                        engine, operator, ..
                    } = &mut *s;
                    operator.finish(engine)
                }
                (0, []) => {
                    s.engine.maintenance()?;
                    Ok(Output::Bytes(b"{\"ok\":true}".to_vec(), 11))
                }
                (1, [path, header]) => s.engine.admit(path, header),
                (1, [path, header, client]) => s.engine.admit_client(path, header, client),
                (2, [stage, header, setup]) => s.engine.execute(stage, header, setup),
                (3, []) => s.engine.complete(),
                (7, [stage, header]) => s.engine.renew(stage, header),
                (8, [stage]) => s.engine.cancel(stage),
                (9, []) => {
                    s.engine.round.take();
                    Ok(Output::Bytes(Vec::new(), 0))
                }
                (4, [name]) => {
                    files::File::open(name)?.retire()?;
                    Ok(Output::Bytes(Vec::new(), 0))
                }
                (5, [path]) => {
                    let valid = path
                        .strip_prefix("/sync/")
                        .is_some_and(|p| crate::engine::SYNC.contains(&p))
                        || path
                            .strip_prefix("/msync/")
                            .is_some_and(|p| crate::engine::MEDIA.contains(&p));
                    if !valid {
                        return Err(Error::new("route_not_found"));
                    }
                    Ok(Output::Bytes(Vec::new(), 0))
                }
                (10, [request, stage, setup, enabled, busy]) => {
                    s.engine.service(request, stage, setup, enabled, busy)
                }
                (11, []) => s.engine.service_finish(),
                (12, [setup, enabled]) => s.engine.configure(setup, enabled),
                (13, [after, busy]) => s.engine.service_maintenance(after, busy),
                (14, []) => s.engine.deletions(""),
                (14, [id]) => s.engine.deletions(id),
                (15, [stage, header]) => s.engine.native_snapshot(stage, header),
                (17, [request, stage]) => s.engine.service_renew(request, stage),
                (20, []) => s.engine.cancel_proofs(),
                (21, []) => s.engine.fence_round(),
                (22, []) => s.engine.discard_transfers(),
                (18, [after]) => s.engine.orphan(after),
                (19, []) => s.engine.admission_state(),
                (16, [request]) => s.engine.service_admit(request),
                _ => Err(crate::invalid()),
            }
        })();
        match result {
            Ok(Output::Bytes(bytes, n)) => {
                s.output = bytes;
                s.original = n;
            }
            Ok(Output::RolledBackBytes(bytes, n)) => {
                s.output = bytes;
                s.original = n;
                s.failed = true;
            }
            Ok(Output::File(f, n)) => {
                s.file = f.name.into_bytes();
                s.original = n;
                s.kind = 1;
            }
            Ok(Output::Stage(name)) => {
                s.file = name.into_bytes();
                s.kind = 2;
            }
            Ok(Output::Pending) => {
                s.kind = 3;
            }
            Ok(Output::Web(r, file, failed)) => {
                s.status = u32::from(r.status);
                s.output = r.body;
                s.failed = failed;
                s.headers = serde_json::to_vec(&r.headers).unwrap_or_default();
                if let Some(f) = file {
                    s.original = f.len().unwrap_or(0);
                    s.file = f.name.into_bytes();
                    s.kind = 1;
                }
            }
            Err(e) => {
                s.failed = true;
                s.status = u32::from(e.status());
                s.output = e.code.as_bytes().to_vec();
            }
        }
        s.status
    })
}
