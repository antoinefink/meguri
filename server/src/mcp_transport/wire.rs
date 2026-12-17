// SPDX-License-Identifier: MIT
//! Native HTTP/diagnostics boundary around the shared wire validator.
use super::{portable_wire, rpc_error, diagnostics::{Diagnostic, Stage, Outcome}};
use axum::{http::{HeaderMap, StatusCode}, response::Response};
use serde_json::{Value, json};
pub(super) use portable_wire::{Dispatch, Operation, VERSION};
#[cfg(test)]
pub(super) use portable_wire::{CLIENT_INFO, CLIENT_CAPABILITIES};
impl portable_wire::Headers for HeaderMap {
    fn singleton(&self, name: &str) -> Result<Option<&str>, ()> {
        let mut values = self.get_all(name).iter();
        let first = values.next().map(|v|v.to_str().map_err(|_|())).transpose()?;
        if values.next().is_some() { return Err(()); }
        Ok(first)
    }
}
pub(super) fn validate(headers: &HeaderMap, value: Value, bytes: &[u8]) -> Result<Dispatch, Response> {
    portable_wire::validate(headers,value,bytes).map_err(|e| {
        let status=StatusCode::from_u16(e.status).expect("fixed protocol status");
        if let Some(requested)=e.requested {
            Diagnostic::new(Stage::Protocol,Outcome::Protocol(e.reason)).attach(
                crate::response::json(status,json!({"jsonrpc":"2.0","id":e.id,"error":{
                    "code":e.code,"message":e.reason.message(),"data":{
                        "supported":super::SUPPORTED_REVISIONS,"requested":requested,"reason":e.reason.reason()}}})))
        } else { rpc_error(status,e.id,e.code,e.reason) }
    })
}
