//! The Deck Preview (`package/deck-preview`): a read-only look inside an
//! inspected deck package before it is imported. Opening reads the staged
//! package collection once into memory, so every search, sort and render
//! afterwards answers from memory without opening a database. Media is
//! decoded from the session's archive copy only when a rendered card names
//! it. Nothing here writes the open collection, the package or its staged
//! collection.
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{self, AtomicBool};
use std::sync::{Arc, Mutex, PoisonError};

use meguri_engine::rendering::{DetachedCard, DetachedRenderer, Platform, RenderMode, RenderedCard};
use meguri_engine::{CancelToken, Collection, EngineError};
use meguri_model::card::Card;
use meguri_model::deck::Deck;
use meguri_model::ids::NoteId;
use meguri_model::note::Note;
use meguri_model::notetype::Notetype;
use meguri_model::proto::deck::DeckKind;
use meguri_storage::{ReadRows, ReaderRole};
use unicode_normalization::UnicodeNormalization;

use super::archive::{DeckArchive, MediaEntry};
use super::session::{ImportSession, unreadable};
use super::{ApkgImportError, ImportOutcome};

/// The folder under the session's staging directory that decoded media goes to.
const MEDIA_FOLDER: &str = "preview-media";
/// Where a file is written before it moves into the media folder, so no
/// partial file ever shares a name with a package's media.
const PARTIAL_FOLDER: &str = "preview-partial";
/// Read in pages, as an import gathers them.
const PAGE: usize = 5000;
/// How many cards the overview shows.
const SAMPLE_CARDS: usize = 8;
/// A table cell keeps this many characters; the card itself shows the rest.
const CELL_CHARS: usize = 400;

/// One deck of the package, in tree order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewDeck {
    pub id: i64,
    /// The full name with its parents, `::` between the parts.
    pub name: String,
    /// The last part of the name.
    pub leaf: String,
    /// 0 for a top-level deck.
    pub depth: u32,
    /// The cards whose home is this deck or one under it.
    pub cards: u64,
    /// The deck's own description, as the package stores it.
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewNotetype {
    pub id: i64,
    pub name: String,
    pub notes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewTag {
    pub name: String,
    pub notes: u64,
}

/// What the overview shows, beside the import facts the inspect gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewOverview {
    /// The description of the package's first top-level deck that has one.
    pub description: String,
    pub decks: Vec<PreviewDeck>,
    pub notetypes: Vec<PreviewNotetype>,
    pub tags: Vec<PreviewTag>,
    /// Notes whose GUID a note of the open collection already has.
    pub notes_in_collection: u64,
    /// The first cards in sort order, for the overview's samples.
    pub sample_rows: Vec<PreviewRow>,
    /// Every media name of the package, for case-insensitive lookups.
    pub media_names: Vec<String>,
}

/// One search of the package (`package/deck-preview` D3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewQuery {
    /// Words that must each appear in a field or a tag, case and accents ignored.
    pub text: String,
    /// A deck id: its cards and those of the decks under it.
    pub deck: Option<i64>,
    pub notetype: Option<i64>,
    /// A tag, matched case-insensitively, with its child tags.
    pub tag: Option<String>,
    /// Only notes the open collection does not hold.
    pub not_in_collection: bool,
    /// One row per note instead of one per card.
    pub notes: bool,
}

/// One table row (D3). Decks and note types are indexes into the
/// overview's lists, so a large result carries no repeated names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    /// The row's card; in notes mode, the note's first card that matched.
    pub card_id: i64,
    /// Whether the open collection holds the note.
    pub in_collection: bool,
    /// The home deck: an index into [`PreviewOverview::decks`].
    pub deck: u32,
    /// The note's sort field as one line of text, then its tags.
    pub sort_field: String,
    pub tags: String,
    /// An index into [`PreviewOverview::notetypes`], and the card's
    /// template name (`Cloze n` for cloze).
    pub notetype: u32,
    pub card: String,
    /// The number of the note's cards (Notes mode shows it).
    pub note_cards: u32,
    pub note_id: i64,
}

/// D4: one note's details below the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewNoteDetail {
    /// Field names and values, values as one line of text.
    pub fields: Vec<(String, String)>,
    pub tags: Vec<String>,
    /// The deck, note type and template the shown card has.
    pub labels: [String; 3],
    pub note_id: i64,
    pub in_collection: bool,
    /// The note's cards, in template order.
    pub cards: Vec<i64>,
}

struct NoteEntry {
    note: Note,
    kind: usize,
    tags: Vec<String>,
    /// The sort field as a line, and its folded form for ordering.
    sort_line: String,
    sort_key: String,
    /// Every field and tag, folded, separated by newlines.
    search: String,
    in_collection: bool,
    cards: Vec<usize>,
}

struct CardEntry {
    card: Card,
    note: usize,
    deck: usize,
    name: String,
}

struct DeckEntry {
    deck: PreviewDeck,
    /// The decks it holds, itself included, by index.
    subtree: Vec<usize>,
}

struct MediaState {
    archive: Option<DeckArchive>,
    by_name: HashMap<String, usize>,
    by_case: HashMap<String, usize>,
    /// Entries handled (written, or left out as damaged).
    written: HashSet<usize>,
    /// The case keys of the files on disk: two names that differ only in
    /// case would be one file on a case-insensitive volume.
    on_disk: HashSet<String>,
    /// The package's deck-wide files (`_` names: fonts, style sheets,
    /// scripts) are decoded with the first render.
    statics_written: bool,
}

/// An open preview. It keeps its session, so the session's staging stays
/// while the preview lives; ending the session does not end the preview.
pub struct DeckPreview {
    session: Arc<ImportSession>,
    kinds: Vec<Notetype>,
    notes: Vec<NoteEntry>,
    cards: Vec<CardEntry>,
    /// Card indexes in table order.
    ordered: Vec<usize>,
    card_index: HashMap<i64, usize>,
    note_index: HashMap<i64, usize>,
    decks: Vec<DeckEntry>,
    overview: PreviewOverview,
    renderer: DetachedRenderer,
    media: Mutex<MediaState>,
    media_dir: PathBuf,
    partial_dir: PathBuf,
    /// Set when the preview's window closed: a decode still running stops.
    closed: AtomicBool,
}

impl std::fmt::Debug for DeckPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckPreview").field("cards", &self.cards.len()).finish_non_exhaustive()
    }
}

/// Case-insensitive and accent-insensitive text for matching.
fn fold_for_search(text: &str) -> String {
    let stripped: String = text.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect();
    meguri_text::fold::folded(&stripped)
}

fn cell(text: String) -> String {
    if text.chars().count() <= CELL_CHARS {
        return text;
    }
    let mut short: String = text.chars().take(CELL_CHARS).collect();
    short.push('…');
    short
}

/// Inspector-only block spacing; H6 still owns media names and entities.
fn field_text(html: &str) -> String {
    static MARKUP: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        // Consume hidden blocks and other complete tags intact, so fragments
        // inside them cannot become boundaries. Quotes must be balanced.
        let attributes = r#"(?:\s+(?:[^<>"']|"[^"]*"|'[^']*')*)?"#;
        let boundary = format!(
            r"</?(?:p|div|li|ul|ol|dl|dt|dd|blockquote|pre|h[1-6]|table|thead|tbody|tfoot|tr|th|td|br|hr){attributes}/?>"
        );
        let tag = r#"<(?:[^<>"']|"[^"]*"|'[^']*')*>"#;
        // Consume unclosed blocks to EOF to avoid repeated scans; pass their
        // full text intact to H6 for its malformed-markup fallback.
        regex::Regex::new(&format!(
            r"(?si)<!--.*?(?:-->|\z)|<style.*?(?:</style>|\z)|<script.*?(?:</script>|\z)|(?P<boundary>(?:{boundary})+)|{tag}"
        ))
        .expect("valid inspector markup pattern")
    });
    let mut spaced = String::with_capacity(html.len());
    let mut copied = 0;
    for markup in MARKUP.captures_iter(html) {
        let found = markup.get(0).expect("markup match");
        spaced.push_str(&html[copied..found.start()]);
        if markup.name("boundary").is_some() {
            // Adjacent boundary tags are one match. Keep authored whitespace
            // on either side instead of adding another separator.
            if !spaced.ends_with(char::is_whitespace) && !html[found.end()..].starts_with(char::is_whitespace) {
                spaced.push(' ');
            }
        } else {
            spaced.push_str(found.as_str());
        }
        copied = found.end();
    }
    spaced.push_str(&html[copied..]);
    meguri_text::html::text_line_keep_media(&spaced)
}

/// A deck description as plain text: line breaks kept, markup removed and
/// entities decoded once.
fn plain_text(html: &str) -> String {
    static BREAKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)<br\s*/?>|</p\s*>|</div\s*>|</li\s*>").expect("valid pattern")
    });
    let broken = BREAKS.replace_all(html, "\n");
    let text = meguri_text::html::strip_markup(&broken);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut joined = lines.join("\n");
    while joined.contains("\n\n\n") {
        joined = joined.replace("\n\n\n", "\n\n");
    }
    joined.trim().to_owned()
}

fn split_tags(tags: &str) -> Vec<String> {
    tags.split_whitespace().map(str::to_owned).collect()
}

fn template_name(kind: &Notetype, card: &Card) -> String {
    if kind.config.kind == 1 {
        format!("Cloze {}", u32::from(card.ord) + 1)
    } else {
        kind.templates
            .iter()
            .find(|t| t.ord == u32::from(card.ord))
            .map_or_else(|| format!("Card {}", u32::from(card.ord) + 1), |t| t.name.clone())
    }
}

/// A name the media map gives that can be a file name in the preview's folder.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

impl DeckPreview {
    /// Reads `session`'s staged collection into memory. `collection` is the
    /// open collection, read once for the GUIDs it shares with the package.
    pub fn open(
        session: Arc<ImportSession>,
        collection: Option<&Collection>,
        cancel: &CancelToken,
    ) -> ImportOutcome<DeckPreview> {
        let context = session.context.clone();
        let opened = meguri_storage::deck_package::open_deck_candidate(
            &session.collection_path(),
            context.clock.as_ref(),
            context.random.as_ref(),
        )
        .map_err(|gate| super::corrupt(format!("candidate gate: {gate}")))?;
        let read = (|| -> ImportOutcome<(Vec<Deck>, Vec<Note>, Vec<Card>)> {
            let rows = opened.writer();
            let decks = rows.deck_rows().map_err(unreadable)?;
            let mut notes = Vec::new();
            let mut after = None;
            loop {
                cancel.check()?;
                let page = rows.notes_after(after, PAGE).map_err(unreadable)?;
                let Some(last) = page.last() else { break };
                after = Some(last.id);
                notes.extend(page);
            }
            let mut cards = Vec::new();
            let mut after = None;
            loop {
                cancel.check()?;
                let page = rows.cards_after(after, PAGE).map_err(unreadable)?;
                let Some(last) = page.last() else { break };
                after = Some(last.id);
                cards.extend(page);
            }
            Ok((decks, notes, cards))
        })();
        let (deck_rows, mut note_rows, card_rows) = match read {
            Ok(value) => value,
            Err(error) => {
                let _ = opened.close();
                return Err(error);
            }
        };
        // D2: a note with no card is not shown, so it reads no note type either.
        let carded: HashSet<NoteId> = card_rows.iter().map(|card| card.note_id).collect();
        note_rows.retain(|note| carded.contains(&note.id));
        let mut kinds: Vec<Notetype> = Vec::new();
        {
            let rows = opened.writer();
            let mut ids: Vec<_> = note_rows.iter().map(|note| note.notetype_id).collect();
            ids.sort();
            ids.dedup();
            for id in ids {
                match rows.notetype(id) {
                    Ok(Some(kind)) => kinds.push(kind),
                    Ok(None) => {}
                    Err(error) => {
                        let _ = opened.close();
                        return Err(unreadable(error));
                    }
                }
            }
        }
        opened.close().map_err(unreadable)?;
        cancel.check()?;

        let held = match collection {
            Some(collection) => guids_held(collection, &note_rows, cancel)?,
            None => HashSet::new(),
        };
        Self::build(session, kinds, deck_rows, note_rows, card_rows, &held, cancel)
    }

    fn build(
        session: Arc<ImportSession>,
        mut kinds: Vec<Notetype>,
        deck_rows: Vec<Deck>,
        note_rows: Vec<Note>,
        card_rows: Vec<Card>,
        held: &HashSet<String>,
        cancel: &CancelToken,
    ) -> ImportOutcome<DeckPreview> {
        kinds.sort_by(|a, b| meguri_text::fold::compare_folded(&a.name, &b.name));
        let kind_index: HashMap<i64, usize> = kinds.iter().enumerate().map(|(i, k)| (k.id.0, i)).collect();

        // Notes whose note type the package lacks have no card to show.
        let mut notes = Vec::with_capacity(note_rows.len());
        let mut note_index = HashMap::with_capacity(note_rows.len());
        for note in note_rows {
            let Some(&kind) = kind_index.get(&note.notetype_id.0) else { continue };
            let sort_line = meguri_text::html::text_line(&note.sort_field);
            let sort_key = meguri_text::fold::folded(&sort_line);
            let tags = split_tags(&note.tags);
            let mut search = String::new();
            for value in note.fields.split('\u{1f}') {
                search.push_str(&fold_for_search(&meguri_text::html::text_line_keep_media(value)));
                search.push('\n');
            }
            for tag in &tags {
                search.push_str(&fold_for_search(tag));
                search.push('\n');
            }
            let in_collection = held.contains(&note.guid);
            note_index.insert(note.id.0, notes.len());
            notes.push(NoteEntry { note, kind, tags, sort_line, sort_key, search, in_collection, cards: Vec::new() });
        }
        cancel.check()?;

        // The decks the cards name, with every parent, in tree order.
        let by_id: HashMap<i64, &Deck> = deck_rows.iter().map(|deck| (deck.id.0, deck)).collect();
        let by_name: HashMap<String, &Deck> = deck_rows.iter().map(|deck| (deck.human_name(), deck)).collect();
        let home = |card: &Card| if card.original_deck_id.0 == 0 { card.deck_id.0 } else { card.original_deck_id.0 };
        let mut named: BTreeMap<String, Option<&Deck>> = BTreeMap::new();
        for card in card_rows.iter().filter(|card| note_index.contains_key(&card.note_id.0)) {
            let name = by_id.get(&home(card)).map_or_else(|| "Default".to_owned(), |deck| deck.human_name());
            let parts: Vec<&str> = name.split("::").collect();
            for end in 1..=parts.len() {
                let path = parts[..end].join("::");
                let deck = by_name.get(&path).copied();
                named.entry(path).or_insert(deck);
            }
        }
        let mut paths: Vec<String> = named.keys().cloned().collect();
        paths.sort_by(|a, b| {
            let a: Vec<&str> = a.split("::").collect();
            let b: Vec<&str> = b.split("::").collect();
            for (x, y) in a.iter().zip(&b) {
                match meguri_text::fold::compare_folded(x, y) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            a.len().cmp(&b.len())
        });
        // A parent the package lacks gets an id below every package deck's,
        // so it never shares an id with one (package ids may be negative).
        let taken: HashSet<i64> = deck_rows.iter().map(|deck| deck.id.0).collect();
        let mut next_synthetic = taken.iter().copied().min().unwrap_or(0).min(0);
        let mut synthetic_id = || {
            loop {
                next_synthetic = next_synthetic.wrapping_sub(1);
                if !taken.contains(&next_synthetic) {
                    return next_synthetic;
                }
            }
        };
        let mut decks: Vec<DeckEntry> = Vec::with_capacity(paths.len());
        let mut path_index: HashMap<String, usize> = HashMap::new();
        for path in &paths {
            let deck = named.get(path).copied().flatten();
            let parts: Vec<&str> = path.split("::").collect();
            let description = deck
                .map(|deck| match &deck.kind.kind {
                    DeckKind::Normal(normal) => normal.description.clone(),
                    DeckKind::Filtered(_) => String::new(),
                })
                .unwrap_or_default();
            path_index.insert(path.clone(), decks.len());
            decks.push(DeckEntry {
                deck: PreviewDeck {
                    id: deck.map_or_else(&mut synthetic_id, |deck| deck.id.0),
                    name: path.clone(),
                    leaf: parts.last().copied().unwrap_or_default().to_owned(),
                    depth: (parts.len() - 1) as u32,
                    cards: 0,
                    description,
                },
                subtree: Vec::new(),
            });
        }
        for index in 0..decks.len() {
            let name = decks[index].deck.name.clone();
            let parts: Vec<&str> = name.split("::").collect();
            for end in 1..=parts.len() {
                if let Some(&ancestor) = path_index.get(&parts[..end].join("::")) {
                    decks[ancestor].subtree.push(index);
                }
            }
        }
        cancel.check()?;

        let mut cards = Vec::with_capacity(card_rows.len());
        let mut card_index = HashMap::with_capacity(card_rows.len());
        for card in card_rows {
            let Some(&note) = note_index.get(&card.note_id.0) else { continue };
            let name = by_id.get(&home(&card)).map_or_else(|| "Default".to_owned(), |deck| deck.human_name());
            let Some(&deck) = path_index.get(&name) else { continue };
            let template = template_name(&kinds[notes[note].kind], &card);
            card_index.insert(card.id.0, cards.len());
            notes[note].cards.push(cards.len());
            cards.push(CardEntry { card, note, deck, name: template });
        }
        for note in &mut notes {
            let card_rows = &cards;
            note.cards.sort_by_key(|&index| card_rows[index].card.ord);
        }
        let mut direct = vec![0_u64; decks.len()];
        for card in &cards {
            direct[card.deck] += 1;
        }
        for entry in &mut decks {
            entry.deck.cards = entry.subtree.iter().map(|&index| direct[index]).sum();
        }
        cancel.check()?;

        let mut ordered: Vec<usize> = (0..cards.len()).collect();
        ordered.sort_by(|&a, &b| {
            let (x, y) = (&cards[a], &cards[b]);
            notes[x.note]
                .sort_key
                .cmp(&notes[y.note].sort_key)
                .then(x.card.note_id.cmp(&y.card.note_id))
                .then(x.card.ord.cmp(&y.card.ord))
        });

        let mut kind_notes = vec![0_u64; kinds.len()];
        let mut tag_notes: BTreeMap<String, (String, u64)> = BTreeMap::new();
        // A note with no card is not shown (D2), so it counts nowhere.
        for note in notes.iter().filter(|note| !note.cards.is_empty()) {
            kind_notes[note.kind] += 1;
            let mut seen = HashSet::new();
            for tag in &note.tags {
                let key = tag.to_lowercase();
                if !seen.insert(key.clone()) {
                    continue;
                }
                let entry = tag_notes.entry(key).or_insert_with(|| (tag.clone(), 0));
                entry.1 += 1;
            }
        }
        let mut tags: Vec<PreviewTag> =
            tag_notes.into_values().map(|(name, notes)| PreviewTag { name, notes }).collect();
        tags.sort_by(|a, b| meguri_text::fold::compare_folded(&a.name, &b.name));
        let notetypes = kinds
            .iter()
            .zip(&kind_notes)
            .map(|(kind, &notes)| PreviewNotetype { id: kind.id.0, name: kind.name.clone(), notes })
            .collect();
        let description = decks
            .iter()
            .filter(|entry| entry.deck.depth == 0)
            .find_map(|entry| Some(plain_text(&entry.deck.description)).filter(|text| !text.is_empty()))
            .unwrap_or_default();
        let media_names = session.media.iter().map(|entry| entry.name.clone()).collect();
        let overview = PreviewOverview {
            description,
            decks: decks.iter().map(|entry| entry.deck.clone()).collect(),
            notetypes,
            tags,
            notes_in_collection: notes.iter().filter(|note| note.in_collection && !note.cards.is_empty()).count() as u64,
            sample_rows: Vec::new(),
            media_names,
        };

        let mut by_name = HashMap::new();
        let mut by_case = HashMap::new();
        for (index, entry) in session.media.iter().enumerate() {
            if !safe_name(&entry.name) {
                continue;
            }
            by_name.entry(entry.name.nfc().collect::<String>()).or_insert(index);
            by_case.entry(entry.name.nfc().collect::<String>().to_lowercase()).or_insert(index);
        }
        let media_dir = session.staging_path().join(MEDIA_FOLDER);
        std::fs::create_dir_all(&media_dir)?;
        let partial_dir = session.staging_path().join(PARTIAL_FOLDER);
        std::fs::create_dir_all(&partial_dir)?;
        let mut preview = DeckPreview {
            session,
            kinds,
            notes,
            cards,
            ordered,
            card_index,
            note_index,
            decks,
            overview,
            renderer: DetachedRenderer::new(),
            media: Mutex::new(MediaState {
                archive: None,
                by_name,
                by_case,
                written: HashSet::new(),
                on_disk: HashSet::new(),
                statics_written: false,
            }),
            media_dir,
            partial_dir,
            closed: AtomicBool::new(false),
        };
        preview.overview.sample_rows =
            preview.ordered.iter().take(SAMPLE_CARDS).map(|&index| preview.row(index)).collect();
        Ok(preview)
    }

    /// D7: the preview's window closed. Media decoding still running stops,
    /// and later renders decode nothing.
    pub fn close(&self) {
        self.closed.store(true, atomic::Ordering::Relaxed);
    }

    pub fn session(&self) -> &Arc<ImportSession> {
        &self.session
    }

    pub fn overview(&self) -> &PreviewOverview {
        &self.overview
    }

    /// The folder rendered cards read their media from.
    pub fn media_directory(&self) -> &std::path::Path {
        &self.media_dir
    }

    /// The rows of `query`, in sort-field order.
    pub fn search(&self, query: &PreviewQuery) -> Vec<PreviewRow> {
        let words: Vec<String> = query.text.split_whitespace().map(fold_for_search).collect();
        let deck_set: Option<HashSet<usize>> = query.deck.map(|id| {
            self.decks
                .iter()
                .find(|entry| entry.deck.id == id)
                .map(|entry| entry.subtree.iter().copied().collect())
                .unwrap_or_default()
        });
        let tag = query.tag.as_ref().map(|tag| tag.to_lowercase());
        let mut note_matches: Vec<Option<bool>> = vec![None; self.notes.len()];
        let mut seen_notes: HashSet<usize> = HashSet::new();
        let mut rows = Vec::new();
        for &index in &self.ordered {
            let card = &self.cards[index];
            if let Some(decks) = &deck_set
                && !decks.contains(&card.deck)
            {
                continue;
            }
            let matches = *note_matches[card.note].get_or_insert_with(|| {
                let note = &self.notes[card.note];
                if query.not_in_collection && note.in_collection {
                    return false;
                }
                if let Some(id) = query.notetype
                    && self.kinds[note.kind].id.0 != id
                {
                    return false;
                }
                if let Some(tag) = &tag
                    && !note.tags.iter().any(|own| {
                        let own = own.to_lowercase();
                        own == *tag || own.strip_prefix(tag.as_str()).is_some_and(|rest| rest.starts_with("::"))
                    })
                {
                    return false;
                }
                words.iter().all(|word| note.search.contains(word.as_str()))
            });
            if !matches {
                continue;
            }
            if query.notes && !seen_notes.insert(card.note) {
                continue;
            }
            rows.push(self.row(index));
        }
        rows
    }

    fn row(&self, index: usize) -> PreviewRow {
        let card = &self.cards[index];
        let note = &self.notes[card.note];
        PreviewRow {
            card_id: card.card.id.0,
            note_id: note.note.id.0,
            sort_field: cell(note.sort_line.clone()),
            card: card.name.clone(),
            note_cards: u32::try_from(note.cards.len()).unwrap_or(u32::MAX),
            deck: card.deck as u32,
            notetype: note.kind as u32,
            tags: cell(note.tags.join(" ")),
            in_collection: note.in_collection,
        }
    }

    /// The details of `card`'s note, or none for a card the package lacks.
    pub fn note_detail(&self, card: i64) -> Option<PreviewNoteDetail> {
        let card = &self.cards[*self.card_index.get(&card)?];
        let note = &self.notes[card.note];
        let kind = &self.kinds[note.kind];
        let values: Vec<&str> = note.note.fields.split('\u{1f}').collect();
        let fields = kind
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let value = values.get(index).copied().unwrap_or_default();
                (field.name.clone(), field_text(value))
            })
            .collect();
        Some(PreviewNoteDetail {
            labels: [self.decks[card.deck].deck.name.clone(), kind.name.clone(), card.name.clone()],
            note_id: note.note.id.0,
            fields,
            tags: note.tags.clone(),
            in_collection: note.in_collection,
            cards: note.cards.iter().map(|&index| self.cards[index].card.id.0).collect(),
        })
    }

    /// The note `note` holds, if the package has it.
    pub fn has_note(&self, note: i64) -> bool {
        self.note_index.contains_key(&note)
    }

    /// `card` as review renders it, with the media it names decoded into
    /// [`Self::media_directory`] first. A media file the package lacks or
    /// cannot decode is left out, as review leaves out a missing file.
    pub fn render(&self, card: i64, platform: Platform, cancel: &CancelToken) -> ImportOutcome<RenderedCard> {
        let index = *self.card_index.get(&card).ok_or_else(|| {
            ApkgImportError::Engine(Box::new(EngineError::NotFound {
                table: meguri_storage::Table::Cards,
                key: card.to_string(),
            }))
        })?;
        let entry = &self.cards[index];
        let note = &self.notes[entry.note];
        let parts = DetachedCard {
            card: entry.card.clone(),
            note: note.note.clone(),
            kind: self.kinds[note.kind].clone(),
            home_name: Some(self.decks[entry.deck].deck.name.clone()),
        };
        let rendered =
            self.renderer.render(parts, RenderMode::Preview, platform).map_err(|error| ApkgImportError::Engine(Box::new(error)))?;
        self.write_statics(cancel)?;
        let mut names = rendered.media_refs.clone();
        for text in [Some(&rendered.css), rendered.question.as_ref(), rendered.answer.as_ref()].into_iter().flatten() {
            names.extend(linked_names(text));
        }
        self.write_media(&names, cancel)?;
        Ok(rendered)
    }

    /// The package's `_` files, which a card's style sheet or script may
    /// name where no media reference shows (fonts, style sheets, scripts).
    /// Decoded under the media lock, so no render returns before them; only
    /// a complete pass marks them done.
    fn write_statics(&self, cancel: &CancelToken) -> ImportOutcome<()> {
        let mut state = self.media.lock().unwrap_or_else(PoisonError::into_inner);
        if state.statics_written {
            return Ok(());
        }
        let names: Vec<String> =
            self.session.media.iter().filter(|entry| entry.name.starts_with('_')).map(|entry| entry.name.clone()).collect();
        self.write_media_locked(&mut state, &names, cancel)?;
        state.statics_written = true;
        Ok(())
    }

    /// Decodes each named file the package holds into the media folder,
    /// once per preview.
    pub fn write_media(&self, names: &[String], cancel: &CancelToken) -> ImportOutcome<()> {
        let mut state = self.media.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_media_locked(&mut state, names, cancel)
    }

    fn write_media_locked(&self, state: &mut MediaState, names: &[String], cancel: &CancelToken) -> ImportOutcome<()> {
        for name in names {
            cancel.check()?;
            // A URL names the decoded file and a sound tag the literal one:
            // where both spellings are in the package, both are staged.
            let mut found: Vec<usize> = Vec::new();
            for candidate in [name.clone(), percent_decoded(name)] {
                let nfc: String = candidate.nfc().collect();
                if let Some(&index) = state.by_name.get(&nfc).or_else(|| state.by_case.get(&nfc.to_lowercase()))
                    && !found.contains(&index)
                {
                    found.push(index);
                }
            }
            for index in found {
                self.write_entry(state, index, cancel)?;
            }
        }
        Ok(())
    }

    /// Stages one media entry once. A payload that cannot be decoded is left
    /// out for good, as review leaves out a missing file; a file system
    /// failure is returned and the entry tried again by the next render.
    fn write_entry(&self, state: &mut MediaState, index: usize, cancel: &CancelToken) -> ImportOutcome<()> {
        {
            if state.written.contains(&index) || self.closed.load(atomic::Ordering::Relaxed) {
                return Ok(());
            }
            let case_key = self.session.media[index].name.nfc().collect::<String>().to_lowercase();
            if state.on_disk.contains(&case_key) {
                // Another spelling of this name is on disk already; the
                // resolver finds it without case.
                state.written.insert(index);
                return Ok(());
            }
            if state.archive.is_none() {
                let check = || cancel.is_cancelled() || self.closed.load(atomic::Ordering::Relaxed);
                state.archive = Some(DeckArchive::open(&self.session.source_path(), &check, self.session.decoded)?);
            }
            let entry: MediaEntry = self.session.media[index].clone();
            let target = self.media_dir.join(&entry.name);
            let partial = self.partial_dir.join(index.to_string());
            let _ = std::fs::remove_file(&partial);
            let mut file = File::options().write(true).create_new(true).open(&partial)?;
            let mut write_failure: Option<std::io::Error> = None;
            let decoded = {
                let check = || cancel.is_cancelled() || self.closed.load(atomic::Ordering::Relaxed);
                let archive = state.archive.as_mut().expect("opened above");
                archive.read_payload(&entry, &check, |part| {
                    file.write_all(part).map_err(|error| {
                        let detail = error.to_string();
                        write_failure = Some(error);
                        crate::Error::Io { detail }
                    })
                })
            };
            if let Some(error) = write_failure {
                let _ = std::fs::remove_file(&partial);
                return Err(error.into());
            }
            match decoded {
                Ok(_) => {
                    let published = file.flush().and_then(|()| std::fs::rename(&partial, &target));
                    if let Err(error) = published {
                        let _ = std::fs::remove_file(&partial);
                        return Err(error.into());
                    }
                    state.written.insert(index);
                    state.on_disk.insert(case_key);
                }
                Err(crate::Error::Cancelled) => {
                    let _ = std::fs::remove_file(&partial);
                    return Err(ApkgImportError::Cancelled);
                }
                Err(error) => {
                    // A damaged payload shows as a missing file, as in review.
                    tracing::warn!(%error, "deck preview media");
                    let _ = std::fs::remove_file(&partial);
                    state.written.insert(index);
                }
            }
        }
        Ok(())
    }
}

/// The local files a card's style sheet or markup links beyond its media
/// references: `url(...)` in CSS and any element's `src` or `href`. Remote
/// and inline addresses are left out.
fn linked_names(text: &str) -> Vec<String> {
    static LINKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)url\(\s*(?:"([^"]+)"|'([^']+)'|([^)\s'"]+))\s*\)|\b(?:src|href)\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s"'>]+))"#,
        )
        .expect("valid pattern")
    });
    LINKS
        .captures_iter(text)
        .filter_map(|found| {
            // A style sheet's url() is read as written; an attribute's value is
            // HTML, so its entities name the file (`&amp;` is `&`).
            if let Some(css) = (1..=3).find_map(|group| found.get(group)) {
                return Some(css.as_str().trim().to_owned());
            }
            (4..=6)
                .find_map(|group| found.get(group))
                .map(|attribute| attribute_text(attribute.as_str().trim()))
        })
        .filter(|address| !address.is_empty() && !address.contains(':') && !address.starts_with("//") && !address.starts_with('#'))
        .map(|address| {
            // A page's base is the media folder: `/name` and `./name` name the same file.
            let relative = address.strip_prefix("./").or_else(|| address.strip_prefix('/')).unwrap_or(&address);
            relative.split(['?', '#']).next().unwrap_or_default().to_owned()
        })
        .filter(|name| safe_name(name))
        .collect()
}

/// An attribute value's character references decoded as a page reads them
/// (`&amp;`, `&apos;`, `&#39;`, `&#x27;`, ...); an `&` that starts none stays.
fn attribute_text(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        // A reference is short: look for its `;` in the next few bytes only.
        let cut = (0..=rest.len().min(11)).rev().find(|at| rest.is_char_boundary(*at)).unwrap_or(0);
        let window = &rest[..cut];
        let decoded = window.find(';').and_then(|end| {
            let name = &rest[1..end];
            let character = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(digits) => u32::from_str_radix(digits, 16).ok(),
                        None => number.parse().ok(),
                    };
                    code.and_then(char::from_u32)
                }
            };
            character.map(|character| (character, end + 1))
        });
        match decoded {
            Some((character, length)) => {
                text.push(character);
                rest = &rest[length..];
            }
            None => {
                text.push('&');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    text
}

/// `%XX` sequences decoded, as a page's URL path is decoded before it names
/// a file; the name as given when it is not valid percent-encoded UTF-8.
fn percent_decoded(name: &str) -> String {
    if !name.contains('%') {
        return name.to_owned();
    }
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[at + 1]), hex(bytes[at + 2]))
        {
            out.push(high << 4 | low);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| name.to_owned())
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The GUIDs of `notes` that a note of the open collection holds.
fn guids_held(collection: &Collection, notes: &[Note], cancel: &CancelToken) -> ImportOutcome<HashSet<String>> {
    let wanted: HashSet<&[u8]> = notes.iter().map(|note| note.guid.as_bytes()).collect();
    let lease = collection.reader(ReaderRole::Query).map_err(|error| ApkgImportError::Engine(Box::new(error)))?;
    let rows = lease.snapshot().map_err(|error| ApkgImportError::Engine(Box::new(error)))?;
    let mut held = HashSet::new();
    let mut after: Option<NoteId> = None;
    loop {
        cancel.check()?;
        let page = rows.note_identities_after(after, PAGE).map_err(unreadable)?;
        let Some(last) = page.last() else { break };
        after = Some(last.id);
        for identity in page {
            if wanted.contains(identity.guid.as_slice())
                && let Ok(guid) = String::from_utf8(identity.guid)
            {
                held.insert(guid);
            }
        }
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::{field_text, linked_names, percent_decoded, plain_text};

    #[test]
    fn repeated_unclosed_field_blocks_keep_h6_fallback() {
        for opening in ["<script>", "<style>", "<!-- >", "<script", "<style", "<!--"] {
            let html = format!("{opening}<p>A</p><p>B</p>&amp;[sound:voice.mp3]").repeat(128);
            assert_eq!(field_text(&html), "AB&voice.mp3".repeat(128), "{opening}");
        }
    }

    #[test]
    fn style_sheets_and_markup_name_their_local_files() {
        let css = r#".card { background: url("bg.png"); } @font-face { src: url(_f.woff2) } .x { background: url(https://e.org/a.png) }"#;
        assert_eq!(linked_names(css), vec!["bg.png".to_owned(), "_f.woff2".to_owned()]);
        let html = r##"<link href="extra.css"><script src='./run.js?v=2'></script><a href="#top">t</a><img src="data:x">"##;
        assert_eq!(linked_names(html), vec!["extra.css".to_owned(), "run.js".to_owned()]);
        let awkward = r#".a { background: url("bg (1).png") } .b { background: url('/top.png') } <script src="it's.js"></script>"#;
        assert_eq!(linked_names(awkward), vec!["bg (1).png".to_owned(), "top.png".to_owned(), "it's.js".to_owned()]);
        let html = r#"<link rel=stylesheet href=extra.css><link href="run&amp;more.css"> .c { background: url(a&amp;b.png) }"#;
        assert_eq!(linked_names(html), vec!["extra.css".to_owned(), "run&more.css".to_owned(), "a&amp;b.png".to_owned()]);
        let entities = r#"<script src='it&apos;s.js'></script><link href="a&#X27;b.css?v=1&t=2"><img src="&what.png">"#;
        assert_eq!(linked_names(entities), vec!["it's.js".to_owned(), "a'b.css".to_owned(), "&what.png".to_owned()]);
        let long = format!("<img src=\"{}é;x.png\">", "&".repeat(20_000));
        assert_eq!(linked_names(&long), vec![format!("{}é;x.png", "&".repeat(20_000))]);
    }

    #[test]
    fn percent_sequences_decode_and_others_stay() {
        let cases = [
            ("my%20pic.png", "my pic.png"),
            ("caf%C3%A9.mp3", "café.mp3"),
            ("100%.png", "100%.png"),
            ("a%2", "a%2"),
            ("bad%FF.png", "bad%FF.png"),
        ];
        for (given, wanted) in cases {
            assert_eq!(percent_decoded(given), wanted, "{given}");
        }
    }

    #[test]
    fn a_description_keeps_its_lines_without_markup() {
        let cases = [
            ("<p>One &amp; two</p><p>Three<br>four</p>", "One & two\nThree\nfour"),
            ("  <b>Bold</b>  ", "Bold"),
            ("&amp;lt;", "&lt;"),
        ];
        for (given, wanted) in cases {
            assert_eq!(plain_text(given), wanted, "{given}");
        }
    }
}
