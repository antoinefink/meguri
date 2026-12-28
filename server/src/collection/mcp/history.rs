// SPDX-License-Identifier: MIT
//! M11 history reads. The caller owns the read transaction and live authority.
//! No connection hooks are replaced: the Worker's request instruction handler
//! and the native adapter's hooks remain intact on success and on every error.
use super::{Backend, Context, invalid, sql_error, too_large, unsupported};
use crate::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(meguri_native_server)]
const PAGE_WORK: usize = 10_000;
#[cfg(not(meguri_native_server))]
const PAGE_WORK: usize = 200;
#[cfg(meguri_native_server)]
const PAGE_DEFAULT: i64 = 100;
#[cfg(not(meguri_native_server))]
const PAGE_DEFAULT: i64 = 20;
#[cfg(meguri_native_server)]
const PAGE_MAX: i64 = 500;
#[cfg(not(meguri_native_server))]
const PAGE_MAX: i64 = 50;
#[cfg(meguri_native_server)]
pub(super) const AGGREGATE_WORK: usize = 2_500_000;
#[cfg(not(meguri_native_server))]
pub(super) const AGGREGATE_WORK: usize = 150_000;
// The transaction adapter may reuse this deadline without replacing its hooks.
#[cfg(meguri_native_server)]
pub(super) const WORK_MILLIS: u64 = 12_000;
#[cfg(not(meguri_native_server))]
pub(super) const WORK_MILLIS: u64 = 500;
const DECK_WORK: usize = 1024;
const MAX_DAYS: i64 = 366;
const DAY: i64 = 86_400;

/// NOT INDEXED scans and point joins below depend on id aliasing the rowid.
/// Inspect SQLite's parsed metadata, not uploaded DDL text: INTEGER PRIMARY
/// KEY DESC, composite keys, generated ids, views and WITHOUT ROWID tables
/// must not turn a bounded scan into a sort or a multiplying join. Metadata
/// inspection itself is capped and never walks collection records.
fn rowid_table(c: &Connection, table: &str) -> Result<()> {
    let ordinary: Option<(String, i64)> = c.query_row(
        "SELECT type,wr FROM pragma_table_list(?1) WHERE schema='main'", [table],
        |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql_error)?;
    if ordinary != Some(("table".into(), 0)) { return Err(unsupported()); }
    let mut q = c.prepare("SELECT name='id' COLLATE nocase,type='INTEGER' COLLATE nocase,pk,hidden FROM pragma_table_xinfo(?1,'main') LIMIT 65")
        .map_err(sql_error)?;
    let mut rows = q.query([table]).map_err(sql_error)?;
    let mut count = 0;
    let mut keys = 0;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 { return Err(too_large()); }
        let pk: i64 = r.get(2).map_err(sql_error)?;
        if pk != 0 {
            let id: bool = r.get(0).map_err(sql_error)?;
            let integer: bool = r.get(1).map_err(sql_error)?;
            let hidden: i64 = r.get(3).map_err(sql_error)?;
            if !id || !integer || pk != 1 || hidden != 0 { return Err(unsupported()); }
            keys += 1;
        }
    }
    if keys != 1 { return Err(unsupported()); }
    // A rowid alias has no separate primary-key index. This distinguishes
    // column-level PRIMARY KEY DESC even on an empty table.
    let mut q = c.prepare("SELECT origin FROM pragma_index_list(?1,'main') LIMIT 65").map_err(sql_error)?;
    let mut rows = q.query([table]).map_err(sql_error)?;
    let mut count = 0;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 { return Err(too_large()); }
        if r.get::<_, String>(0).map_err(sql_error)? == "pk" { return Err(unsupported()); }
    }
    Ok(())
}

struct Work {
    left: usize,
    #[cfg(not(target_arch = "wasm32"))]
    started: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    started: i64,
}
impl Work {
    fn new(left: usize) -> Self {
        Self { left,
            #[cfg(not(target_arch = "wasm32"))]
            started: std::time::Instant::now(),
            #[cfg(target_arch = "wasm32")]
            started: crate::files::now(),
        }
    }
    fn take(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let expired = self.started.elapsed() >= std::time::Duration::from_millis(WORK_MILLIS);
        #[cfg(target_arch = "wasm32")]
        let expired = crate::files::now().saturating_sub(self.started) >= WORK_MILLIS as i64;
        if self.left == 0 || expired { return false; }
        self.left -= 1;
        true
    }
}

fn object<'a>(args: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>> {
    let a = args.as_object().ok_or_else(invalid)?;
    if a.keys().any(|k| !allowed.contains(&k.as_str())) { return Err(invalid()); }
    Ok(a)
}
fn text<'a>(a: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>> {
    a.get(key).map(|v| v.as_str().ok_or_else(invalid)).transpose()
}
fn decimal(s: &str, positive: bool) -> Result<i64> {
    // Review timestamps admit the epoch; object identities remain positive.
    if !positive && s=="0" { return Ok(0); }
    super::input::id(s)
}
fn id(a: &Map<String, Value>, key: &str) -> Result<Option<i64>> {
    text(a, key)?.map(|s| decimal(s, true)).transpose()
}
fn integer(a: &Map<String, Value>, key: &str, default: i64, min: i64, max: i64) -> Result<i64> {
    let n = match a.get(key) { None => default, Some(v) => v.as_i64().ok_or_else(invalid)? };
    if !(min..=max).contains(&n) { return Err(invalid()); }
    Ok(n)
}
fn boolean(a: &Map<String, Value>, key: &str, default: bool) -> Result<bool> {
    a.get(key).map(|v| v.as_bool().ok_or_else(invalid)).unwrap_or(Ok(default))
}

#[derive(Clone)]
struct Scope { deck: Option<i64>, descendants: bool, ids: BTreeSet<i64> }
const DECK_NAME_COLUMNS: &str = "id,
    CASE WHEN typeof(name)='text' AND octet_length(name)<=4096 THEN name END,
    CASE WHEN typeof(name)='text' THEN octet_length(name) END";
fn deck_name(r: &Row<'_>) -> Result<String> {
    let size: Option<i64> = r.get(2).map_err(sql_error)?;
    if size.ok_or_else(unsupported)? > 4096 { return Err(too_large()); }
    r.get::<_, Option<String>>(1).map_err(sql_error)?.ok_or_else(unsupported)
}
impl Scope {
    fn read(c: &Connection, a: &Map<String, Value>, work: &mut Work) -> Result<Self> {
        let deck = id(a, "deck_id")?;
        let descendants = boolean(a, "include_descendants", false)?;
        if deck.is_none() && descendants { return Err(invalid()); }
        let mut scope = Self { deck, descendants, ids: BTreeSet::new() };
        let Some(deck) = deck else { return Ok(scope); };
        // Guard text allocation before loading a full name. Names on disk use
        // U+001F separators, not display-form double colons (R7).
        rowid_table(c, "decks")?;
        let name = c.query_row(
            &format!("SELECT {DECK_NAME_COLUMNS} FROM main.decks NOT INDEXED WHERE id=?1"),
            [deck], |r| Ok(deck_name(r))).optional().map_err(sql_error)?
            .ok_or_else(|| Error::new("not_found"))??;
        scope.ids.insert(deck);
        if descendants {
            // Stats G2.1 uses Unicode simple case folding, as deck search's
            // regex does. Full string folding would incorrectly match ß/ss.
            let prefix = regex::Regex::new(&format!("(?i)\\A{}\\x1f", regex::escape(&name)))
                .map_err(|_| unsupported())?;
            // A bounded scan avoids a collation-sensitive prefix or an
            // unbounded LIKE scan on a user-supplied/missing secondary index.
            let mut q = c.prepare(&format!("SELECT {DECK_NAME_COLUMNS} FROM main.decks NOT INDEXED ORDER BY id LIMIT ?1"))
                .map_err(sql_error)?;
            let mut rows = q.query([DECK_WORK as i64 + 1]).map_err(sql_error)?;
            let mut examined = 0;
            while let Some(r) = rows.next().map_err(sql_error)? {
                if examined == DECK_WORK || !work.take() { return Err(too_large()); }
                examined += 1;
                if prefix.is_match(&deck_name(r)?) {
                    let id = r.get::<_, i64>(0).map_err(sql_error)?;
                    if id <= 0 { return Err(unsupported()); }
                    scope.ids.insert(id);
                }
            }
        }
        Ok(scope)
    }
    fn contains(&self, did: Option<i64>, odid: Option<i64>) -> bool {
        self.deck.is_none() || did.is_some_and(|d| self.ids.contains(&d))
            || odid.is_some_and(|d| self.ids.contains(&d))
    }
    fn value(&self) -> Value {
        json!({"deck_id":self.deck.map(|d|d.to_string()),"include_descendants":self.descendants,
            "membership":"current_or_original_deck"})
    }
}

#[derive(Debug)]
struct Event { id: i64, cid: i64, rating: u8, interval: i32, previous: i32, factor: u32,
    time: u32, kind: u8 }
// Bound values before native history materializes its candidate window. Required
// integers become NULL on invalid storage types, so event validation still fails.
// Deck NULLs are legitimate for deleted cards; invalid types need a distinct,
// small noninteger sentinel that fails Option<i64> decoding and cannot match ids.
// CAST is deliberate only for R5's two REAL-tolerant interval columns.
const EVENT_COLUMNS: &str = "r.id,
    CASE WHEN typeof(r.cid)='integer' THEN r.cid END,
    CASE WHEN typeof(r.ease)='integer' THEN r.ease END,
    CASE WHEN typeof(r.ivl) IN ('integer','real') THEN CAST(r.ivl AS INTEGER) END,
    CASE WHEN typeof(r.lastIvl) IN ('integer','real') THEN CAST(r.lastIvl AS INTEGER) END,
    CASE WHEN typeof(r.factor)='integer' THEN r.factor END,
    CASE WHEN typeof(r.time)='integer' AND r.time BETWEEN 0 AND 4294967295 THEN r.time ELSE 0 END,
    CASE WHEN typeof(r.type)='integer' THEN r.type ELSE 0 END,
    CASE WHEN typeof(c.did) IN ('integer','null') THEN c.did ELSE '' END,
    CASE WHEN typeof(c.odid) IN ('integer','null') THEN c.odid ELSE '' END,
    CASE WHEN typeof(r.usn)='integer' THEN r.usn END";
fn event(r: &Row<'_>) -> Result<Event> {
    let id: i64 = r.get(0).map_err(sql_error)?;
    let cid: i64 = r.get(1).map_err(sql_error)?;
    if id < 0 || cid <= 0 { return Err(unsupported()); }
    let _: i64 = r.get(10).map_err(sql_error)?;
    let rating = u8::try_from(r.get::<_, i64>(2).map_err(sql_error)?).map_err(|_| unsupported())?;
    let interval = i32::try_from(r.get::<_, i64>(3).map_err(sql_error)?).map_err(|_| unsupported())?;
    let previous = i32::try_from(r.get::<_, i64>(4).map_err(sql_error)?).map_err(|_| unsupported())?;
    let factor = u32::try_from(r.get::<_, i64>(5).map_err(sql_error)?).map_err(|_| unsupported())?;
    let kind = meguri_model::revlog::RevlogKind::from_stored(r.get(7).map_err(sql_error)?).stored() as u8;
    Ok(Event { id, cid, rating, interval, previous, factor, time:r.get(6).map_err(sql_error)?, kind })
}
fn interval(value: i32) -> Value {
    json!({"value":i64::from(value).abs(),"unit":if value < 0 {"seconds"} else {"days"}})
}
impl Event {
    fn value(&self) -> Value {
        let kinds = ["learning", "review", "relearning", "filtered", "manual", "rescheduled"];
        json!({"review_id":self.id.to_string(),"card_id":self.cid.to_string(),
            "reviewed_at_ms":self.id.to_string(),"reviewed_at":crate::mcp_dates::display(self.id,true),
            "kind":kinds[self.kind as usize],"kind_code":self.kind,"rating":self.rating,
            "graded":self.rating>0 && self.kind<4,"answer_time_ms":self.time,
            "interval":interval(self.interval),"previous_interval":interval(self.previous),
            "interval_raw":self.interval,"previous_interval_raw":self.previous,"factor":self.factor,
            "factor_unit":"permille_or_fsrs_mapped_difficulty"})
    }
    fn retention(&self) -> bool {
        self.rating > 0 && !(self.kind == 3 && self.factor == 0)
            && (self.kind == 1 || self.previous >= 1 || self.previous <= -86_400)
    }
}

fn history(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value, work: &mut Work) -> Result<Value> {
    let a = object(args, &["card_id","deck_id","include_descendants","start_time_ms","end_time_ms","kind","limit","cursor"])?;
    let card = id(a,"card_id")?;
    if name == "get_card_history" && card.is_none() { return Err(invalid()); }
    let limit = integer(a,"limit",PAGE_DEFAULT,1,PAGE_MAX)? as usize;
    let start = text(a,"start_time_ms")?.map(|s|decimal(s,false)).transpose()?.unwrap_or(0);
    let end = text(a,"end_time_ms")?.map(|s|decimal(s,false)).transpose()?;
    if end.is_some_and(|e|e<=start) { return Err(invalid()); }
    let kind = if a.contains_key("kind") { Some(integer(a,"kind",0,0,5)? as u8) } else { None };
    let cursor = text(a,"cursor")?;
    let mut shape = a.clone(); shape.remove("cursor");
    let shape = super::tokens::shape(&shape)?;
    let page = backend.page(cursor,ctx,name,&shape)?;
    if page.as_ref().is_some_and(|p|p.kind!=0) { return Err(invalid()); }
    let scope = Scope::read(c,a,work)?;
    rowid_table(c, "revlog")?;
    rowid_table(c, "cards")?;
    // History of deleted cards remains queryable; card existence is not a
    // precondition. A deck filter requires an existing current card.
    let upper = page.map(|p|p.after).unwrap_or(i64::MAX).min(end.map(|n|n-1).unwrap_or(i64::MAX));
    #[cfg(meguri_native_server)]
    let (result,after,more,incomplete) = native_history(c,card,&scope,kind,start,upper,limit,work)?;
    #[cfg(not(meguri_native_server))]
    let (result,after,more,incomplete) = {
        let mut q = c.prepare(&format!("SELECT {EVENT_COLUMNS} FROM main.revlog r NOT INDEXED LEFT JOIN main.cards c NOT INDEXED ON c.id=r.cid
            WHERE r.id>=?1 AND r.id<=?2 ORDER BY r.id DESC LIMIT ?3")).map_err(sql_error)?;
        let mut rows = q.query(params![start,upper,PAGE_WORK as i64 + 1]).map_err(sql_error)?;
        let mut result = Vec::new();
        let mut examined = 0;
        let mut after = upper;
        let mut more = false;
        let mut incomplete = false;
        while let Some(r) = rows.next().map_err(sql_error)? {
            // Leave this candidate for the next page if the result or work limit
            // was reached; the continuation points at the last examined row - 1.
            if result.len() == limit { more=true; break; }
            if examined == PAGE_WORK || !work.take() { more=true; incomplete=true; break; }
            examined += 1;
            after = r.get::<_,i64>(0).map_err(sql_error)? - 1;
            let cid = r.get::<_,i64>(1).map_err(sql_error)?;
            if card.is_some_and(|id|id!=cid) {continue;}
            if !scope.contains(r.get(8).map_err(sql_error)?,r.get(9).map_err(sql_error)?) {continue;}
            let candidate_kind=meguri_model::revlog::RevlogKind::from_stored(r.get(7).map_err(sql_error)?).stored() as u8;
            if kind.is_some_and(|k|k!=candidate_kind) {continue;}
            result.push(event(r)?.value());
        }
        // Do not issue a nonprogressing handle if even the first candidate could
        // not be examined. No incomplete page may masquerade as an exhausted one.
        if more && examined == 0 { return Err(too_large()); }
        (result,after,more,incomplete)
    };
    let next = if more { Some(backend.page_token(ctx,name,&shape,0,after)?) } else { None };
    let mut value = json!({"events":result,"next_cursor":next,"order":"newest_first",
        "scope":scope.value(),"start_time_ms":start.to_string(),"end_time_ms":end.map(|e|e.to_string())});
    if incomplete { value["scan_incomplete"] = json!(true); }
    Ok(value)
}

/// Only trust the known single-cid index after inspecting parsed metadata.
/// Extra key columns would require sorting a card's entire retained history;
/// partial/expression/collated indexes cannot stand in for all of its rows.
#[cfg(meguri_native_server)]
fn card_history_index(c: &Connection) -> Result<bool> {
    let listed: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_index_list('revlog','main')
            WHERE name='ix_revlog_cid' AND partial=0)", [], |r|r.get(0)).map_err(sql_error)?;
    if !listed { return Ok(false); }
    let mut q=c.prepare("SELECT cid,name,coll,key FROM pragma_index_xinfo('ix_revlog_cid','main') LIMIT 3")
        .map_err(sql_error)?;
    let mut rows=q.query([]).map_err(sql_error)?;
    let Some(key)=rows.next().map_err(sql_error)? else {return Ok(false);};
    let valid=key.get::<_,i64>(0).map_err(sql_error)? >= 0
        && key.get::<_,Option<String>>(1).map_err(sql_error)?.as_deref()==Some("cid")
        && key.get::<_,Option<String>>(2).map_err(sql_error)?.as_deref()==Some("BINARY")
        && key.get::<_,bool>(3).map_err(sql_error)?;
    let Some(tie)=rows.next().map_err(sql_error)? else {return Ok(false);};
    let rowid=tie.get::<_,i64>(0).map_err(sql_error)? == -1
        && !tie.get::<_,bool>(3).map_err(sql_error)?;
    Ok(valid && rowid && rows.next().map_err(sql_error)?.is_none())
}

/// The inner keyset window bounds *examined* rows even for sparse deck/kind
/// filters or an absent/unusable cid index. SQL applies every filter before
/// the outer match limit. Materialization prevents the optimizer from moving
/// those predicates through the physical work bound. No per-event SQL calls.
#[cfg(meguri_native_server)]
fn native_history(c: &Connection, card: Option<i64>, scope: &Scope, kind: Option<u8>,
    start: i64, upper: i64, limit: usize, work: &mut Work) -> Result<(Vec<Value>,i64,bool,bool)> {
    let indexed=card.is_some() && card_history_index(c)?;
    let source=if indexed {"INDEXED BY ix_revlog_cid"} else {"NOT INDEXED"};
    // These fragments contain only validated integer identities, never text
    // from uploaded SQL or caller strings. Keep the cid equality at the seek.
    let seek=if indexed {format!(" AND r.cid={}",card.expect("indexed card"))} else {String::new()};
    let mut filters=Vec::new();
    if let Some(card)=card { filters.push(format!("cid={card}")); }
    if scope.deck.is_some() {
        let ids=scope.ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        filters.push(format!("(did IN ({ids}) OR odid IN ({ids}))"));
    }
    if let Some(kind)=kind {
        // R5 normalizes integer kinds by their low byte; EVENT_COLUMNS has
        // already defaulted noninteger kinds to learning. Keep both tolerances.
        filters.push(format!("(CASE WHEN (type & 255) BETWEEN 1 AND 5 THEN type & 255 ELSE 0 END)={kind}"));
    }
    let predicate=if filters.is_empty() {"1".into()} else {filters.join(" AND ")};
    // Without post-seek filters, only a page plus lookahead is useful work.
    let cap=work.left.min(PAGE_WORK).min(if scope.deck.is_none() && kind.is_none() && (card.is_none() || indexed) {
        limit
    } else {PAGE_WORK});
    let mut q=c.prepare(&format!("WITH candidates(id,cid,ease,ivl,lastIvl,factor,time,type,did,odid,usn) AS MATERIALIZED (
            SELECT {EVENT_COLUMNS} FROM main.revlog r {source}
            LEFT JOIN main.cards c NOT INDEXED ON c.id=r.cid
            WHERE r.id>=?1 AND r.id<=?2{seek} ORDER BY r.id DESC LIMIT ?3+1),
        examined AS MATERIALIZED (SELECT * FROM candidates ORDER BY id DESC LIMIT ?3),
        matches AS MATERIALIZED (SELECT * FROM examined WHERE {predicate} ORDER BY id DESC LIMIT ?4)
        SELECT m.*,(SELECT count(*) FROM candidates),(SELECT min(id) FROM examined)
        FROM (SELECT 1) LEFT JOIN matches m ON 1 ORDER BY m.id DESC")).map_err(sql_error)?;
    let mut rows=q.query(params![start,upper,cap as i64,limit as i64+1]).map_err(sql_error)?;
    let mut result=Vec::new();
    let mut after=upper;
    let mut more=false;
    let mut incomplete=false;
    let mut first=true;
    let mut last_returned=upper;
    while let Some(r)=rows.next().map_err(sql_error)? {
        if first {
            first=false;
            let candidates=usize::try_from(r.get::<_,i64>(11).map_err(sql_error)?)
                .map_err(|_|unsupported())?;
            let examined=candidates.min(cap);
            for _ in 0..examined {if !work.take() {return Err(too_large());}}
            if candidates>cap {
                if examined==0 {return Err(too_large());}
                more=true;incomplete=true;
                after=r.get::<_,i64>(12).map_err(sql_error)?-1;
            }
        }
        if r.get::<_,Option<i64>>(0).map_err(sql_error)?.is_none() {break;}
        if result.len()==limit {
            // Do not skip the unreturned matching lookahead. Rows after the
            // last returned match will be reexamined on the continuation.
            more=true;incomplete=false;
            after=last_returned;
            break;
        }
        // Preserve the stored deck-column validation for returned events even
        // without a deck filter; deleted cards legitimately yield NULLs.
        let _:Option<i64>=r.get(8).map_err(sql_error)?;
        let _:Option<i64>=r.get(9).map_err(sql_error)?;
        let e=event(r)?;
        last_returned=e.id-1;
        result.push(e.value());
    }
    // Exactly limit matches can still leave rejected candidates after the
    // last match. Keep the examined-window boundary in that case; only an
    // actual unreturned matching lookahead above may rewind it.
    if more && result.len()==limit {incomplete=false;}
    Ok((result,after,more,incomplete))
}

#[derive(Debug)]
pub(super) struct Timing {
    pub(super) today: u32, pub(super) next: i64, rollover: i64, pub(super) now: i64,
    start: i64, local: Option<i64>, last_unburied: u32,
    #[cfg(meguri_native_server)]
    inputs: Value,
}
const MAX_TIMING_CONFIG_BYTES:usize=1024;
fn config(c: &Connection, key: &str) -> Result<Option<Value>> {
    let row: Option<(bool,Option<Vec<u8>>)> = c.query_row(
        "SELECT typeof(val)='blob' AND octet_length(val)>?2,
            CASE WHEN typeof(val)='blob' AND octet_length(val)<=?2 THEN val END FROM main.config WHERE key=?1",
        params![key,MAX_TIMING_CONFIG_BYTES as i64],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql_error)?;
    match row {
        Some((true,_))=>Err(too_large()),
        Some((false,bytes))=>Ok(bytes.and_then(|b|serde_json::from_slice(&b).ok())),
        None=>Ok(None),
    }
}
impl Timing {
    pub(super) fn read(c: &Connection, now: i64) -> Result<Self> {
        Self::read_with(c,now,config)
    }
    pub(super) fn read_with(c: &Connection, now: i64,
        read: impl Fn(&Connection,&str)->Result<Option<Value>>) -> Result<Self> {
        // No device zone is available. The synced offset is a fixed observation
        // basis, not an IANA zone or a prediction of DST/travel. Never repair
        // timing keys or perform persistent rollover maintenance here.
        if !(0..=253_402_300_799).contains(&now) { return Err(unsupported()); }
        rowid_table(c, "col")?;
        let crt: i64 = c.query_row("SELECT crt FROM main.col NOT INDEXED WHERE id=1",[],|r|r.get(0)).map_err(sql_error)?;
        if !(0..=253_402_300_799).contains(&crt) { return Err(unsupported()); }
        let rollover = read(c,"rollover")?.and_then(|v|v.as_u64())
            .filter(|n|*n<=255).unwrap_or(4).min(23) as i64;
        let creation = read(c,"creationOffset")?.and_then(|v|v.as_i64())
            .filter(|n|(-1439..=1439).contains(n));
        let local = read(c,"localOffset")?.and_then(|v|v.as_i64())
            .filter(|n|(-1439..=1439).contains(n));
        let seconds = -local.unwrap_or(0)*60;
        let last_unburied = read(c,"lastUnburied")?.and_then(|v|v.as_u64())
            .and_then(|n|u32::try_from(n).ok()).unwrap_or(0);
        let current_date = (now+seconds).div_euclid(DAY);
        let boundary = current_date*DAY + rollover*3600 - seconds;
        let (today,next) = if let Some(west) = creation {
            let creation_date = (crt-west*60).div_euclid(DAY);
            let today = (current_date-creation_date-i64::from(now<boundary)).max(0);
            (u32::try_from(today).map_err(|_|unsupported())?,if now>=boundary {boundary+DAY} else {boundary})
        } else {
            let first = (crt+seconds).div_euclid(DAY)*DAY + rollover*3600 - seconds;
            (((now-first)/DAY) as u32,if boundary<now {boundary+DAY} else {boundary})
        };
        Ok(Self {today,next,rollover,now,start:if now<boundary {boundary-DAY}else{boundary},local,last_unburied,
            #[cfg(meguri_native_server)]
            inputs:json!([crt,creation,rollover,local,last_unburied]),
        })
    }
    #[cfg(meguri_native_server)]
    pub(super) fn inputs(&self) -> Value {
        self.inputs.clone()
    }
    fn burials_expired(&self) -> bool {
        self.last_unburied<self.today || u64::from(self.last_unburied)>u64::from(self.today)+7
    }
    pub(super) fn effective_queue(&self, kind: i64, queue: i64, due: i64, modified: Option<i64>) -> i64 {
        if !self.burials_expired() || !matches!(queue,-2|-3) {return queue;}
        // Existing MCP manual bury does not establish D8's marker. Its mtime
        // protects current-day/future burials; unknown mtimes stay conservative.
        if queue==-3 && !modified.is_some_and(|m|m<self.start) {return queue;}
        restored_queue(kind,due)
    }
    #[cfg(meguri_native_server)]
    pub(super) fn effective_queue_sql(&self) -> String {
        if !self.burials_expired() {return "c.queue".into();}
        let due=super::card_search::CURRENT_DUE;
        // cards() narrows integer queue/type values to their low byte. Keep
        // ordinary queues stored, and never let SQLite coerce other types.
        format!("(CASE WHEN typeof(c.queue)='integer' AND typeof(c.type)='integer' AND ((c.queue & 255)=254 OR ((c.queue & 255)=253 AND typeof(c.mod)='integer' AND c.mod<{})) THEN CASE (c.type & 255) WHEN 0 THEN 0 WHEN 2 THEN 2 ELSE CASE WHEN {due}>1000000000 THEN 1 ELSE 3 END END ELSE c.queue END)",self.start)
    }
    pub(super) fn burial_value(&self) -> Value {
        json!({"basis":"read_only_effective_queue","last_unburied":self.last_unburied,
            "d7_expired":self.burials_expired(),"scheduler_day_start_seconds":self.start.to_string(),
            "manual_burial_guard":"stored queue -3 with current-day, future or unreadable modification time stays buried because MCP bury does not set lastUnburied",
            "stored_state":"queue/state inspection and buried searches remain stored; an expired burial can match both is:due and is:buried",
            "mutates_collection":false})
    }
    pub(super) fn value(&self) -> Value {
        json!({"basis":if self.local.is_some() {"synced_local_offset"}else{"server_utc"},
            "utc_offset_seconds":-self.local.unwrap_or(0)*60,"local_offset_minutes_west":self.local,
            "offset_limitation":"fixed last synced localOffset; no device time zone, DST or travel prediction; UTC fallback when absent or invalid",
            "rollover_hour":self.rollover,
            "today":self.today,"next_day_at_seconds":self.next.to_string(),
            "observed_at_seconds":self.now.to_string(),"day_seconds":DAY,
            "review_day_rule":"stats/day-buckets B3: whole seconds, quotient toward zero"})
    }
}

#[derive(Default)]
struct Activity { reviews: u64, rated: u64, time: u64, passed: u64, failed: u64, manual: u64, rescheduled: u64 }
impl Activity {
    fn add(&mut self,e: &Event) -> Result<()> {
        if e.kind < 4 {
            self.reviews += 1;
            self.time = self.time.checked_add(u64::from(e.time)).ok_or_else(unsupported)?;
            if e.rating > 0 { self.rated += 1; }
        } else if e.kind==4 { self.manual += 1; } else { self.rescheduled += 1; }
        if e.retention() { if e.rating==1 {self.failed+=1;} else {self.passed+=1;} }
        Ok(())
    }
    fn value(&self) -> Value {
        let total=self.passed+self.failed;
        json!({"reviews":self.reviews,"rated_reviews":self.rated,"answer_time_ms":self.time,
            "manual_events":self.manual,"rescheduled_events":self.rescheduled,
            "retention":{"passed":self.passed,"failed":self.failed,
                "ratio":if total==0 {None} else {Some(self.passed as f64 / total as f64)}}})
    }
}

fn activities(c: &Connection, scope: &Scope, timing: &Timing, days: i64, with_buckets: bool, work: &mut Work)
    -> Result<(Activity, BTreeMap<i64, Activity>)> {
    // B3 is asymmetric at exact negative boundaries. Start one second after
    // N-days*86400 so the requested indices are -(days-1)..0. As in the page
    // history reads (AH3), future-day rows are folded onto day zero.
    let lower = (timing.next-days*DAY+1).max(0)*1000;
    rowid_table(c, "revlog")?;
    rowid_table(c, "cards")?;
    let mut q = c.prepare(&format!("SELECT {EVENT_COLUMNS} FROM main.revlog r NOT INDEXED LEFT JOIN main.cards c NOT INDEXED ON c.id=r.cid
        WHERE r.id>=?1 ORDER BY r.id LIMIT ?2")).map_err(sql_error)?;
    let mut rows=q.query(params![lower,AGGREGATE_WORK as i64+1]).map_err(sql_error)?;
    let mut total=Activity::default(); let mut buckets=BTreeMap::new(); let mut n=0;
    while let Some(r)=rows.next().map_err(sql_error)? {
        if n==AGGREGATE_WORK || !work.take() {return Err(too_large());} n+=1;
        if !scope.contains(r.get(8).map_err(sql_error)?,r.get(9).map_err(sql_error)?) {continue;}
        let e=event(r)?;
        let day=((e.id.div_euclid(1000)-timing.next)/DAY).min(0);
        if day<=-days {continue;}
        total.add(&e)?;
        if with_buckets { buckets.entry(day).or_insert_with(Activity::default).add(&e)?; }
    }
    Ok((total,buckets))
}

#[derive(Default)]
struct Counts { new: u64, learn: u64, relearn: u64, young: u64, mature: u64, suspended: u64, buried: u64 }
impl Counts {
    fn add(&mut self, kind: u8, ivl: u32) {
        match kind {0=>self.new+=1,1=>self.learn+=1,3=>self.relearn+=1,
            _=>if ivl<21 {self.young+=1;} else {self.mature+=1;}}
    }
    fn value(&self) -> Value { json!({"new":self.new,"learning":self.learn,"relearning":self.relearn,
        "young":self.young,"mature":self.mature,"suspended":self.suspended,"buried":self.buried}) }
}
#[derive(Default)]
struct Cards { active: Counts, stored: Counts, all: Counts, total: u64, notes: BTreeSet<i64>, due: Vec<u64>, overdue: u64 }
fn cards(c: &Connection, scope: &Scope, timing: &Timing, forecast_days: Option<i64>, work: &mut Work) -> Result<Cards> {
    rowid_table(c, "cards")?;
    let mut q=c.prepare("SELECT id,nid,did,odid,type,queue,
        CASE WHEN typeof(ivl) IN ('integer','real') THEN CAST(ivl AS INTEGER) END,
        CASE WHEN typeof(due)='integer' AND due BETWEEN -2147483648 AND 2147483647 THEN due ELSE 0 END,
        CASE WHEN typeof(odue)='integer' AND odue BETWEEN -2147483648 AND 2147483647 THEN odue ELSE 0 END,
        CASE WHEN typeof(mod)='integer' THEN mod END
        FROM main.cards NOT INDEXED ORDER BY id LIMIT ?1").map_err(sql_error)?;
    let mut rows=q.query([AGGREGATE_WORK as i64+1]).map_err(sql_error)?;
    let mut out=Cards { due:vec![0;forecast_days.unwrap_or(0) as usize], ..Cards::default() }; let mut n=0;
    while let Some(r)=rows.next().map_err(sql_error)? {
        if n==AGGREGATE_WORK || !work.take() {return Err(too_large());} n+=1;
        let did:i64=r.get(2).map_err(sql_error)?;let odid:i64=r.get(3).map_err(sql_error)?;
        if !scope.contains(Some(did),Some(odid)) {continue;}
        let id:i64=r.get(0).map_err(sql_error)?;let nid:i64=r.get(1).map_err(sql_error)?;
        let kind=r.get::<_,i64>(4).map_err(sql_error)? as u8;
        let queue=r.get::<_,i64>(5).map_err(sql_error)? as i8;
        let ivl=u32::try_from(r.get::<_,i64>(6).map_err(sql_error)?).map_err(|_|unsupported())?;
        if id<=0 || nid<=0 || did<=0 || kind>3 || !(-3..=4).contains(&queue) {return Err(unsupported());}
        let stored_queue=queue;
        let queue=timing.effective_queue(i64::from(kind),i64::from(queue),r.get::<_,i64>(7).map_err(sql_error)?,r.get(9).map_err(sql_error)?) as i8;
        if forecast_days.is_none() {
            match stored_queue {-1=>out.stored.suspended+=1,-2|-3=>out.stored.buried+=1,_=>out.stored.add(kind,ivl)}
            out.total+=1; out.notes.insert(nid); out.all.add(kind,ivl);
            match queue {-1=>out.active.suspended+=1,-2|-3=>out.active.buried+=1,_=>out.active.add(kind,ivl)}
            continue;
        }
        if kind==0 || queue==-1 {continue;}
        // C2: a zero or negative original deck is not filtered, even with a
        // stray original due. Deck scope still matches current OR original.
        let due:i32=r.get(if odid>0 {8} else {7}).map_err(sql_error)?;
        let day=if due>1_000_000_000 {((i64::from(due)-timing.next)/DAY) as i32}
            else {due.wrapping_sub(timing.today as i32)};
        if (queue==-2 || queue==-3) && day<=0 {continue;}
        if day<0 { out.overdue+=1; }
        else if let Some(bucket)=out.due.get_mut(day as usize) { *bucket+=1; }
    }
    Ok(out)
}

fn summary(c: &Connection, name: &str, args: &Value, now: i64, work: &mut Work) -> Result<Value> {
    let a=object(args,&["deck_id","include_descendants","days"])?;
    let days=integer(a,"days",if name=="get_due_forecast" {30} else {31},1,MAX_DAYS)?;
    let scope=Scope::read(c,a,work)?;
    let timing=Timing::read(c,now)?;
    let mut out=json!({"scope":scope.value(),"day_boundary":timing.value(),"days":days,
        "exact":true,"study_counts":"stored_cards_not_scheduler_limited","burial_policy":timing.burial_value()});
    if name=="get_due_forecast" {
        let cards=cards(c,&scope,&timing,Some(days),work)?;
        let buckets:Vec<Value>=cards.due.iter().enumerate().map(|(d,n)|json!({"day_offset":d,"cards":n})).collect();
        out["overdue_cards"]=json!(cards.overdue); out["buckets"]=json!(buckets);
        out["due_rule"]=json!("stats/graphs-cards C3; original due for filtered cards; excludes new and suspended; remaining effective burials only after today; expired D7 burials restored in memory with manual mtime guard");
    } else {
        if name=="get_collection_stats" {
            let cards=cards(c,&scope,&timing,None,work)?;
            out["cards"]=json!(cards.total); out["notes_with_cards"]=json!(cards.notes.len());
            out["excluding_inactive"]=cards.active.value();out["including_inactive"]=cards.all.value();
            out["stored_excluding_inactive"]=cards.stored.value();
            out["effective_excluding_inactive"]=cards.active.value();
            out["card_count_rules"]=json!({"excluding_inactive":"effective type/age buckets exclude suspended and remaining buried cards; suspended/buried are separate disjoint buckets, not omitted from the object",
                "including_inactive":"all stored cards classified by type/age regardless of queue; suspended/buried fields are zero, not counts of inactive cards",
                "stored_excluding_inactive":"same disjoint buckets using the stored queue before effective unburying",
                "effective_excluding_inactive":"alias of excluding_inactive; read-only D7 restoration with manual mtime guard"});
        }
        let (total,buckets)=activities(c,&scope,&timing,days,name=="get_study_activity",work)?;
        out["range"]=json!({"first_day_offset":1-days,"last_day_offset":0,"future_rows_folded_to_today":true});
        out["activity"]=total.value();
        out["counting_rules"]=json!({"reviews":"stats/graphs-revlog V1-V2; kinds 0-3 including unrated",
            "retention":"stats/graphs-revlog V4.1; rated, review or long prior interval, excluding nonrescheduling cram",
            "deleted_cards":if scope.deck.is_none() {"included"} else {"excluded"},"time_unit":"milliseconds"});
        if name=="get_study_activity" {
            out["buckets"]=Value::Array((1-days..=0).map(|day| {
                let mut value=buckets.get(&day).map(Activity::value).unwrap_or_else(||Activity::default().value());
                value["day_offset"]=json!(day);value
            }).collect());
        }
    }
    Ok(out)
}

fn sync_status(c: &Connection, args: &Value) -> Result<Value> {
    object(args,&[])?;
    rowid_table(c, "col")?;
    let (modified,schema,usn,last):(i64,i64,i64,i64)=c.query_row("SELECT mod,scm,usn,ls FROM main.col NOT INDEXED WHERE id=1",[],|r|
        Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(sql_error)?;
    if modified<0 || schema<0 || last<0 || !(0..=i32::MAX as i64).contains(&usn) {return Err(unsupported());}
    Ok(json!({"service":"meguri_sync","state":"committed_server_snapshot",
        "collection_modified_at_ms":modified.to_string(),"schema_modified_at_ms":schema.to_string(),
        "committed_usn":usn,"last_sync_at_ms":last.to_string(),
        "device_unsent_changes":"unknown","device_sync_state":"unknown"}))
}

pub(super) fn query(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value) -> Result<Value> {
    query_at(backend,c,ctx,name,args,None)
}
fn query_at(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value, now: Option<i64>) -> Result<Value> {
    let mut work=Work::new(AGGREGATE_WORK);
    let value=match name {
        "get_card_history"|"get_review_history"=>history(backend,c,ctx,name,args,&mut work)?,
        "get_collection_stats"|"get_due_forecast"|"get_study_activity"=>{
            let now=match now {Some(n)=>n,None=>c.query_row("SELECT unixepoch()",[],|r|r.get(0)).map_err(sql_error)?};
            summary(c,name,args,now,&mut work)?
        }
        "get_sync_status"=>sync_status(c,args)?,
        _=>return Err(Error::new("unknown_tool")),
    };
    // Mirror M4 limits even when called without the transport serializer.
    Backend::result_json(&value)?;
    Ok(value)
}

#[cfg(meguri_native_server)]
macro_rules! history_description {
    ($intro:literal) => { concat!($intro, " limit defaults to 100, maximum 500; at most 10000 keyset candidates plus one lookahead and 12000 ms per call. Follow scan_incomplete pages even when empty. Card filters seek a verified cid index when available, with bounded scanning otherwise. Cursors bind account, publication, tool and arguments, expire on server/isolate restart, and survive ordinary edits. 128 KiB record and 512 KiB result caps.") };
}
#[cfg(not(meguri_native_server))]
macro_rules! history_description {
    ($intro:literal) => { concat!($intro, " limit defaults to 20, maximum 50; examines at most 200 candidates and 500 ms per call. Follow scan_incomplete pages even when empty. Cursors bind account, publication, tool and arguments, expire on server/isolate restart, and survive ordinary edits. 128 KiB record and 512 KiB result caps.") };
}
#[cfg(meguri_native_server)]
macro_rules! summary_description {
    ($intro:literal) => { concat!($intro, " Bound: 2500000 examined rows across cards, history and decks, 1024 decks for descendants, 12000 ms and 512 KiB; refuse excess with result_too_large, never partial totals.") };
}
#[cfg(not(meguri_native_server))]
macro_rules! summary_description {
    ($intro:literal) => { concat!($intro, " Bound: 150000 examined rows across cards, history and decks, 1024 decks for descendants, 500 ms and 512 KiB; refuse excess with result_too_large, never partial totals.") };
}

pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let id=json!({"type":"string","pattern":"^[1-9][0-9]{0,18}$","maxLength":19});
    let millis=json!({"type":"string","pattern":"^(0|[1-9][0-9]{0,18})$","maxLength":19});
    let scope=json!({"deck_id":id,"include_descendants":{"type":"boolean","default":false}});
    let mut history=scope.as_object().expect("literal object").clone();
    history.insert("card_id".into(),id);
    history.insert("start_time_ms".into(),millis.clone());history.insert("end_time_ms".into(),millis);
    history.insert("kind".into(),json!({"type":"integer","minimum":0,"maximum":5}));
    history.insert("limit".into(),json!({"type":"integer","minimum":1,"maximum":PAGE_MAX,"default":PAGE_DEFAULT}));
    history.insert("cursor".into(),json!({"type":"string","maxLength":2048}));
    let history_schema=json!({"type":"object","properties":history,"additionalProperties":false});
    let mut card_schema=history_schema.clone();card_schema["required"]=json!(["card_id"]);
    let mut summary=scope.as_object().expect("literal object").clone();
    summary.insert("days".into(),json!({"type":"integer","minimum":1,"maximum":MAX_DAYS,"default":31}));
    let summary_schema=json!({"type":"object","properties":summary,"additionalProperties":false});
    let mut forecast_schema=summary_schema.clone();forecast_schema["properties"]["days"]["default"]=json!(30);
    vec![
        ("get_review_history",history_description!("Read review and scheduling events newest first. Optional card_id, deck_id (current or original deck), include_descendants, normalized kind code 0-5, inclusive start_time_ms and exclusive end_time_ms; timestamps and IDs are decimal strings in signed 64-bit range. Returns events with manual/graded distinctions, rating, answer time in milliseconds, raw intervals and explicit days/seconds units, plus nullable next_cursor."),history_schema),
        ("get_card_history",history_description!("Read one card's retained review and manual history newest first, including deleted cards. Requires card_id. Same filters, interval units and output as get_review_history."),card_schema),
        ("get_collection_stats",summary_description!("Exact effective and stored card state counts and review/retention totals over 1-366 B3 days (default 31), with optional deck_id and include_descendants. Returns excluding/including inactive counts, notes_with_cards, activity, scope, fixed synced-localOffset day boundary (UTC fallback) and milliseconds units. Deck scope matches current or original deck; collection history includes deleted cards. Future review days fold to today. Retention uses V4.1, with null ratio for no eligible rows. Excluding inactive separates suspended/buried into disjoint buckets; including inactive classifies all cards by type/age with zero inactive buckets. stored_excluding_inactive preserves stored queues; excluding_inactive uses read-only effective queues. No DST/travel prediction or collection writes. Counts are not scheduler-limited."),summary_schema.clone()),
        ("get_study_activity",summary_description!("Exact review activity and retention per B3 day, offsets -(days-1) through zero. days 1-366, default 31; optional deck_id and include_descendants use current or original deck membership. Returns zero-filled buckets, totals, scope and explicit fixed synced-localOffset day boundary (UTC fallback; no DST/travel prediction); answer time in milliseconds. Review counts include unrated kinds 0-3, manual/rescheduled counts separate; retention V4.1. Collection includes deleted cards, deck excludes them; future days fold to zero."),summary_schema),
        ("get_due_forecast",summary_description!("Exact effective due-card buckets for day offsets 0 through days-1 plus separate overdue_cards. days 1-366, default 30; optional deck_id and include_descendants use current or original decks. Returns scope, fixed synced-localOffset scheduler day (UTC fallback; no DST/travel prediction) and explicit day units. Uses graphs-cards C3: filtered cards use original due, new/suspended omitted, remaining burials due today or earlier omitted; D7-expired burials restored in memory with current-day manual mtime protection. Not scheduler-limited study counts."),forecast_schema),
        ("get_sync_status","Read committed server collection modification/schema timestamps in epoch milliseconds and committed USN. Empty arguments only. Device unsent changes and device sync state are explicitly unknown; returns no account, credentials, paths or media internals. Read-only fixed bounded output.",json!({"type":"object","properties":{},"additionalProperties":false})),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(meguri_native_server)]
    mod native { include!("history/native_tests.rs"); }
    mod clock { include!("history/clock_tests.rs"); }

    const NOW: i64 = 22_000*DAY+12*3600;
    const NEXT: i64 = 22_001*DAY+4*3600;
    const BIG: i64 = 9_007_199_254_740_993;

    fn backend() -> Backend { Backend::new([0x42; 32]) }
    fn context() -> Context { Context { account:"generated-account".into(),publication:"fixture-publication".into() } }
    fn fixture() -> Connection {
        let c=Connection::open_in_memory().unwrap();
        super::super::super::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,?1,12000,5000,18,0,9,11000,'','','','','')",
            [21_970*DAY+4*3600]).unwrap();
        for (id,name) in [(1,"Root"),(2,"Root\u{1f}Child"),(3,"Rootish"),(4,"Cram")] {
            c.execute("INSERT INTO decks VALUES(?1,?2,0,0,x'',x'')",params![id,name]).unwrap();
        }
        setting(&c,"creationOffset",json!(0));
        c
    }
    fn setting(c: &Connection, key: &str, value: Value) {
        c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)",params![key,serde_json::to_vec(&value).unwrap()]).unwrap();
    }
    fn card(c: &Connection, id: i64, did: i64, odid: i64, kind: i64, queue: i64, due: i64, odue: i64, ivl: i64) {
        c.execute("INSERT INTO cards VALUES(?1,?1,?2,0,0,0,?3,?4,?5,?6,2500,0,0,0,?7,?8,0,'')",
            params![id,did,kind,queue,due,ivl,odue,odid]).unwrap();
    }
    fn review(c: &Connection, id: i64, cid: i64, kind: i64, rating: i64, previous: i64, time: i64, factor: i64) {
        c.execute("INSERT INTO revlog VALUES(?1,?2,0,?3,7,?4,?5,?6,?7)",params![id,cid,rating,previous,factor,time,kind]).unwrap();
    }
    fn run(c: &Connection, name: &str, args: Value) -> Value {
        query_at(&backend(),c,&context(),name,&args,Some(NOW)).unwrap()
    }
    fn error(c: &Connection, name: &str, args: Value, code: &str) {
        assert_eq!(query_at(&backend(),c,&context(),name,&args,Some(NOW)).unwrap_err().code,code);
    }
    fn dump(c: &Connection) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
        ["col","notes","cards","revlog","graves","config","decks","deck_config","tags","fields","templates","notetypes"]
            .iter().map(|table| {
                let mut q=c.prepare(&format!("SELECT * FROM {table}")).unwrap();let columns=q.column_count();
                let rows=q.query_map([],|r|(0..columns).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap();
                rows.map(|r|r.unwrap()).collect()
            }).collect()
    }

    #[test]
    fn all_six_descriptors_match_empty_and_required_argument_dispatch() {
        let c=fixture();
        let tools=descriptors();
        assert_eq!(tools.len(),6);
        let names:BTreeSet<_>=tools.iter().map(|(name,_,_)|*name).collect();assert_eq!(names.len(),6);
        for (name,description,schema) in tools {
            assert!(!description.is_empty());
            assert_eq!(schema["type"],"object");assert_eq!(schema["additionalProperties"],false);
            assert!(schema["properties"].is_object());
            if name=="get_card_history" {
                assert_eq!(schema["required"],json!(["card_id"]));
                assert_eq!(run(&c,name,json!({"card_id":BIG.to_string()}))["events"],json!([]));
            } else {assert!(run(&c,name,json!({})).is_object());}
            error(&c,name,json!({"unexpected":"private generated text"}),"invalid_input");
            error(&c,name,json!(null),"invalid_input");
        }
        error(&c,"get_card_history",json!({}),"invalid_input");
        error(&c,"absent",json!({}),"unknown_tool");
    }

    #[test]
    fn input_types_ranges_nulls_and_canonical_decimal_ids_are_strict() {
        let c=fixture();
        for args in [json!({"limit":null}),json!({"limit":1.0}),json!({"limit":true}),json!({"limit":0}),
            json!({"limit":PAGE_MAX+1}),json!({"cursor":null}),json!({"card_id":BIG}),json!({"card_id":"01"}),
            json!({"card_id":"0"}),json!({"card_id":"-1"}),json!({"card_id":"9223372036854775808"}),
            json!({"card_id":"1e3"}),json!({"kind":6}),json!({"kind":1.0}),json!({"kind":null}),
            json!({"start_time_ms":0}),json!({"start_time_ms":"-1"}),json!({"end_time_ms":"0"}),
            json!({"start_time_ms":"10","end_time_ms":"10"}),json!({"start_time_ms":"11","end_time_ms":"10"}),
            json!({"include_descendants":true}),json!({"deck_id":"1","include_descendants":null}),
            json!({"deck_id":"1","include_descendants":"true"})] {
            error(&c,"get_review_history",args,"invalid_input");
        }
        for name in ["get_collection_stats","get_study_activity","get_due_forecast"] {
            for args in [json!({"days":null}),json!({"days":1.0}),json!({"days":"31"}),json!({"days":0}),
                json!({"days":367}),json!({"deck_id":1}),json!({"deck_id":null}),json!({"include_descendants":true})] {
                error(&c,name,args,"invalid_input");
            }
            error(&c,name,json!({"deck_id":"99"}),"not_found");
        }
        error(&c,"get_sync_status",json!({"days":1}),"invalid_input");
    }

    #[test]
    fn generated_decimal_vectors_preserve_positive_ids_and_zero_timestamp_bounds() {
        let mut valid=vec![1,9_007_199_254_740_993,i64::MAX];
        for power in 0..19 {valid.push(10_i64.pow(power));}
        for n in valid {
            let value=n.to_string();
            assert_eq!(decimal(&value,true).unwrap(),n);
            assert_eq!(decimal(&value,false).unwrap(),n);
            for malformed in [format!("0{value}"),format!("+{value}"),format!("-{value}"),
                format!(" {value}"),format!("{value}\0"),format!("{value} ")] {
                for positive in [false,true] {
                    assert_eq!(decimal(&malformed,positive).unwrap_err().code,"invalid_input");
                }
            }
        }
        for value in ["","00","01","1e3","1.0","１","9223372036854775808","99999999999999999999"] {
            for positive in [false,true] {assert_eq!(decimal(value,positive).unwrap_err().code,"invalid_input");}
        }
        assert_eq!(decimal("0",false).unwrap(),0);
        assert_eq!(decimal("0",true).unwrap_err().code,"invalid_input");
        let c=fixture();review(&c,0,BIG,1,3,7,100,500);
        let page=run(&c,"get_review_history",json!({"start_time_ms":"0","end_time_ms":"1"}));
        assert_eq!(page["events"].as_array().unwrap().len(),1);
        assert_eq!(page["events"][0]["review_id"],"0");
        assert_eq!(page["start_time_ms"],"0");assert!(page["next_cursor"].is_null());
    }

    #[test]
    fn retained_history_distinguishes_manual_cram_and_graded_events_and_exact_bounds() {
        let c=fixture();
        // No card row: deleting a card retains its history (E3).
        for k in 0..6 {review(&c,BIG+k,BIG,k,if k>=4 {0} else {3},-600,1200,if k==3 {0} else {500});}
        c.execute("UPDATE revlog SET ivl=-600,lastIvl=-2147483648 WHERE type=4",[]).unwrap();
        let out=run(&c,"get_card_history",json!({"card_id":BIG.to_string(),"limit":50}));
        let events=out["events"].as_array().unwrap();assert_eq!(events.len(),6);
        assert_eq!(events[0]["review_id"],(BIG+5).to_string());assert_eq!(events[0]["kind"],"rescheduled");
        assert_eq!(events[1]["kind"],"manual");assert_eq!(events[1]["graded"],false);
        assert_eq!(events[1]["interval"],json!({"value":600,"unit":"seconds"}));
        assert_eq!(events[1]["previous_interval"],json!({"value":2147483648_i64,"unit":"seconds"}));
        assert_eq!(events[2]["kind"],"filtered");assert_eq!(events[2]["rating"],3);
        assert_eq!(events[2]["answer_time_ms"],1200);
        assert!(out["next_cursor"].is_null());
        let out=run(&c,"get_review_history",json!({"start_time_ms":(BIG+1).to_string(),"end_time_ms":(BIG+4).to_string()}));
        assert_eq!(out["events"].as_array().unwrap().iter().map(|v|v["kind_code"].as_u64().unwrap()).collect::<Vec<_>>(),[3,2,1]);
        let out=run(&c,"get_review_history",json!({"kind":4}));assert_eq!(out["events"].as_array().unwrap().len(),1);
        assert_eq!(out["events"][0]["interval_raw"],-600);
    }

    #[test]
    fn sparse_empty_pages_progress_without_losing_matches_or_maximum_id() {
        let c=fixture();
        review(&c,1,BIG,1,3,7,100,500);
        for id in 2..=402 {review(&c,id,2,0,3,-60,100,500);}
        review(&c,i64::MAX,BIG,4,0,0,0,0);
        let mut args=json!({"card_id":BIG.to_string(),"limit":1});
        let mut found=Vec::new();let mut empty=0;let mut cursors=BTreeSet::new();
        for _ in 0..10 {
            let page=run(&c,"get_card_history",args.clone());
            let events=page["events"].as_array().unwrap();
            if events.is_empty() {empty+=1;assert_eq!(page["scan_incomplete"],true);}
            found.extend(events.iter().map(|e|e["review_id"].as_str().unwrap().to_string()));
            if page["next_cursor"].is_null() {break;}
            let cursor=page["next_cursor"].as_str().unwrap().to_string();
            assert!(cursors.insert(cursor.clone()));args["cursor"]=json!(cursor);
        }
        #[cfg(not(meguri_native_server))]
        assert!(empty>=1);
        #[cfg(meguri_native_server)]
        assert_eq!(empty,0);
        assert_eq!(found,vec![i64::MAX.to_string(),"1".into()]);
    }

    #[test]
    fn continuation_binds_context_tool_and_filters_but_survives_ordinary_edits() {
        let c=fixture();
        for n in 1..=4 {review(&c,n,BIG,1,3,1,100,500);}
        let first=run(&c,"get_review_history",json!({"limit":1}));let token=first["next_cursor"].clone();
        let args=json!({"limit":1,"cursor":token});
        for changed in [Context{account:"another".into(),..context()},Context{publication:"new-publication".into(),..context()}] {
            assert_eq!(query_at(&backend(),&c,&changed,"get_review_history",&args,Some(NOW)).unwrap_err().code,"conflict");
        }
        error(&c,"get_card_history",json!({"limit":1,"card_id":BIG.to_string(),"cursor":token}),"invalid_input");
        error(&c,"get_review_history",json!({"limit":2,"cursor":token}),"invalid_input");
        error(&c,"get_review_history",json!({"limit":1,"kind":1,"cursor":token}),"invalid_input");
        let mut altered=token.as_str().unwrap().to_string();altered.push('a');
        error(&c,"get_review_history",json!({"limit":1,"cursor":altered}),"invalid_input");
        // A separate tool cannot redeem a history handle even with an otherwise
        // valid authenticated payload.
        let backend=backend();let shape=super::super::tokens::shape(&json!({"limit":1})).unwrap();
        let wrong=backend.page_token(&context(),"get_card_history",&shape,0,2).unwrap();
        error(&c,"get_review_history",json!({"limit":1,"cursor":wrong}),"invalid_input");
        c.execute("UPDATE col SET mod=mod+1,usn=usn+1",[]).unwrap();
        review(&c,5,BIG,1,3,1,100,500);
        let next=run(&c,"get_review_history",args);assert_eq!(next["events"][0]["review_id"],"3");
    }

    #[test]
    fn cursors_use_the_supplied_backend_key_and_rotate_with_it() {
        let c=fixture();
        for n in 1..=3 {review(&c,n,BIG,1,3,7,100,500);}
        let first=query(&backend(),&c,&context(),"get_review_history",&json!({"limit":1})).unwrap();
        let args=json!({"limit":1,"cursor":first["next_cursor"]});
        let next=query(&Backend::new([0x42;32]),&c,&context(),"get_review_history",&args).unwrap();
        assert_eq!(next["events"][0]["review_id"],"2");
        assert_eq!(query(&Backend::new([0x43;32]),&c,&context(),"get_review_history",&args)
            .unwrap_err().code,"invalid_input");
    }

    #[test]
    fn explicit_false_descendants_is_valid_without_a_deck_for_every_scoped_tool() {
        let c=fixture();
        for (name,_,_) in descriptors().into_iter().filter(|(name,_,_)|*name!="get_sync_status") {
            let args=if name=="get_card_history" {json!({"card_id":BIG.to_string()})} else {json!({})};
            let expected=run(&c,name,args.clone());
            let mut explicit=args;explicit["include_descendants"]=json!(false);
            assert_eq!(run(&c,name,explicit),expected,"{name}");
        }
    }

    #[test]
    fn deck_scope_uses_current_or_original_membership_and_exact_descendant_separator() {
        let c=fixture();
        for (id,did,odid) in [(1,1,0),(2,2,0),(3,3,0),(4,4,1)] {
            card(&c,id,did,odid,2,2,31,31,7);
            review(&c,(NEXT-3600)*1000+id,id,1,3,7,100,500);
        }
        review(&c,(NEXT-3600)*1000+5,99,1,3,7,100,500);
        for name in ["get_collection_stats","get_study_activity"] {
            let whole=run(&c,name,json!({}));assert_eq!(whole["activity"]["reviews"],5);
            let own=run(&c,name,json!({"deck_id":"1"}));assert_eq!(own["activity"]["reviews"],2);
            let descendants=run(&c,name,json!({"deck_id":"1","include_descendants":true}));
            assert_eq!(descendants["activity"]["reviews"],3);
            assert_eq!(descendants["scope"]["membership"],"current_or_original_deck");
        }
        let page=run(&c,"get_review_history",json!({"deck_id":"1","include_descendants":true}));
        assert_eq!(page["events"].as_array().unwrap().iter().map(|e|e["card_id"].as_str().unwrap()).collect::<Vec<_>>(),["4","2","1"]);
        let filtered=run(&c,"get_collection_stats",json!({"deck_id":"4"}));
        assert_eq!(filtered["cards"],1);assert_eq!(filtered["activity"]["reviews"],1);
    }

    #[test]
    fn descendant_names_use_unicode_simple_case_folding_and_literal_levels() {
        let c=fixture();
        for (id,name) in [(1,"Σ[+]"),(2,"ς[+]\u{1f}Child"),(3,"σ[+]\u{1f}Nested\u{1f}Leaf"),
            (4,"Σx\u{1f}Other"),(5,"Σ[+]ish\u{1f}Other"),(6,"Σ[+]::WrongSeparator")] {
            c.execute("INSERT OR REPLACE INTO decks VALUES(?1,?2,0,0,x'',x'')",params![id,name]).unwrap();
            card(&c,id,id,0,2,2,31,0,7);
            review(&c,(NEXT-3600)*1000+id,id,1,3,7,100,500);
        }
        let args=json!({"deck_id":"1","include_descendants":true});
        let page=run(&c,"get_review_history",args.clone());
        assert_eq!(page["events"].as_array().unwrap().iter().map(|e|e["card_id"].as_str().unwrap()).collect::<Vec<_>>(),["3","2","1"]);
        for name in ["get_collection_stats","get_study_activity"] {
            assert_eq!(run(&c,name,args.clone())["activity"]["reviews"],3);
        }
        assert_eq!(run(&c,"get_due_forecast",args)["buckets"][1]["cards"],3);
        // Full case folding expands ß to ss; deck ancestry must not do so.
        c.execute("UPDATE decks SET name=?1 WHERE id=1",["Straße"]).unwrap();
        c.execute("UPDATE decks SET name=?1 WHERE id=2",["STRASSE\u{1f}Child"]).unwrap();
        assert_eq!(run(&c,"get_collection_stats",json!({"deck_id":"1","include_descendants":true}))["cards"],1);
        // Simple folding also equates characters with different UTF-8 widths.
        c.execute("UPDATE decks SET name=?1 WHERE id=1",["K"]).unwrap();
        c.execute("UPDATE decks SET name=?1 WHERE id=2",["K\u{1f}Child"]).unwrap();
        assert_eq!(run(&c,"get_collection_stats",json!({"deck_id":"1","include_descendants":true}))["cards"],2);
    }

    #[test]
    fn oversized_deck_names_are_size_errors_without_loading_the_name() {
        let c=fixture();
        c.execute("UPDATE decks SET name=?1 WHERE id=1",["x".repeat(4097)]).unwrap();
        for (name,_,_) in descriptors().into_iter().filter(|(name,_,_)|*name!="get_sync_status") {
            let mut args=json!({"deck_id":"1"});
            if name=="get_card_history" {args["card_id"]=json!(BIG.to_string());}
            error(&c,name,args,"result_too_large");
        }
        c.execute("UPDATE decks SET name=?1 WHERE id=1",["x".repeat(4096)]).unwrap();
        assert_eq!(run(&c,"get_collection_stats",json!({"deck_id":"1"}))["cards"],0);
        c.execute("UPDATE decks SET name=?1 WHERE id=2",["é".repeat(2049)]).unwrap();
        error(&c,"get_review_history",json!({"deck_id":"1","include_descendants":true}),"result_too_large");
        c.execute("UPDATE decks SET name=x'526f6f74' WHERE id=1",[]).unwrap();
        error(&c,"get_review_history",json!({"deck_id":"1"}),"unsupported_collection");
    }

    #[test]
    fn activity_b3_edges_retention_cram_manual_and_deleted_rows_are_constructed() {
        let c=fixture();
        let s=(NEXT-DAY)*1000;
        // Exact S and its subsecond part are day -1, S+1000 is day 0.
        for (id,kind,rating,previous,factor,time) in [
            (s-1,1,1,21,500,10),(s,1,3,7,500,20),(s+500,0,0,-600,500,30),
            (s+1000,3,3,7,0,40), // cram: review count yes, retention no
            (s+2000,4,2,-86_400,500,50), // rated manual: retention only
            (s+3000,5,0,7,500,60),(s+4000,1,5,7,500,70),
            ((NEXT+2*DAY)*1000,1,1,7,500,80)] {
            review(&c,id,99,kind,rating,previous,time,factor);
        }
        let out=run(&c,"get_study_activity",json!({"days":2}));
        assert_eq!(out["buckets"][0]["day_offset"],-1);assert_eq!(out["buckets"][0]["reviews"],3);
        assert_eq!(out["buckets"][1]["reviews"],3);assert_eq!(out["activity"]["reviews"],6);
        assert_eq!(out["activity"]["rated_reviews"],5);assert_eq!(out["activity"]["answer_time_ms"],250);
        assert_eq!(out["activity"]["manual_events"],1);assert_eq!(out["activity"]["rescheduled_events"],1);
        assert_eq!(out["activity"]["retention"],json!({"passed":3,"failed":2,"ratio":0.6}));
        let one=run(&c,"get_study_activity",json!({"days":1}));
        assert_eq!(one["activity"]["reviews"],3);assert_eq!(one["activity"]["answer_time_ms"],190);
        assert_eq!(one["activity"]["retention"]["passed"],2);assert_eq!(one["activity"]["retention"]["failed"],1);
        assert_eq!(one["day_boundary"]["basis"],"server_utc");
        assert_eq!(one["day_boundary"]["next_day_at_seconds"],NEXT.to_string());
        assert_eq!(run(&c,"get_study_activity",json!({"days":3}))["buckets"][0]["reviews"],0);
    }

    #[test]
    fn card_state_counts_and_forecast_follow_filtered_buried_suspended_and_wrap_rules() {
        let c=fixture();
        // Current marker deliberately keeps these stored burials in effect.
        setting(&c,"lastUnburied",json!(30));
        // today=30; each entry exercises one C3/C4 choice.
        for (id,kind,queue,due,odid,odue,ivl) in [
            (1,0,0,31,0,0,0),(2,1,1,NEXT+1800,0,0,0),(3,3,3,31,0,0,7),
            (4,2,2,27,0,0,20),(5,2,2,31,0,0,21),(6,2,-1,31,0,0,21),
            (7,2,-2,30,0,0,21),(8,2,-3,31,0,0,21),(9,2,2,-100000,1,32,7),
            (10,2,2,i32::MIN as i64,0,0,7)] {
            card(&c,id,if odid==0 {1} else {4},odid,kind,queue,due,odue,ivl);
        }
        let out=run(&c,"get_collection_stats",json!({}));assert_eq!(out["cards"],10);assert_eq!(out["notes_with_cards"],10);
        assert_eq!(out["excluding_inactive"],json!({"new":1,"learning":1,"relearning":1,"young":3,"mature":1,"suspended":1,"buried":2}));
        assert_eq!(out["including_inactive"]["mature"],4);assert_eq!(out["including_inactive"]["suspended"],0);
        assert_eq!(out["activity"]["retention"]["ratio"],Value::Null);
        let due=run(&c,"get_due_forecast",json!({"days":3}));assert_eq!(due["overdue_cards"],1);
        assert_eq!(due["buckets"],json!([{"day_offset":0,"cards":1},{"day_offset":1,"cards":3},{"day_offset":2,"cards":1}]));
        assert_eq!(due["day_boundary"]["today"],30);
        // Missing/unsuitable secondary indexes cannot change a primary scan.
        c.execute_batch("DROP INDEX ix_cards_sched; DROP INDEX idx_cards_odid; DROP INDEX ix_revlog_cid;").unwrap();
        assert_eq!(run(&c,"get_due_forecast",json!({"days":3})),due);
    }

    #[test]
    fn forecast_uses_home_due_only_for_positive_original_decks_and_keeps_both_scopes() {
        let c=fixture();
        for (id,did,odid,due,odue) in [(1,1,-1,31,37),(2,1,0,31,37),
            (3,4,1,-100000,32),(4,4,1,31,0),(5,1,i64::MIN,29,100)] {
            card(&c,id,did,odid,2,2,due,odue,7);
            review(&c,(NEXT-3600)*1000+id,id,1,3,7,100,500);
        }
        let whole=run(&c,"get_due_forecast",json!({"days":3}));
        assert_eq!(whole["overdue_cards"],2);
        assert_eq!(whole["buckets"],json!([{"day_offset":0,"cards":0},{"day_offset":1,"cards":2},{"day_offset":2,"cards":1}]));
        let home=run(&c,"get_due_forecast",json!({"deck_id":"1","days":3}));
        assert_eq!(home["buckets"],whole["buckets"]);assert_eq!(home["overdue_cards"],2);
        let filtered=run(&c,"get_due_forecast",json!({"deck_id":"4","days":3}));
        assert_eq!(filtered["overdue_cards"],1);
        assert_eq!(filtered["buckets"],json!([{"day_offset":0,"cards":0},{"day_offset":1,"cards":0},{"day_offset":2,"cards":1}]));
        for (deck,total) in [("1",5),("4",2)] {
            let counts=run(&c,"get_collection_stats",json!({"deck_id":deck}));
            assert_eq!(counts["cards"],total);assert_eq!(counts["activity"]["reviews"],total);
        }
    }

    #[test]
    fn scan_guards_reject_non_rowid_keys_even_on_empty_tables() {
        for (table,columns) in [("revlog","cid,usn,ease,ivl,lastIvl,factor,time,type"),
            ("cards","nid,did,odid,type,queue,ivl,due,odue"),("decks","name")] {
            for (definition,extra,suffix) in [("INT PRIMARY KEY","",""),
                ("INTEGER PRIMARY KEY DESC","",""),("INTEGER",",aux,PRIMARY KEY(id,aux)",""),
                ("INTEGER PRIMARY KEY",""," WITHOUT ROWID"),("INTEGER","",""),
                ("INTEGER GENERATED ALWAYS AS (aux) VIRTUAL",",aux INTEGER PRIMARY KEY","")] {
                let c=fixture();
                c.execute_batch(&format!("DROP TABLE main.{table}; CREATE TABLE main.{table}(id {definition},{columns}{extra}){suffix};")).unwrap();
                assert_eq!(rowid_table(&c,table).unwrap_err().code,"unsupported_collection","{table}: {definition}{extra}{suffix}");
                let args=if table=="decks" {json!({"deck_id":"1","include_descendants":true})} else {json!({})};
                error(&c,"get_review_history",args,"unsupported_collection");
                if table!="decks" {error(&c,"get_study_activity",json!({}),"unsupported_collection");}
            }
            let c=fixture();
            c.execute_batch(&format!("DROP TABLE main.{table}; CREATE VIEW main.{table} AS SELECT 1 AS id;")).unwrap();
            assert_eq!(rowid_table(&c,table).unwrap_err().code,"unsupported_collection");
            // A table-level DESC declaration still aliases the rowid in
            // SQLite; metadata, rather than a DDL substring, decides this.
            let c=fixture();
            c.execute_batch(&format!("DROP TABLE main.{table}; CREATE TABLE main.{table}(id INTEGER,{columns},PRIMARY KEY(id DESC));")).unwrap();
            rowid_table(&c,table).unwrap();
        }
    }

    #[test]
    fn temporary_schema_objects_cannot_shadow_the_committed_main_tables() {
        let c=fixture();card(&c,1,1,0,2,2,31,0,7);review(&c,(NEXT-3600)*1000,1,1,3,7,100,500);
        let expected:Vec<_>=descriptors().iter().map(|(name,_,_)| {
            let args=if *name=="get_card_history" {json!({"card_id":"1","deck_id":"1"})}
                else if *name=="get_sync_status" {json!({})} else {json!({"deck_id":"1"})};
            (*name,args.clone(),run(&c,name,args))
        }).collect();
        for table in ["cards","revlog","decks","col","config"] {
            c.execute_batch(&format!("CREATE TEMP TABLE {table} AS SELECT * FROM main.{table} WHERE 0;")).unwrap();
        }
        for (name,args,value) in expected {assert_eq!(run(&c,name,args),value,"{name}");}
    }

    #[test]
    fn timing_creation_offsets_legacy_exact_boundary_defaults_and_no_writes() {
        let c=fixture();
        c.execute("UPDATE col SET crt=?1",[10*DAY+23*3600+1800]).unwrap();
        setting(&c,"creationOffset",json!(-60));
        let t=Timing::read(&c,12*DAY+4*3600).unwrap();
        assert_eq!((t.today,t.next),(1,13*DAY+4*3600));
        setting(&c,"creationOffset",json!(1440));
        let legacy=Timing::read(&c,12*DAY+4*3600).unwrap();
        assert_eq!((legacy.today,legacy.next),(2,12*DAY+4*3600));
        assert_eq!(Timing::read(&c,12*DAY+4*3600+1).unwrap().next,13*DAY+4*3600);
        for v in [json!(-1),json!(256),json!(4.0),json!("4"),json!(null)] {
            setting(&c,"rollover",v);assert_eq!(Timing::read(&c,NOW).unwrap().rollover,4);
        }
        setting(&c,"rollover",json!(255));assert_eq!(Timing::read(&c,NOW).unwrap().rollover,23);
        c.execute("UPDATE config SET val='0' WHERE key='rollover'",[]).unwrap();
        assert_eq!(Timing::read(&c,NOW).unwrap().rollover,4); // non-BLOB defaults
        c.execute("DELETE FROM config WHERE key='rollover'",[]).unwrap();
        assert_eq!(Timing::read(&c,NOW).unwrap().rollover,4);
        assert_eq!(c.query_row("SELECT count(*) FROM config WHERE key='rollover'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        setting(&c,"creationOffset",json!(0));
        assert_eq!(Timing::read(&c,0).unwrap().today,0);
        c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();
        assert_eq!(Timing::read(&c,0).unwrap().today,(-10_i64 as u32));
    }

    #[test]
    #[cfg(meguri_native_server)]
    fn effective_queue_sql_matches_rust_for_synthetic_stored_values() {
        use rusqlite::types::Value as Stored;
        let c=fixture();
        let mut timing=Timing::read(&c,NOW).unwrap();
        for marker in [0,timing.today,timing.today+8] {
            timing.last_unburied=marker;
            let sql=format!("SELECT {} FROM (SELECT ?1 AS type,?2 AS queue,?3 AS due,?4 AS mod) c",timing.effective_queue_sql());
            let mut query=c.prepare(&sql).unwrap();
            for kind in [0,1,2,3,256,257,258,259] {
                for queue in [-3,-2,-1,0,1,2,3,4,253,254,255,256,-259,-258] {
                    for due in [30,1_000_000_000,1_000_000_001] {
                        for modified in [Stored::Integer(timing.start-1),Stored::Integer(timing.start),
                            Stored::Integer(timing.start+1),Stored::Real((timing.start-1) as f64),
                            Stored::Text((timing.start-1).to_string()),Stored::Blob(b"0".to_vec()),Stored::Null] {
                            let mtime=match &modified {Stored::Integer(n)=>Some(*n),_=>None};
                            let expected=timing.effective_queue(i64::from(kind as u8),i64::from(queue as i8),due,mtime);
                            let actual:i64=query.query_row(params![kind,queue,due,modified],|r|r.get(0)).unwrap();
                            assert_eq!(i64::from(actual as i8),expected,"marker={marker}, type={kind}, queue={queue}, due={due}, mod={modified:?}");
                            if expected==i64::from(queue as i8) {assert_eq!(actual,queue);}
                        }
                    }
                }
            }
            // Affinity-free synthetic columns retain non-integer storage so
            // coercion cannot disguise a malformed queue or type as a burial.
            for invalid in [Stored::Real(-2.0),Stored::Text("-2".into()),Stored::Blob(b"-2".to_vec()),Stored::Null] {
                let actual:Stored=query.query_row(params![2,invalid,30,timing.start-1],|r|r.get(0)).unwrap();
                assert_eq!(actual,invalid);
            }
            for invalid in [Stored::Real(0.0),Stored::Text("0".into()),Stored::Blob(b"0".to_vec()),Stored::Null] {
                for queue in [-3,-2,253,254] {
                    let actual:i64=query.query_row(params![invalid,queue,30,timing.start-1],|r|r.get(0)).unwrap();
                    assert_eq!(actual,queue);
                }
            }
        }
    }

    #[test]
    fn oversized_timing_blobs_refuse_exact_summaries_instead_of_defaulting() {
        for (key,value) in [("rollover","23"),("creationOffset","-60"),("localOffset","-60"),("lastUnburied","29")] {
            let c=fixture();
            let mut bytes=value.as_bytes().to_vec();
            bytes.resize(MAX_TIMING_CONFIG_BYTES,b' ');
            c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)",params![key,bytes]).unwrap();
            let timing=Timing::read(&c,NOW).unwrap();
            match key {
                "rollover"=>assert_eq!(timing.rollover,23),
                "localOffset"=>assert_eq!(timing.local,Some(-60)),
                "lastUnburied"=>assert_eq!(timing.last_unburied,29),
                _=>assert_eq!(config(&c,key).unwrap(),Some(json!(-60))),
            }
            for name in ["get_collection_stats","get_study_activity","get_due_forecast"] {
                assert!(run(&c,name,json!({})).is_object());
            }
            // Both valid padded JSON and malformed blobs are oversized. Include
            // an embedded NUL to ensure bytes after it cannot evade the cap.
            for suffix in [b' ',0] {
                let mut oversized=bytes.clone();oversized.push(suffix);
                c.execute("UPDATE config SET val=?1 WHERE key=?2",params![oversized,key]).unwrap();
                let before=dump(&c);let changes=c.total_changes();
                assert_eq!(Timing::read(&c,NOW).err().unwrap().code,"result_too_large");
                for name in ["get_collection_stats","get_study_activity","get_due_forecast"] {
                    error(&c,name,json!({}),"result_too_large");
                }
                assert_eq!(dump(&c),before);assert_eq!(c.total_changes(),changes);
            }
        }
    }

    #[test]
    fn generated_deck_work_and_maximum_output_bounds_are_enforced() {
        let c=fixture();
        // Prefix-heavy names do not turn one requested subtree into an
        // unbounded secondary-index or collation scan.
        for id in 5..=DECK_WORK as i64+1 {
            c.execute("INSERT INTO decks VALUES(?1,?2,0,0,x'',x'')",params![id,format!("Root\u{1f}Generated{id}")]).unwrap();
        }
        for name in ["get_review_history","get_collection_stats","get_study_activity","get_due_forecast"] {
            error(&c,name,json!({"deck_id":"1","include_descendants":true}),"result_too_large");
        }
        // No descendant request needs the deck scan. The largest supported
        // zero-filled range is still well below the transport result cap.
        for name in ["get_study_activity","get_due_forecast"] {
            let out=run(&c,name,json!({"days":MAX_DAYS,"deck_id":"1"}));
            assert_eq!(out["buckets"].as_array().unwrap().len(),MAX_DAYS as usize);
            assert!(serde_json::to_vec(&out).unwrap().len()<super::super::MAX_RESULT_BYTES);
        }
        for id in 1..=PAGE_MAX+1 {review(&c,id,BIG,1,255,i32::MIN as i64,u32::MAX as i64,u32::MAX as i64);}
        c.execute("UPDATE revlog SET ivl=?1",[i32::MIN]).unwrap();
        let out=run(&c,"get_card_history",json!({"card_id":BIG.to_string(),"limit":PAGE_MAX}));
        assert_eq!(out["events"].as_array().unwrap().len(),PAGE_MAX as usize);assert!(out["next_cursor"].is_string());
        assert!(serde_json::to_vec(&out).unwrap().len()<super::super::MAX_RESULT_BYTES);
        for e in out["events"].as_array().unwrap() {
            assert!(serde_json::to_vec(e).unwrap().len()<super::super::MAX_RECORD_BYTES);
        }
    }

    #[test]
    fn stored_tolerances_are_preserved_without_repair_and_out_of_scope_damage_is_ignored() {
        let c=fixture();card(&c,1,1,0,2,2,31,0,7);card(&c,2,3,0,2,2,31,0,7);
        review(&c,(NEXT-3600)*1000,1,260,2,7,-1,500);
        review(&c,(NEXT-3600)*1000+1,1,6,3,-600,i64::MAX,500);
        c.execute("UPDATE revlog SET ivl=2.9,lastIvl=-60.9,type=1.5 WHERE id=?1",[(NEXT-3600)*1000+1]).unwrap();
        let out=run(&c,"get_review_history",json!({}));
        assert_eq!(out["events"][0]["kind"],"learning");assert_eq!(out["events"][0]["interval_raw"],2);
        assert_eq!(out["events"][0]["previous_interval_raw"],-60);assert_eq!(out["events"][0]["answer_time_ms"],0);
        assert_eq!(out["events"][1]["kind"],"manual");assert_eq!(out["events"][1]["answer_time_ms"],0);
        review(&c,(NEXT-3500)*1000,2,1,256,7,100,500);
        let scoped=run(&c,"get_study_activity",json!({"deck_id":"1"}));assert_eq!(scoped["activity"]["reviews"],1);
        let scoped=run(&c,"get_review_history",json!({"card_id":"1"}));assert_eq!(scoped["events"].as_array().unwrap().len(),2);
        error(&c,"get_study_activity",json!({}),"unsupported_collection");
        error(&c,"get_review_history",json!({}),"unsupported_collection");
        c.execute("UPDATE cards SET type=258,due=1099511627776 WHERE id=1",[]).unwrap();
        assert_eq!(run(&c,"get_due_forecast",json!({"deck_id":"1"}))["overdue_cards"],1);
        assert_eq!(c.query_row("SELECT due FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),1_i64<<40);
    }

    #[test]
    fn intervals_reject_text_blob_and_null_without_coercing_corrupt_values() {
        use rusqlite::types::Value as Stored;
        for column in ["ivl","lastIvl"] {
            for value in [Stored::Text("7".into()),Stored::Text("generated-invalid".into()),
                Stored::Blob(b"7".to_vec()),Stored::Null] {
                let c=fixture();
                // No affinity: keep numeric-looking TEXT as TEXT, just as a
                // malformed imported schema may do. The id remains a rowid.
                c.execute_batch("DROP TABLE revlog; CREATE TABLE revlog(id INTEGER PRIMARY KEY,cid,usn,ease,ivl,lastIvl,factor,time,type);").unwrap();
                review(&c,(NEXT-3600)*1000,1,1,3,7,100,500);
                c.execute(&format!("UPDATE revlog SET {column}=?1"),[value]).unwrap();
                error(&c,"get_review_history",json!({}),"unsupported_collection");
                error(&c,"get_study_activity",json!({}),"unsupported_collection");
            }
        }
        for value in [Stored::Text("7".into()),Stored::Text("generated-invalid".into()),
            Stored::Blob(b"7".to_vec()),Stored::Null] {
            let c=fixture();
            c.execute_batch("DROP TABLE cards; CREATE TABLE cards(id INTEGER PRIMARY KEY,nid,did,odid,type,queue,ivl,due,odue,mod);
                INSERT INTO cards VALUES(1,1,1,0,2,2,7,31,0,0);").unwrap();
            assert_eq!(run(&c,"get_collection_stats",json!({}))["cards"],1);
            assert_eq!(run(&c,"get_due_forecast",json!({}))["buckets"][1]["cards"],1);
            c.execute("UPDATE cards SET ivl=?1",[value]).unwrap();
            for name in ["get_collection_stats","get_due_forecast"] {error(&c,name,json!({}),"unsupported_collection");}
        }
    }

    #[test]
    fn numeric_intervals_keep_sqlites_real_truncation_at_native_boundaries() {
        let c=fixture();review(&c,(NEXT-3600)*1000,1,1,3,7,100,500);
        for (raw,expected) in [(-2147483648.9,i32::MIN),(2147483647.9,i32::MAX),(-0.9,0),(2.9,2)] {
            c.execute("UPDATE revlog SET ivl=?1,lastIvl=?1",[raw]).unwrap();
            let out=run(&c,"get_review_history",json!({}));
            assert_eq!(out["events"][0]["interval_raw"],expected);
            assert_eq!(out["events"][0]["previous_interval_raw"],expected);
        }
        for raw in [-2147483649.0,2147483648.0,f64::INFINITY,f64::NEG_INFINITY] {
            c.execute("UPDATE revlog SET ivl=?1",[raw]).unwrap();
            error(&c,"get_review_history",json!({}),"unsupported_collection");
        }
        card(&c,1,1,0,2,2,31,0,7);
        for (raw,mature) in [(-0.9,false),(20.9,false),(21.9,true),(4294967295.9,true)] {
            c.execute("UPDATE cards SET ivl=?1",[raw]).unwrap();
            let mut work=Work::new(100);
            let scope=Scope::read(&c,json!({}).as_object().unwrap(),&mut work).unwrap();
            let timing=Timing::read(&c,NOW).unwrap();
            let counts=cards(&c,&scope,&timing,None,&mut work).unwrap();
            assert_eq!(counts.all.mature,u64::from(mature));assert_eq!(counts.all.young,u64::from(!mature));
        }
        for raw in [-1.0,4294967296.0,f64::INFINITY,f64::NEG_INFINITY] {
            c.execute("UPDATE cards SET ivl=?1",[raw]).unwrap();
            error(&c,"get_due_forecast",json!({}),"unsupported_collection");
        }
    }

    #[test]
    fn forced_work_limits_never_publish_partial_totals_and_leave_connection_hooks_owned_by_caller() {
        let mut c=fixture();
        for n in 1..=4 {card(&c,n,1,0,2,2,31,0,7);review(&c,n,n,1,3,7,100,500);}
        let scope=Scope::read(&c,json!({}).as_object().unwrap(),&mut Work::new(100)).unwrap();
        let timing=Timing::read(&c,NOW).unwrap();
        assert_eq!(cards(&c,&scope,&timing,None,&mut Work::new(2)).err().unwrap().code,"result_too_large");
        assert_eq!(activities(&c,&scope,&timing,366,true,&mut Work::new(0)).err().map(|e|e.code),None); // no rows in range
        review(&c,(NEXT-3600)*1000,1,1,3,7,100,500);
        assert_eq!(activities(&c,&scope,&timing,1,true,&mut Work::new(0)).err().unwrap().code,"result_too_large");
        let page=history(&backend(),&c,&context(),"get_review_history",&json!({}),&mut Work::new(2)).unwrap();
        assert_eq!(page["scan_incomplete"],true);assert!(page["next_cursor"].is_string());
        assert_eq!(history(&backend(),&c,&context(),"get_review_history",&json!({}),&mut Work::new(0)).unwrap_err().code,"result_too_large");
        // Install a caller-owned callback. These reads must not replace or
        // remove it; the final query must still be interrupted by that callback.
        use std::sync::{Arc,atomic::{AtomicBool,AtomicUsize,Ordering}};
        let stop=Arc::new(AtomicBool::new(false));let calls=Arc::new(AtomicUsize::new(0));
        let stop_hook=stop.clone();let calls_hook=calls.clone();
        c.progress_handler(1,Some(move || {calls_hook.fetch_add(1,Ordering::Relaxed);stop_hook.load(Ordering::Relaxed)})).unwrap();
        run(&c,"get_sync_status",json!({}));
        error(&c,"get_review_history",json!({"limit":0}),"invalid_input");
        assert!(calls.load(Ordering::Relaxed)>0);stop.store(true,Ordering::Relaxed);
        assert!(c.query_row("SELECT sum(a.id*b.id) FROM cards a,cards b",[],|r|r.get::<_,i64>(0)).is_err());
        c.progress_handler(0,None::<fn()->bool>).unwrap();
        assert_eq!(run(&c,"get_sync_status",json!({}))["committed_usn"],9);
    }

    #[test]
    fn sync_status_is_committed_only_and_all_reads_leave_database_unchanged() {
        let c=fixture();card(&c,BIG,4,1,2,2,31,32,7);review(&c,(NEXT-1000)*1000,BIG,1,3,7,999,500);
        let before=dump(&c);let changes=c.total_changes();
        c.execute_batch("BEGIN DEFERRED").unwrap();
        let status=run(&c,"get_sync_status",json!({}));
        assert_eq!(status,json!({"service":"meguri_sync","state":"committed_server_snapshot",
            "collection_modified_at_ms":"12000","schema_modified_at_ms":"5000","committed_usn":9,
            "last_sync_at_ms":"11000","device_unsent_changes":"unknown","device_sync_state":"unknown"}));
        for (name,_,_) in descriptors() {
            let args=if name=="get_card_history" {json!({"card_id":BIG.to_string()})} else {json!({})};
            run(&c,name,args);
        }
        assert_eq!(dump(&c),before);assert_eq!(c.total_changes(),changes);
        c.execute_batch("COMMIT").unwrap();
        c.execute("UPDATE col SET mod=13000,usn=10",[]).unwrap();
        assert_eq!(run(&c,"get_sync_status",json!({}))["collection_modified_at_ms"],"13000");
        c.execute("UPDATE col SET usn=-1",[]).unwrap();error(&c,"get_sync_status",json!({}),"unsupported_collection");
    }
}

// Shared portable restoration used by browser unsuspension on Workers.
pub(super) fn restored_queue(kind: i64, due: i64) -> i64 {
    match kind {0=>0,2=>2,_ if due>1_000_000_000=>1,_=>3}
}
