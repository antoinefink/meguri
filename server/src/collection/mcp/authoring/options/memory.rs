// SPDX-License-Identifier: MIT
//! Server adapter for native Deck Options' memory-only replay. The external
//! fsrs crate owns the numerical model; only meguri-model is first party.
//! Caller owns the frozen runtime, transaction, authority and durable plan.
use super::*;
use fsrs::{FSRS, FSRSItem, FSRSReview};
use meguri_model::{card::CardType, card_data::{CardData, MemoryState}, revlog::RevlogKind};
use rusqlite::types::ValueRef;

// Work is measured as visited records and input bytes, across the entire shared
// edit. No deck-size preflight: even large decks stream through keyed probes.
const MAX_RECORDS: usize = 5_000_000;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_HISTORY: usize = 250_000;
const MAX_DATA: usize = 1024 * 1024;

struct Work { records: usize, bytes: usize }
impl Work {
    fn take(&mut self, bytes: usize) -> Result<()> {
        self.records=self.records.checked_add(1).ok_or_else(too_large)?;
        if self.records>MAX_RECORDS { return Err(Error::too_large(self.records as u64,MAX_RECORDS as u64,"records")); }
        self.charge(bytes)
    }
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.bytes=self.bytes.checked_add(bytes).ok_or_else(too_large)?;
        if self.bytes>MAX_BYTES { return Err(Error::too_large(self.bytes as u64,MAX_BYTES as u64,"bytes")); }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Replay {
    updates: Vec<(i64,Option<MemoryState>,f32,f32)>,
    processed: usize,
    skipped: Vec<String>,
    witness: Option<String>,
}
impl Replay {
    pub(super) fn changed(&self) -> usize { self.updates.len() }
    pub(super) fn counts(&self, out: &mut Value) {
        out["counts"]["cards_processed"]=json!(self.processed);
        out["counts"]["cards_changed"]=json!(self.changed());
        out["counts"]["skipped_preset_ids"]=json!(self.skipped);
        // Result equality in management's frozen replay detects history changes
        // even when they produce identical rounded memory (or no memory).
        out["memory_input_revision"]=json!(self.witness);
    }
    pub(super) fn apply(&self,c: &Connection,s: &Stamp) -> Result<()> {
        let mut get=c.prepare("SELECT CASE WHEN typeof(data)='text' AND octet_length(data)<=?2 THEN data END FROM cards WHERE id=?1").map_err(sql_error)?;
        let mut put=c.prepare("UPDATE cards SET data=?1,mod=?2,usn=?3 WHERE id=?4").map_err(sql_error)?;
        for (id,memory,retention,decay) in &self.updates {
            let text:Option<String>=get.query_row(params![id,MAX_DATA as i64],|r|r.get(0)).map_err(sql_error)?;
            let mut data=CardData::parse(&text.ok_or_else(unsupported)?);
            data.memory_state = *memory;
            data.desired_retention = Some(*retention);
            data.decay = Some(*decay);
            if put.execute(params![data.to_text(),s.seconds(),s.usn,id]).map_err(sql_error)?!=1 { return Err(unsupported()); }
        }
        Ok(())
    }
}

/// The supplied decks and presets are the post-edit read view, before any
/// writes. A missing preset keeps factory values, including when preset 1 was
/// edited; it never borrows the user's preset 1.
pub(super) fn plan(b: &Backend,c: &Connection,ctx: &Context,targets: &[(Deck,&DeckConfigMessage)],s: &Stamp) -> Result<Replay> {
    let mut out=Replay::default();
    if targets.is_empty() { return Ok(out); }
    require_binary_index(c,"ix_cards_sched","did")?;
    require_binary_index(c,"idx_cards_odid","odid")?;
    require_binary_index(c,"ix_revlog_cid","cid")?;
    for table in ["cards","revlog"] { keyed_table(c,table)?; }
    // cid equality must produce rowid order directly, without sorting an
    // unbounded uploaded index suffix before the history LIMIT can apply.
    let ordered:bool=c.query_row("SELECT (SELECT count(*) FROM pragma_index_xinfo('ix_revlog_cid') WHERE key=1)=1 AND EXISTS(SELECT 1 FROM pragma_index_list('revlog') WHERE name='ix_revlog_cid' AND partial=0)",[],|r|r.get(0)).map_err(sql_error)?;
    if !ordered {return Err(unsupported());}
    let timing=super::super::super::history::Timing::read(c,s.seconds())?;
    let mut hash=RecordHash::new(b"options-memory-input-v1");
    hash.part(&timing.next.to_le_bytes());
    let mut work=Work {records:0,bytes:0};
    let mut history=c.prepare("SELECT id,
        CASE WHEN typeof(cid)='integer' THEN cid END,
        CASE WHEN typeof(usn)='integer' THEN usn END,
        CASE WHEN typeof(ease)='integer' THEN ease END,
        CASE WHEN typeof(ivl) IN ('integer','real') THEN ivl END,
        CASE WHEN typeof(lastIvl) IN ('integer','real') THEN lastIvl END,
        CASE WHEN typeof(factor)='integer' THEN factor END,
        CASE WHEN typeof(time) NOT IN ('text','blob') OR octet_length(time)<=?3 THEN time END,
        CASE WHEN typeof(type)='integer' THEN type END,
        CASE WHEN typeof(time) IN ('text','blob') THEN octet_length(time) ELSE 0 END
        FROM revlog INDEXED BY ix_revlog_cid WHERE cid=?1 ORDER BY id LIMIT ?2").map_err(sql_error)?;
    for (deck,fields) in targets {
        let DeckKind::Normal(normal)=&deck.kind.kind else { return Err(unsupported()); };
        hash.part(&deck.id.0.to_le_bytes());hash.part(&normal.config_id.to_le_bytes());hash.part(&fields.encode());
        let retention=normal.desired_retention.unwrap_or(fields.desired_retention);
        hash.part(&retention.to_bits().to_le_bytes());
        let params=[fields.fsrs_params_6(),fields.fsrs_params_5(),fields.fsrs_params_4()]
            .into_iter().find(|p|!p.is_empty()).unwrap_or(&[]);
        // Native skips unsupported presets, rather than inventing a model.
        let model=if fields.has_later_fsrs_parameters() || !matches!(params.len(),0|17|19|21)
            || params.iter().any(|v|!v.is_finite()) { None } else { FSRS::new(params).ok() };
        let Some(model)=model else {
            let id=normal.config_id.to_string();if !out.skipped.contains(&id) {out.skipped.push(id);}
            continue;
        };
        // Validate even when this deck has no cards eligible for replay.
        let cutoff=date_cutoff(&fields.ignore_revlogs_before_date)?;
        let decay=if params.is_empty() {0.1542} else {params.get(20).copied().unwrap_or(0.5)};
        if !retention.is_finite() { return Err(unsupported()); }
        for (source,current) in [("ix_cards_sched WHERE did=?1",true),("idx_cards_odid WHERE odid!=0 AND odid=?1",false)] {
            // No ORDER BY over the scheduler index: that would materialize all
            // candidates. The unchanged keys give deterministic index order.
            let sql=format!("SELECT id,CASE WHEN typeof(type)='integer' THEN type END,CASE WHEN typeof(odid)='integer' THEN odid END,CASE WHEN typeof(mod)='integer' THEN mod END,CASE WHEN typeof(data) IN ('text','blob') THEN octet_length(data) ELSE 0 END,CASE WHEN typeof(data)='text' AND octet_length(data)<=?2 THEN data END FROM cards INDEXED BY {source}");
            let mut q=c.prepare(&sql).map_err(sql_error)?;
            let mut rows=q.query(params![deck.id.0,MAX_DATA as i64]).map_err(sql_error)?;
            while let Some(row)=rows.next().map_err(sql_error)? {
                let size=usize::try_from(row.get::<_,i64>(4).map_err(sql_error)?).map_err(|_|too_large())?;
                if size>MAX_DATA { return Err(Error::too_large(size as u64,MAX_DATA as u64,"bytes")); }
                work.take(48+size)?;
                let odid=row.get::<_,Option<i64>>(2).map_err(sql_error)?.ok_or_else(unsupported)?;
                if current && odid!=0 { continue; }
                let id:i64=row.get(0).map_err(sql_error)?;
                let kind=row.get::<_,Option<i64>>(1).map_err(sql_error)?.ok_or_else(unsupported)?;
                let modified=row.get::<_,Option<i64>>(3).map_err(sql_error)?.ok_or_else(unsupported)?;
                let text:Option<String>=row.get(5).map_err(sql_error)?;
                hash.part(b"card");hash.part(&id.to_le_bytes());hash.part(&kind.to_le_bytes());hash.part(&odid.to_le_bytes());hash.part(&modified.to_le_bytes());hash.part(text.as_deref().unwrap_or("").as_bytes());
                let kind=CardType::from_stored(kind).ok_or_else(unsupported)?;
                if kind==CardType::New { continue; }
                let mut events=Vec::new();
                let mut found=history.query(params![id,MAX_HISTORY as i64+1,MAX_DATA as i64]).map_err(sql_error)?;
                while let Some(r)=found.next().map_err(sql_error)? {
                    work.take(72)?;
                    let size:i64=r.get(9).map_err(sql_error)?;
                    if size>MAX_DATA as i64 {return Err(Error::too_large(size as u64,MAX_DATA as u64,"bytes"));}
                    if events.len()==MAX_HISTORY { return Err(Error::too_large(MAX_HISTORY as u64+1,MAX_HISTORY as u64,"history_rows")); }
                    hash.part(b"event");
                    // Validate every scalar as the native storage reader does;
                    // retain raw cells in the witness, including ignored rows.
                    for i in 0..9 {
                        match r.get_ref(i).map_err(sql_error)? {
                            ValueRef::Integer(v)=>{hash.part(b"integer");hash.part(&v.to_le_bytes());},
                            ValueRef::Real(v) if matches!(i,4|5|7)=>{hash.part(b"real");hash.part(&v.to_bits().to_le_bytes());},
                            // Answer duration alone tolerates arbitrary storage.
                            ValueRef::Text(v) if i==7=>{work.charge(v.len())?;hash.part(b"text");hash.part(v);},
                            ValueRef::Blob(v) if i==7=>{work.charge(v.len())?;hash.part(b"blob");hash.part(v);},
                            ValueRef::Null if i==7=>hash.part(b"null"),
                            _=>return Err(unsupported()),
                        }
                    }
                    let _:i64=r.get(1).map_err(sql_error)?;let _:i32=r.get(2).map_err(|_|unsupported())?;
                    let _=interval(r,5)?;
                    events.push(Event {at:r.get(0).map_err(sql_error)?,rating:r.get(3).map_err(|_|unsupported())?,interval:interval(r,4)?,factor:r.get(6).map_err(|_|unsupported())?,kind:RevlogKind::from_stored(r.get(8).map_err(sql_error)?)});
                }
                if events.is_empty() { continue; }
                let memory=replay(&model,&events,cutoff,timing.next,fields.historical_retention)?;
                let mut desired=CardData::default();desired.memory_state=memory;desired.desired_retention=Some(retention);desired.decay=Some(decay);
                if !CardData::parse(text.as_deref().unwrap_or("")).same_memory_values(&desired) {
                    if text.is_none() {return Err(unsupported());}
                    out.updates.push((id,memory,retention,decay));
                }
                out.processed+=1;
            }
        }
    }
    // Card membership/empty histories are framed by each next card identity.
    out.witness=Some(hash.finish(b,ctx)?);
    Ok(out)
}

fn keyed_table(c: &Connection,table: &str) -> Result<()> {
    let rowid:bool=c.query_row("SELECT type='table' AND wr=0 FROM pragma_table_list(?1) WHERE schema='main'",[table],|r|r.get(0)).map_err(sql_error)?;
    let alias:bool=c.query_row("SELECT count(*)=1 AND coalesce(min(name='id' COLLATE NOCASE AND type='INTEGER' COLLATE NOCASE AND pk=1 AND hidden=0),0) FROM pragma_table_xinfo(?1,'main') WHERE pk!=0",[table],|r|r.get(0)).map_err(sql_error)?;
    let separate_pk:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1,'main') WHERE origin='pk')",[table],|r|r.get(0)).map_err(sql_error)?;
    if !rowid || !alias || separate_pk {return Err(unsupported());}
    Ok(())
}

fn interval(r: &rusqlite::Row<'_>,column: usize) -> Result<i32> {
    match r.get_ref(column).map_err(sql_error)? {
        ValueRef::Integer(n)=>i32::try_from(n).map_err(|_|unsupported()),
        ValueRef::Real(n) if n.is_finite() && n.trunc()>=i32::MIN as f64 && n.trunc()<=i32::MAX as f64=>Ok(n as i32),
        _=>Err(unsupported()),
    }
}

#[derive(Clone,Copy)]
struct Event {at:i64,rating:u8,interval:i32,factor:u32,kind:RevlogKind}
impl Event {
    fn cram(self)->bool {self.kind==RevlogKind::Filtered && self.factor==0}
    fn graded(self)->bool {self.rating>0 && !self.cram()}
}

fn replay(model: &FSRS,events: &[Event],cutoff: i64,next: i64,historical: f32) -> Result<Option<MemoryState>> {
    // Locate the latest learning run after the latest reset. Cram entries
    // neither start nor break a learning run, but still count as final rows.
    let mut reset=0;let mut learning=None;let mut active=false;
    for (i,e) in events.iter().copied().enumerate() {
        if e.kind==RevlogKind::Manual && e.factor==0 {reset=i;learning=None;active=false;}
        if e.cram() {continue;}
        let starts=e.graded() && e.kind==RevlogKind::Learning;
        if starts && !active {learning=Some(i);}
        active=starts;
    }
    let complete=learning.filter(|i|events[*i].at>=cutoff || *i+1==events.len());
    let start=match complete {
        Some(i)=>i,
        None=>match (learning.unwrap_or(reset)..events.len()).find(|i| {
            let e=events[*i];e.graded() && (e.interval>=1 || e.interval<=-86_400) && e.at>cutoff
        }) {Some(i)=>i,None=>return Ok(None)},
    };
    let kept:Vec<_>=events[start..].iter().copied().filter(|e|e.graded()).collect();
    // Uploaded u8 ratings can exceed the model's four buttons. Reject before
    // entering the tensor implementation; never clamp or reinterpret them.
    if kept.iter().any(|e|e.rating>4) {return Err(unsupported());}
    let mut reviews=Vec::with_capacity(kept.len());let mut previous=None;
    for e in &kept {
        let age=(next.wrapping_sub(e.at/1000).max(0)/86_400) as u32;
        reviews.push(FSRSReview {rating:u32::from(e.rating),delta_t:previous.map(|p:u32|p.wrapping_sub(age)).unwrap_or(0)});
        previous=Some(age);
    }
    let initial=if complete.is_some() {None} else {
        let first=kept.first().ok_or_else(unsupported)?;
        let ease=if first.factor==0 {2.5} else {first.factor as f32/1000.0};
        let mut state=model.memory_state_from_sm2(ease,first.interval.max(1) as f32,historical).map_err(|_|unsupported())?;
        if ease<=1.1 {state.difficulty=(ease-0.1)*9.0+1.0;}
        reviews.remove(0);Some(state)
    };
    let state=if reviews.is_empty() {initial.ok_or_else(unsupported)?}
        else {model.memory_state(FSRSItem {reviews},initial).map_err(|_|unsupported())?};
    if !state.stability.is_finite() || !state.difficulty.is_finite() {return Err(unsupported());}
    Ok(Some(MemoryState {stability:state.stability,difficulty:state.difficulty}))
}

// Native cutoff language: signed expanded Gregorian year, variable-width
// month/day and leading whitespace at each number; no trailing whitespace.
fn date_cutoff(text: &str) -> Result<i64> {
    if text.is_empty() {return Ok(0);}
    fn digits<'a>(rest: &mut &'a str,max: usize)->Result<i64> {
        *rest=rest.trim_start_matches(char::is_whitespace);
        let len=rest.bytes().take_while(u8::is_ascii_digit).count();
        if len==0 || len>max {return Err(unsupported());}
        let n=rest[..len].parse().map_err(|_|unsupported())?;*rest=&rest[len..];Ok(n)
    }
    let mut rest=text.trim_start_matches(char::is_whitespace);
    let sign=match rest.as_bytes().first() {Some(b'+')=>Some(1),Some(b'-')=>Some(-1),_=>None};
    if sign.is_some() {rest=&rest[1..];if !rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {return Err(unsupported());}}
    let year=digits(&mut rest,if sign.is_some() {usize::MAX} else {4})?.checked_mul(sign.unwrap_or(1)).ok_or_else(unsupported)?;
    rest=rest.strip_prefix('-').ok_or_else(unsupported)?;let month=digits(&mut rest,2)?;
    rest=rest.strip_prefix('-').ok_or_else(unsupported)?;let day=digits(&mut rest,2)?;
    if !rest.is_empty() || !(-262_143..=262_142).contains(&year) || !(1..=12).contains(&month) {return Err(unsupported());}
    let leap=year%4==0 && (year%100!=0 || year%400==0);
    let last=match month {2=>if leap {29}else{28},4|6|9|11=>30,_=>31};
    if !(1..=last).contains(&day) {return Err(unsupported());}
    // March-based Gregorian eras support year zero and negative years.
    let y=year-i64::from(month<=2);let era=y.div_euclid(400);let within=y-era*400;
    let m=month+if month>2 {-3}else{9};
    let days=era*146097+within*365+within/4-within/100+(153*m+2)/5+day-1-719468;
    Ok(days*86_400_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_calendar_and_native_number_language() {
        for (text,millis) in [("",0),("1970-1-1",0),("1969-12-31",-86_400_000),
            ("  +1970- 1- 2",86_400_000),("2000-2-29",951_782_400_000),
            ("0000-1-1",-62_167_219_200_000)] {
            assert_eq!(date_cutoff(text).unwrap(),millis,"{text}");
        }
        for text in [" ","1970-01-01 ","1900-2-29","2000-2-30","+ 1970-1-1",
            "10000-1-1","+262143-1-1","-262144-1-1"] {assert!(date_cutoff(text).is_err(),"{text}");}
    }

    #[test]
    fn measured_work_has_shared_record_and_byte_limits() {
        let mut work=Work {records:MAX_RECORDS-1,bytes:MAX_BYTES-1};
        work.take(1).unwrap();assert_eq!(work.take(0).unwrap_err().mcp_size,Some((5_000_001,5_000_000,"records")));
        let mut work=Work {records:0,bytes:MAX_BYTES};
        assert_eq!(work.take(1).unwrap_err().mcp_size,Some((MAX_BYTES as u64+1,MAX_BYTES as u64,"bytes")));
        let mut work=Work {records:MAX_RECORDS,bytes:MAX_BYTES-3};
        work.charge(3).unwrap();assert_eq!(work.records,MAX_RECORDS);
        assert_eq!(work.charge(1).unwrap_err().mcp_size,Some((MAX_BYTES as u64+1,MAX_BYTES as u64,"bytes")));
    }
}
