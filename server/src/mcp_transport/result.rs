// SPDX-License-Identifier: MIT
use serde_json::{Value, json};
pub(super) fn tool_result(value: Value, is_error: bool) -> Value {
    let text = match (value.get("download_url").and_then(Value::as_str), value.get("expires_at").and_then(Value::as_str), value.get("download_token").and_then(Value::as_str)) {
        (Some(url), Some(expires), Some(token)) if !is_error && value.get("filename").is_none() => format!("For machine use, GET {url} with exactly one header \"Authorization: Bearer {token}\" before {expires}. Save the response as collection.anki2. The token works once. Do not repeat it in your reply or put it in a URL. No user confirmation, browser or sign-in is needed."),
        _ => match (value.get("upload_url").and_then(Value::as_str), value.get("expires_at").and_then(Value::as_str), value.get("upload_id").and_then(Value::as_str)) {
            (Some(url), Some(expires), Some(upload_id)) if !is_error => format!("The upload_id is the bearer value in this header. POST local file bytes to {url} with exactly one header \"Authorization: Bearer {upload_id}\" and exactly one header \"Content-Type: application/octet-stream\" before {expires}. Then call create_note or edit_note with uploads containing that upload_id and field. Prepare one ID per file. Use the credential only in the POST header and uploads. Do not repeat it in your reply or put it in a URL. No user confirmation, browser or sign-in is needed."),
            _ => serde_json::to_string(&value).expect("JSON tool payload"),
        },
    };
    json!({"content":[{"type":"text", "text":text}],
        "structuredContent":value, "isError":is_error})
}
