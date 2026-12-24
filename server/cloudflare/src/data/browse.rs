// SPDX-License-Identifier: MIT
//! Browser adapter; every collection rule comes from the shared MCP backend.
use super::*;
use crate::collection::mcp::{self, Backend, Context, browse};
use std::path::Path;

struct Access<'a> {
    c: &'a Connection,
    a: &'a Authority,
    context: Context,
    write: bool,
}
impl mcp::Authority for Access<'_> {
    type Guard = ();
    fn context(&self) -> &Context {
        &self.context
    }
    fn admit(&self, write: bool) -> Result<()> {
        if write != self.write {
            return Err(unavailable());
        }
        fence(self.c, self.a, true)
    }
    fn recheck(&self, _: &()) -> Result<()> {
        fence(self.c, self.a, true)
    }
}
fn browser_error(e: Error) -> Error {
    Error::new(match e.code {
        "invalid_input" => "invalid_request",
        "not_found" => "route_not_found",
        "conflict" => "browse_conflict",
        "result_too_large" => "request_too_large",
        "unsupported_collection" => "storage_unavailable",
        code => code,
    })
}
pub(super) fn handle(
    c: &Connection,
    a: &Authority,
    op: &str,
    body: &[u8],
    now: i64,
) -> Result<Value> {
    let write = matches!(op, "create" | "edit" | "delete" | "suspend");
    let backend = super::backend(c)?;
    let access = Access {
        c,
        a,
        write,
        context: Context {
            account: a.id.clone(),
            publication: format!("{}:{}", a.generation, a.epoch),
        },
    };
    fence(c, a, true)?;
    if write {
        snapshot(c, a, now)?;
    }
    // Writes use an unpublished copy: the inner SQLite COMMIT is still private
    // until the outer host transaction publishes the new file and pointer.
    let file = if write {
        File::open(&a.current)?.copy()?
    } else {
        File::open(&a.current)?
    };
    let path = Path::new(&file.name);
    let runtime = Runtime::new(now);
    let result = (|| -> Result<Value> {
        Ok(match op {
            "catalog" => {
                let mut value = serde_json::to_value(backend.browse_catalog(
                    path,
                    &access,
                    Backend::parse(body)?,
                )?)?;
                value.as_object_mut().ok_or_else(unavailable)?.insert(
                    "generation".into(),
                    backend.browse_generation(&access)?.into(),
                );
                value
            }
            "page" => {
                serde_json::to_value(backend.browse_page(path, &access, Backend::parse(body)?)?)?
            }
            "detail" => serde_json::to_value(backend.browse_detail(
                path,
                &access,
                Backend::parse(body)?,
            )?)?,
            "create" => {
                let input: browse::Create = Backend::parse(body)?;
                backend.check_browse_generation(&access, &input.generation)?;
                serde_json::to_value(backend.create_note(
                    path,
                    &access,
                    mcp::CreateInput {
                        deck_id: input.deck_id,
                        note_type_id: input.note_type_id,
                        fields: input.fields,
                        tags: input.tags,
                    },
                    &runtime,
                )?)?
            }
            "edit" => serde_json::to_value(backend.edit_note(
                path,
                &access,
                Backend::parse(body)?,
                &runtime,
            )?)?,
            "suspend" => serde_json::to_value(backend.browse_suspend(
                path,
                &access,
                Backend::parse(body)?,
                &runtime,
            )?)?,
            "delete" => {
                backend.browse_delete(path, &access, Backend::parse(body)?, &runtime)?;
                json!({})
            }
            _ => return Err(Error::new("route_not_found")),
        })
    })()
    .map_err(browser_error)?;
    if write {
        fence(c, a, true)?;
        let next = a.revision.checked_add(1).ok_or_else(unavailable)?;
        crate::web::register_file(c, &a.id, &file.name)?;
        file.publish()?;
        if c.execute("UPDATE accounts SET current=?1,revision=?2 WHERE id=?3 AND generation=?4 AND epoch=?5 AND current=?6 AND revision=?7",
            params![file.name,next,a.id,a.generation,a.epoch,a.current,a.revision])?!=1 {return Err(busy());}
        File::open(&a.current)?.retire()?;
    }
    let mut result = result;
    result
        .as_object_mut()
        .ok_or_else(unavailable)?
        .insert("account_id".into(), a.id.clone().into());
    Ok(result)
}
