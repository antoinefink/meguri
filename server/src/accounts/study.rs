// SPDX-License-Identifier: MIT
//! W14 browser authority, guarded collection work and external receipt publication.
use super::*;
use crate::collection::mcp::{
    self,
    study::{self, Request, recovery::Journal, session::Sessions},
};
use serde_json::{Value, json};
use std::{io::Read, time::Duration};
pub(crate) enum Output {
    Json(Value),
    Media {
        bytes: Vec<u8>,
        kind: &'static str,
        reservation: Arc<crate::limits::TempReservation>,
    },
}
struct Media {
    session_id: String,
    generation: String,
    file: std::fs::File,
    content: crate::media::blobs::Content,
    name: String,
    _work: Arc<MediaWork>,
}
enum Work {
    Json(Value),
    Media(Media),
}
fn check(root: &DataRoot, actor: &BrowserAuthority, epoch: i64, generation: &str) -> Result<()> {
    let mut c = crate::storage::inspect(root.database())?;
    c.busy_timeout(Duration::ZERO)?;
    let tx = c.transaction()?;
    admission(&tx)?;
    check_browser(&tx, actor, "authentication_failed")?;
    if crate::storage::reset::admitted_epoch(&tx, &actor.identity().id)? != epoch
        || study::recovery::generation(root, &actor.identity().id, epoch)? != generation
    {
        return Err(Error::new("generation_changed"));
    }
    tx.commit()?;
    Ok(())
}
/// A second live sign-in is a competitor, not proof of expiry. Revocation and
/// generation changes also cannot authorize recovery of an old offer.
fn pending_expiry(root: &DataRoot, actor: &BrowserAuthority, prior: &[u8; 32]) -> Result<()> {
    let c = crate::storage::inspect(root.database())?;
    c.busy_timeout(Duration::ZERO)?;
    let account = check_browser(&c, actor, "authentication_failed")?;
    let expired = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM credentials WHERE hash=?1 AND account_id=?2 AND kind='session' AND revoked=0 AND generation=?3 AND expires_at<=?4)",
        params![prior.as_slice(), account.identity.id, account.generation, now()],
        |r| r.get::<_, bool>(0),
    )?;
    if !expired {
        return Err(Error::new("session_gone"));
    }
    Ok(())
}
impl Service {
    pub(crate) async fn study(
        &self,
        original: BrowserAuthority,
        expected: String,
        request: Request,
    ) -> Result<Output> {
        let actor = original.clone();
        let epoch = self
            .metadata
            .run(move |c| {
                admission(c)?;
                let account = check_browser(c, &actor, "authentication_failed")?;
                if expected != account.identity.id {
                    return Err(Error::new("stale_authority"));
                }
                crate::storage::reset::admitted_epoch(c, &account.identity.id)
            })
            .await?;
        let receipt = if request.durable() {
            Some(request.receipt()?)
        } else {
            None
        };
        let id = original.identity().id.clone();
        let gate = self.barriers.get(&id)?;
        let queue = tokio::time::timeout(Duration::from_secs(6), gate.enter_mcp())
            .await
            .map_err(|_| Error::new("collection_busy"))?;
        let media_work = if request.name == "media" {
            Some(gate.media_work().await)
        } else {
            None
        };
        let write = request.writes();
        let guard = if write {
            gate.try_enter()
                .ok_or_else(|| Error::new("collection_busy"))?
        } else {
            tokio::time::timeout(Duration::from_millis(500), gate.enter())
                .await
                .map_err(|_| Error::new("collection_busy"))?
        };
        let browser_commit = if write {
            Some(
                gate.try_browser_commit()
                    .ok_or_else(|| Error::new("collection_busy"))?,
            )
        } else {
            None
        };
        let root = self.metadata.owner();
        let native = self.normal_sessions.clone();
        let sessions = self.study_sessions.clone();
        let capacity = self.collections.acquire()?;
        let key = self.mcp_key;
        let reply_actor = original.clone();
        let reply_root = root.clone();
        let reply_sessions = self.study_sessions.clone();
        let budget = self.temp.clone();
        let work = self
            .metadata
            .files_try(move |_| {
                // Tuple fields drop in order: release publication and worker
                // capacity before admitting the next queued request's replay.
                let _held = (browser_commit, guard, capacity, queue, gate);
                let path = root.collection_path(&id)?;
                let _pin = root.pin_collection(&path)?;
                let generation = study::recovery::generation(&root, &id, epoch)?;
                check(&root, &original, epoch, &generation)?;
                // Bind every attempt to the overview, including receipt retries,
                // before reconciling or replaying work on this publication.
                if matches!(request.name.as_str(), "start" | "deck-action" | "custom")
                    && request.value["generation"] != generation
                {
                    return Err(Error::new("generation_changed"));
                }
                // Reconcile before the shared fence. A failed/ambiguous COMMIT must
                // never be classified as a new scheduling attempt.
                let mut c = crate::collection::schema::open_mcp(&path, write)?;
                let journal = Journal::open(&root.state().join("study.sqlite"))?;
                journal.reconcile(&c, &id, &generation)?;
                mcp::management::journal::check_account(
                    &root.state().join("mcp-operations.sqlite"),
                    &id,
                )?;
                let replay = if let Some((receipt, digest)) = &receipt {
                    journal.replay(&id, &generation, receipt, digest)?
                } else {
                    None
                };
                let old = sessions.lock()?.get(&id).cloned();
                let mut slot = old.clone();
                if let Some(s) = slot.as_ref() {
                    if s.generation != generation || s.epoch != epoch {
                        sessions.lock()?.remove(&id);
                        if request.name != "overview"
                            && request.name != "start"
                            && request.name != "prepare"
                            && request.name != "custom"
                            && request.name != "settings"
                            && request.name != "card-info"
                            && request.name != "deck-action"
                        {
                            return Err(Error::new("generation_changed"));
                        }
                        slot = None;
                    }
                }
                let publication = path
                    .parent()
                    .and_then(std::path::Path::file_name)
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| Error::new("storage_unavailable"))?;
                let context = mcp::Context {
                    account: id.clone(),
                    publication: format!("{}:{epoch}:{publication}", original.account.generation),
                };
                let backend = mcp::Backend::new(key);
                let now = if request.name == "answer" {
                    request.received
                } else {
                    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
                };
                if let Some(mut outcome) = replay {
                    // Replays never resurrect or rebind a session. Its live head is
                    // separately projected from the present collection, or null.
                    let replay_tx = c.unchecked_transaction()?;
                    let expected_session = outcome["session_id"]
                        .as_str()
                        .or_else(|| request.value["session_id"].as_str())
                        .or_else(|| outcome["started"]["session_id"].as_str())
                        .map(str::to_owned);
                    let live = slot.as_mut().filter(|s| {
                        s.sign_in == original.hash
                            && s.generation == generation
                            && s.epoch == epoch
                            && expected_session.as_deref().is_none_or(|id| id == s.id)
                    });
                    let mut publish_live = None;
                    let mut retire_live = false;
                    if outcome.is_object() {
                        outcome["head"] = Value::Null;
                    }
                    if let Some(s) = live {
                        let keep = s.head["cards"][0]["card_id"].as_str().map(str::to_owned);
                        let west = s.west;
                        match study::project(&replay_tx, s, now, west, keep.as_deref()) {
                            Ok(_) => {
                                study::prune(&replay_tx, s);
                                if outcome.is_object() {
                                    outcome["head"] = s.head.clone();
                                    outcome["session_id"] = json!(s.id);
                                }
                                if outcome.get("started").is_some() {
                                    outcome["started"]["head"] = s.head.clone();
                                }
                                publish_live = Some(s.clone());
                            }
                            Err(error) => {
                                let missing_deck = if let Some(deck) = s.scope["deck_id"].as_str() {
                                    replay_tx.query_row(
                                        "SELECT NOT EXISTS(SELECT 1 FROM decks WHERE id=?1)",
                                        [deck],
                                        |row| row.get::<_, bool>(0),
                                    )?
                                } else {
                                    false
                                };
                                if error.code != "not_found" || !missing_deck {
                                    return Err(error);
                                }
                                // The outcome is committed even though its scope vanished.
                                retire_live = true;
                            }
                        }
                    }
                    check(&root, &original, epoch, &generation)?;
                    replay_tx.commit()?;
                    if let Some(s) = publish_live {
                        Sessions::insert(&mut *sessions.lock()?, &id, s);
                    } else if retire_live {
                        sessions.lock()?.remove(&id);
                    }
                    return Ok(Work::Json(outcome));
                }
                if write && native.has_retained_writer(&id)? {
                    return Err(Error::new("collection_busy"));
                }
                // FSRS preparation may touch the whole 50k trial collection. It
                // has no client operation ID and is already atomic/idempotent in
                // the collection transaction; do not turn it into an undo tape.
                let capture = if request.durable() || request.name == "edit" {
                    Some(study::Capture::install(&c)?)
                } else {
                    None
                };
                let tx = c
                    .transaction_with_behavior(if write {
                        rusqlite::TransactionBehavior::Immediate
                    } else {
                        rusqlite::TransactionBehavior::Deferred
                    })
                    .map_err(study::sql_error)?;
                let mut execution = request.clone();
                let mut before = old.clone();
                let reauth = request.name == "answer"
                    && slot.as_ref().is_some_and(|s| s.sign_in != original.hash);
                if reauth {
                    let prior = study::active(
                        &mut slot,
                        &generation,
                        epoch,
                        &original.hash,
                        &request,
                        true,
                    )?;
                    pending_expiry(&root, &original, &prior.sign_in)?;
                    let fresh = prior.pending(original.hash)?;
                    // Receipt identity always uses the original request. Only
                    // execution is bound to the newly reconstructed session.
                    execution.value["session_id"] = json!(fresh.id);
                    before = Some(fresh.clone());
                    slot = Some(fresh);
                }
                // No session-dependent maintenance may run before authority for the
                // named session has been established. Same-account reauthentication
                // is allowed only for a still-retained pending answer offer.
                if matches!(
                    request.name.as_str(),
                    "answer" | "action" | "undo" | "redo" | "edit"
                ) {
                    study::active(
                        &mut slot,
                        &generation,
                        epoch,
                        &original.hash,
                        &execution,
                        false,
                    )?;
                }
                let before_changes = tx.total_changes();
                let mut value = study::run(
                    &tx,
                    now,
                    &generation,
                    epoch,
                    original.hash,
                    &execution,
                    &mut slot,
                    &backend,
                    &context,
                )
                .map_err(study::error)?;
                if reauth && value["result"] != "accepted" {
                    // Rejection preserves the old binding and exposes none of
                    // its head or history to the new sign-in.
                    slot = old.clone();
                    before = old.clone();
                    value["head"] = Value::Null;
                    value["session_id"] = Value::Null;
                }
                if request.name == "media" {
                    let name = request.value["name"]
                        .as_str()
                        .ok_or_else(|| Error::new("invalid_request"))?
                        .to_owned();
                    let metadata = crate::storage::inspect(root.database())?;
                    let content = crate::media::index::state(&metadata, &id, &name)?
                        .and_then(|s| s.content)
                        .ok_or_else(|| Error::new("not_found"))?;
                    let file = root.media_blob(&id, &content.blob)?;
                    let work = media_work.ok_or_else(|| Error::new("internal_error"))?;
                    check(&root, &original, epoch, &generation)?;
                    tx.commit()?;
                    if let Some(s) = slot {
                        Sessions::insert(&mut *sessions.lock()?, &id, s);
                    }
                    return Ok(Work::Media(Media {
                        session_id: request.value["session_id"]
                            .as_str()
                            .ok_or_else(|| Error::new("invalid_request"))?
                            .into(),
                        generation,
                        file,
                        content,
                        name,
                        _work: work,
                    }));
                }
                if request.name == "settings" && tx.total_changes() != before_changes {
                    if let Some(s) = slot.as_mut() {
                        s.redo.clear();
                    }
                }
                let changes = match &capture {
                    Some(capture) => capture.changes(&tx)?,
                    None => vec![],
                };
                study::record(&mut slot, &before, &request.name, changes.clone())?;
                if slot.as_ref().is_some_and(|s| s.sign_in == original.hash) {
                    study::decorate(&tx, &mut slot, now, &mut value)?;
                }
                check(&root, &original, epoch, &generation)?;
                if let Some((receipt, digest)) = &receipt {
                    let sealed = journal
                        .prepare(
                            &id,
                            &generation,
                            receipt,
                            digest,
                            now,
                            changes,
                            study::compact(&value),
                        )
                        // Authority can expire while the FULL-synchronous intent lands.
                        .and_then(|()| check(&root, &original, epoch, &generation));
                    if let Err(error) = sealed {
                        // Nothing was committed. Withdraw the intent now: it
                        // fences native sync, which must not wait for study.
                        let _ = tx.rollback();
                        let _ = journal.reconcile(&c, &id, &generation);
                        return Err(error);
                    }
                }
                if tx.commit().is_err() {
                    sessions.lock()?.remove(&id);
                    let _ = journal.reconcile(&c, &id, &generation);
                    return Err(Error::new("storage_unavailable"));
                }
                // Publish volatile effects immediately after a proven collection
                // commit, before any fallible journal acknowledgement or phase hook.
                published(&c, before_changes, &mut slot)?;
                {
                    let mut map = sessions.lock()?;
                    if let Some(s) = slot {
                        Sessions::insert(&mut map, &id, s);
                    } else {
                        map.remove(&id);
                    }
                }
                if let Some((receipt, _)) = &receipt {
                    if journal
                        .complete(&id, &generation, receipt, &study::compact(&value))
                        .is_err()
                    {
                        journal.reconcile(&c, &id, &generation)?;
                    }
                }
                check(&root, &original, epoch, &generation)?;
                Ok(Work::Json(value))
            })
            .await
            .map_err(study::error)?;
        match work {
            Work::Json(v) => Ok(Output::Json(v)),
            Work::Media(mut media) => {
                // Immutable blob verification/reading runs outside publication.
                self.metadata
                    .files_try(move |_| {
                        let _root = reply_root.clone();
                        let reservation = Arc::new(budget.reserve(media.content.size)?);
                        crate::media::blobs::verify(&mut media.file, &media.content)?;
                        let mut bytes = Vec::with_capacity(media.content.size as usize);
                        media
                            .file
                            .take(media.content.size + 1)
                            .read_to_end(&mut bytes)?;
                        if bytes.len() as u64 != media.content.size {
                            return Err(Error::new("storage_unavailable"));
                        }
                        check(&reply_root, &reply_actor, epoch, &media.generation)?;
                        let map = reply_sessions.lock()?;
                        let s = map
                            .get(&reply_actor.identity().id)
                            .filter(|s| {
                                s.id == media.session_id
                                    && s.sign_in == reply_actor.hash
                                    && s.epoch == epoch
                                    && s.generation == media.generation
                            })
                            .ok_or_else(|| Error::new("session_gone"))?;
                        if !s.media().contains(&media.name) {
                            return Err(Error::new("not_found"));
                        }
                        Ok(Output::Media {
                            bytes,
                            kind: media_type(&media.name)?,
                            reservation,
                        })
                    })
                    .await
            }
        }
    }
}
/// A read on a fresh connection must leave the retained observer witness alone.
pub(crate) fn published(
    c: &rusqlite::Connection,
    before_changes: u64,
    slot: &mut Option<study::session::Session>,
) -> Result<()> {
    if c.total_changes() != before_changes {
        if let Some(s) = slot {
            s.published(c)?;
        }
    }
    Ok(())
}

fn media_type(name: &str) -> Result<&'static str> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    Ok(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return Err(Error::new("not_found")),
    })
}

struct ReservedBody {
    inner: axum::body::Body,
    _reservation: Arc<crate::limits::TempReservation>,
}
impl http_body::Body for ReservedBody {
    type Data = axum::body::Bytes;
    type Error = axum::Error;
    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<std::result::Result<http_body::Frame<Self::Data>, Self::Error>>>
    {
        http_body::Body::poll_frame(std::pin::Pin::new(&mut self.inner), cx)
    }
    fn is_end_stream(&self) -> bool {
        http_body::Body::is_end_stream(&self.inner)
    }
    fn size_hint(&self) -> http_body::SizeHint {
        http_body::Body::size_hint(&self.inner)
    }
}
pub(crate) fn media_response(
    bytes: Vec<u8>,
    kind: &'static str,
    reservation: Arc<crate::limits::TempReservation>,
) -> axum::response::Response {
    let body = axum::body::Body::new(ReservedBody {
        inner: axum::body::Body::from(bytes),
        _reservation: reservation,
    });
    let mut response = axum::response::Response::new(body);
    response
        .headers_mut()
        .insert("content-type", kind.parse().expect("fixed media type"));
    response
        .headers_mut()
        .insert("cache-control", "private, no-store".parse().unwrap());
    response
}
