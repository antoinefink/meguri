// SPDX-License-Identifier: MIT
use super::super::input::Custom;
use super::*;
use meguri_model::{
    card::{CardQueue, CardType},
    ids::DeckConfigId,
    proto::{
        ProtoBlob,
        deck::{DeckCommon, DeckKind, DeckKindMessage, FilteredDeck, SearchTerm},
    },
    time::EpochSecs,
    usn::Usn,
};
use meguri_search::{
    Plan, SearchContext, SearchMode, SearchNotetypes,
    builder::build,
    filter_tokens::{DeckValue, Value as FilterValue},
};
use meguri_storage::{Cell, paging::FilteredGather};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CUSTOM_NAME: &str = "Custom Study Session";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeckAction {
    kind: String,
    deck_id: String,
}

fn register(c: &Connection) -> Result<()> {
    meguri_search::sqlfns::register(c)?;
    meguri_sched::sqlfns::register(c)?;
    Ok(())
}
fn random() -> Result<u64> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|_| Error::new("storage_unavailable"))?;
    Ok(u64::from_le_bytes(bytes))
}
fn context(c: &Connection, now: i64, west: i32) -> Result<SearchContext> {
    let day = day(c, now, west)?;
    Ok(SearchContext {
        now: now.div_euclid(1000),
        today: day.today,
        next_day_at: day.next_day_at,
        learn_ahead_secs: timing::collapse_time(integer(c, "collapseTime")?),
        current_deck: DeckId(
            integer(c, "curDeck")?
                .and_then(|n| i64::try_from(n).ok())
                .unwrap_or(1),
        ),
        normalize_note_text: boolean(c, "normalize_note_text", true)?,
        ignore_accents: boolean(c, "ignoreAccentsInSearch", false)?,
        fold: Default::default(),
    })
}
fn filtered(deck: &Deck) -> Result<&FilteredDeck> {
    match &deck.kind.kind {
        DeckKind::Filtered(f) => Ok(f),
        _ => Err(invalid()),
    }
}
fn plan(c: &Connection, text: &str, context: &SearchContext) -> Result<Plan> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let query = meguri_search::parse(text).map_err(|_| invalid())?;
    Plan::build(
        &query,
        SearchMode::Cards,
        context,
        &SearchNotetypes::read(&rows).map_err(storage)?,
    )
    .map_err(|_| invalid())
}
fn cells(plan: &Plan) -> Vec<Cell> {
    plan.params()
        .iter()
        .map(|p| match p {
            meguri_search::Param::Integer(i) => Cell::Integer(*i),
            meguri_search::Param::Real(f) => Cell::Real(*f),
            meguri_search::Param::Text(t) => Cell::text(t.clone()),
        })
        .collect()
}
fn gather(
    c: &Connection,
    context: &SearchContext,
    plan: &Plan,
    order: u32,
    limit: u32,
    salt: i64,
) -> Result<Vec<CardId>> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let decks = rows
        .deck_rows()
        .map_err(storage)?
        .into_iter()
        .filter(|d| matches!(d.kind.kind, DeckKind::Filtered(_)))
        .map(|d| d.id)
        .collect::<Vec<_>>();
    rows.filtered_card_ids(FilteredGather {
        search_from: plan.from_sql(),
        search_predicate: plan.predicate_sql(),
        search_params: &cells(plan),
        filtered: &decks,
        order,
        limit,
        today: context.today,
        now: context.now,
        salt,
    })
    .map_err(storage)
}
fn members(c: &Connection, id: DeckId) -> Result<Vec<CardId>> {
    let mut q = c.prepare("SELECT id FROM cards WHERE did=?1 ORDER BY id")?;
    Ok(q.query_map([id.0], |r| r.get::<_, i64>(0).map(CardId))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}
fn release(c: &Connection, stamps: &write::Stamps, deck: &Deck) -> Result<usize> {
    let preview = !filtered(deck)?.reschedule;
    let rows = meguri_storage::paging::BorrowedRows(c);
    let mut changed = 0;
    for id in members(c, deck.id)? {
        let mut card = card(c, id.0)?;
        let zero = preview
            && card.original_deck_id.0 != 0
            && card.card_type == CardType::Review
            && card.queue == CardQueue::Preview
            && card.original_due == 0
            && rows
                .deck(card.original_deck_id)
                .map_err(storage)?
                .is_some_and(|home| matches!(home.kind.kind, DeckKind::Normal(_)));
        if zero {
            card.due = 0;
        }
        if meguri_sched::model::card_sched::return_from_filtered(&mut card) {
            save_schedule(c, stamps, &card, false)?;
            changed += 1;
        }
    }
    Ok(changed)
}
fn assign(
    c: &Connection,
    stamps: &write::Stamps,
    target: DeckId,
    ids: &[CardId],
    start: usize,
    reschedule: bool,
) -> Result<()> {
    for (index, id) in ids.iter().enumerate() {
        let mut card = card(c, id.0)?;
        card.original_deck_id = card.deck_id;
        card.original_due = card.due;
        card.deck_id = target;
        if card.due > 0 {
            card.due = i32::try_from(start + index)
                .ok()
                .and_then(|n| (-100_000_i32).checked_add(n))
                .ok_or_else(invalid)?;
        }
        if !reschedule {
            card.queue = CardQueue::Review;
        }
        save_schedule(c, stamps, &card, false)?;
    }
    Ok(())
}

pub(super) fn deck_action(c: &Connection, now: i64, west: i32, value: &Value) -> Result<()> {
    let action: DeckAction = decode(value)?;
    let id = id(&json!(action.deck_id))?;
    if action.kind == "unbury" {
        return unbury(c, now, id);
    }
    if !matches!(action.kind.as_str(), "rebuild" | "return_cards") {
        return Err(invalid());
    }
    let deck = deck(c, id)?;
    let f = filtered(&deck)?;
    if action.kind == "return_cards" {
        let stamps = write::Stamps::read(c, now)?;
        let count = release(c, &stamps, &deck)?;
        let mut updated = deck.clone();
        let mut data = study_data(&updated)?;
        let receipt = data.session.take().is_some();
        if receipt {
            put_study_data(&mut updated, &data)?;
            save_deck(c, &stamps, &updated)?;
        }
        if count != 0 || receipt {
            stamps.save(c)?;
        }
        return Ok(());
    }
    register(c)?;
    let ctx = context(c, now, west)?;
    if !(1..=2).contains(&f.search_terms.len()) {
        return Err(invalid());
    }
    let plans = f
        .search_terms
        .iter()
        .map(|term| {
            if !(0..=10).contains(&term.order) {
                return Err(invalid());
            }
            plan(c, &term.search, &ctx)
        })
        .collect::<Result<Vec<_>>>()?;
    super::super::queue::maintain(c, now, west)?;
    let stamps = write::Stamps::read(c, now)?;
    // Both terms are validated before releasing the old assignments. SQL and
    // runtime pattern failures still roll the outer guarded transaction back.
    let mut changed = release(c, &stamps, &deck)?;
    let salt = random()? as i64;
    let mut count = 0;
    for (term, plan) in f.search_terms.iter().zip(plans) {
        let ids = gather(c, &ctx, &plan, term.order as u32, term.limit, salt)?;
        assign(c, &stamps, deck.id, &ids, count, f.reschedule)?;
        count += ids.len();
        changed += ids.len();
    }
    if changed != 0 {
        stamps.save(c)?;
    }
    Ok(())
}
fn unbury(c: &Connection, now: i64, id: i64) -> Result<()> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let Some(source) = rows.deck(DeckId(id)).map_err(storage)? else {
        return Ok(());
    };
    let ids = rows
        .deck_rows()
        .map_err(storage)?
        .into_iter()
        .filter(|d| d.id == source.id || descendant(&d.name, &source.name))
        .map(|d| d.id.0)
        .collect::<Vec<_>>();
    let ids = serde_json::to_string(&ids).map_err(|_| unsupported())?;
    let mut statement = c.prepare("SELECT id FROM cards WHERE did IN (SELECT value FROM json_each(?1)) AND queue IN (-2,-3) ORDER BY id")?;
    let targets = statement
        .query_map([ids], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let stamps = write::Stamps::read(c, now)?;
    for id in &targets {
        let mut card = card(c, *id)?;
        if meguri_sched::ops::suspend::restore(&mut card) {
            c.execute(
                "UPDATE cards SET queue=?1,mod=max(mod,?2),usn=?3 WHERE id=?4",
                params![card.queue.stored(), stamps.seconds, stamps.usn, id],
            )?;
        }
    }
    if !targets.is_empty() {
        stamps.save(c)?;
    }
    Ok(())
}

pub(super) fn run(c: &Connection, now: i64, west: i32, request: &Value) -> Result<Value> {
    let source = deck(c, id(member(request, "deck_id")?)?)?;
    if !matches!(source.kind.kind, DeckKind::Normal(_)) {
        return Err(invalid());
    }
    let input: Custom = decode(member(request, "custom")?)?;
    match input {
        Custom::MoreNew { count } if count == 0 || count > 99_999 => return Err(invalid()),
        Custom::Ahead { days } if days == 0 || days > 99_999 => return Err(invalid()),
        Custom::Forgotten { days } if days == 0 || days > 30 => return Err(invalid()),
        _ => (),
    }
    // Preparation belongs to its separate endpoint/publication, never a read
    // or an implicit side effect of starting custom study.
    if !boolean(c, "fsrs", false)? {
        return Err(Error::new("fsrs_policy_pending"));
    }
    supported(c, &source)?;
    let ctx = context(c, now, west)?;
    if !matches!(input, Custom::Practice {}) {
        super::super::queue::maintain(c, now, west)?;
    }
    if let Custom::MoreNew { count } = input {
        extend(c, now, &source, ctx.today, count)?;
        let rows = meguri_storage::paging::BorrowedRows(c);
        let decks = rows
            .deck_rows()
            .map_err(storage)?
            .into_iter()
            .filter(|d| {
                matches!(d.kind.kind, DeckKind::Normal(_))
                    && (d.id == source.id || descendant(&d.name, &source.name))
            })
            .map(|d| d.id.0)
            .collect::<Vec<_>>();
        let decks = serde_json::to_string(&decks).map_err(|_| unsupported())?;
        let mut statement = c.prepare("SELECT id FROM cards WHERE did IN (SELECT value FROM json_each(?1)) AND queue>=0 AND odid=0 ORDER BY id")?;
        let ids = statement
            .query_map([decks], |r| r.get::<_, i64>(0).map(CardId))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(scope(source.id, &input, ids));
    }
    register(c)?;
    // As native: a name that search cannot express literally uses deck IDs.
    let tree = meguri_storage::paging::BorrowedRows(c)
        .deck_rows()
        .map_err(storage)?
        .into_iter()
        .filter(|d| d.id == source.id || descendant(&d.name, &source.name))
        .map(|d| d.id)
        .collect();
    let item = FilterValue::Deck(DeckValue {
        id: source.id,
        native: source.name.clone(),
        tree,
    })
    .item()
    .ok_or_else(invalid)?;
    let literal = build(&item).map_err(|_| invalid())?;
    let (search, order, reschedule, amount, mode) = match input {
        Custom::Ahead { days } => (
            format!("{literal} (prop:due<={days})"),
            6,
            true,
            days,
            "Ahead",
        ),
        Custom::Forgotten { days } => (
            format!("{literal} (rated:{days}:1)"),
            1,
            false,
            days,
            "Forgotten",
        ),
        Custom::Practice {} => (literal, 1, false, 99_999, "ByState"),
        Custom::MoreNew { .. } => unreachable!(),
    };
    let plan = plan(c, &search, &ctx)?;
    let salt = random()?;
    if matches!(input, Custom::Practice {}) {
        let ids = gather(c, &ctx, &plan, order, u32::MAX, salt as i64)?;
        return Ok(scope(source.id, &input, ids));
    }
    // A no-match rebuild must preserve an existing shared session exactly.
    // Day maintenance, performed above, is outside this rollback boundary.
    c.execute_batch("SAVEPOINT meguri_web_custom_selection")?;
    let result = saved_custom(
        c, now, &source, &ctx, &search, &plan, order, reschedule, amount, mode, salt,
    );
    match result {
        Ok(Some(id)) => {
            let ids = members(c, id)?;
            c.execute_batch("RELEASE meguri_web_custom_selection")?;
            let mut selected = scope(id, &input, ids);
            selected["source_deck_id"] = json!(source.id.0.to_string());
            Ok(selected)
        }
        Ok(None) => {
            c.execute_batch(
                "ROLLBACK TO meguri_web_custom_selection; RELEASE meguri_web_custom_selection",
            )?;
            Ok(Value::Null)
        }
        Err(error) => {
            c.execute_batch(
                "ROLLBACK TO meguri_web_custom_selection; RELEASE meguri_web_custom_selection",
            )?;
            Err(error)
        }
    }
}
fn scope(deck: DeckId, custom: &Custom, ids: Vec<CardId>) -> Value {
    if ids.is_empty() {
        return Value::Null;
    }
    // Only practice consumes this selection ephemerally. The other kinds use
    // their persisted deck's native queue; done must not suppress repetitions.
    json!({"deck_id":deck.0.to_string(),"custom":custom,
        "ids":ids.into_iter().map(|id|id.0.to_string()).collect::<Vec<_>>(),"done":[]})
}
fn supported(c: &Connection, source: &Deck) -> Result<()> {
    use meguri_sched::{model::preset::PresetView, states::fsrs_glue::FsrsCache};
    let rows = meguri_storage::paging::BorrowedRows(c);
    let mut cache = FsrsCache::default();
    for deck in rows.deck_rows().map_err(storage)? {
        if deck.id != source.id && !descendant(&deck.name, &source.name) {
            continue;
        }
        let DeckKind::Normal(normal) = &deck.kind.kind else {
            continue;
        };
        let preset =
            PresetView::for_config(&rows, DeckConfigId(normal.config_id)).map_err(storage)?;
        if cache.model(&preset).is_err() {
            return Err(Error::new("preset_unsupported"));
        }
    }
    // Practice skips queue::start's maintenance, but admission still includes
    // Easy Days even when the selection is empty and no head will be built.
    if meguri_sched::model::sched_config::SchedConfig::new(&rows)
        .load_balancer_enabled()
        .map_err(storage)?
        && rows
            .deck_config_rows()
            .map_err(storage)?
            .iter()
            .any(|p| !matches!(p.config.easy_days_percentages.len(), 0 | 7))
    {
        return Err(Error::new("preset_unsupported"));
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn saved_custom(
    c: &Connection,
    now: i64,
    source: &Deck,
    ctx: &SearchContext,
    search: &str,
    plan: &Plan,
    order: u32,
    reschedule: bool,
    amount: u32,
    mode: &str,
    salt: u64,
) -> Result<Option<DeckId>> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let previous = rows.deck_with_name(CUSTOM_NAME).map_err(storage)?;
    if previous
        .as_ref()
        .is_some_and(|deck| !matches!(deck.kind.kind, DeckKind::Filtered(_)))
    {
        return Err(invalid());
    }
    let stamps = write::Stamps::read(c, now)?;
    if let Some(deck) = &previous {
        release(c, &stamps, deck)?;
    }
    let ids = gather(c, ctx, plan, order, 99_999, salt as i64)?;
    if ids.is_empty() {
        return Ok(None);
    }
    let mut target = if let Some(deck) = previous {
        deck
    } else {
        let mut common = DeckCommon::default();
        common.study_collapsed = true;
        common.browser_collapsed = true;
        Deck {
            id: DeckId(write::allocate(c, "decks", now)?),
            name: CUSTOM_NAME.into(),
            mtime: EpochSecs(stamps.seconds),
            usn: Usn(stamps.usn),
            common: ProtoBlob::new(common),
            kind: ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(
                FilteredDeck::default(),
            ))),
        }
    };
    // Keep unknown protobuf fields in the deck, retained term and delays.
    let DeckKind::Filtered(ref mut f) = target.kind.kind else {
        return Err(invalid());
    };
    f.reschedule = reschedule;
    f.preview_again_secs = 60;
    f.preview_hard_secs = 600;
    f.preview_good_secs = 0;
    f.search_terms.resize_with(1, SearchTerm::default);
    f.search_terms[0].search = search.into();
    f.search_terms[0].limit = 99_999;
    f.search_terms[0].order = order as i32;
    let mut data = study_data(&target)?;
    // These are F5.1's native stored receipt fields, not browser session data.
    data.session = Some(
        json!({"source":source.id.0,"token":salt,"definition":target.kind.to_bytes().as_ref(),
        "request":{"mode":mode,"amount":amount,"state":"All","include_tags":[],"exclude_tags":[]}}),
    );
    put_study_data(&mut target, &data)?;
    save_deck(c, &stamps, &target)?;
    assign(c, &stamps, target.id, &ids, 0, reschedule)?;
    // W14 never persists the browser's selected deck.
    stamps.save(c)?;
    Ok(Some(target.id))
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Receipt {
    source: i64,
    day: u32,
    new: bool,
    amount: i32,
    token: u64,
    targets: Vec<i64>,
}
#[derive(Default, Deserialize, Serialize)]
struct StudyData {
    #[serde(default)]
    receipts: Vec<Receipt>,
    #[serde(default)]
    session: Option<Value>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}
fn study_data(deck: &Deck) -> Result<StudyData> {
    meguri_model::schema11::deck::custom_study_data(&deck.common)
        .map(|text| serde_json::from_str(&text).map_err(|_| unsupported()))
        .unwrap_or_else(|| Ok(StudyData::default()))
}
fn put_study_data(deck: &mut Deck, data: &StudyData) -> Result<()> {
    let text = serde_json::to_string(data).map_err(|_| unsupported())?;
    meguri_model::schema11::deck::set_custom_study_data(&mut deck.common, &text)
        .map_err(|_| unsupported())
}
fn valid(c: &Connection, receipt: &Receipt) -> Result<bool> {
    if receipt.targets.is_empty() || !receipt.targets.contains(&receipt.source) {
        return Ok(false);
    }
    let rows = meguri_storage::paging::BorrowedRows(c);
    for target in &receipt.targets {
        let Some(deck) = rows.deck(DeckId(*target)).map_err(storage)? else {
            return Ok(false);
        };
        if !matches!(deck.kind.kind, DeckKind::Normal(_))
            || deck.common.last_day_studied != receipt.day
            || !study_data(&deck)?.receipts.contains(receipt)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
fn extend(c: &Connection, now: i64, source: &Deck, today: u32, count: u32) -> Result<()> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let parents = boolean(c, "applyAllParentLimits", false)?;
    let decks = rows
        .deck_rows()
        .map_err(storage)?
        .into_iter()
        .filter(|d| {
            d.id == source.id
                || (parents
                    && matches!(d.kind.kind, DeckKind::Normal(_))
                    && descendant(&source.name, &d.name))
        })
        .collect::<Vec<_>>();
    let receipt = Receipt {
        source: source.id.0,
        day: today,
        new: true,
        amount: count as i32,
        token: random()?,
        targets: decks.iter().map(|d| d.id.0).collect(),
    };
    let mut updated = Vec::new();
    // Validate all receipt copies and arithmetic before replacing any row.
    for mut deck in decks {
        let mut data = study_data(&deck)?;
        let mut kept = Vec::new();
        for item in data.receipts {
            if item.day == today && valid(c, &item)? {
                kept.push(item);
            }
        }
        data.receipts = kept;
        if deck.common.last_day_studied != today {
            deck.common.last_day_studied = today;
            deck.common.new_studied = 0;
            deck.common.review_studied = 0;
            deck.common.milliseconds_studied = 0;
        }
        deck.common.new_studied = deck
            .common
            .new_studied
            .checked_sub(count as i32)
            .ok_or_else(invalid)?;
        data.receipts.push(receipt.clone());
        put_study_data(&mut deck, &data)?;
        if deck.id == source.id {
            let DeckKind::Normal(ref mut normal) = deck.kind.kind else {
                return Err(invalid());
            };
            normal.extend_new = count;
        }
        updated.push(deck);
    }
    let stamps = write::Stamps::read(c, now)?;
    for deck in &updated {
        save_deck(c, &stamps, deck)?;
    }
    stamps.save(c)
}
