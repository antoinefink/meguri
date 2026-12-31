// SPDX-License-Identifier: MIT
//! Application-owned transport seams; protocol metadata never selects authority.
use super::*;
use crate::mcp_transport::{self as transport, Access, backend::ApiRefusal, AuthorizationRequest, BoxFuture,
    DispatchFailure, ToolCall, ToolFailure, ToolOutput, AuthorizationDecision};
use axum::{http::HeaderMap, response::{IntoResponse, Response}};
use serde_json::json;

/// Accept exactly one credential, leaving its authority to the caller. Neither
/// cookies nor native credentials nor request-supplied account selectors apply.
pub(crate) fn bearer(headers: &HeaderMap) -> std::result::Result<&str, oauth::BearerFailure> {
    let mut values = headers.get_all("authorization").iter();
    let Some(value) = values.next() else { return Err(oauth::BearerFailure::Missing); };
    if values.next().is_some() { return Err(oauth::BearerFailure::Invalid); }
    let value = value.to_str().map_err(|_| oauth::BearerFailure::Invalid)?;
    let (scheme, token) = value.split_once(' ').ok_or(oauth::BearerFailure::Invalid)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || token.is_empty()
        || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
    { return Err(oauth::BearerFailure::Invalid); }
    Ok(token)
}
impl McpService {
    fn denial(&self, failure: oauth::BearerFailure, access: Access) -> Response {
        let challenge = self.service.mcp_challenge(failure, access);
        transport::authorization_response(
            (challenge.status, [("www-authenticate", challenge.value)]).into_response(), AuthorizationDecision::Challenge)
    }
    fn api_refusal(&self, key: bool, status: axum::http::StatusCode, authority: Option<&oauth::Authority>, access: Access) -> ApiRefusal {
        use axum::http::StatusCode;
        let challenge = |failure| self.service.mcp_challenge(failure, access).value;
        match status {
            StatusCode::UNAUTHORIZED if key => ApiRefusal::InvalidKey,
            StatusCode::FORBIDDEN if key => ApiRefusal::ReadOnlyKey,
            StatusCode::UNAUTHORIZED => ApiRefusal::InvalidToken(challenge(oauth::BearerFailure::Invalid)),
            StatusCode::FORBIDDEN => ApiRefusal::InsufficientScope(challenge(if authority.is_some_and(oauth::Authority::can_write)
                {oauth::BearerFailure::ManagementConsentRequired} else {oauth::BearerFailure::InsufficientScope})),
            _ => ApiRefusal::Unavailable,
        }
    }
}
impl transport::Authorizer<oauth::Authority> for McpService {
    fn caller(&self, authority: &oauth::Authority) -> Option<transport::Caller> {
        Some(transport::Caller::new(authority.client_id(), authority.grant_id()))
    }
    fn authorize_api<'a>(&'a self, headers: &'a HeaderMap, required: Access)
        -> BoxFuture<'a, std::result::Result<oauth::Authority, ApiRefusal>> {
        Box::pin(async move {
            let token = bearer(headers).map_err(|_| ApiRefusal::InvalidKey)?;
            // Only the shape of an access token selects OAuth. Anything else is
            // a wrong key, as it always was.
            let key = crypto::bearer(token).is_err();
            let authority = if key { self.service.api_authority(token, Access::Read).await }
                else { self.service.mcp_authority(token, Access::Read).await };
            let authority = authority.map_err(|error| match error.code {
                "invalid_token" => self.api_refusal(key, axum::http::StatusCode::UNAUTHORIZED, None, required),
                _ => ApiRefusal::Unavailable,
            })?;
            authority.clone().require(required).map_err(|_| self.refuse_api(&authority, axum::http::StatusCode::FORBIDDEN, required))
        })
    }
    fn refuse_api(&self, authority: &oauth::Authority, status: axum::http::StatusCode, required: Access) -> ApiRefusal {
        self.api_refusal(authority.is_key(), status, Some(authority), required)
    }
    fn authorize<'a>(&'a self, request: AuthorizationRequest<'a>)
        -> BoxFuture<'a, std::result::Result<oauth::Authority, Response>> {
        Box::pin(async move {
            let access = request.required;
            let token = bearer(request.headers).map_err(|failure| self.denial(failure, access))?;
            // Resolve the actual grant before scope selection, so client identity
            // and effective permissions always come from the verified bearer.
            let authority = self.service.mcp_authority(token, false).await
                .map_err(|error| match error.code {
                    "invalid_token" => self.denial(oauth::BearerFailure::Invalid, access),
                    _ => transport::authorization_response(axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(),
                        AuthorizationDecision::Unavailable),
                })?;
            if !access.permits(authority.can_write(),authority.can_manage()) {
                let (failure, description) = if matches!(access,Access::Manage) && authority.can_write() && !authority.can_manage() {
                    (oauth::BearerFailure::ManagementConsentRequired,"Reconnect Meguri and choose Read + Write")
                } else {
                    (oauth::BearerFailure::InsufficientScope,"Additional collection permission required")
                };
                if authority.client_id() == "https://chatgpt.com/oauth/client.json"
                    && request.tool_name.is_some() && request.rpc_id.is_some() {
                    let challenge = self.service.mcp_challenge(failure, access);
                    let mut result = json!({"isError":true,
                        "content":[{"type":"text","text":description}],
                        "_meta":{"mcp/www_authenticate":[challenge.value]}});
                    if request.headers.get("mcp-protocol-version").and_then(|v| v.to_str().ok())
                        == Some(transport::SUPPORTED_REVISIONS[0]) {
                        result["resultType"] = json!("complete");
                        result["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(transport::SUPPORTED_REVISIONS[0]);
                    }
                    return Err(transport::authorization_response(crate::response::json(axum::http::StatusCode::OK,json!({"jsonrpc":"2.0","id":request.rpc_id,
                        "result":result})), AuthorizationDecision::StepUp));
                }
                return Err(self.denial(failure, access));
            }
            authority.require(access).map_err(|_|self.denial(oauth::BearerFailure::InsufficientScope,access))
        })
    }
}
fn failure(error: Error) -> ToolFailure {
    if error.code == "result_too_large" {
        let failure = match error.mcp_size {
            Some((actual, limit, unit)) => ToolFailure::MeasuredTooLarge { actual, limit, unit },
            None => ToolFailure::ResultTooLarge,
        };
        return failure.with_examined_count(error.mcp_progress);
    }
    match error.code {
        "not_found" => ToolFailure::NotFound,
        "no_matching_cards" => ToolFailure::NoMatchingCards,
        "conflict" if error.field==Some("expected_revision") => ToolFailure::CollectionRevisionConflict,
        "conflict" => ToolFailure::Conflict,
        "invalid_input" => ToolFailure::InvalidInput,
        "result_too_large" => ToolFailure::ResultTooLarge,
        "busy" => ToolFailure::Busy,
        #[cfg(meguri_native_server)]
        "safety_unavailable" => ToolFailure::SafetyUnavailable,
        #[cfg(meguri_native_server)]
        "upload_capacity" => ToolFailure::UploadCapacity,
        #[cfg(meguri_native_server)]
        "review_capacity" => ToolFailure::ReviewCapacity,
        "attachment_invalid" => ToolFailure::AttachmentInvalid,
        "attachment_unavailable" => ToolFailure::AttachmentUnavailable,
        "attachment_conflict" => ToolFailure::AttachmentConflict,
        "unsupported_collection" => ToolFailure::UnsupportedCollection,
        // Never reclassify unknown/storage/post-commit failures as retryable.
        _ => ToolFailure::Internal,
    }
}
impl McpService {
    fn dispatch_failure(&self, error: Error, access: Access) -> DispatchFailure {
        match error.code {
            "invalid_token" => DispatchFailure::Challenge(self.denial(oauth::BearerFailure::Invalid, access)),
            "insufficient_scope" => DispatchFailure::Challenge(self.denial(oauth::BearerFailure::InsufficientScope, access)),
            _ => match error.mcp_detail {
                Some(detail) => DispatchFailure::Diagnosed { failure: failure(error), detail },
                None => DispatchFailure::Tool(failure(error)),
            },
        }
    }
}
impl transport::Backend<oauth::Authority> for McpService {
    fn dispatch(&self, authority: oauth::Authority, call: ToolCall)
        -> BoxFuture<'_, std::result::Result<ToolOutput, DispatchFailure>> {
        Box::pin(async move {
            let access = call.access();
            Ok(match call {
                ToolCall::Management {name,arguments} => {
                    // This is a second managed-grant check at dispatch, after
                    // transport authorization and before resolving collection work.
                    if !authority.can_manage() {
                        let failure = if authority.can_write() {oauth::BearerFailure::ManagementConsentRequired}
                            else {oauth::BearerFailure::InsufficientScope};
                        return Err(DispatchFailure::Challenge(self.denial(failure,Access::Manage)));
                    }
                    ToolOutput::Management(self.management(authority,name,arguments).await.map_err(|e|self.dispatch_failure(e,Access::Manage))?)
                }
                ToolCall::Read {name,arguments} => {
                    if matches!(name.as_str(), "get_cards" | "validate_notes") && authority.can_preview_media() {
                        return self.read_with_preview_media(authority,name,arguments).await
                            .map_err(|e|self.dispatch_failure(e,access));
                    }
                    let value = if name == "get_capabilities" {
                        Backend::validate_read(&name,&arguments).map_err(|e|self.dispatch_failure(e,access))?;
                        let granted=if authority.can_write() {Access::Write.scopes()} else {Access::Read.scopes()};
                        let mut value=mcp::Backend::runtime_capabilities(transport::descriptors::descriptors(),granted,oauth::direct_file_client(&authority));
                        value["modes"]["management"] = json!(authority.can_manage());
                        value["modes"]["preview_media"] = json!(authority.can_preview_media());
                        self.execute(authority,false,move |_,_,a| {
                            let guard=mcp::Authority::admit(a,false)?;
                            let value=Backend::capabilities_output(value,arguments["compact"]==true)?;
                            mcp::Authority::recheck(a,&guard)?;
                            Ok(value)
                        }).await.map_err(|e|self.dispatch_failure(e,access))?
                    } else if mcp::scan::supports(&name,&arguments) {
                        self.scan_read(authority,name,arguments).await.map_err(|e|self.dispatch_failure(e,access))?
                    } else {
                        self.execute(authority,false,move |backend,path,a|
                            backend.read_tool(path,a,&name,arguments)).await.map_err(|e|self.dispatch_failure(e,access))?
                    };
                    ToolOutput::Read(value)
                }
                ToolCall::SendFeedback(input) => {
                    self.send_feedback(authority,input).await.map_err(|e|self.dispatch_failure(e,access))?;
                    ToolOutput::Read(json!({"status":"recorded"}))
                }
                ToolCall::SubmitReviews(input) => ToolOutput::Read(
                    self.submit_reviews(authority,input).await.map_err(|e|self.dispatch_failure(e,access))?),
                ToolCall::DownloadNotes(arguments) => {
                    let csv=arguments["format"]=="csv";
                    let (download_url,download_token,expires,revision)=self.download_notes(authority,arguments).await.map_err(|e|self.dispatch_failure(e,access))?;
                    let expires_at=time::OffsetDateTime::from_unix_timestamp(expires).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?
                        .format(&time::format_description::well_known::Rfc3339).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?;
                    ToolOutput::Read(json!({"download_url":download_url,"download_token":download_token,"expires_at":expires_at,
                        "filename":if csv {"notes.csv"}else{"notes.jsonl"},"content_type":if csv {"text/csv; charset=utf-8"}else{"application/x-ndjson"},"collection_revision":revision}))
                }
                ToolCall::DownloadCollection => {
                    let (download_url, download_token, expires) = self.download_collection(authority).await.map_err(|e|self.dispatch_failure(e,access))?;
                    let expires_at = time::OffsetDateTime::from_unix_timestamp(expires).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?
                        .format(&time::format_description::well_known::Rfc3339).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?;
                    ToolOutput::Download { download_url, download_token, expires_at }
                }
                ToolCall::PrepareMediaUpload => {
                    let (upload_id, upload_url, expires) = self.prepare_media_upload(authority).await.map_err(|e|self.dispatch_failure(e,access))?;
                    let expires_at = time::OffsetDateTime::from_unix_timestamp(expires).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?
                        .format(&time::format_description::well_known::Rfc3339).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?;
                    ToolOutput::Upload {upload_id,upload_url,expires_at}
                }
                #[cfg(meguri_native_server)]
                ToolCall::PrepareMediaUploads(count) => {
                    let (upload_ids,upload_url,expires) = self.prepare_media_uploads(authority,count).await.map_err(|e|self.dispatch_failure(e,access))?;
                    let expires_at = time::OffsetDateTime::from_unix_timestamp(expires).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?
                        .format(&time::format_description::well_known::Rfc3339).map_err(|_|DispatchFailure::Tool(ToolFailure::Internal))?;
                    ToolOutput::Uploads {upload_ids,upload_url,expires_at}
                }
                #[cfg(meguri_native_server)]
                ToolCall::StoreMedia(input) => {
                    if !Access::Manage.permits(authority.can_write(),authority.can_manage()) {
                        let failure = if authority.can_write() {oauth::BearerFailure::ManagementConsentRequired}
                            else {oauth::BearerFailure::InsufficientScope};
                        return Err(DispatchFailure::Challenge(self.denial(failure,Access::Manage)));
                    }
                    let authority=authority.require(Access::Manage).map_err(|e|self.dispatch_failure(e,access))?;
                    let filenames = self.store_media(authority,input.upload_ids,input.name_stems).await.map_err(|e|self.dispatch_failure(e,access))?;
                    ToolOutput::StoredMedia {filenames}
                }
                ToolCall::SearchNotes(input) => {
                    let order = input.search_order();
                    let out = self.search_notes(authority, SearchInput {
                        query: input.query, deck_id: input.deck_id, tag: input.tag,
                        note_type_id:input.note_type_id, added_since:input.added_since, added_before:input.added_before,
                        edited_since:input.edited_since, edited_before:input.edited_before, order,
                        note_id: input.note_id, limit: input.limit.map(|v| v as usize), cursor: input.cursor,
                    }).await.map_err(|e| self.dispatch_failure(e, access))?;
                    ToolOutput::Notes { next_cursor: out.next_cursor, scan_incomplete: out.scan_incomplete, notes: out.notes.into_iter().map(|n| transport::Note {
                        note_id:n.note_id, note_type_id:n.note_type_id, added_at:n.added_at, edited_at:n.edited_at, fields:n.fields, tags:n.tags, revision:n.revision,
                    }).collect() }
                }
                ToolCall::ListDecksAndNoteTypes(input) => {
                    use transport::inputs::CatalogKind;
                    let out = self.list_decks_and_note_types(authority, CatalogInput {
                        kind:input.kind.map(|k| match k { CatalogKind::All=>mcp::CatalogKind::All,
                            CatalogKind::Deck=>mcp::CatalogKind::Deck, CatalogKind::NoteType=>mcp::CatalogKind::NoteType }),
                        limit:input.limit.map(|v| v as usize), cursor:input.cursor,
                    }).await.map_err(|e| self.dispatch_failure(e, access))?;
                    ToolOutput::Catalog { next_cursor:out.next_cursor,
                        decks:out.decks.into_iter().map(|d| transport::Deck { deck_id:d.deck_id, name:d.name, filtered:d.filtered }).collect(),
                        note_types:out.note_types.into_iter().map(|n| transport::NoteType { note_type_id:n.note_type_id, name:n.name, field_names:n.field_names }).collect() }
                }
                ToolCall::CreateNote(input) => {
                    let plain = CreateInput { deck_id:input.deck_id, note_type_id:input.note_type_id, fields:mcp::Fields(input.fields), tags:input.tags };
                    let out = if input.files.is_some() || input.uploads.is_some() {
                        self.write_with_media(authority,input.files,input.file_fields,input.uploads,move |backend,path,a,refs,hook|
                            backend.create_note_with_media(path,a,plain,&Runtime,refs,Some(hook))).await
                    } else { self.create_note(authority,plain).await }.map_err(|e| self.dispatch_failure(e,access))?;
                    ToolOutput::Changed { note_id:out.note_id, revision:out.revision }
                }
                ToolCall::EditNote(input) => {
                    let plain = EditInput { note_id:input.note_id, revision:input.revision, fields:input.fields.map(mcp::Fields), add_tags:input.add_tags, remove_tags:input.remove_tags };
                    let out = if input.files.is_some() || input.uploads.is_some() {
                        self.write_with_media(authority,input.files,input.file_fields,input.uploads,move |backend,path,a,refs,hook|
                            backend.edit_note_with_media(path,a,plain,&Runtime,refs,Some(hook))).await
                    } else { self.edit_note(authority,plain).await }.map_err(|e| self.dispatch_failure(e,access))?;
                    ToolOutput::Changed { note_id:out.note_id, revision:out.revision }
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_mapping_stays_distinct_from_storage_failure() {
        assert!(matches!(failure(mcp::busy()),ToolFailure::Busy));
        #[cfg(meguri_native_server)]
        assert_eq!(failure(Error::new("upload_capacity")),ToolFailure::UploadCapacity);
        assert!(matches!(failure(Error::new("unsupported_collection")),ToolFailure::UnsupportedCollection));
        for code in ["storage_unavailable", "provision_unavailable", "media_integrity", "generated_unknown_fault"] {
            assert!(matches!(failure(Error::new(code)),ToolFailure::Internal));
        }
    }
    #[test]
    #[cfg(meguri_native_server)]
    fn safety_preview_failure_is_distinct_from_opaque_and_uncertain_errors() {
        assert_eq!(failure(Error::new("safety_unavailable")),ToolFailure::SafetyUnavailable);
        for error in [Error::from(rusqlite::Error::InvalidQuery),
            Error::from(std::io::Error::other("generated private backup path")),
            mcp::management::uncertain_error(mcp::busy())] {
            assert_eq!(failure(error),ToolFailure::Internal);
        }
        assert_eq!(failure(Error::new("conflict")),ToolFailure::Conflict);
        assert_eq!(failure(mcp::busy()),ToolFailure::Busy);
    }
    #[test]
    fn diagnostic_phases_preserve_generic_errors_and_observed_details() {
        let erased=Error::from(std::io::Error::other("generated private path/error"))
            .mcp_storage_detail(Detail::CollectionOpen);
        assert_eq!(erased.code,"storage_unavailable");
        assert_eq!(erased.mcp_detail,Some(Detail::CollectionOpen));
        assert_eq!(failure(erased),ToolFailure::Internal);
        let locked=mcp::busy().with_mcp_detail(Detail::SqliteOpenBusy)
            .mcp_storage_detail(Detail::CollectionWorker);
        assert_eq!(locked.mcp_detail,Some(Detail::SqliteOpenBusy));
        assert_eq!(failure(locked),ToolFailure::Busy);
        let invalid=Error::new("invalid_input").mcp_storage_detail(Detail::CollectionStorage);
        assert_eq!(invalid.mcp_detail,None);
        assert_eq!(failure(invalid),ToolFailure::InvalidInput);
    }
    #[test]
    fn collection_revision_mismatch_preserves_conflict_and_distinguishes_object_revision_guidance() {
        let error=mcp::management::collection_revision_conflict();
        assert_eq!(error.code,"conflict");assert_eq!(error.field,Some("expected_revision"));
        assert_eq!(failure(error),ToolFailure::CollectionRevisionConflict);
        assert_eq!(failure(Error::new("conflict")),ToolFailure::Conflict);
        assert_eq!(failure(Error::too_large(225,200,"notes")),ToolFailure::MeasuredTooLarge {actual:225,limit:200,unit:"notes"});
    }
    #[test]
    fn limit_mapping_preserves_measurements_and_exact_optional_progress() {
        for unit in ["working_set_bytes", "scan_bytes", "result_bytes", "milliseconds", "sqlite_instructions", "candidates"] {
            assert_eq!(failure(Error::too_large(201, 200, unit)),
                ToolFailure::MeasuredTooLarge { actual: 201, limit: 200, unit });
            for examined_count in [0, 12_345] {
                assert_eq!(failure(Error::too_large(201, 200, unit).with_mcp_progress(examined_count)),
                    ToolFailure::MeasuredTooLargeWithProgress { actual: 201, limit: 200, unit, examined_count });
            }
        }
        assert_eq!(failure(Error::new("result_too_large")), ToolFailure::ResultTooLarge);
        assert_eq!(failure(Error::new("result_too_large").with_mcp_progress(0)),
            ToolFailure::ResultTooLargeWithProgress { examined_count: 0 });
        for code in ["busy", "storage_unavailable", "invalid_input", "generated_unknown_fault"] {
            let mut error = Error::too_large(201, 200, "scan_bytes").with_mcp_progress(12_345);
            error.code = code;
            assert_eq!(failure(error), failure(Error::new(code)), "ignore unrelated metadata");
        }
    }
    #[test]
    fn bearer_is_single_exact_and_has_no_cookie_fallback() {
        let mut headers = HeaderMap::new();
        headers.insert("cookie", "__Host-meguri-session=generated".parse().unwrap());
        assert!(matches!(bearer(&headers), Err(oauth::BearerFailure::Missing)));
        for value in ["Basic generated", "Bearer", "Bearer ", "Bearer  generated", "Bearer generated extra", "Bearer Bearer generated", "Bearer generated,other"] {
            headers.insert("authorization", value.parse().unwrap());
            assert!(matches!(bearer(&headers), Err(oauth::BearerFailure::Invalid)));
        }
        headers.insert("authorization", "bEaReR generated_exact-token".parse().unwrap());
        assert_eq!(bearer(&headers).ok(), Some("generated_exact-token"));
        headers.append("authorization", "Bearer second".parse().unwrap());
        assert!(matches!(bearer(&headers), Err(oauth::BearerFailure::Invalid)));
    }
}
