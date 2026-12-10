// SPDX-License-Identifier: MIT
use axum::{
    body::Body,
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// Response encoding only; callers retain their transport and header policies.
pub(crate) fn json<T: Serialize>(status: StatusCode, value: T) -> Response {
    let (status, body) = match serde_json::to_vec(&value) {
        Ok(bytes) => (status, Body::from(bytes)),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Body::from(r#"{"error":{"code":"internal_error"}}"#),
        ),
    };
    (status, [(CONTENT_TYPE, "application/json")], body).into_response()
}
