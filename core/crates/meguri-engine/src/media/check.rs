//! U4 report-first local maintenance. This is intentionally separate from C2's
//! registration/repair pipeline. Call these blocking APIs on a host worker.
use super::*;
use crate::{CancelToken, OpSource, OpSpec, Subscription};
use meguri_model::ids::NotetypeId;
use meguri_storage::media::{LocalMediaFile, LocalMediaHold, TrashSummary};
use std::collections::BTreeSet;
use meguri_storage::{Table, rows::config::ConfigValue};
use crate::Precondition;

pub(super) fn key(name: &str) -> String {
    meguri_text::normalize::nfc(name).to_lowercase()
}

#[derive(Debug)]
pub struct MediaReferenceReport {
    pub generation: u64,
    pub snapshot_seq: u64,
    pub missing: Vec<String>,
    pub unused: Vec<String>,
    pub held: Vec<MediaTrashSkip>,
    /// True when dynamic template/CSS code prevents proving non-use. Such a
    /// report offers no destructive candidates, but still reports missing files.
    pub uncertain_templates: bool,
    files: Vec<LocalMediaFile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaTrashSkipReason {
    Store(LocalMediaHold),
    Referenced,
    Static,
    Latex,
    Dynamic,
    Attachment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaTrashSkip {
    pub name: String,
    pub reason: MediaTrashSkipReason,
}

#[derive(Debug, Default)]
pub struct MediaTrashResult {
    pub trashed: Vec<String>,
    pub skipped: Vec<MediaTrashSkip>,
    pub backup: Option<String>,
    /// Cancellation is between batches. Earlier moves remain recoverable.
    pub cancelled: bool,
    /// A move-phase failure can leave earlier files in recoverable trash.
    /// Refresh trash status before presenting the terminal result.
    pub failure: Option<EngineError>,
}

#[derive(Default)]
struct References {
    notes: BTreeSet<String>,
    protected: BTreeSet<String>,
    uncertain: bool,
}

fn html_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

impl References {
    fn reference(&mut self, name: &str, note: bool) {
        if name.contains("{{") {
            self.uncertain = true;
        } else if !name.starts_with("data:") {
            let name = meguri_text::normalize::nfc(name).into_owned();
            self.protected.insert(key(&name));
            self.protected.insert(key(&meguri_text::media_name::safe_media_name(&name)));
            if note { self.notes.insert(name); }
        }
    }

    // Report-local HTML attribute scan. M2's journal-compatible regex has a
    // deliberately narrower grammar (and can match inside another attribute).
    // Keep that contract, but also protect what the web view can actually load.
    fn html(&mut self, mut text: &str, note: bool) {
        while let Some(start) = text.find('<') {
            text = &text[start + 1..];
            let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != ':' && c != '-')
                .unwrap_or(text.len());
            let tag = text[..end].to_ascii_lowercase();
            if tag.is_empty() { continue; }
            text = &text[end..];
            let supported = matches!(tag.as_str(), "img" | "audio" | "video" | "object" | "source" | "track" | "input" | "image" | "use");
            // Tokenize all start tags, including their irrelevant attributes:
            // Ignore tag syntax inside an attribute value.
            loop {
                text = text.trim_start_matches(html_space);
                if let Some(rest) = text.strip_prefix('>') { text = rest; break; }
                if text.starts_with('<') { self.uncertain = true; break; }
                if let Some(rest) = text.strip_prefix('/') { text = rest; continue; }
                if text.is_empty() {
                    self.uncertain |= supported;
                    return;
                }
                let end = text.find(|c| html_space(c) || matches!(c, '=' | '>' | '/'))
                    .unwrap_or(text.len());
                if end == 0 {
                    // A malformed attribute could be interpreted differently
                    // after template expansion; never prove non-use from it.
                    self.uncertain |= supported;
                    text = &text[1..];
                    continue;
                }
                let attribute = text[..end].to_ascii_lowercase();
                self.uncertain |= supported && attribute.contains("{{");
                text = text[end..].trim_start_matches(html_space);
                let Some(rest) = text.strip_prefix('=') else { continue; };
                text = rest.trim_start_matches(html_space);
                let value;
                if let Some(quote) = text.chars().next().filter(|c| matches!(c, '\'' | '"')) {
                    let quoted = &text[1..];
                    let Some(end) = quoted.find(quote) else {
                        self.uncertain |= supported;
                        return;
                    };
                    value = &quoted[..end];
                    text = &quoted[end + 1..];
                } else {
                    let end = text.find(|c| html_space(c) || c == '>').unwrap_or(text.len());
                    value = &text[..end];
                    text = &text[end..];
                }
                let single = match attribute.as_str() {
                    "src" => matches!(tag.as_str(), "img" | "audio" | "video" | "source" | "track" | "input"),
                    "data" => tag == "object",
                    "poster" => tag == "video",
                    "href" | "xlink:href" => matches!(tag.as_str(), "image" | "use"),
                    _ => false,
                };
                if single {
                    let name = meguri_text::entities::decode_text(value);
                    // URL resolution, percent escapes and partially decoded
                    // entities can name different local bytes. Hold rather
                    // than guess; remote/data URLs do not own local files.
                    if name.contains("{{") { self.uncertain = true; }
                    else if !name.is_empty() && !meguri_text::media_refs::is_remote(&name)
                        && !name.to_ascii_lowercase().starts_with("data:") {
                        if name.contains(['%', '&', '/', '?', '#']) || name.chars().any(char::is_control)
                            || name.trim_matches(html_space) != name.as_ref() {
                            self.uncertain = true;
                        }
                        self.reference(&name, note);
                    }
                } else if attribute == "srcset" && matches!(tag.as_str(), "img" | "source") && !value.is_empty() {
                    // A set has its own URL/descriptor grammar (including data
                    // URLs and commas within names). It is not a single literal.
                    self.uncertain = true;
                }
            }
        }
    }

    fn text(&mut self, text: &str, note: bool) {
        for name in meguri_text::media_refs::local_references(text) {
            self.reference(&name, note);
        }
        self.html(text, note);
        // CSS is also allowed in fields. Literal url() references are kept;
        // escaped CSS, imports and executable template code are uncertain.
        let lower = text.to_lowercase();
        // Treat every on* assignment as executable, including unknown future
        // HTML handlers and whitespace before '='. Entity/CSS escapes, embedded
        // documents and active URL schemes also prevent proving non-use.
        static HANDLER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(||
            regex::Regex::new(r"(?i)\bon[a-z][a-z0-9_:.-]*\s*=").expect("inline handler pattern"));
        let compact = lower.chars().filter(|c| !c.is_ascii_whitespace() && !c.is_ascii_control()).collect::<String>();
        if HANDLER.is_match(&lower) || lower.contains("<script") || lower.contains("<link")
            || lower.contains("<iframe") || lower.contains("<object") || lower.contains("<embed")
            || lower.contains("<base") || lower.contains("<meta") || lower.contains("srcdoc")
            || lower.contains("@import") || compact.contains("expression(") || compact.contains("image-set(")
            || compact.contains("javascript:") || compact.contains("vbscript:")
            || compact.contains("data:text/html") || compact.contains("data:image/svg")
            || lower.contains('\\') || lower.contains("&#") || lower.contains("&colon")
            || lower.contains("&tab") || lower.contains("&newline") {
            self.uncertain = true;
        }
        let mut tail = lower.as_str();
        while let Some(start) = tail.find("url(") {
            tail = tail[start + 4..].trim_start();
            let (name, rest) = if let Some(quote) = tail.chars().next().filter(|c| matches!(c, '\'' | '"')) {
                let quoted = &tail[1..];
                let Some(end) = quoted.find(quote) else { self.uncertain = true; break; };
                let rest = quoted[end + 1..].trim_start();
                let Some(rest) = rest.strip_prefix(')') else { self.uncertain = true; break; };
                (&quoted[..end], rest)
            } else {
                let Some(end) = tail.find(')') else { self.uncertain = true; break; };
                let name = tail[..end].trim();
                if name.contains('(') || name.chars().any(char::is_whitespace) { self.uncertain = true; }
                (name, &tail[end + 1..])
            };
            if name.is_empty() || name.contains(['\\', '{', '%', '&', '\'', '"']) {
                self.uncertain = true;
            } else if !name.starts_with("https://") && !name.starts_with("http://") && !name.starts_with("data:") {
                if name.contains(['/', '?', '#']) { self.uncertain = true; }
                self.protected.insert(key(name));
            }
            tail = rest;
        }
    }

    fn template(&mut self, text: &str) {
        // Only byte-exact Meguri stock IO templates get the exception. A
        // copied script in another template or any edit takes the usual path.
        use crate::notetypes::stock::image_occlusion::known_media_template;
        if let Some(markup) = known_media_template(text) { self.text(&markup, false); }
        else { self.text(text, false); }
    }

    fn notetype(&mut self, rows: &impl ReadRows, id: NotetypeId) -> Result<(), EngineError> {
        if let Some(kind) = rows.notetype(id)? {
            let css = &kind.config.css;
            if css.contains('\\') || css.contains("{{")
                || css.to_lowercase().contains("image-set(") { self.uncertain = true; }
            self.text(css, false);
            for template in kind.templates {
                self.template(&template.config.q_format);
                self.template(&template.config.a_format);
                self.template(&template.config.q_format_browser);
                self.template(&template.config.a_format_browser);
            }
        }
        Ok(())
    }

    fn read(rows: &impl ReadRows, cancel: &CancelToken) -> Result<Self, EngineError> {
        let mut references = Self::default();
        references.review_extra(rows)?;
        for (id, _) in rows.notetype_names_by_name()? {
            cancel.check()?;
            references.notetype(rows, id)?;
        }
        let mut after = None;
        loop {
            cancel.check()?;
            let notes = rows.notes_after(after, 250)?;
            if notes.is_empty() { break; }
            for note in notes {
                cancel.check()?;
                after = Some(note.id);
                references.text(&note.fields, true);
            }
        }
        Ok(references)
    }

    fn review_extra(&mut self, rows: &impl ReadRows) -> Result<(), EngineError> {
        if let Some(ConfigValue::String(text)) = rows.config_value("reviewExtra")? {
            self.text(&text, false);
        }
        Ok(())
    }

    // Retaining older references is conservative: removing a reference during
    // this operation can delay deletion; it cannot make a referenced file eligible.
    fn catch_up(&mut self, events: &Subscription, rows: &impl ReadRows) -> Result<(), EngineError> {
        while let Some(event) = events.try_recv() {
            if let EventKind::Changes(changes) = &event.kind {
                if changes.whole_collection {
                    return Err(stale_report());
                }
                if changes.config_keys.iter().any(|change| change.key == "reviewExtra") {
                    self.review_extra(rows)?;
                }
                for change in &changes.notes {
                    if let Some(note) = rows.note(change.id)? { self.text(&note.fields, true); }
                }
                for change in &changes.notetypes { self.notetype(rows, change.id)?; }
            }
            if matches!(event.kind, EventKind::CollectionReplaced { .. }) { return Err(stale_report()); }
        }
        Ok(())
    }

    fn reason(&self, name: &str, attachments: &BTreeSet<String>) -> Option<MediaTrashSkipReason> {
        let name_key = key(name);
        if self.protected.contains(&name_key) { Some(MediaTrashSkipReason::Referenced) }
        else if name.starts_with('_') { Some(MediaTrashSkipReason::Static) }
        // Preserve all derived LaTeX images, including variants generated from
        // cloze expansions. This scan does not render or repair LaTeX.
        else if name_key.starts_with("latex-") { Some(MediaTrashSkipReason::Latex) }
        else if attachments.contains(&name_key) { Some(MediaTrashSkipReason::Attachment) }
        else if self.uncertain { Some(MediaTrashSkipReason::Dynamic) }
        else { None }
    }
}

fn stale_report() -> EngineError {
    EngineError::InvalidArgument { message: "stale media report; check media again".into() }
}

impl MediaService {
    /// Read-only file/reference inspection: no registration, repairs, note
    /// writes, receipt recovery, feed changes or persisted last-success time.
    /// Cancellation/failure retains the previous successful report.
    pub fn inspect_references(&self, cancel: &CancelToken) -> Result<Arc<MediaReferenceReport>, EngineError> {
        let _job = self.try_job(MediaJobKind::CheckMedia)?;
        let reader = self.collection.operation_reader(ReaderRole::Maintenance)?;
        let snapshot = reader.snapshot()?;
        let references = References::read(&*snapshot, cancel)?;
        let initial_attachments = self.state.attachments.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let inventory = self.state.store.inspect_local_media_candidates(
            &mut || !cancel.is_cancelled(),
            &|name| references.reason(name, &initial_attachments).is_none(),
        ).map_err(|e| {
            if cancel.is_cancelled() { EngineError::Cancelled } else { error(e) }
        })?;
        let present = inventory.present.iter().map(|n| key(n)).collect::<BTreeSet<_>>();
        let attachments = self.state.attachments.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut report = MediaReferenceReport {
            generation: self.collection.generation().0,
            snapshot_seq: snapshot.seq().0,
            missing: references.notes.iter().filter(|n| !present.contains(&key(n))
                && !present.contains(&key(&meguri_text::media_name::safe_media_name(n)))).cloned().collect(),
            unused: Vec::new(),
            held: inventory.held.iter().cloned().map(|(name, reason)| MediaTrashSkip { name, reason: MediaTrashSkipReason::Store(reason) }).collect(),
            uncertain_templates: references.uncertain,
            files: Vec::new(),
        };
        for name in &inventory.skipped {
            if let Some(reason) = references.reason(name, &attachments) {
                report.held.push(MediaTrashSkip { name: name.clone(), reason });
            }
        }
        for file in &inventory.files {
            if let Some(reason) = references.reason(&file.name, &attachments) {
                report.held.push(MediaTrashSkip { name: file.name.clone(), reason });
            } else {
                report.unused.push(file.name.clone());
                report.files.push(file.clone());
            }
        }
        drop(attachments);
        report.held.sort_by(|a, b| a.name.cmp(&b.name));
        cancel.check()?;
        let seq = snapshot.seq();
        drop(snapshot);
        // Publish on the writer under the same table-set convention used by
        // planned collection selections. Edits during either reference reads
        // or hashing refuse the result, retaining the previous sealed report.
        let spec = OpSpec::named("publish_media_report", OpSource::Maintenance)
            .cancel(Arc::new(cancel.clone())).preconditions(
            [Table::Notes, Table::Notetypes, Table::Fields, Table::Templates, Table::Config]
                .map(|table| Precondition::TableUntouched { table, since: seq }));
        let state = self.state.clone();
        let report = Arc::new(report);
        let published = report.clone();
        meguri_model::faultpoint!("media.local_check.before_publish").map_err(|e| EngineError::Internal { message: e.to_string() })?;
        let outcome = Arc::new(std::sync::Mutex::new(None));
        let completed = outcome.clone();
        self.collection.run(spec, move |ctx| {
            // Commit failure cannot publish a successful report. The hook is
            // still on the writer, before any following collection op.
            ctx.on_commit(move |_| {
                let attachments = state.attachments.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let result = if published.files.iter().any(|file| attachments.contains(&key(&file.name))) {
                    Err(stale_report())
                } else {
                    state.store.with_current_local_inspection(&inventory, || {
                        *state.report.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(published);
                    }).map_err(error)
                };
                *completed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
            });
            Ok(())
        })?;
        outcome.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
            .ok_or_else(stale_report)??;
        Ok(report)
    }

    pub fn latest_reference_report(&self) -> Result<Option<Arc<MediaReferenceReport>>, EngineError> {
        let _reader = self.collection.operation_reader(ReaderRole::Query)?;
        Ok(self.state.report.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    }

    /// Separately confirmed action. The caller confirms the report's unused
    /// count first; only the current sealed report is accepted. A fresh safety
    /// backup is held through the last batch. No collection row/undo is changed.
    pub fn trash_unused(&self, report: &Arc<MediaReferenceReport>, cancel: Arc<CancelToken>) -> Result<MediaTrashResult, EngineError> {
        let _job = self.try_job(MediaJobKind::CheckMedia)?;
        let reader = self.collection.operation_reader(ReaderRole::Maintenance)?;
        if !self.state.report.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().is_some_and(|latest| Arc::ptr_eq(latest, report)) { return Err(stale_report()); }
        cancel.check()?;
        // Subscribe before the snapshot. Every writer batch catches up before
        // taking attachments and journal locks, so pre-move commits are seen.
        let events = self.collection.core.exec.stream.subscribe();
        let snapshot = reader.snapshot()?;
        let references = References::read(&*snapshot, &cancel)?;
        drop(snapshot);
        let mut result = MediaTrashResult::default();
        let mut candidates = Vec::new();
        let preflight = self.state.store.prepare_local_media_moves().map_err(error)?;
        {
            let attachments = self.state.attachments.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            for file in &report.files {
                cancel.check()?;
                let reason = match references.reason(&file.name, &attachments) {
                    Some(reason) => Some(reason),
                    None => self.state.store.local_media_preflight(file, &preflight).map_err(error)?.map(MediaTrashSkipReason::Store),
                };
                if let Some(reason) = reason { result.skipped.push(MediaTrashSkip { name: file.name.clone(), reason }); }
                else { candidates.push(file.clone()); }
            }
        }
        if candidates.is_empty() { return Ok(result); }
        // Safety capture needs the maintenance reader itself. Release ours
        // first; admission and every batch remain bound to this generation.
        drop(reader);
        let spec = OpSpec::named("trash_unused_media", OpSource::Maintenance).cancel(cancel.clone());
        let backup = self.collection.admit_safety(&spec)?;
        self.check_generation(report.generation)?;
        result.backup = backup.receipt.as_ref().map(|r| r.name.clone());
        let references = Arc::new(std::sync::Mutex::new(references));
        let events = Arc::new(events);
        'batches: for batch in candidates.chunks(25) {
            if cancel.is_cancelled() { result.cancelled = true; break; }
            // A move consumes its inventory, even when our own rename changed
            // the directory stamps. Refresh names off-writer before every next
            // file; never rescan file contents or enumerate under the writer.
            // Keep the 25-file feed/cancellation boundary while each writer op
            // performs only one exact-file check and move.
            for file in batch {
                let prepared = (|| {
                    let reader = self.collection.operation_reader(ReaderRole::Maintenance)?;
                    self.check_generation(report.generation)?;
                    let guard = self.state.store.prepare_local_media_moves().map_err(error)?;
                    Ok((reader, guard))
                })();
                let (_reader, mut move_guard) = match prepared {
                    Ok(prepared) => prepared,
                    Err(e) => {
                        self.notify_feed(self.collection.generation());
                        result.failure = Some(e);
                        break 'batches;
                    }
                };
                let file = file.clone();
                let name = file.name.clone();
                let state = self.state.clone();
                let references = references.clone();
                let events = events.clone();
                // Filesystem changes cannot be rolled back by the collection op:
                // retain each outcome, including partial I/O failure, outside it.
                let outcome = Arc::new(std::sync::Mutex::new(None));
                let written = outcome.clone();
                let committed = self.collection.run(OpSpec::named("trash_unused_media", OpSource::Maintenance), move |ctx| {
                    let mut refs = references.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    refs.catch_up(&events, ctx.scope())?;
                    let attachments = state.attachments.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let reason = match refs.reason(&file.name, &attachments) {
                        Some(reason) => Some(reason),
                        None => state.store.trash_local_media(&file, &mut move_guard).map_err(error)?.map(MediaTrashSkipReason::Store),
                    };
                    *written.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((reason, move_guard));
                    Ok(())
                });
                if let Some((reason, guard)) = outcome.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
                    // The op and its hooks have returned. Resolve a typed
                    // post-rename mismatch on this worker, retaining both the
                    // job exclusion and generation-pinning maintenance reader.
                    // Do this even if the no-row collection commit failed.
                    if let Err(e) = self.state.store.finish_local_media_move(guard) {
                        self.notify_feed(self.collection.generation());
                        result.failure = Some(error(e));
                        break 'batches;
                    }
                    if let Some(reason) = reason { result.skipped.push(MediaTrashSkip { name, reason }); }
                    else { result.trashed.push(name); }
                }
                if let Err(e) = committed {
                    self.notify_feed(self.collection.generation());
                    result.failure = Some(e);
                    break 'batches;
                }
            }
            self.notify_feed(self.collection.generation());
        }
        drop(backup);
        Ok(result)
    }

    /// Separate from reference inspection: store status may recover outstanding
    /// trash receipts, as every ordinary trash API does.
    pub fn media_trash_status(&self) -> Result<TrashSummary, EngineError> {
        let _reader = self.collection.operation_reader(ReaderRole::Query)?;
        self.state.store.trash_summary().map_err(error)
    }

    /// Uses recoverable store trash, including collision-safe restoration.
    /// The returned summary describes what still needs recovery afterwards.
    pub fn restore_media_trash(&self) -> Result<TrashSummary, EngineError> {
        let _job = self.try_job(MediaJobKind::CheckMedia)?;
        let reader = self.collection.operation_reader(ReaderRole::Maintenance)?;
        let restored = self.state.store.restore().map_err(error)
            .and_then(|()| self.state.store.trash_summary().map_err(error));
        drop(reader);
        self.notify_feed(self.collection.generation());
        restored
    }
}
