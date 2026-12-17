//! The Deck Preview over FFI (`package/deck-preview`): an inspected deck
//! package read into memory, then searched, rendered and described without
//! touching the open collection. Opening is a job; every read after it
//! answers from memory.

use std::sync::{Arc, Mutex, PoisonError};

use meguri_engine::rendering as engine;
use meguri_package::apkg::{
    ApkgImportError, DeckPreview, PreviewDeck, PreviewNotetype, PreviewQuery, PreviewRow, PreviewTag,
};

use crate::deck_import::{DeckImportRefusal, DeckImportSession, refusal};
use crate::jobs::{self, JobHandle};
use crate::render::{RenderPlatform, RenderedCard};
use crate::{CoreError, callback, runtime};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewDeck {
    pub id: i64,
    pub name: String,
    pub leaf: String,
    pub depth: u32,
    pub cards: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewNotetype {
    pub id: i64,
    pub name: String,
    pub notes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewTag {
    pub name: String,
    pub notes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewOverview {
    pub description: String,
    pub decks: Vec<DeckPreviewDeck>,
    pub notetypes: Vec<DeckPreviewNotetype>,
    pub tags: Vec<DeckPreviewTag>,
    pub notes_in_collection: u64,
    pub sample_rows: Vec<DeckPreviewRow>,
    pub media_names: Vec<String>,
    /// The folder the rendered cards' media is decoded into.
    pub media_directory: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewQuery {
    pub text: String,
    pub deck: Option<i64>,
    pub notetype: Option<i64>,
    pub tag: Option<String>,
    pub not_in_collection: bool,
    pub notes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewRow {
    pub card_id: i64,
    pub note_id: i64,
    pub sort_field: String,
    pub card: String,
    pub note_cards: u32,
    /// Index into the overview's decks.
    pub deck: u32,
    /// Index into the overview's note types.
    pub notetype: u32,
    pub tags: String,
    pub in_collection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewField {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeckPreviewNote {
    pub note_id: i64,
    pub notetype: String,
    pub deck: String,
    pub card: String,
    pub fields: Vec<DeckPreviewField>,
    pub tags: Vec<String>,
    pub in_collection: bool,
    pub cards: Vec<i64>,
}

impl From<&PreviewDeck> for DeckPreviewDeck {
    fn from(deck: &PreviewDeck) -> Self {
        Self { id: deck.id, name: deck.name.clone(), leaf: deck.leaf.clone(), depth: deck.depth, cards: deck.cards }
    }
}
impl From<&PreviewNotetype> for DeckPreviewNotetype {
    fn from(kind: &PreviewNotetype) -> Self {
        Self { id: kind.id, name: kind.name.clone(), notes: kind.notes }
    }
}
impl From<&PreviewTag> for DeckPreviewTag {
    fn from(tag: &PreviewTag) -> Self {
        Self { name: tag.name.clone(), notes: tag.notes }
    }
}
impl From<DeckPreviewQuery> for PreviewQuery {
    fn from(query: DeckPreviewQuery) -> Self {
        Self {
            text: query.text,
            deck: query.deck,
            notetype: query.notetype,
            tag: query.tag,
            not_in_collection: query.not_in_collection,
            notes: query.notes,
        }
    }
}
impl From<PreviewRow> for DeckPreviewRow {
    fn from(row: PreviewRow) -> Self {
        Self {
            card_id: row.card_id,
            note_id: row.note_id,
            sort_field: row.sort_field,
            card: row.card,
            note_cards: row.note_cards,
            deck: row.deck,
            notetype: row.notetype,
            tags: row.tags,
            in_collection: row.in_collection,
        }
    }
}

/// An open preview. Letting it go removes nothing: the session it was opened
/// from owns the staging directory.
#[derive(Debug, uniffi::Object)]
pub struct DeckPreviewHandle {
    inner: Arc<DeckPreview>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum DeckPreviewOpenOutcome {
    Opened { preview: Arc<DeckPreviewHandle>, overview: DeckPreviewOverview },
    Refused { refusal: DeckImportRefusal },
}

#[derive(Debug, uniffi::Object)]
pub struct DeckPreviewOpenJob {
    outcome: Arc<Mutex<Option<DeckPreviewOpenOutcome>>>,
}

#[uniffi::export]
impl DeckPreviewOpenJob {
    /// The outcome once the job finished; none while it runs. Taken once.
    pub fn outcome(&self) -> Result<Option<DeckPreviewOpenOutcome>, CoreError> {
        callback::enter("DeckPreviewOpenJob::outcome");
        Ok(self.outcome.lock().unwrap_or_else(PoisonError::into_inner).take())
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DeckPreviewOpenStart {
    pub handle: JobHandle,
    pub result: Arc<DeckPreviewOpenJob>,
}

/// Each item of `items` as its FFI record.
fn records<'a, T: 'a, R: From<&'a T>>(items: &'a [T]) -> Vec<R> {
    items.iter().map(R::from).collect()
}

/// D2's overview as it crosses, with the folder rendered cards read media from.
fn overview(preview: &DeckPreview) -> DeckPreviewOverview {
    let read = preview.overview();
    let media_directory = preview.media_directory().to_string_lossy().into_owned();
    let sample_rows = read.sample_rows.iter().map(|row| DeckPreviewRow::from(row.clone())).collect();
    DeckPreviewOverview {
        media_directory,
        sample_rows,
        decks: records(&read.decks),
        tags: records(&read.tags),
        notetypes: records(&read.notetypes),
        media_names: read.media_names.clone(),
        notes_in_collection: read.notes_in_collection,
        description: read.description.clone(),
    }
}

#[uniffi::export]
impl DeckImportSession {
    /// D1: reads the session's staged package into memory as a job, and
    /// compares its GUIDs with the open collection's notes. A closed session
    /// answers `SessionClosed`.
    pub fn start_preview(&self) -> Result<DeckPreviewOpenStart, CoreError> {
        callback::enter("DeckImportSession::start_preview");
        let session = self.shared();
        let collection = runtime::host()?.collection().ok();
        let outcome = Arc::new(Mutex::new(None));
        let out = outcome.clone();
        let handle = jobs::start("deck preview open", runtime::engine()?.generation().0, move |job| {
            let opened = match session {
                Some(session) => DeckPreview::open(session, collection.as_ref(), job.cancel.engine_token()),
                None => Err(ApkgImportError::SessionClosed),
            };
            let cancelled = matches!(opened, Err(ApkgImportError::Cancelled));
            let value = match opened {
                Ok(preview) => {
                    let overview = overview(&preview);
                    DeckPreviewOpenOutcome::Opened {
                        preview: Arc::new(DeckPreviewHandle { inner: Arc::new(preview) }),
                        overview,
                    }
                }
                Err(error) => DeckPreviewOpenOutcome::Refused { refusal: refusal(error) },
            };
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
            if cancelled { Err(CoreError::Cancelled) } else { Ok(()) }
        })?;
        Ok(DeckPreviewOpenStart { handle, result: Arc::new(DeckPreviewOpenJob { outcome }) })
    }
}

#[uniffi::export]
impl DeckPreviewHandle {
    /// D3: the rows of `query` in sort-field order, from memory.
    pub fn search(&self, query: DeckPreviewQuery) -> Result<Vec<DeckPreviewRow>, CoreError> {
        callback::enter("DeckPreviewHandle::search");
        Ok(self.inner.search(&query.into()).into_iter().map(Into::into).collect())
    }

    /// D4: the note of `card_id`, none for a card the package lacks.
    pub fn note(&self, card_id: i64) -> Result<Option<DeckPreviewNote>, CoreError> {
        callback::enter("DeckPreviewHandle::note");
        Ok(self.inner.note_detail(card_id).map(|note| {
            let [deck, notetype, card] = note.labels;
            DeckPreviewNote {
                note_id: note.note_id,
                notetype,
                deck,
                card,
                fields: note.fields.into_iter().map(|(name, value)| DeckPreviewField { name, value }).collect(),
                tags: note.tags,
                in_collection: note.in_collection,
                cards: note.cards,
            }
        }))
    }

    /// D7: the window closed; a media decode still running stops.
    pub fn close(&self) -> Result<(), CoreError> {
        callback::enter("DeckPreviewHandle::close");
        self.inner.close();
        Ok(())
    }

    /// D5: `card_id` as review renders it, its media decoded first.
    pub fn render(&self, card_id: i64, platform: RenderPlatform) -> Result<RenderedCard, CoreError> {
        callback::enter("DeckPreviewHandle::render");
        let platform = match platform {
            RenderPlatform::Mac => engine::Platform::Mac,
            RenderPlatform::Ios => engine::Platform::Ios,
        };
        let cancel = meguri_engine::CancelToken::new();
        match self.inner.render(card_id, platform, &cancel) {
            Ok(card) => Ok(card.into()),
            Err(ApkgImportError::Engine(error)) => Err((*error).into()),
            Err(other) => Err(CoreError::Internal { message: format!("deck preview render: {other:?}") }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_crosses_unchanged() {
        let query = DeckPreviewQuery {
            text: "gato".into(),
            deck: Some(3),
            notetype: Some(4),
            tag: Some("A1".into()),
            not_in_collection: true,
            notes: true,
        };
        let crossed: PreviewQuery = query.into();
        assert_eq!(crossed.text, "gato");
        assert_eq!((crossed.deck, crossed.notetype), (Some(3), Some(4)));
        assert_eq!(crossed.tag.as_deref(), Some("A1"));
        assert!(crossed.not_in_collection && crossed.notes);
    }
}
