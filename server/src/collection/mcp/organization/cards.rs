// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::{card_data::CardData, proto::{ProtoBlob, deck::DeckKind, deck_config::DeckConfigMessage}};

#[derive(Clone, Copy)]
pub(super) enum ReleaseDeckKind { Normal, Preview, Other }
fn release_deck_kind(c: &Connection, id: i64, out: &mut Effects) -> Result<ReleaseDeckKind> {
    if let Some(kind) = out.release_decks.get(&id) { return Ok(*kind); }
    let kind = match super::decks::optional_load(c,id,out)? {
        Some(d) => match &d.kind.kind {
            DeckKind::Normal(_) => ReleaseDeckKind::Normal,
            DeckKind::Filtered(f) if !f.reschedule => ReleaseDeckKind::Preview,
            _ => ReleaseDeckKind::Other,
        },
        None => ReleaseDeckKind::Other,
    };
    // Filtered actions release all members before changing any deck kind.
    // Delete can remove home decks between releases, so it must read afresh.
    if out.filtered.is_some() { out.release_decks.insert(id,kind); }
    Ok(kind)
}

pub(super) struct Card {
    pub(super) id: i64, pub(super) nid: i64,
    did: i64, ord: u16, kind: u8, queue: i8, due: i32,
    ivl: u32, factor: u16, reps: u32, lapses: u32, left: u32,
    pub(super) odue: i32, odid: i64, flags: u8, modified: i64, data: String,
}
pub(super) fn load(c: &Connection, id: i64) -> Result<Card> {
    let mut q = c.prepare("SELECT id,nid,did,ord,type,queue,
        CASE WHEN typeof(due)='integer' AND due BETWEEN -2147483648 AND 2147483647 THEN due ELSE 0 END,
        CASE WHEN typeof(ivl) IN ('integer','real') THEN CAST(ivl AS INTEGER) END,factor,reps,lapses,left,
        CASE WHEN typeof(odue)='integer' AND odue BETWEEN -2147483648 AND 2147483647 THEN odue ELSE 0 END,
        odid,flags,CASE WHEN typeof(mod) IN ('integer','real') THEN CAST(mod AS INTEGER) END,
        CASE WHEN typeof(data)!='text' THEN '{}' WHEN octet_length(data)<=65536 THEN data END,usn FROM cards WHERE id=?1").map_err(sql_error)?;
    let mut rows = q.query([id]).map_err(sql_error)?;
    let r = rows.next().map_err(sql_error)?.ok_or_else(not_found)?;
    let data: Option<String> = r.get(16).map_err(sql_error)?;
    // R1 accepts every INTEGER USN (including values outside i32), but no
    // other storage class, even when the action would otherwise be a no-op.
    let _: i64 = r.get(17).map_err(sql_error)?;
    let card = Card {
        id:r.get(0).map_err(sql_error)?, nid:r.get(1).map_err(sql_error)?, did:r.get(2).map_err(sql_error)?, ord:r.get(3).map_err(sql_error)?,
        kind:r.get::<_,i64>(4).map_err(sql_error)? as u8, queue:r.get::<_,i64>(5).map_err(sql_error)? as i8, due:r.get(6).map_err(sql_error)?, ivl:r.get(7).map_err(sql_error)?,
        factor:r.get(8).map_err(sql_error)?, reps:r.get(9).map_err(sql_error)?, lapses:r.get(10).map_err(sql_error)?, left:r.get(11).map_err(sql_error)?,
        odue:r.get(12).map_err(sql_error)?, odid:r.get(13).map_err(sql_error)?, flags:r.get(14).map_err(sql_error)?, modified:r.get(15).map_err(sql_error)?,
        data:data.ok_or_else(too_large)?,
    };
    if card.id<=0 || card.nid<=0 || card.did<=0 || card.odid<0 || card.kind>3 || !(-3..=4).contains(&card.queue) { return Err(unsupported()); }
    Ok(card)
}
pub(super) fn load_work(c: &Connection, id: i64, out: &mut Effects) -> Result<Card> {
    let card = load(c,id)?; out.work(card.data.len()+160)?; Ok(card)
}
fn targets(c: &Connection, values: &[String], out: &mut Effects) -> Result<Vec<Card>> {
    ids(values)?.into_iter().map(|id| load_work(c,id,out)).collect()
}
impl Card {
    pub(super) fn filtered_eligible(&self) -> bool { self.queue >= 0 && self.odid == 0 }
    pub(super) fn gather_filtered(&mut self, deck: i64, position: i32, reschedule: bool) {
        self.odid = self.did;
        self.odue = self.due;
        self.did = deck;
        if self.due > 0 { self.due = position; }
        if !reschedule { self.queue = 2; }
    }
    fn restored_queue(&self) -> i8 {
        match self.kind { 0=>0, 2=>2, _ if self.due>1_000_000_000=>1, _=>3 }
    }
    pub(super) fn leave_filtered(&mut self, c: &Connection, out: &mut Effects) -> Result<bool> {
        if self.odid == 0 { return Ok(false); }
        // F4's sole schedule-preservation exception: a preview-repeat review
        // originally due on collection day zero returns to that genuine zero.
        let day_zero = if self.kind==2 && self.queue==4 && self.odue==0 {
            let home = release_deck_kind(c,self.odid,out)?;
            let source = release_deck_kind(c,self.did,out)?;
            matches!(home,ReleaseDeckKind::Normal) && matches!(source,ReleaseDeckKind::Preview)
        } else { false };
        self.did = self.odid;
        if self.odue != 0 || day_zero { self.due = self.odue; }
        if self.queue>=0 { self.queue = self.restored_queue(); }
        self.odid=0; self.odue=0;
        Ok(true)
    }
    pub(super) fn readback(&self) -> Value {
        json!({"card_id":self.id.to_string(),"note_id":self.nid.to_string(),"deck_id":self.did.to_string(),"home_deck_id":(if self.odid!=0 {self.odid} else {self.did}).to_string(),
            "original_deck_id":(self.odid!=0).then(|| self.odid.to_string()),"template_ordinal":self.ord,"type":self.kind,"queue":self.queue,"due":self.due,"original_due":self.odue,
            "due_unit":if self.odid!=0 && self.due<0 {"filtered_position"} else {match self.queue {0=>"position",1|4=>"epoch_seconds",2|3=>"collection_day",_ if self.kind==0=>"position",_ if self.kind==2=>"collection_day",_ if self.due>1_000_000_000=>"epoch_seconds",_=>"collection_day"}},
            "interval":self.ivl,"factor":self.factor,"repetitions":self.reps,"lapses":self.lapses,"remaining_steps":self.left,"flag":self.flags&7,"flags":self.flags,"modified_at":self.modified,"data":self.data})
    }
}
pub(super) fn save(c: &Connection, card: &Card, s: &Stamps, preserve_mod: bool, out: &mut Effects) -> Result<()> {
    out.card_ids.insert(card.id); out.bound()?;
    // The tolerant readback representation is not the stored opaque value.
    // Scheduling/assignment writes must never replace it, including BLOBs.
    c.execute("UPDATE cards SET did=?1,type=?2,queue=?3,due=?4,ivl=?5,factor=?6,reps=?7,lapses=?8,left=?9,odue=?10,odid=?11,flags=?12,mod=?13,usn=?14 WHERE id=?15",
        params![card.did,card.kind,card.queue,card.due,card.ivl,card.factor,card.reps,card.lapses,card.left,card.odue,card.odid,card.flags,
            if preserve_mod {card.modified} else {s.seconds},s.usn,card.id]).map_err(sql_error)?;
    Ok(())
}
pub(super) fn flags(c: &Connection, a: Flags, s: &Stamps, out: &mut Effects) -> Result<()> {
    if a.flag>7 { return Err(invalid()); }
    let cards = targets(c,&a.card_ids,out)?;
    for mut card in cards {
        let changed = card.flags&7 != a.flag;
        if changed { card.flags = (card.flags&!7)|a.flag; save(c,&card,s,true,out)?; }
        out.target("card_id",card.id,changed);
    }
    Ok(())
}
pub(super) fn state(c: &Connection, a: State, s: &Stamps, out: &mut Effects) -> Result<()> {
    let cards = targets(c,&a.card_ids,out)?;
    for mut card in cards {
        let queue = match a.state {
            CardState::Suspend => -1,
            CardState::Bury if matches!(card.queue,-1|-3) => card.queue,
            CardState::Bury => -3,
            CardState::Unsuspend | CardState::Unbury if card.queue<0 => card.restored_queue(),
            _ => card.queue,
        };
        let changed = queue!=card.queue;
        if changed { card.queue=queue; save(c,&card,s,false,out)?; }
        out.target("card_id",card.id,changed);
    }
    Ok(())
}
/// P3 fallback is used by Change Deck, including the built-in step lists when
/// either the home deck or the default preset is absent.
fn steps(c: &Connection, deck: i64, kind: u8, out: &mut Effects) -> Result<Vec<f32>> {
    let built_in = || if kind==1 {vec![1.0,10.0]} else {vec![10.0]};
    let Some(d) = super::decks::optional_load(c,deck,out)? else { return Ok(built_in()); };
    let DeckKind::Normal(n) = &d.kind.kind else { return Ok(built_in()); };
    Ok(match preset(c,n.config_id,out)? {
        Some(config) => if kind==1 {config.learn_steps.clone()} else {config.relearn_steps.clone()},
        None => built_in(),
    })
}
fn preset(c: &Connection, config_id: i64, out: &mut Effects) -> Result<Option<ProtoBlob<DeckConfigMessage>>> {
    for id in if config_id==1 {vec![1]} else {vec![config_id,1]} {
        let row: Option<(bool,Option<Vec<u8>>)> = c.query_row("SELECT octet_length(config)>65536,CASE WHEN octet_length(config)<=65536 THEN config END FROM deck_config WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql_error)?;
        if let Some((oversized,blob)) = row {
            if oversized { return Err(too_large()); }
            let blob = blob.ok_or_else(unsupported)?; out.work(blob.len())?;
            return ProtoBlob::decode(&blob).map(Some).map_err(|_| unsupported());
        }
    }
    Ok(None)
}
/// Validate I1.3's lenient proleptic Gregorian date without needing a history
/// reducer or imposing the narrower year range of the server's time library.
fn valid_cutoff(text: &str) -> bool {
    fn number(text: &str, max_digits: usize) -> Option<(i32,&str)> {
        let text = text.trim_start_matches(char::is_whitespace);
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        if digits==0 || digits>max_digits { return None; }
        Some((text[..digits].parse().ok()?,&text[digits..]))
    }
    if text.is_empty() { return true; }
    let text = text.trim_start_matches(char::is_whitespace);
    let (sign,year_text,signed) = match text.as_bytes().first() {
        Some(b'+') => (1,&text[1..],true),
        Some(b'-') => (-1,&text[1..],true),
        _ => (1,text,false),
    };
    // Whitespace is allowed before a number, but not between its sign and digits.
    if signed && !year_text.as_bytes().first().is_some_and(u8::is_ascii_digit) { return false; }
    let Some((year,rest)) = number(year_text,if signed {usize::MAX} else {4}) else { return false; };
    let year = sign*year;
    if !(-262143..=262142).contains(&year) { return false; }
    let Some(rest) = rest.strip_prefix('-') else { return false; };
    let Some((month,rest)) = number(rest,2) else { return false; };
    let Some(rest) = rest.strip_prefix('-') else { return false; };
    let Some((day,rest)) = number(rest,2) else { return false; };
    let days = match month {
        1|3|5|7|8|10|12 => 31,
        4|6|9|11 => 30,
        2 if year%4==0 && (year%100!=0 || year%400==0) => 29,
        2 => 28,
        _ => return false,
    };
    rest.is_empty() && (1..=days).contains(&day)
}
fn remap(left: u32, old: &[f32], new: &[f32]) -> u32 {
    if old.is_empty() { return left; }
    let remaining = (left%1000) as usize;
    let count = if remaining>=old.len() { new.len() } else {
        let passed = old[old.len()-remaining-1];
        new.iter().rposition(|delay| *delay<=passed).map(|p| new.len()-p-1).unwrap_or(new.len())
    }.max(1) as u32;
    if count==left%1000 {left} else {count}
}
pub(super) fn move_cards(c: &Connection, a: MoveCards, s: &Stamps, out: &mut Effects) -> Result<()> {
    let target = input::id(&a.deck_id)?;
    let d = super::decks::load(c,target,out)?;
    if super::decks::filtered(&d) { return Err(invalid()); }
    let cards = targets(c,&a.card_ids,out)?;
    if cards.iter().any(|card|card.did!=target) && read_config(c,"fsrs")?.and_then(|v|v.as_bool()).unwrap_or(false) {
        let DeckKind::Normal(n)=&d.kind.kind else {return Err(unsupported());};
        if let Some(config)=preset(c,n.config_id,out)? {
            if !valid_cutoff(&config.ignore_revlogs_before_date) {return Err(unsupported());}
        }
    }
    // Compute remaps and releases before the first write.
    let mut planned = Vec::new();
    for mut card in cards {
        let changed = card.did!=target;
        if changed {
            if matches!(card.kind,1|3) {
                let home = if card.odid!=0 {card.odid} else {card.did};
                let old = steps(c,home,card.kind,out)?; let new = steps(c,target,card.kind,out)?;
                card.left = remap(card.left,&old,&new);
            }
            card.leave_filtered(c,out)?;
            // A deck move changes assignment, not the card's learned memory.
            // Keep the original JSON bytes, including future opaque values.
            card.did=target;
        }
        planned.push((card,changed));
    }
    for (card,changed) in planned {
        if changed { save(c,&card,s,false,out)?; }
        out.target("card_id",card.id,changed);
    }
    Ok(())
}
// C3: only bounded BLOB values participate in typed config reads.
fn read_config(c: &Connection, key: &str) -> Result<Option<Value>> {
    super::super::write::config_bounded(c,key,1024)
}
fn config(c: &Connection, key: &str, value: &Value, s: &Stamps, out: &mut Effects) -> Result<()> {
    // read_config validates the stored USN before the equal-value comparison.
    if read_config(c,key)?.as_ref()==Some(value) { return Ok(()); }
    let bytes = serde_json::to_vec(value).map_err(|_| unsupported())?;
    out.config_keys.insert(key.to_owned()); out.bound()?;
    c.execute("INSERT INTO config(key,usn,mtime_secs,val) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET usn=excluded.usn,mtime_secs=excluded.mtime_secs,val=excluded.val",params![key,s.usn,s.seconds,bytes]).map_err(sql_error)?;
    Ok(())
}
pub(super) fn forget(c: &Connection, a: Forget, now: i64, s: &Stamps, out: &mut Effects) -> Result<()> {
    let cards = targets(c,&a.card_ids,out)?;
    let mut next = read_config(c,"nextPos")?.and_then(|v|v.as_u64()).and_then(|n|u32::try_from(n).ok()).unwrap_or(0);
    for mut card in cards {
        let mut data = CardData::parse(&card.data);
        out.reset_cards.insert(card.id);
        if data.memory_state.is_some() { out.memory_cleared.insert(card.id); }
        let original = if card.kind==0 {Some((if card.odid!=0 {card.odue} else {card.due}) as u32)} else {data.new_position};
        let position = if let Some(pos) = original.filter(|_|a.restore_position) {pos} else {let pos=next; next=next.wrapping_add(1); pos};
        let last = card.ivl.min(i32::MAX as u32);
        // Reset leaves filtered membership without restoring an old due or
        // queue: the new position and new state replace both.
        if card.odid!=0 { card.did=card.odid; card.odid=0; card.odue=0; }
        card.kind=0; card.queue=0; card.due=position as i32;
        card.ivl=0; card.factor=0;
        if a.reset_counts {
            out.repetitions_lost += u64::from(card.reps); out.lapses_lost += u64::from(card.lapses);
            card.reps=0; card.lapses=0;
        }
        data.memory_state=None; data.new_position=None; card.data=data.to_text();
        if card.data.len()>65536 { return Err(too_large()); }
        save(c,&card,s,false,out)?;
        c.execute("UPDATE cards SET data=?1 WHERE id=?2",params![card.data,card.id]).map_err(sql_error)?;
        let id = super::super::write::allocate(c,"revlog",now)?;
        out.revlog_ids.push(id); out.bound()?;
        c.execute("INSERT INTO revlog(id,cid,usn,ease,ivl,lastIvl,factor,time,type) VALUES(?1,?2,?3,0,0,?4,0,0,4)",params![id,card.id,s.usn,last]).map_err(sql_error)?;
        out.target("card_id",card.id,true);
    }
    config(c,"nextPos",&json!(next),s,out)?;
    let keys = match a.context {
        Some(ChoiceContext::Browser)=>Some(("restorePositionBrowser","resetCountsBrowser")),
        Some(ChoiceContext::Reviewer)=>Some(("restorePositionReviewer","resetCountsReviewer")),
        _=>None,
    };
    if let Some((restore,reset)) = keys {
        config(c,restore,&json!(a.restore_position),s,out)?;
        config(c,reset,&json!(a.reset_counts),s,out)?;
    }
    Ok(())
}
