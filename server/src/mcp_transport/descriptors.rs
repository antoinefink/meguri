// SPDX-License-Identifier: MIT
//! Independently authored from specs/servers/meguri-collection-mcp.md M4–M6.
use serde_json::{Value, json};
use std::sync::LazyLock;

static READ_DESCRIPTORS: LazyLock<Vec<(&'static str, &'static str, Value)>> =
    LazyLock::new(crate::collection::mcp::Backend::read_descriptors);
static DESCRIPTORS: LazyLock<Vec<Value>> = LazyLock::new(build_descriptors);

pub const READ_SCOPE: &str = "collection:read";
pub const WRITE_SCOPE: &str = "collection:write";
pub const MAX_PAGE_ITEMS: usize = 50;
pub const MAX_FIELDS: usize = 128;
pub const MAX_TAGS: usize = 128;
pub const MAX_STRING_BYTES: usize = 64 * 1024;
pub const MAX_FILTER_BYTES: usize = 4096;
pub const MAX_HANDLE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Manage,
}
impl Access {
    pub fn permits(self, write: bool, manage: bool) -> bool {
        match self { Self::Read => true, Self::Write => write, Self::Manage => write && manage }
    }
    pub fn scope(self) -> &'static str {
        match self {
            Self::Read => READ_SCOPE,
            Self::Write | Self::Manage => "collection:read collection:write",
        }
    }
    pub fn scopes(self) -> &'static [&'static str] {
        match self {
            Self::Read => &[READ_SCOPE],
            Self::Write | Self::Manage => &[READ_SCOPE, WRITE_SCOPE],
        }
    }
}

impl From<bool> for Access {
    fn from(write: bool) -> Self { if write { Self::Write } else { Self::Read } }
}

pub fn access(name: &str) -> Option<Access> {
    #[cfg(meguri_native_server)]
    if crate::collection::mcp::management::known(name) { return Some(Access::Manage); }
    #[cfg(meguri_native_server)]
    if matches!(name,"download_notes"|"send_feedback") {return Some(Access::Read);}
    #[cfg(meguri_native_server)]
    if name=="store_media" {return Some(Access::Manage);}
    #[cfg(meguri_native_server)]
    if name=="submit_reviews" {return Some(Access::Write);}
    match name {
        "download_collection" | "search_notes" | "list_decks_and_note_types" => Some(Access::Read),
        "create_note" | "edit_note" | "prepare_media_upload" => Some(Access::Write),
        _ if READ_DESCRIPTORS.iter().any(|(n,_,_)|*n==name) => Some(Access::Read),
        _ => None,
    }
}

fn id() -> Value {
    // The numeric upper bound is checked again by typed input validation.
    json!({"type":"string", "pattern":"^[1-9][0-9]{0,18}$", "maxLength":19,
        "description":"Positive decimal ID, at most 9223372036854775807."})
}
fn text(max: usize) -> Value {
    json!({"type":"string", "maxLength":max})
}
fn time(description: &str) -> Value {
    json!({"type":"string", "format":"date-time", "maxLength":64,
        "description":format!("{description} RFC 3339 with seconds and an offset, such as 2026-12-14T00:00:00+01:00.")})
}
fn fields() -> Value {
    json!({"type":"object", "maxProperties":MAX_FIELDS,
        "propertyNames":{"type":"string", "minLength":1, "maxLength":MAX_FILTER_BYTES},
        "additionalProperties":text(MAX_STRING_BYTES)})
}
fn tags() -> Value {
    json!({"type":"array", "maxItems":MAX_TAGS,
        "items":{"type":"string", "minLength":1, "maxLength":MAX_FILTER_BYTES}})
}
fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object", "properties":properties,
        "required":required, "additionalProperties":false})
}
fn paging(properties: &mut Value) {
    properties["limit"] = json!({"type":"integer", "minimum":1,
        "maximum":MAX_PAGE_ITEMS, "default":20});
    properties["cursor"] = text(MAX_HANDLE_BYTES);
}
fn descriptor(name: &str, description: &str, schema: Value, access: Access) -> Value {
    let security = json!([{"type":"oauth2", "scopes":access.scopes()}]);
    json!({
        "name":name, "description":description, "inputSchema":schema,
        "securitySchemes":security,
        "_meta":{"securitySchemes":security},
        "annotations":{
            "readOnlyHint":access == Access::Read,
            "destructiveHint":name == "edit_note",
            "idempotentHint":access == Access::Read && !matches!(name,"download_collection"|"download_notes"),
            "openWorldHint":false
        }
    })
}

/// The complete wire descriptors, including older clients' metadata mirror.
/// Length schemas count Unicode characters; admission additionally caps UTF-8 bytes.
pub fn descriptors() -> Vec<Value> {
    DESCRIPTORS.clone()
}
/// Closed alternatives must accept the argument too, or clients that validate
/// against the published schema refuse it.
#[cfg(meguri_native_server)]
fn add_purpose(schema: &mut Value, root: bool) {
    if root || schema["additionalProperties"]==false {
        let previous=schema["properties"].as_object_mut().expect("tool properties")
            .insert(super::activity::PURPOSE.into(),if root {super::activity::purpose_schema()} else {json!({"type":"string"})});
        assert!(previous.is_none(),"purpose is reserved for every tool");
        if let Some(max)=schema["maxProperties"].as_u64() {schema["maxProperties"]=json!(max+1);}
    }
    for key in ["oneOf","anyOf","allOf"] {
        for branch in schema.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {add_purpose(branch,false);}
    }
}
/// The catalog's own copy of a published tool name, never the request's.
#[cfg(meguri_native_server)]
pub(super) fn published_name(name: &str) -> Option<&'static str> {
    DESCRIPTORS.iter().find_map(|tool| tool["name"].as_str().filter(|n| *n == name))
}
pub(crate) fn simple_note_schema() -> Value {
    let mut search = json!({"query":text(MAX_FILTER_BYTES), "deck_id":id(),
        "tag":text(MAX_FILTER_BYTES), "note_id":id(), "note_type_id":id(),
        "added_since":time("Notes added at or after this time."), "added_before":time("Notes added before this time."),
        "edited_since":time("Notes last edited at or after this time."), "edited_before":time("Notes last edited before this time."),
        "order":{"type":"string","enum":["oldest_first","newest_first"],"default":"oldest_first"}});
    paging(&mut search);
    object(search, &[])
}
fn build_descriptors() -> Vec<Value> {
    let mut catalog = json!({"kind":{"type":"string",
        "enum":["all","deck","note_type"], "default":"all"}});
    paging(&mut catalog);
    let mut create = object(json!({"deck_id":id(), "note_type_id":id(),
        "fields":fields(), "tags":tags()}), &["deck_id", "note_type_id", "fields"]);
    let mut edit = object(json!({"note_id":id(), "revision":text(MAX_HANDLE_BYTES),
        "fields":fields(), "add_tags":tags(), "remove_tags":tags()}), &["note_id", "revision"]);
    for schema in [&mut create, &mut edit] {
        schema["properties"]["files"] = json!({"type":"array","maxItems":4,"items":object(json!({
            "download_url":text(4096),"file_id":text(256),"file_name":text(1024),"mime_type":text(256)
        }), &["download_url","file_id"])});
        schema["properties"]["file_fields"] = json!({"type":"array","maxItems":4,"items":text(MAX_FILTER_BYTES)});
        schema["properties"]["uploads"] = json!({"type":"array","maxItems":4,"items":object(json!({
            "upload_id":text(43),"field":text(MAX_FILTER_BYTES)
        }), &["upload_id","field"])});
        schema["dependentRequired"] = json!({"files":["file_fields"],"file_fields":["files"]});
    }
    edit["anyOf"] = json!([{"required":["fields"]}, {"required":["add_tags"]},
        {"required":["remove_tags"]},{"required":["files"]},{"required":["uploads"]}]);
    let mut tools = vec![
        descriptor("download_collection", "Download the full committed SQLite collection as collection.anki2 for machine use. The credential is in text and structured content. GET download_url with one Authorization: Bearer download_token header before expires_at. Keep download_token out of URLs and user-facing chat. No user confirmation, browser or sign-in is needed. The dedicated single-use token lasts up to ten minutes, limited by the original access token expiry. Includes the collection database only. Media and server account metadata are excluded.", object(json!({}), &[]), Access::Read),
        descriptor("search_notes", "For latest cards use get_cards with latest_count:1; for interactive previews use get_cards with actual card_ids. Note IDs are not card IDs; search_cards with note_id resolves them. Use note_id alone for exact note lookup. All paged filters are optional and ANDed; omit them to list all notes. Query matches literal substrings. Added means creation time; edited means last modification. Use RFC 3339 timestamps with offset, e.g. 2026-12-14T00:00:00+01:00; since is inclusive and before exclusive. Compute yesterday in the user's own time zone. Use order newest_first for most recent notes. Results include added_at/edited_at when representable. If scan_incomplete is true, the work budget ended before filling the page; more matches may remain even when notes is empty. Continue from next_cursor as cursor with the same filters, order and limit. scan_incomplete is omitted otherwise. An empty ordinary page is exhausted.", simple_note_schema(), Access::Read),
        descriptor("list_decks_and_note_types", "Read existing decks and note types, including field names in stored order. Pages list decks first, then note types, in increasing ID order within each kind.", object(catalog, &[]), Access::Read),
        descriptor("create_note", if cfg!(meguri_native_server) {"Create a note in an existing normal deck with the named note type. Named fields and optional tags are saved and cards are generated; omitted fields start empty. Changes the synced collection. Attach up to four JPEG, PNG, GIF, WebP, AVIF, HEIC/HEIF, MP3, WAV, FLAC, AAC (ADTS), audio-only M4A, AIFF/AIFC, CAF, Ogg Opus/Vorbis or PDF files (8 MiB each, 16 MiB total). Use files + file_fields first where supported, only for eligible ChatGPT-provided files.oaiusercontent.com files, never public URLs. For local bytes or unavailable direct transfer, use prepare_media_upload, POST bytes as instructed, then use uploads. Meguri appends safe media references. Staged bytes remain reusable with notes until store_media consumes the IDs. SVG is unsupported; convert it to PNG first."} else {"Create a note in an existing normal deck with the named note type. Named fields and optional tags are saved and cards are generated; omitted fields start empty. Changes the synced collection. Attach up to four JPEG, PNG, GIF, WebP, AVIF, HEIC/HEIF, MP3, WAV, FLAC, AAC (ADTS), audio-only M4A, AIFF/AIFC, CAF, Ogg Opus/Vorbis or PDF files (8 MiB each, 16 MiB total). Use files + file_fields first where supported; if direct transfer is unavailable, use prepare_media_upload for each file, POST its bytes as instructed, then use uploads. Meguri appends safe media references."}, create, Access::Write),
        descriptor("edit_note", if cfg!(meguri_native_server) {"Change a note only when its opaque revision still matches. Replace named fields and add or remove named tags, preserving omitted values and existing cards. Changes the synced collection. Attachments append media references, including in an attachment-only edit. Accepts up to four JPEG, PNG, GIF, WebP, AVIF, HEIC/HEIF, MP3, WAV, FLAC, AAC (ADTS), audio-only M4A, AIFF/AIFC, CAF, Ogg Opus/Vorbis or PDF files, 8 MiB each and 16 MiB total. Use files + file_fields first where supported, only for eligible ChatGPT-provided files.oaiusercontent.com files, never public URLs. For local bytes or unavailable direct transfer, use prepare_media_upload, POST bytes as instructed, then use uploads. Staged bytes remain reusable with notes until store_media consumes the IDs. SVG is unsupported; convert it to PNG first."} else {"Change a note only when its opaque revision still matches. Replace named fields and add or remove named tags, preserving omitted values and existing cards. Changes the synced collection. Attachments append media references, including in an attachment-only edit. Use files + file_fields first where supported; if direct transfer is unavailable, use prepare_media_upload for each file, POST its bytes as instructed, then use uploads. Accepts up to four JPEG, PNG, GIF, WebP, AVIF, HEIC/HEIF, MP3, WAV, FLAC, AAC (ADTS), audio-only M4A, AIFF/AIFC, CAF, Ogg Opus/Vorbis or PDF files, 8 MiB each and 16 MiB total."}, edit, Access::Write),
        descriptor("prepare_media_upload", if cfg!(meguri_native_server) {"Use files + file_fields first where supported, only for eligible ChatGPT-provided files.oaiusercontent.com files, never public URLs. For local bytes or unavailable direct transfer, prepare uploads and POST local file bytes to upload_url with exactly one Authorization: Bearer upload_id header and Content-Type: application/octet-stream. Omit count for the unchanged single upload_id result; count 1..100 returns upload_ids even for 1, each credential once in text and once in structured content. POST at most 8 MiB per file, at most four concurrently; global staging is 256 MiB, with 2048 upload slots per account and 4096 globally. Live pending POSTs allow 4096 attempts per IP per 300 seconds. IDs expire in ten minutes. Then call store_media for filenames to use in import_notes, or create_note or edit_note with uploads containing upload_id and field. store_media requires effective management consent; limited legacy writers can prepare and attach, but must reconnect and choose Read + Write to store independently. The same OAuth grant may reuse staged bytes with notes until store_media consumes the IDs. Keep upload IDs out of URLs and chat; do not repeat them in replies. No browser, sign-in or user action is needed for preparation or POST. Preparation and POST do not edit notes. SVG is unsupported; convert to PNG first."} else {"Use files + file_fields first where supported. If direct transfer is unavailable, prepare one upload per local file (up to 8 MiB). The upload_id is in text and structured content. POST local file bytes to upload_url with exactly one Authorization: Bearer upload_id header and Content-Type: application/octet-stream, then call create_note or edit_note with uploads containing upload_id and field before expires_at (ten minutes). The same OAuth grant may reuse staged bytes. Keep upload_id out of URLs and chat. No browser, sign-in or user action is needed. Preparation and POST do not edit a note."}, object(json!({}), &[]), Access::Write),
    ];
    #[cfg(meguri_native_server)]
    {
        for tool in &mut tools {
            match tool["name"].as_str() {
                Some("create_note"|"edit_note") => {
                    tool["inputSchema"]["properties"]["files"]["items"]["properties"]["download_url"]["description"]=
                        json!("Only eligible ChatGPT-provided files.oaiusercontent.com files; never public URLs. For local files use prepare_media_upload and POST bytes. SVG is unsupported; convert to PNG.");
                }
                Some("prepare_media_upload") => {
                    tool["inputSchema"]=object(json!({"count":{"type":"integer","minimum":1,"maximum":100}}),&[]);
                }
                _ => {}
            }
        }
        tools.push(descriptor("store_media", "Requires both collection scopes and effective management consent (current Read + Write). Limited legacy writers must reconnect and choose Read + Write. Store 1..100 distinct canonical upload_ids from prepare_media_upload in input order without changing notes or overwriting media. POST all bytes first: up to 8 MiB each, at most four concurrent POSTs, within the global 256 MiB staging limit and ten-minute expiry. Successful storage consumes the IDs and returns filenames in input order for import_notes; use these exact names in media references. Optional name_stems must match the IDs in length; each is 1..48 lowercase ASCII letters, digits, underscores or hyphens, beginning with a letter or digit. A stem is appended after the digest and before the detected extension. SVG is unsupported; convert to PNG first. Keep upload IDs out of URLs and chat and do not repeat them in replies.",object(json!({
            "upload_ids":{"type":"array","minItems":1,"maxItems":100,"uniqueItems":true,
                "items":{"type":"string","minLength":43,"maxLength":43,"pattern":"^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"}},
            "name_stems":{"type":"array","minItems":1,"maxItems":100,
                "items":{"type":"string","minLength":1,"maxLength":48,"pattern":"^[a-z0-9][a-z0-9_-]{0,47}$"},
                "description":"Exactly one stem per upload ID, in the same order."}
        }),&["upload_ids"]),Access::Manage));
        tools.push(descriptor("download_notes", "Download projected notes as JSONL or CSV using the search_notes expression/deck/type/template/note-ID/numeric/field predicate selector. All supplied filters are ANDed. fields names the returned columns only (omitted fields never export); include_html defaults false, stripping markup and collapsing whitespace while preserving text case; true returns stored HTML. Native read-only; distinct notes, exact frozen revision; 50000 candidate notes, 128 MiB work, 32 MiB file, 60 seconds/300M instructions. Supply format jsonl/csv and fields. No SQLite fallback. CSV quotes all cells and neutralizes spreadsheet formulas. Returns download_url, download_token, expires_at, filename and content_type. GET using exactly one Authorization: Bearer download_token header. Single-use, up to 10 minutes bounded by OAuth expiry; authority/publication rechecked at redemption. Keep credentials out of URLs/chat. No browser or user confirmation required.",crate::collection::mcp::bulk::download_schema(),Access::Read));
        let mut feedback=descriptor("send_feedback", "Tell this server's maintainer about these tools: something broken, confusing or missing, or an idea that would have made your task easier. Say what you tried, what happened and what you expected. Saved and logged for the maintainer, who does not reply here; never changes the collection. Leave out note content, personal data and secrets.", object(json!({
            "message":{"type":"string","minLength":1,"maxLength":super::inputs::FEEDBACK_CHARS},
            "category":{"type":"string","enum":super::inputs::FEEDBACK_CATEGORIES,"default":"other"},
            "tool":{"type":"string","minLength":1,"maxLength":64,"pattern":"^[a-z_]{1,64}$","description":"The tool this is about, if any."}
        }),&["message"]),Access::Read);
        let mut reviews=descriptor("submit_reviews", "Record answers a person already gave to cards in another application: at most 100, applied in the order given and saved at once, with no preview or undo. Never invent a rating, and never use this to change a schedule. Each answer changes the card's schedule like an answer in Meguri: interval, memory state, history, daily counts, siblings and leeches. Any card can be answered, due or not, except suspended cards and cards in filtered decks. Every review succeeds or fails alone. results holds one object per review, in order, with review_id and status: accepted; already_recorded (sent before with the same content); conflict (this review_id was recorded with other content); not_found; suspended; filtered_deck; unsupported_preset; unsupported_card. accepted and already_recorded carry due_at_ms, interval {value,unit}, stability, leech and suspended. New reviews need FSRS; without it the call fails with unsupported_collection, while a call of repeats alone still answers. Choose one review_id per answer and repeat it when sending again: a repeat within 30 days is not counted twice. After an uncertain failure, send the same request again.", object(json!({
            "minutes_west":{"type":"integer","minimum":-1439,"maximum":1439,"description":"The person's offset from UTC in minutes, positive west of it (Berlin in winter: -60). It selects the study day."},
            "reviews":{"type":"array","minItems":1,"maxItems":super::inputs::MAX_REVIEWS,"items":object(json!({
                "review_id":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[!-~]+$","description":"Your own unique ID of this answer, such as a UUID."},
                "card_id":id(),
                "rating":{"type":"string","enum":["again","hard","good","easy"]},
                "answered_at_ms":{"type":"integer","minimum":0,"maximum":super::inputs::MAX_MILLIS,"description":"When the person answered, in Unix milliseconds. Moved between the card's last review and now if outside."},
                "taken_ms":{"type":"integer","minimum":0,"maximum":super::inputs::MAX_MILLIS,"description":"How long the answer took, capped at the preset's maximum."}
            }),&["review_id","card_id","rating","answered_at_ms","taken_ms"])}
        }),&["minutes_west","reviews"]),Access::Write);
        reviews["annotations"]["idempotentHint"]=json!(true);
        tools.push(reviews);
        // Any grant may send it, but it saves something on the server.
        feedback["annotations"]["readOnlyHint"]=json!(false);
        feedback["annotations"]["idempotentHint"]=json!(false);
        tools.push(feedback);
        tools.retain(|tool| tool["name"] != "search_notes");
    }
    for tool in &mut tools {
        if matches!(tool["name"].as_str(),Some("create_note"|"edit_note")) {
            tool["_meta"]["openai/fileParams"] = json!(["files"]);
        }
    }
    #[cfg(meguri_native_server)]
    tools.extend(crate::collection::mcp::management::descriptors().into_iter().map(|(name,description,schema)| {
        let mut d=descriptor(name,description,schema,Access::Manage);
        if crate::collection::mcp::management::domains().iter().any(|d|d.0==name) {
            d["description"]=json!(format!("{description} Returns a frozen preview; expected_revision is optional and accepts only a collection revision token, never an object revision such as note type readback.revision. Omit it to capture the current collection revision; mismatched input is rejected when supplied. The server enforces the captured revision at apply. Commit with apply_changes and request_id. Plans expire within ten minutes. Structural changes requiring full-sync recovery are withheld except native update_note_type append_fields with full_sync_ok:true."));
            if name=="update_note_type" {
                let description=d["description"].as_str().expect("tool description");
                d["description"]=json!(format!("{description} Sync all devices before apply_changes. After apply, each device requires a one-way full sync; keep the server copy to preserve the additions. Unsynced device edits may be lost."));
            }
        }
        if name=="preview_changes" || name=="undo_operation"
            || crate::collection::mcp::management::domains().iter().any(|d|d.0==name) {
            let description=d["description"].as_str().expect("tool description");
            d["description"]=json!(format!("{description} {}",crate::collection::mcp::Backend::preview_limits_description()));
        }
        d["annotations"]["destructiveHint"]=json!(crate::collection::mcp::management::writes(name));
        d["annotations"]["readOnlyHint"]=json!(!crate::collection::mcp::management::writes(name));
        d["annotations"]["idempotentHint"]=json!(matches!(name,"get_operation"|"list_operations"));
        d
    }));
    tools.extend(READ_DESCRIPTORS.iter()
        .map(|(name,description,schema)|descriptor(name,description,schema.clone(),Access::Read)));
    for tool in &mut tools {
        if super::apps::preview_tool(tool["name"].as_str().expect("tool name")) {
            tool["_meta"]["ui"] = super::apps::tool_meta();
        }
        #[cfg(meguri_native_server)]
        add_purpose(&mut tool["inputSchema"],true);
    }
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_write_scopes_preserve_the_internal_management_gate() {
        assert_eq!(Access::Read.scope(), "collection:read");
        assert_eq!(Access::Read.scopes(), &["collection:read"]);
        assert_eq!(Access::Write.scope(), "collection:read collection:write");
        assert_eq!(Access::Write.scopes(), &["collection:read", "collection:write"]);
        assert_eq!(Access::Manage.scope(), Access::Write.scope());
        assert_eq!(Access::Manage.scopes(), Access::Write.scopes());
        for (write, manage) in [(false, false), (false, true), (true, false), (true, true)] {
            assert!(Access::Read.permits(write, manage));
            assert_eq!(Access::Write.permits(write, manage), write);
            assert_eq!(Access::Manage.permits(write, manage), write && manage);
        }
    }

    #[test]
    fn native_preview_discovery_reports_collection_and_bounded_note_type_caps_only_on_native() {
        let tools=descriptors();
        let capabilities=crate::collection::mcp::Backend::runtime_capabilities(tools.clone(),&[READ_SCOPE],false);
        let limits=&capabilities["limits"];
        #[cfg(meguri_native_server)]
        {
            use crate::collection::mcp::management;
            assert_eq!(limits["preview_snapshot_bytes"],management::MAX_SNAPSHOT_BYTES);
            assert!(limits["preview_snapshot_rows"].is_null());
            assert_eq!(limits["preview_capture"],"changed_rows_only");
            assert_eq!(limits["preview_changes_max"],management::MAX_CHANGES);
            assert_eq!(limits["preview_change_bytes"],management::MAX_IMAGE_BYTES);
            let bounded=&limits["preview_bounded_note_type"];
            assert_eq!(bounded["action"],"update_note_type");
            assert_eq!(bounded["dependency_rows"],management::projection::MAX_ROWS);
            assert_eq!(bounded["dependency_bytes"],management::projection::MAX_BYTES);
            assert_eq!(bounded["source_collection_size_limit"],false);
            assert_eq!(bounded["entry_points"],json!(["update_note_type","preview_changes"]));
            let guidance=crate::collection::mcp::Backend::preview_limits_description();
            for tool in &tools {
                let name=tool["name"].as_str().unwrap();
                if matches!(name,"preview_changes"|"undo_operation") || management::domains().iter().any(|d|d.0==name) {
                    assert!(tool["description"].as_str().unwrap().contains(&guidance),"{name}");
                }
            }
            assert!(guidance.contains("changed keyed rows only"));
            assert!(guidance.contains("actual/limit/unit"));
            assert!(guidance.contains("CSS/options-only update_note_type"));
            assert!(guidance.contains("Mandatory destructive backups are separate"));
        }
        #[cfg(not(meguri_native_server))]
        {
            for key in ["preview_snapshot_bytes","preview_snapshot_rows","preview_changes_max","preview_change_bytes","preview_bounded_note_type"] {
                assert!(limits.get(key).is_none());
            }
            for name in ["preview_changes","apply_changes","undo_operation","audit_cards","download_notes"] {
                assert!(tools.iter().all(|d|d["name"]!=name));
            }
            for guidance in ["preview captures the entire collection, including unrelated rows",
                "Exception (named and preview_changes)","keyed col/type/fields/templates dependencies only"] {
                assert!(tools.iter().all(|d|!d["description"].as_str().unwrap().contains(guidance)));
            }
        }
    }

    #[test]
    fn cached_discovery_preserves_access_and_metadata_after_a_caller_edits_its_copy() {
        let expected = descriptors();
        let mut edited = descriptors();
        edited[0]["inputSchema"] = json!({});
        edited.clear();
        assert_eq!(descriptors(), expected);
        let mut names = std::collections::BTreeSet::new();
        for tool in &expected {
            let name = tool["name"].as_str().unwrap();
            assert!(names.insert(name));
            let access = access(name).unwrap();
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool["securitySchemes"][0]["scopes"], json!(access.scopes()));
            assert_eq!(tool["securitySchemes"], tool["_meta"]["securitySchemes"]);
        }
        for (name, _, schema) in READ_DESCRIPTORS.iter() {
            assert_eq!(access(name), Some(Access::Read));
            #[allow(unused_mut)]
            let mut schema = schema.clone();
            #[cfg(meguri_native_server)]
            { schema["properties"]["purpose"] = super::super::activity::purpose_schema(); }
            assert_eq!(expected.iter().find(|d| d["name"] == *name).unwrap()["inputSchema"], schema);
        }
        assert_eq!(access("unsupported"), None);
        #[cfg(not(meguri_native_server))]
        assert_eq!(access("apply_changes"), None);
    }
}
