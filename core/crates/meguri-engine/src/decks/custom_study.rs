//! Deck-scoped Custom Study (filtered-study F5). Every effect, including
//! remembered choices and selection, belongs to the same undo journal.
use super::{filtered::{self, Definition, Term, invalid}, names, require, save_in, select_in};
use crate::{Collection, EngineError, OpResult};
use meguri_model::{ids::DeckId, proto::deck::DeckKind};
use meguri_search::builder::{BuiltItem, build};
use meguri_storage::{ReadRows, WriteScope, ConfigValue};
use meguri_sched::model::sched_config::SchedConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode { IncreaseNew, IncreaseReview, Forgotten, Ahead, PreviewNew, ByState }
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State { New, Due, Review, All }
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub mode: Mode,
    pub amount: i32,
    pub state: State,
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defaults {
    pub active: Active,
    pub available_new: u32,
    pub available_review: u32,
    pub extend_new: i32,
    pub extend_review: i32,
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
}
fn normal(rows: &impl ReadRows, id: DeckId) -> Result<meguri_model::deck::Deck, EngineError> {
    let deck = require(rows, id)?;
    if !matches!(deck.kind.kind, DeckKind::Normal(_)) { return Err(invalid("Custom Study requires a normal deck")); }
    Ok(deck)
}
fn literal(item: BuiltItem) -> Result<String, EngineError> {
    build(&item).map_err(|_| invalid("This name cannot be represented by a literal search"))
}
fn tags(rows: &impl ReadRows, id: DeckId, key: &str) -> Result<Vec<String>, EngineError> {
    Ok(match rows.config_value(&format!("_deck_{}_{key}", id.0))? {
        Some(ConfigValue::Array(values)) => values.into_iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    })
}
pub fn defaults(collection: &Collection, id: DeckId) -> Result<Defaults, EngineError> {
    let reader = collection.reader(meguri_storage::ReaderRole::Query)?;
    let snapshot = reader.snapshot()?;
    let rows = &*snapshot;
    let context = crate::browse::search::search_context(collection, rows)?;
    let deck = normal(rows, id)?;
    let DeckKind::Normal(ref n) = deck.kind.kind else { unreachable!() };
    let scope = rows.deck_rows()?.iter().filter(|d| !super::is_filtered(d) &&
        (d.id == id || names::descendant(&d.name, &deck.name))).map(|d| d.id).collect::<Vec<_>>();
    let (available_new, available_review) = rows.study_availability(&scope, context.today)?;
    Ok(Defaults { active: active_in(rows, id, context.today)?, available_new, available_review,
        extend_new: i32::try_from(n.extend_new).unwrap_or(i32::MAX),
        extend_review: i32::try_from(n.extend_review).unwrap_or(i32::MAX),
        include_tags: tags(rows, id, "customStudyIncludeTags")?,
        exclude_tags: tags(rows, id, "customStudyExcludeTags")? })
}
fn extend_in(scope: &mut WriteScope<'_>, id: DeckId, request: &Request, today: u32, token: u64) -> Result<(), EngineError> {
    if !(-99_999..=99_999).contains(&request.amount) {
        return Err(invalid("Daily limit adjustments must be between -99999 and 99999"));
    }
    let source = normal(scope, id)?;
    let parents = SchedConfig::new(scope).apply_all_parent_limits()?;
    let targets = scope.deck_rows()?.into_iter().filter(|d| d.id == id ||
        (parents && !super::is_filtered(d) && names::descendant(&source.name, &d.name)))
        .map(|d| d.id.0).collect::<Vec<_>>();
    let receipt = Receipt { source: id.0, day: today, new: request.mode == Mode::IncreaseNew,
        amount: request.amount, token, targets: targets.clone() };
    for target in targets {
        let mut deck = require(scope, DeckId(target))?;
        let mut data = data(&deck)?;
        // A fresh adjustment discards unverifiable bookkeeping, without
        // reversing any of its past effects on real counters.
        let mut current = Vec::new();
        for receipt in data.receipts {
            if receipt.day == today && valid_receipt(scope, &receipt)? { current.push(receipt); }
        }
        data.receipts = current;
        if deck.common.last_day_studied != today {
            deck.common.last_day_studied = today;
            deck.common.new_studied = 0; deck.common.review_studied = 0;
            deck.common.learning_studied = 0; deck.common.milliseconds_studied = 0;
        }
        let counter = if receipt.new { &mut deck.common.new_studied } else { &mut deck.common.review_studied };
        *counter = counter.checked_sub(request.amount).ok_or_else(|| invalid("The daily limit adjustment is too large"))?;
        if request.amount != 0 { data.receipts.push(receipt.clone()); }
        put_data(&mut deck, &data)?;
        if deck.id == id && request.amount > 0 {
            let DeckKind::Normal(ref mut n) = deck.kind.kind else { unreachable!() };
            if receipt.new { n.extend_new = request.amount as u32; }
            else { n.extend_review = request.amount as u32; }
        }
        save_in(scope, deck)?;
    }
    Ok(())
}
fn definition_for(deck_scope: String, request: &Request) -> Result<Definition, EngineError> {
    if request.amount < 1 { return Err(invalid("Provide a positive day count or card limit")); }
    let (search, limit, order, reschedule) = match request.mode {
        Mode::Forgotten => {
            if request.amount > 30 { return Err(invalid("Forgotten card days must be between 1 and 30")); }
            (format!("rated:{}:1", request.amount), 99_999, 1, false)
        },
        Mode::Ahead => (format!("prop:due<={}", request.amount), 99_999, 6, true),
        Mode::PreviewNew => (format!("is:new added:{}", request.amount), 99_999, 5, false),
        Mode::ByState => {
            let (s, order, reschedule) = match request.state {
                State::New => ("is:new", 5, true), State::Due => ("is:due", 6, true),
                State::Review => ("-is:new", 1, true), State::All => ("", 1, false),
            };
            (s.to_owned(), request.amount as u32, order, reschedule)
        },
        _ => return Err(invalid("A search mode is required")),
    };
    let mut operands = vec![deck_scope];
    if !search.is_empty() { operands.push(format!("({search})")); }
    if request.mode == Mode::ByState {
        if !request.include_tags.is_empty() {
            let included = request.include_tags.iter().map(|t| literal(BuiltItem::Tag(t.clone()))).collect::<Result<Vec<_>, _>>()?;
            operands.push(format!("({})", included.join(" OR ")));
        }
        for t in &request.exclude_tags { operands.push(format!("-({})", literal(BuiltItem::Tag(t.clone()))?)); }
    }
    Ok(Definition { name: "Custom Study Session".into(),
        terms: vec![Term { search: operands.join(" "), limit, order }], reschedule, ..Definition::default() })
}
pub fn custom(collection: &Collection, id: DeckId, request: Request) -> Result<OpResult<DeckId>, EngineError> {
    custom_controlled(collection, id, request, crate::CancelToken::new())
}
pub fn custom_controlled(collection: &Collection, id: DeckId, request: Request, cancel: std::sync::Arc<crate::CancelToken>) -> Result<OpResult<DeckId>, EngineError> {
    run_custom(collection, id, request, None, false, false, cancel)
}

/// The UI supplies the state it read. Compare again on the writer, including
/// receipts on each affected parent and the shared session's current definition.
pub fn manage_controlled(collection: &Collection, id: DeckId, request: Request, expected: String,
    replace_daily: bool, clear_session: bool, cancel: std::sync::Arc<crate::CancelToken>) -> Result<OpResult<DeckId>, EngineError> {
    run_custom(collection, id, request, Some(expected), replace_daily, clear_session, cancel)
}
fn run_custom(collection: &Collection, id: DeckId, request: Request, expected: Option<String>,
    replace_daily: bool, clear_session: bool, cancel: std::sync::Arc<crate::CancelToken>) -> Result<OpResult<DeckId>, EngineError> {
    collection.check_rollover()?;
    let c = collection.clone();
    collection.run(filtered::study_spec(crate::undo::names::CUSTOM_STUDY).cancel(cancel), move |ctx| {
        let salt = ctx.random().next_u64() as i64;
        let scope = ctx.scope();
        normal(scope, id)?;
        let context = crate::browse::search::search_context(&c, scope)?;
        if let Some(expected) = &expected {
            let active = active_in(scope, id, context.today)?;
            if &active.token != expected {
                return Err(EngineError::Stale { table: meguri_storage::Table::Decks, key: id.0.to_string() });
            }
            if clear_session {
                let session = active.session.ok_or_else(|| invalid("The custom session changed"))?;
                filtered::return_home_in(scope, session.deck)?;
                let mut deck = require(scope, session.deck)?;
                let mut data = data(&deck)?; data.session = None;
                put_data(&mut deck, &data)?; save_in(scope, deck)?;
                return Ok(id);
            }
            if replace_daily && matches!(request.mode, Mode::IncreaseNew | Mode::IncreaseReview) {
                remove_daily_in(scope, id, request.mode == Mode::IncreaseNew, context.today)?;
                if request.amount == 0 { return Ok(id); }
            }
        }
        if matches!(request.mode, Mode::IncreaseNew | Mode::IncreaseReview) {
            extend_in(scope, id, &request, context.today, salt as u64)?;
            return Ok(id);
        }
        let def = definition_for(super::search_scope::deck(scope, id)?, &request)?;
        let rows = scope.deck_rows()?;
        let previous = names::find(&rows, &names::native_name(&def.name));
        if previous.is_some_and(|d| !super::is_filtered(d)) {
            return Err(invalid("A normal deck named Custom Study Session already exists"));
        }
        if let Some(deck) = previous { filtered::return_home_in(scope, deck.id)?; }
        let selected = filtered::save_definition_in(scope, previous.map(|d| d.id), &def)?;
        if filtered::gather_in(scope, selected, &context, salt)? == 0 { return Err(super::refused(super::Refusal::NoMatches)); }
        if request.mode == Mode::ByState {
            for (key, values) in [("customStudyIncludeTags", &request.include_tags), ("customStudyExcludeTags", &request.exclude_tags)] {
                scope.set_config(&format!("_deck_{}_{key}", id.0),
                    &ConfigValue::Array(values.iter().cloned().map(ConfigValue::String).collect()))?;
            }
        }
        let mut session = require(scope, selected)?;
        let mut data = data(&session)?;
        data.session = Some(SessionReceipt { source: id.0, token: salt as u64,
            definition: session.kind.to_bytes().into_owned(), request: request.clone() });
        put_data(&mut session, &data)?;
        save_in(scope, session)?;
        select_in(scope, selected)?;
        Ok(selected)
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct StudyData {
    #[serde(default)] receipts: Vec<Receipt>,
    #[serde(default)] session: Option<SessionReceipt>,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Receipt {
    source: i64, day: u32, new: bool, amount: i32, token: u64, targets: Vec<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SessionReceipt {
    source: i64, token: u64, definition: Vec<u8>, request: Request,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSession { pub deck: DeckId, pub request: Request }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub new_amount: Option<i32>, pub review_amount: Option<i32>,
    pub session: Option<ActiveSession>, pub token: String,
}
fn data(deck: &meguri_model::deck::Deck) -> Result<StudyData, EngineError> {
    meguri_model::schema11::deck::custom_study_data(&deck.common)
        .map(|s| serde_json::from_str(&s).map_err(|_| invalid("Unreadable study receipts")))
        .unwrap_or_else(|| Ok(StudyData::default()))
}
fn put_data(deck: &mut meguri_model::deck::Deck, data: &StudyData) -> Result<(), EngineError> {
    let encoded = serde_json::to_string(data).map_err(|_| invalid("Invalid study receipts"))?;
    meguri_model::schema11::deck::set_custom_study_data(&mut deck.common, &encoded)
        .map_err(|_| invalid("Invalid study receipts"))?;
    Ok(())
}
fn valid_receipt(rows: &impl ReadRows, receipt: &Receipt) -> Result<bool, EngineError> {
    if receipt.targets.is_empty() || !receipt.targets.contains(&receipt.source) { return Ok(false); }
    for id in &receipt.targets {
        let Some(deck) = rows.deck(DeckId(*id))? else { return Ok(false); };
        if super::is_filtered(&deck) || deck.common.last_day_studied != receipt.day ||
            !data(&deck)?.receipts.contains(receipt) { return Ok(false); }
    }
    Ok(true)
}
fn active_in(rows: &impl ReadRows, id: DeckId, today: u32) -> Result<Active, EngineError> {
    let deck = normal(rows, id)?;
    let owned = data(&deck)?.receipts.into_iter()
        .filter(|r| r.source == id.0 && r.day == today).collect::<Vec<_>>();
    let mut totals = [0i32; 2]; let mut valid = [true; 2]; let mut checks = Vec::new();
    for receipt in &owned {
        let index = usize::from(!receipt.new);
        let current = valid_receipt(rows, receipt)?;
        checks.push(current); valid[index] &= current;
        totals[index] = totals[index].checked_add(receipt.amount).ok_or_else(|| invalid("Study adjustment overflow"))?;
    }
    let decks = rows.deck_rows()?;
    let shared = names::find(&decks, &names::native_name("Custom Study Session"));
    let mut session = None;
    // Include the single shared deck even if another source owns it or it has
    // no receipt. A stale form may not take over a replacement session.
    let shared_image = if let Some(deck) = shared {
        let data = data(deck)?;
        let definition = deck.kind.to_bytes();
        if super::is_filtered(deck) {
            if let Some(receipt) = &data.session {
                if receipt.source == id.0 && receipt.definition.as_slice() == definition.as_ref() &&
                    !rows.deck_card_ids_page(deck.id, None)?.is_empty() {
                    session = Some(ActiveSession { deck: deck.id, request: receipt.request.clone() });
                }
            }
        }
        Some((deck.id.0, deck.name.clone(), definition.into_owned(), data.session))
    } else { None };
    let token = serde_json::to_string(&(today, &owned, checks, shared_image))
        .map_err(|_| invalid("Invalid active study settings"))?;
    let has_new = owned.iter().any(|r| r.new);
    let has_review = owned.iter().any(|r| !r.new);
    Ok(Active { new_amount: (valid[0] && has_new).then_some(totals[0]),
        review_amount: (valid[1] && has_review).then_some(totals[1]), session, token })
}
fn remove_daily_in(scope: &mut WriteScope<'_>, id: DeckId, new: bool, today: u32) -> Result<(), EngineError> {
    let owned = data(&normal(scope, id)?)?.receipts.into_iter()
        .filter(|r| r.source == id.0 && r.day == today && r.new == new).collect::<Vec<_>>();
    // Validate every counter before touching any of them. The original targets
    // remain authoritative after reparenting or a parent-limit preference edit.
    for receipt in &owned {
        if !valid_receipt(scope, receipt)? { return Err(invalid("Study counters changed. The previous adjustment cannot be cleared.")); }
    }
    for receipt in owned {
        for target in &receipt.targets {
            let mut deck = require(scope, DeckId(*target))?;
            let mut data = data(&deck)?;
            let counter = if new { &mut deck.common.new_studied } else { &mut deck.common.review_studied };
            *counter = counter.checked_add(receipt.amount).ok_or_else(|| invalid("Study counter overflow"))?;
            data.receipts.retain(|r| r != &receipt);
            put_data(&mut deck, &data)?; save_in(scope, deck)?;
        }
    }
    Ok(())
}
