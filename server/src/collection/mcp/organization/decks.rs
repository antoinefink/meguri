// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::{deck::{Deck, normalize_native_name}, proto::{ProtoBlob, deck::{DeckCommon, DeckKind, DeckKindMessage, NormalDeck}}};
use unicase::UniCase;
use unicode_normalization::UnicodeNormalization;

pub(super) fn filtered(d: &Deck) -> bool { matches!(&d.kind.kind, DeckKind::Filtered(_)) }
fn same(a: &str, b: &str) -> bool { UniCase::new(a) == UniCase::new(b) }
fn descendant(name: &str, ancestor: &str) -> bool {
    let a: Vec<_> = ancestor.split('\u{1f}').collect();
    let n: Vec<_> = name.split('\u{1f}').collect();
    n.len() > a.len() && a.iter().zip(n).all(|(a,b)| same(a,b))
}
fn normalize(name: &str) -> Result<String> {
    if name.len() > MAX_NAME { return Err(invalid()); }
    let components = name.split("::").map(|part| {
        let clean: String = part.chars().filter(|c| !c.is_ascii_control()).collect();
        let composed: String = clean.nfc().collect();
        let trimmed = composed.trim_matches(|c: char| c.is_whitespace() || c == ':');
        if trimmed.is_empty() { "blank".to_owned() } else { trimmed.to_owned() }
    }).collect::<Vec<_>>();
    let name = components.join("\u{1f}");
    if name.len() > MAX_NAME { return Err(invalid()); }
    Ok(name)
}
pub(super) fn load(c: &Connection, id: i64, out: &mut Effects) -> Result<Deck> {
    optional_load(c,id,out)?.ok_or_else(not_found)
}
pub(super) fn optional_load(c: &Connection, id: i64, out: &mut Effects) -> Result<Option<Deck>> {
    let Some(d) = super::super::read::deck(c,id)? else { return Ok(None); };
    out.work(d.name.len() + d.common.to_bytes().len() + d.kind.to_bytes().len())?;
    if d.name.len() > MAX_NAME { return Err(too_large()); }
    Ok(Some(d))
}
fn find(c: &Connection, name: &str) -> Result<Option<i64>> {
    c.query_row("SELECT id FROM decks INDEXED BY idx_decks_name WHERE name=?1 COLLATE unicase",[name],|r|r.get(0)).optional().map_err(sql_error)
}
fn unique(c: &Connection, mut name: String, own: i64) -> Result<String> {
    for _ in 0..=MAX_AFFECTED {
        if name.len() > MAX_NAME { return Err(too_large()); }
        if find(c,&name)?.is_none_or(|id| id == own) { return Ok(name); }
        name.push('+');
    }
    Err(too_large())
}
fn descendants(c: &Connection, d: &Deck, out: &mut Effects) -> Result<Vec<Deck>> {
    let mut q = c.prepare("SELECT id,CASE WHEN octet_length(name)<=1024 THEN name END FROM decks INDEXED BY idx_decks_name WHERE name>=?1 COLLATE unicase AND name<?2 COLLATE unicase ORDER BY name COLLATE unicase LIMIT ?3").map_err(sql_error)?;
    let mut rows = q.query(params![format!("{}\u{1f}",d.name),format!("{} ",d.name),(MAX_AFFECTED+1) as i64]).map_err(sql_error)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(sql_error)? {
        let name: Option<String> = row.get(1).map_err(sql_error)?;
        let name = name.ok_or_else(too_large)?;
        if !descendant(&name,&d.name) { break; }
        if found.len() == MAX_AFFECTED { return Err(too_large()); }
        found.push(load(c,row.get(0).map_err(sql_error)?,out)?);
    }
    Ok(found)
}
fn save(c: &Connection, d: &Deck, s: &Stamps, out: &mut Effects) -> Result<()> {
    out.deck_ids.insert(d.id.0); out.bound()?;
    c.execute("UPDATE decks SET name=?1,mtime_secs=?2,usn=?3,common=?4,kind=?5 WHERE id=?6",
        params![d.name,s.seconds,s.usn,d.common.to_bytes().as_ref(),d.kind.to_bytes().as_ref(),d.id.0]).map_err(sql_error)?;
    Ok(())
}
fn insert(c: &Connection, name: &str, now: i64, s: &Stamps, out: &mut Effects) -> Result<i64> {
    let id = super::super::write::allocate(c,"decks",now)?;
    let mut common = DeckCommon::default(); common.study_collapsed = true; common.browser_collapsed = true;
    let mut normal = NormalDeck::default(); normal.config_id = 1;
    let common = ProtoBlob::new(common).to_bytes().into_owned();
    let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    out.deck_ids.insert(id); out.created_decks.insert(id); out.bound()?;
    c.execute("INSERT INTO decks(id,name,mtime_secs,usn,common,kind) VALUES(?1,?2,?3,?4,?5,?6)",params![id,name,s.seconds,s.usn,common,kind]).map_err(sql_error)?;
    Ok(id)
}
/// Validate before creating anything; missing ancestors are allocated nearest
/// first, and the nearest existing ancestor supplies its exact case spelling.
fn ancestors(c: &Connection, name: &str, now: i64, s: &Stamps, out: &mut Effects) -> Result<String> {
    let (adopted, missing) = ancestor_plan(c,name,out)?;
    insert_ancestors(c,&adopted,&missing,now,s,out)?;
    Ok(adopted)
}
fn ancestor_plan(c: &Connection, name: &str, out: &mut Effects) -> Result<(String, Vec<usize>)> {
    let parts: Vec<_> = name.split('\u{1f}').collect();
    let mut missing = Vec::new();
    let mut adopted = name.to_owned();
    for count in (1..parts.len()).rev() {
        let parent = parts[..count].join("\u{1f}");
        if let Some(id) = find(c,&parent)? {
            let d = load(c,id,out)?;
            if filtered(&d) { return Err(invalid()); }
            adopted = format!("{}\u{1f}{}",d.name,parts[count..].join("\u{1f}"));
            break;
        }
        missing.push(count);
        if missing.len() >= 11 { return Err(invalid()); }
    }
    if adopted.len() > MAX_NAME { return Err(too_large()); }
    Ok((adopted, missing))
}
fn insert_ancestors(c: &Connection, name: &str, missing: &[usize], now: i64, s: &Stamps, out: &mut Effects) -> Result<()> {
    let parts: Vec<_> = name.split('\u{1f}').collect();
    for &count in missing {
        let parent = normalize_native_name(&parts[..count].join("\u{1f}"));
        if find(c,&parent)?.is_none() { insert(c,&parent,now,s,out)?; }
    }
    Ok(())
}
pub(super) fn create(c: &Connection, a: CreateDeck, now: i64, s: &Stamps, out: &mut Effects) -> Result<()> {
    let name = normalize(&a.name)?;
    if let Some(id) = find(c,&name)? {
        let _ = load(c,id,out)?;
        out.target("deck_id",id,false);
        // Existing results are included in readback without making them effects.
        out.targets.last_mut().unwrap()["name"] = json!(super::super::read::deck(c,id)?.ok_or_else(not_found)?.human_name());
        return Ok(());
    }
    let name = normalize_native_name(&ancestors(c,&name,now,s,out)?);
    let id = insert(c,&name,now,s,out)?;
    out.target("deck_id",id,true);
    Ok(())
}
/// Stage the whole subtree so an in-subtree rename never collides with its
/// former names. Unknown blobs and descendant suffix bytes remain untouched.
fn rewrite(c: &Connection, mut d: Deck, name: String, s: &Stamps, out: &mut Effects) -> Result<()> {
    let descendants = descendants(c,&d,out)?;
    let old_parts = d.name.split('\u{1f}').count();
    let mut changes = vec![];
    for mut child in descendants {
        let suffix = child.name.split('\u{1f}').skip(old_parts).collect::<Vec<_>>().join("\u{1f}");
        child.name = format!("{name}\u{1f}{suffix}");
        if child.name.len() > MAX_NAME { return Err(too_large()); }
        changes.push(child);
    }
    d.name = name; changes.push(d);
    let ids: BTreeSet<_> = changes.iter().map(|d| d.id.0).collect();
    let mut names = BTreeSet::new();
    for d in &changes {
        if !names.insert(UniCase::new(d.name.clone())) { return Err(super::super::conflict()); }
        if find(c,&d.name)?.is_some_and(|id| !ids.contains(&id)) { return Err(super::super::conflict()); }
    }
    for d in &changes {
        let stage = unique(c,format!("_meguri_mcp_stage_{}",d.id.0),d.id.0)?;
        c.execute("UPDATE decks SET name=?1 WHERE id=?2",params![stage,d.id.0]).map_err(sql_error)?;
    }
    for d in &changes { save(c,d,s,out)?; }
    Ok(())
}
pub(super) fn update(c: &Connection, a: UpdateDeck, now: i64, s: &Stamps, out: &mut Effects) -> Result<()> {
    if a.name.is_none() && a.description.is_none() && a.markdown_description.is_none() { return Err(invalid()); }
    if a.description.as_ref().is_some_and(|v| v.len()>65536) { return Err(invalid()); }
    let id = input::id(&a.deck_id)?;
    let mut d = load(c,id,out)?;
    if filtered(&d) && (a.description.is_some() || a.markdown_description.is_some()) { return Err(invalid()); }
    let before_kind = d.kind.to_bytes().into_owned();
    if let DeckKind::Normal(n) = &mut d.kind.kind {
        if let Some(text) = a.description { n.description = text; }
        if let Some(markdown) = a.markdown_description { n.markdown_description = markdown; }
    }
    let mut name = match a.name { Some(name) => unique(c,normalize(&name)?,id)?, None => unique(c,normalize_native_name(&d.name),id)? };
    // Resolve adoption without creating rows, so an effective no-op never
    // rewrites the subtree (or needs writable stamp space).
    let missing = if name != d.name {
        let (adopted, missing) = ancestor_plan(c,&name,out)?;
        name = normalize_native_name(&adopted);
        missing
    } else { Vec::new() };
    let changed = name != d.name || d.kind.to_bytes().as_ref() != before_kind.as_slice();
    if changed {
        if name != d.name {
            // D6 protects descendants, while permitting a move under the old
            // root when it is not an existing descendant.
            let parent = name.rsplit_once('\u{1f}').map(|p| p.0);
            if let Some(parent) = parent {
                for child in descendants(c,&d,out)? {
                    if same(parent,&child.name) || descendant(parent,&child.name) { return Err(invalid()); }
                }
            }
            insert_ancestors(c,&name,&missing,now,s,out)?;
            rewrite(c,d,name.clone(),s,out)?;
            // Moving under its own old path may have moved ancestors created
            // in the first pass, so recreate any now missing ancestors.
            // D6 step 8 recreates ancestors, without applying D3's initial
            // nesting refusal a second time after the old root moved.
            let parts: Vec<_> = name.split('\u{1f}').collect();
            let mut missing = Vec::new();
            for count in (1..parts.len()).rev() {
                let parent = parts[..count].join("\u{1f}");
                if find(c,&parent)?.is_some() { break; }
                missing.push(count);
            }
            insert_ancestors(c,&name,&missing,now,s,out)?;
        } else { save(c,&d,s,out)?; }
    }
    out.target("deck_id",id,changed);
    Ok(())
}
pub(super) fn move_decks(c: &Connection, a: MoveDecks, s: &Stamps, out: &mut Effects) -> Result<()> {
    let ids = ids(&a.deck_ids)?;
    for id in &ids { load(c,*id,out)?; }
    let target = a.target_deck_id.as_deref().map(input::id).transpose()?;
    if let Some(id) = target { if filtered(&load(c,id,out)?) { return Err(invalid()); } }
    for id in ids {
        let d = load(c,id,out)?;
        let parent = target.map(|id| load(c,id,out)).transpose()?;
        if parent.as_ref().is_some_and(|p| p.id == d.id || descendant(&p.name,&d.name)) {
            out.target("deck_id",id,false); continue;
        }
        let leaf = d.name.rsplit('\u{1f}').next().ok_or_else(unsupported)?;
        let name = parent.map(|p| format!("{}\u{1f}{leaf}",p.name)).unwrap_or_else(|| leaf.to_owned());
        if name == d.name { out.target("deck_id",id,false); continue; }
        let name = unique(c,name,id)?;
        rewrite(c,d,name,s,out)?;
        out.target("deck_id",id,true);
    }
    Ok(())
}

fn grave(c: &Connection, id: i64, kind: i64, s: &Stamps) -> Result<()> {
    super::super::browse::record_local_grave(c,id,kind,s.usn)
}
fn remove_card(c: &Connection, card: &cards::Card, s: &Stamps, out: &mut Effects) -> Result<()> {
    out.card_ids.insert(card.id); out.deleted_cards.insert(card.id); out.bound()?;
    c.execute("DELETE FROM cards WHERE id=?1",[card.id]).map_err(sql_error)?;
    grave(c,card.id,0,s)?;
    let sibling: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cards INDEXED BY ix_cards_nid WHERE nid=?1)",[card.nid],|r|r.get(0)).map_err(sql_error)?;
    if !sibling {
        let removed = c.execute("DELETE FROM notes WHERE id=?1",[card.nid]).map_err(sql_error)?;
        if removed != 0 {
            out.note_ids.insert(card.nid); out.deleted_notes.insert(card.nid); out.bound()?;
            grave(c,card.nid,1,s)?;
        }
    }
    Ok(())
}
pub(super) fn scoped_card_ids(c: &Connection, id: i64, include_home: bool) -> Result<Vec<i64>> {
    // LIMIT each indexed branch before sorting/deduplication in memory. An
    // ORDER BY id or compound UNION in SQL could sort a whole large deck.
    let queries = ["SELECT id FROM cards INDEXED BY ix_cards_sched WHERE did=?1 LIMIT 1001",
        "SELECT id FROM cards INDEXED BY idx_cards_odid WHERE odid=?1 AND odid!=0 LIMIT 1001"];
    let mut found = BTreeSet::new();
    for sql in queries.iter().take(if include_home {2} else {1}) {
        let mut q = c.prepare(sql).map_err(sql_error)?;
        for id in q.query_map([id],|r|r.get::<_,i64>(0)).map_err(sql_error)? {
            found.insert(id.map_err(sql_error)?);
            if found.len()>MAX_AFFECTED { return Err(too_large()); }
        }
    }
    Ok(found.into_iter().collect())
}
fn scoped_cards(c: &Connection, id: i64, include_home: bool, out: &mut Effects) -> Result<Vec<cards::Card>> {
    scoped_card_ids(c,id,include_home)?.into_iter().map(|id| cards::load_work(c,id,out)).collect()
}
fn release(c: &Connection, d: &Deck, include_home: bool, s: &Stamps, out: &mut Effects) -> Result<()> {
    for mut card in scoped_cards(c,d.id.0,include_home,out)? {
        card.leave_filtered(c,out)?;
        // Empty clears damaged odue even without odid (manual-ops M8).
        // Delete preserves it for that damaged case (decks D9).
        if !include_home { card.odue = 0; }
        cards::save(c,&card,s,false,out)?;
    }
    Ok(())
}
/// Snapshot only bounded identities through the scheduling index before any
/// release changes its keys. No OFFSET pagination over a mutating membership,
/// and no ORDER BY id that could sort an arbitrarily large source deck.
pub(super) fn filtered_member_ids(c: &Connection, id: i64) -> Result<Vec<i64>> {
    let mut q = c.prepare("SELECT id FROM cards INDEXED BY ix_cards_sched WHERE did=?1 LIMIT ?2").map_err(sql_error)?;
    let found = q.query_map(params![id,(MAX_FILTERED_CHANGES+1) as i64],|r|r.get(0)).map_err(sql_error)?
        .collect::<rusqlite::Result<Vec<i64>>>().map_err(sql_error)?;
    if found.len() > MAX_FILTERED_CHANGES { return Err(too_large()); }
    Ok(found)
}
fn release_filtered(c: &Connection, d: &Deck, s: &Stamps, out: &mut Effects) -> Result<()> {
    let ids = filtered_member_ids(c,d.id.0)?;
    for id in ids {
        let mut card = cards::load_work(c,id,out)?;
        if card.leave_filtered(c,out)? {
            out.filtered.as_mut().ok_or_else(unsupported)?.released += 1;
            out.bound()?;
        }
        card.odue = 0;
        cards::save(c,&card,s,false,out)?;
    }
    Ok(())
}
pub(super) fn empty(c: &Connection, a: Filtered, s: &Stamps, out: &mut Effects) -> Result<()> {
    let id = input::id(a.deck_id.as_deref().ok_or_else(invalid)?)?;
    let d = load(c,id,out)?;
    if !filtered(&d) { return Err(invalid()); }
    out.filtered.as_mut().ok_or_else(unsupported)?.deck_id = Some(id);
    release_filtered(c,&d,s,out)?;
    out.target("deck_id",id,!out.card_ids.is_empty());
    Ok(())
}
pub(super) fn delete(c: &Connection, a: DeleteDecks, s: &Stamps, out: &mut Effects) -> Result<()> {
    let ids = ids(&a.deck_ids)?;
    // M12 refuses a missing explicit target even though the native deck op
    // permits one. Overlapping existing roots are processed only once.
    for id in &ids { load(c,*id,out)?; }
    let mut processed = BTreeSet::new();
    for root in ids {
        if processed.contains(&root) { out.target("deck_id",root,true); continue; }
        let d = load(c,root,out)?;
        let mut tree = vec![d.clone()]; tree.extend(descendants(c,&d,out)?);
        for mut d in tree {
            let id = d.id.0;
            if !processed.insert(id) { continue; }
            if filtered(&d) { release(c,&d,true,s,out)?; }
            else { for card in scoped_cards(c,id,true,out)? { remove_card(c,&card,s,out)?; } }
            let prefix = format!("_deck_{id}_");
            let mut q = c.prepare("SELECT CASE WHEN octet_length(key)<=1024 THEN key END,usn FROM config WHERE key>?1 AND key<?2 ORDER BY key LIMIT 1001").map_err(sql_error)?;
            // ASCII backtick immediately follows '_', so this exclusive upper
            // boundary includes precisely nonempty suffixes of the prefix.
            let upper = format!("_deck_{id}`");
            let mut keys = Vec::new();
            let mut rows = q.query(params![prefix,upper]).map_err(sql_error)?;
            while let Some(row) = rows.next().map_err(sql_error)? {
                let key: Option<String> = row.get(0).map_err(sql_error)?;
                let _: i64 = row.get(1).map_err(sql_error)?;
                keys.push(key.ok_or_else(too_large)?);
            }
            if keys.len()>MAX_AFFECTED { return Err(too_large()); }
            for key in keys {
                if key.len()>MAX_NAME { return Err(too_large()); }
                out.work(key.len())?; out.config_keys.insert(key.clone()); out.deleted_config += 1; out.bound()?;
                c.execute("DELETE FROM config WHERE key=?1",[key]).map_err(sql_error)?;
            }
            if id == 1 {
                d.name = unique(c,"Default".into(),1)?;
                save(c,&d,s,out)?;
            } else {
                out.deck_ids.insert(id); out.deleted_decks.insert(id); out.bound()?;
                c.execute("DELETE FROM decks WHERE id=?1",[id]).map_err(sql_error)?;
                grave(c,id,2,s)?;
            }
        }
        out.target("deck_id",root,true);
    }
    Ok(())
}


fn require_filtered_leaf(c: &Connection, name: &str) -> Result<()> {
    let child: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM decks INDEXED BY idx_decks_name WHERE name>=?1 COLLATE unicase AND name<?2 COLLATE unicase)",
        params![format!("{name}\u{1f}"),format!("{name} ")],|r|r.get(0)).map_err(sql_error)?;
    if child { return Err(invalid()); }
    Ok(())
}

pub(super) fn manage_filtered(c:&Connection,a:Filtered,now:i64,s:&Stamps,out:&mut Effects,runtime:&impl WriteRuntime)->Result<()> {
    use meguri_model::proto::deck::{FilteredDeck,SearchTerm};
    out.filtered = Some(FilteredEffects::default());
    if matches!(a.mode,FilteredMode::Empty) {
        if a.name.is_some() || a.search.is_some() || a.limit.is_some() || a.order.is_some() || a.reschedule.is_some() || a.allow_empty.is_some() {return Err(invalid());}
        return empty(c,a,s,out);
    }
    let creating=matches!(a.mode,FilteredMode::Create);
    if creating && (a.deck_id.is_some() || a.name.is_none() || a.search.is_none()) {return Err(invalid());}
    if a.limit.is_some_and(|limit|limit==0 || limit>MAX_FILTERED_SELECTED as u32) {return Err(invalid());}
    let editing=a.name.is_some() || a.search.is_some() || a.limit.is_some() || a.order.is_some() || a.reschedule.is_some();
    let mut definition=FilteredDeck::default();definition.reschedule=true;definition.preview_again_secs=60;definition.preview_hard_secs=600;
    let mut existing=if !creating {
        let d=load(c,input::id(a.deck_id.as_deref().ok_or_else(invalid)?)?,out)?;
        let DeckKind::Filtered(f)=&d.kind.kind else {return Err(invalid());};definition=f.clone();Some(d)
    }else{None};
    let original=existing.as_ref().map(|d|(d.name.clone(),d.kind.to_bytes().into_owned()));
    if let Some(d)=&existing { require_filtered_leaf(c,&d.name)?; }
    if let Some(name)=&a.name {
        let normalized=normalize(name)?;
        require_filtered_leaf(c,&normalized)?;
        if find(c,&normalized)?.is_some_and(|id|existing.as_ref().is_none_or(|d|d.id.0!=id)) {return Err(invalid());}
        // Renaming a filtered deck cannot have descendants by F1.
        if let Some(d)=&mut existing {d.name=normalize_native_name(&ancestors(c,&normalized,now,s,out)?);}
    }
    if let Some(reschedule)=a.reschedule {definition.reschedule=reschedule;}
    if creating || a.search.is_some() || a.limit.is_some() || a.order.is_some() {
        if !creating && definition.search_terms.len()>1 {return Err(invalid());}
        // Clone the stored term so editing known fields retains its unknowns.
        let mut term=definition.search_terms.first().cloned().unwrap_or_else(||SearchTerm::new(String::new(),100,1));
        if let Some(search)=&a.search {term.search=search.clone();}
        if let Some(limit)=a.limit {term.limit=limit;}
        if let Some(order)=a.order {term.order=order;}
        definition.search_terms=vec![term];
    }
    if definition.search_terms.is_empty() || definition.search_terms.len()>2 || definition.search_terms.iter().any(|t|!(0..=10).contains(&t.order)) {return Err(invalid());}
    let selected_limit=definition.search_terms.iter().map(|t|u64::from(t.limit)).sum::<u64>();
    if selected_limit>MAX_FILTERED_SELECTED as u64 {return Err(Error::too_large(selected_limit,MAX_FILTERED_SELECTED as u64,"cards"));}
    // Validate every term before releasing the first membership.
    let timing=super::super::history::Timing::read(c,now.div_euclid(1000))?;
    for term in definition.search_terms.iter().filter(|term|term.limit!=0) {super::super::card_search::compile(c,&json!({"search":term.search}),&timing)?;}
    let mut d=if let Some(d)=existing {
        release_filtered(c,&d,s,out)?;d
    }else{
        let name=normalize_native_name(&ancestors(c,&normalize(a.name.as_deref().ok_or_else(invalid)?)?,now,s,out)?);
        let id=insert(c,&name,now,s,out)?;load(c,id,out)?
    };
    out.filtered.as_mut().ok_or_else(unsupported)?.deck_id = Some(d.id.0);
    let mut position= -100_000i32;let mut selected=0usize;
    let mut current_decks=std::collections::BTreeMap::new();
    // Existing target members with damaged odid=0 are still ineligible.
    current_decks.insert(d.id.0,true);
    for term in definition.search_terms.iter().filter(|term|term.limit!=0) {
        let mut p=super::super::card_search::compile(c,&json!({"search":term.search}),&timing)?;
        p.sql=format!("({}) AND c.queue>=0 AND c.odid=0",p.sql);
        let today=p.bind(i64::from(timing.today));let stamp=p.bind(timing.now);
        let key=match term.order {
            0=>"(SELECT max(r.id) FROM revlog r INDEXED BY ix_revlog_cid WHERE r.cid=c.id)".into(),
            1=> {let salt=p.bind(runtime.guid_random_u64()? as i64);format!("mg_order_hash(c.id,{salt})")},
            2=>"c.ivl".into(),3=>"c.ivl DESC".into(),4=>"c.lapses DESC".into(),
            5=>"c.nid,c.ord".into(),7=>"c.nid DESC,c.ord".into(),
            6=>format!("CASE WHEN c.due>1000000000 THEN c.due ELSE {stamp}+(c.due-{today})*86400 END,c.ord"),
            8=>format!("mg_retrievability(c.data,c.due,c.ivl,{today},{stamp})"),
            9=>format!("mg_retrievability(c.data,c.due,c.ivl,{today},{stamp}) DESC"),
            10=>format!("mg_relative(c.data,c.due,c.ivl,{today},{stamp})"),
            _=>return Err(invalid()),
        };
        // A filtered current deck must be excluded before taking the term's
        // limit even when odid is damaged. Read bounded ordered candidates and
        // validate each card and each distinct current deck with existing loaders.
        let found=p.ids(c,0,MAX_FILTERED_WORK_ROWS+1,&format!("{key},mg_order_hash(c.id,c.mod),c.id"))?;
        let mut gathered=0;
        for id in found {
            out.work(16)?;
            let (current,kind,queue):(i64,i64,i64)=c.query_row("SELECT did,type,queue FROM cards WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_error)?;
            if current<=0 {return Err(unsupported());}
            // A newly allocated target cannot be the home of an orphan card.
            if creating && current==d.id.0 {return Err(unsupported());}
            let is_filtered=if let Some(value)=current_decks.get(&current) {*value} else {
                let home=optional_load(c,current,out)?.ok_or_else(unsupported)?;
                let value=filtered(&home);current_decks.insert(current,value);value
            };
            if is_filtered {continue;}
            // Gathering requires supported raw values before the legacy
            // organization loader's narrowing casts can wrap damaged values.
            if !(0..=3).contains(&kind) || !(-3..=4).contains(&queue) {return Err(unsupported());}
            let mut card=cards::load_work(c,id,out)?;
            if !card.filtered_eligible() {continue;}
            out.filtered.as_mut().ok_or_else(unsupported)?.gathered+=1;
            out.bound()?;
            card.gather_filtered(d.id.0,position,definition.reschedule);
            cards::save(c,&card,s,false,out)?;
            position+=1;selected+=1;gathered+=1;
            if gathered==term.limit {break;}
        }
    }
    if selected==0 && (creating || editing) && !a.allow_empty.unwrap_or(false) {return Err(Error::new("no_matching_cards"));}
    d.kind.kind=DeckKind::Filtered(definition);
    let deck_changed=original.as_ref().is_none_or(|(name,kind)|d.name!=*name || d.kind.to_bytes().as_ref()!=kind.as_slice());
    if deck_changed {save(c,&d,s,out)?;}
    out.target("deck_id",d.id.0,deck_changed || !out.card_ids.is_empty());
    Ok(())
}
