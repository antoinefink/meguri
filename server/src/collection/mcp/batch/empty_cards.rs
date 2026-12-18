// SPDX-License-Identifier: MIT
//! E1/E4 on explicit notes. Preview and live replay run this same evaluator;
//! callers cannot nominate arbitrary card IDs or use generation's G6 fallback.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    note_ids: Vec<String>,
    #[serde(default="keep_notes")]
    keep_notes: bool,
}
fn keep_notes() -> bool { true }
pub(super) fn schema() -> Value {
    let mut notes=list(id_schema()); notes["uniqueItems"]=json!(true);
    object(json!({"note_ids":notes,"keep_notes":{"type":"boolean","default":true}}), &["note_ids"])
}

pub(super) fn execute(backend:&Backend,c:&Connection,ctx:&Context,input:Input,runtime:&At<'_,impl WriteRuntime>) -> Result<Value> {
    count(input.note_ids.len())?;
    let ids=ids(input.note_ids.iter().map(String::as_str),MAX_NOTES)?;
    let mut budget=Budget::default();
    let mut plans=Vec::new();
    // Validate all live targets and bound the whole inspection before effects.
    for id in ids {
        let note=read::stored_note(c,id)?.ok_or_else(conflict)?;
        budget.note(&note)?;
        let nt=read::notetype(c,note.mid)?; generation::validate_type(&nt)?;
        let before=backend.note_result(ctx,&note,&nt)?;
        // Note revisions omit templates. Bind their exact stored state to this
        // frozen result even when a back-only edit leaves required cards alone.
        let template_revision=tokens::shape(&nt.templates.iter().map(|t|
            (t.ord,&t.name,t.mtime.0,t.usn.0,t.config.to_bytes().into_owned())).collect::<Vec<_>>())?;
        let required=generation::required(&nt,&note.fields,&note.tags);
        drop(generation::prepare_siblings(c)?);
        let mut q=c.prepare("SELECT id,ord FROM cards INDEXED BY ix_cards_nid WHERE nid=?1 ORDER BY id LIMIT 2049").map_err(sql_error)?;
        let mut cards=q.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,u16>(1)?)))
            .map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        budget.cards(cards.len())?;
        cards.sort_unstable_by_key(|(id,ord)|(*ord,*id));
        let mut all=Vec::new(); let mut empty=Vec::new(); let mut ordinals=Vec::new();
        for (card,ord) in cards {
            let card=card.to_string(); input::id(&card).map_err(|_|unsupported())?;
            ordinals.push(json!({"card_id":card,"ordinal":ord}));
            if !required.contains(&ord) { empty.push(card.clone()); }
            all.push(card);
        }
        let all_empty=!all.is_empty() && empty.len()==all.len();
        let preserved=if input.keep_notes && all_empty { empty.first().cloned() } else { None };
        let removed=empty.iter().filter(|id|Some(*id)!=preserved.as_ref()).cloned().collect::<Vec<_>>();
        plans.push((note.id,before,template_revision,all,empty,removed,preserved,all_empty,ordinals));
    }
    let mut out=Outcome::default();
    let mut empty_ids=Vec::new(); let mut kept_ids=Vec::new(); let mut kept_empty_ids=Vec::new();
    let mut stamps:Option<Stamps>=None;
    for (id,before,template_revision,all,empty,removed,preserved,all_empty,ordinals) in plans {
        let kept=all.iter().filter(|id|!removed.contains(id)).cloned().collect::<Vec<_>>();
        // A pre-existing cardless note is not a last-card loss of this action.
        let deleted=!removed.is_empty() && kept.is_empty();
        empty_ids.extend_from_slice(&empty); kept_ids.extend_from_slice(&kept);
        kept_empty_ids.extend(preserved.iter().cloned());
        out.rows.push(json!({"note_id":id.to_string(),"revision":before.revision,"template_revision":template_revision,
            "card_ids":all,"cards":ordinals,"empty_card_ids":empty,"kept_card_ids":kept,
            "kept_empty_card_ids":preserved.into_iter().collect::<Vec<_>>(),
            "deleted_card_ids":removed,"all_empty":all_empty,"note_deleted":deleted}));
        if removed.is_empty() { out.unchanged+=1; }
        else {
            if stamps.is_none() { stamps=Some(Stamps::read(c,runtime.now)?); }
            let s=stamps.as_ref().ok_or_else(unsupported)?;
            if deleted {
                out.discarded.push(json!({"note_id":id.to_string(),"fields":before.fields}));
                out.discarded_tags.push(json!({"note_id":id.to_string(),"tags":before.tags}));
                delete(c,id,&removed,s,&mut out)?;
            } else {
                for card in &removed {
                    let card=input::id(card)?;
                    browse::record_local_grave(c,card,0,s.usn)?;
                    c.execute("DELETE FROM cards WHERE id=?1 AND nid=?2",params![card,id]).map_err(sql_error)?;
                }
                out.affected_cards.extend_from_slice(&removed); out.deleted_cards.extend_from_slice(&removed);
                out.affected.push(id.to_string()); out.changed+=1;
            }
        }
        if !deleted { out.read_note(backend,c,ctx,id)?; }
        if size(&out.rows)?+size(&out.readback)?+size(&out.discarded)?+size(&out.discarded_tags)?>MAX_RESULT_BYTES-TOKEN_RESERVE { return Err(too_large()); }
    }
    let mut result=out.finish(c,stamps)?;
    result["empty_card_ids"]=json!(empty_ids);
    result["kept_card_ids"]=json!(kept_ids);
    result["kept_empty_card_ids"]=json!(kept_empty_ids);
    result["losses"]["last_card_note_ids"]=result["deleted_note_ids"].clone();
    Backend::result_json(&result)?;
    Ok(result)
}
