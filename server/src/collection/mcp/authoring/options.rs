// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::BlobMessage;
use meguri_model::{deck::Deck, deck_config::DeckConfig,
    proto::{deck::DeckKind, deck_config::DeckConfigMessage}};
use unicode_normalization::UnicodeNormalization;

#[path = "options/memory.rs"]
mod memory;

fn settings_schema() -> Value {
    let mut p=Object::new();
    for (key,lo,hi) in [
        ("new_per_day",0,9999),("reviews_per_day",0,9999),
        ("minimum_lapse_interval",1,9999),("leech_threshold",1,9999),
        ("cap_answer_time_to_secs",1,7200),("maximum_review_interval",1,36500),
        ("new_card_insert_order",0,1),("leech_action",0,1),
        ("new_card_gather_priority",0,5),("new_card_sort_order",0,4),
        ("new_mix",0,2),("interday_learning_mix",0,2),("review_order",0,12),
        ("question_action",0,1),("answer_action",0,4),
    ] { p.insert(key.into(),integer_schema(lo,hi)); }
    for key in ["bury_new","bury_reviews","bury_interday_learning","disable_autoplay",
        "skip_question_when_replaying_answer","wait_for_audio"] { p.insert(key.into(),bool_schema()); }
    for (key,lo,hi) in [("desired_retention",0.7,0.99),("historical_retention",0.7,0.97),
        ("seconds_to_show_question",0.0,9999.0),("seconds_to_show_answer",0.0,9999.0)] {
        p.insert(key.into(),json!({"type":"number","minimum":lo,"maximum":hi}));
    }
    for key in ["learn_steps","relearn_steps"] { p.insert(key.into(),string_schema(4096)); }
    let mut s=schema(Value::Object(p),&[]); s["minProperties"]=json!(1); s
}
pub(super) fn descriptors() -> Vec<(&'static str,&'static str,Value)> {
    vec![
        ("manage_presets","Preview/apply incremental presets. create takes name and optional settings; clone takes source_preset_id, name and optional settings and/or deck_ids, atomically creating the preset and assigning only those decks; rename takes preset_id and name; update takes preset_id and settings; assign takes preset_id and deck_ids. Other fields for each mode are rejected. deck_ids must be explicit and distinct (maximum 200). Omitted clone settings preserve the raw source config; neither creation nor cloning implicitly switches decks. Shared edits list every affected deck; collections with more than 200 decks refuse creation, cloning and shared scans. Creation and cloning refuse an allocated ID referenced by a live deck with a missing preset. Removal and subtree assignment are unavailable. Assignment to a different preset and step/order changes require affected normal decks without cards (including filtered home cards). Desired retention changes replay FSRS memory for affected studied home cards, including filtered cards, even when global FSRS is off. Historical retention is editable; alone it does not trigger native replay. Reports cards_processed/cards_changed and skipped_preset_ids. Streams indexed cards/history under measured work and byte limits; existing atomic plan limits apply. Due dates, intervals, revlog, parameter lists and opaque fields are preserved.",
            schema(json!({"mode":{"type":"string","enum":["create","clone","rename","update","assign"]},
                "preset_id":id_schema(),"source_preset_id":id_schema(),"name":string_schema(1024),
                "settings":settings_schema(),"deck_ids":list_schema(id_schema(),MAX_TARGETS)}),&["mode"])),
        ("update_deck_options","Preview/apply typed deck overrides or shared preset settings. scope=deck accepts settings and/or clear; scope=preset requires preset_id and settings. Maximum 200 decks for shared impact enumeration. Today-only overrides are retained. Other step/order changes require affected decks without cards. Desired retention setting/clearing replays native FSRS memory for affected studied home cards, including filtered cards and while global FSRS is off. Historical retention is editable in preset scope; alone it does not trigger native replay. Reports cards_processed/cards_changed and skipped_preset_ids. Streams indexed cards/history under measured work and byte limits; existing atomic plan limits apply. Due dates, intervals, revlog and opaque fields are preserved. Deck names must already be normalized. Today edits, removal, FSRS transitions, parameter editing and secondary scheduling rewrites are unavailable.",
            schema(json!({"deck_id":id_schema(),"scope":{"type":"string","enum":["deck","preset"]},
                "preset_id":id_schema(),"settings":{"type":"object","description":"Deck scope: new_limit, review_limit (integers 0..9999), desired_retention (0.7..0.99). Preset scope: the manage_presets settings schema.",
                    "properties":combined_settings(),"additionalProperties":false,"minProperties":1},
                "clear":list_schema(json!({"type":"string","enum":["new_limit","review_limit","desired_retention"]}),3)}),&["deck_id","scope"])),
        ("update_scheduling_preferences","Preview/apply scheduling Preferences: learn_ahead_minutes (integer 0..999) and load_balancer_enabled. Omitted learn-ahead seconds are retained exactly; the Preferences save also materializes missing collapseTime and loadBalancerEnabled defaults. Day rollover and FSRS transitions are unavailable.",
            schema(json!({"learn_ahead_minutes":integer_schema(0,999),"load_balancer_enabled":bool_schema()}),&[])),
    ]
}
fn combined_settings() -> Value {
    let mut p=settings_schema()["properties"].as_object().cloned().unwrap_or_default();
    p.insert("new_limit".into(),integer_schema(0,9999));
    p.insert("review_limit".into(),integer_schema(0,9999));
    Value::Object(p)
}
fn steps(v: &Value) -> Result<Vec<f32>> {
    let text=text(v,4096)?;
    let mut out=Vec::new();
    for token in text.split_whitespace() {
        if out.len()==256 { return Err(invalid()); }
        let n=token.bytes().take_while(u8::is_ascii_digit).count();
        if n==0 { return Err(invalid()); }
        let unit=match &token[n..] { ""|"m"=>60u64,"s"=>1,"h"=>3600,"d"=>86400,_=>return Err(invalid()) };
        let amount=token[..n].parse::<u64>().map_err(|_|invalid())?;
        let seconds=amount.checked_mul(unit).filter(|n|*n>0 && *n<=2_147_483_648).ok_or_else(invalid)?;
        out.push((seconds as f64/60.0) as f32);
    }
    Ok(out)
}
fn patch_settings(v: &Value, out: &mut DeckConfigMessage) -> Result<()> {
    let keys=settings_schema()["properties"].as_object().ok_or_else(unsupported)?.keys().cloned().collect::<Vec<_>>();
    let allowed=keys.iter().map(String::as_str).collect::<Vec<_>>();
    let m=object(v,&allowed)?;
    if m.is_empty() { return Err(invalid()); }
    for (key,v) in m {
        match key.as_str() {
            "learn_steps"=>out.learn_steps=steps(v)?, "relearn_steps"=>out.relearn_steps=steps(v)?,
            "desired_retention"=>out.desired_retention=float(v,0.7,0.99)?,
            "historical_retention"=>out.historical_retention=float(v,0.7,0.97)?,
            "seconds_to_show_question"=>out.seconds_to_show_question=float(v,0.0,9999.0)?,
            "seconds_to_show_answer"=>out.seconds_to_show_answer=float(v,0.0,9999.0)?,
            "new_per_day"=>out.new_per_day=uint(v,0,9999)? as u32,
            "reviews_per_day"=>out.reviews_per_day=uint(v,0,9999)? as u32,
            "minimum_lapse_interval"=>out.minimum_lapse_interval=uint(v,1,9999)? as u32,
            "leech_threshold"=>out.leech_threshold=uint(v,1,9999)? as u32,
            "cap_answer_time_to_secs"=>out.cap_answer_time_to_secs=uint(v,1,7200)? as u32,
            "maximum_review_interval"=>out.maximum_review_interval=uint(v,1,36500)? as u32,
            "new_card_insert_order"=>out.new_card_insert_order=uint(v,0,1)? as i32,
            "leech_action"=>out.leech_action=uint(v,0,1)? as i32,
            "new_card_gather_priority"=>out.new_card_gather_priority=uint(v,0,5)? as i32,
            "new_card_sort_order"=>out.new_card_sort_order=uint(v,0,4)? as i32,
            "new_mix"=>out.new_mix=uint(v,0,2)? as i32,
            "interday_learning_mix"=>out.interday_learning_mix=uint(v,0,2)? as i32,
            "review_order"=>out.review_order=uint(v,0,12)? as i32,
            "question_action"=>out.question_action=uint(v,0,1)? as i32,
            "answer_action"=>out.answer_action=uint(v,0,4)? as i32,
            "bury_new"=>out.bury_new=boolean(v)?, "bury_reviews"=>out.bury_reviews=boolean(v)?,
            "bury_interday_learning"=>out.bury_interday_learning=boolean(v)?,
            "disable_autoplay"=>out.disable_autoplay=boolean(v)?,
            "skip_question_when_replaying_answer"=>out.skip_question_when_replaying_answer=boolean(v)?,
            "wait_for_audio"=>out.wait_for_audio=boolean(v)?,
            _=>return Err(invalid()),
        }
    }
    Ok(())
}
fn preset(c: &Connection, id: i64) -> Result<DeckConfig> {
    exists(c,"deck_config",id)?;
    let size:i64=c.query_row("SELECT octet_length(name)+octet_length(config) FROM deck_config WHERE id=?1",[id],|r|r.get(0)).map_err(sql_error)?;
    if usize::try_from(size).map_err(|_|too_large())?>super::super::MAX_OBJECT_BYTES { return Err(too_large()); }
    let mut q=c.prepare("SELECT id,name,mtime_secs,usn,config FROM deck_config WHERE id=?1").map_err(sql_error)?;
    let mut rows=q.query([id]).map_err(sql_error)?;
    super::super::super::objects::preset(rows.next().map_err(sql_error)?.ok_or_else(unsupported)?).map_err(|_|unsupported())
}
fn retention_value(value: f32) -> Result<Value> {
    if !value.is_finite() { return Err(unsupported()); }
    value.to_string().parse::<f64>().map(|n|json!(n)).map_err(|_|unsupported())
}
fn preset_readback(b: &Backend, ctx: &Context, p: &DeckConfig) -> Result<Value> {
    let effective=p.for_use();
    let v=&effective.config;
    if v.learn_steps.iter().chain(&v.relearn_steps).any(|n|!n.is_finite())
        || !v.seconds_to_show_question.is_finite() || !v.seconds_to_show_answer.is_finite() {
        return Err(unsupported());
    }
    let data=json!({"preset_id":p.id.0.to_string(),"name":p.name,"settings":{
        "learn_steps_minutes":v.learn_steps,"relearn_steps_minutes":v.relearn_steps,
        "new_per_day":v.new_per_day,"reviews_per_day":v.reviews_per_day,
        "desired_retention":retention_value(v.desired_retention)?,"historical_retention":retention_value(v.historical_retention)?,
        "minimum_lapse_interval":v.minimum_lapse_interval,"leech_threshold":v.leech_threshold,
        "leech_action":v.leech_action,"maximum_review_interval":v.maximum_review_interval,
        "cap_answer_time_to_secs":v.cap_answer_time_to_secs,"new_card_insert_order":v.new_card_insert_order,
        "new_card_gather_priority":v.new_card_gather_priority,"new_card_sort_order":v.new_card_sort_order,
        "new_mix":v.new_mix,"interday_learning_mix":v.interday_learning_mix,"review_order":v.review_order,
        "bury_new":v.bury_new,"bury_reviews":v.bury_reviews,"bury_interday_learning":v.bury_interday_learning,
        "disable_autoplay":v.disable_autoplay,"skip_question_when_replaying_answer":v.skip_question_when_replaying_answer,
        "seconds_to_show_question":v.seconds_to_show_question,"seconds_to_show_answer":v.seconds_to_show_answer,
        "question_action":v.question_action,"answer_action":v.answer_action,"wait_for_audio":v.wait_for_audio}});
    let mut out=data;
    let mut hash=RecordHash::new(b"preset");
    hash.part(&p.id.0.to_le_bytes());hash.part(p.name.as_bytes());
    hash.part(&p.mtime.0.to_le_bytes());hash.part(&p.usn.0.to_le_bytes());hash.part(&p.config.to_bytes());
    out["revision"]=json!(hash.finish(b,ctx)?);
    Ok(out)
}
fn all_decks(c: &Connection) -> Result<Vec<Deck>> {
    let mut q=c.prepare("SELECT id,octet_length(name)+octet_length(common)+octet_length(kind) FROM decks ORDER BY id LIMIT 201").map_err(sql_error)?;
    let mut rows=q.query([]).map_err(sql_error)?; let mut out=Vec::new(); let mut bytes=0usize;
    while let Some(r)=rows.next().map_err(sql_error)? {
        let n:i64=r.get(1).map_err(sql_error)?;
        bytes=bytes.checked_add(usize::try_from(n).map_err(|_|too_large())?).ok_or_else(too_large)?;
        if out.len()==MAX_TARGETS || bytes>super::super::MAX_PAGE_WORK_BYTES { return Err(too_large()); }
        out.push(read::deck(c,r.get(0).map_err(sql_error)?)?.ok_or_else(unsupported)?);
    }
    Ok(out)
}
fn users(c: &Connection, id: i64) -> Result<Vec<String>> {
    let mut out=Vec::new();
    for d in all_decks(c)? {
        let DeckKind::Normal(n)=&d.kind.kind else { continue; };
        let missing=if id==1 && n.config_id!=1 {
            c.query_row("SELECT id FROM deck_config WHERE id=?1",[n.config_id],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_none()
        } else { false };
        if n.config_id==id || missing { out.push(d.id.0.to_string()); }
    }
    Ok(out)
}
fn has_cards(c: &Connection,id: i64) -> Result<bool> {
    // Include filtered cards by home deck. Both probes use existing keyed
    // scheduler/home-deck indexes; no scheduling scan is hidden in an edit.
    require_binary_index(c,"ix_cards_sched","did")?;
    require_binary_index(c,"idx_cards_odid","odid")?;
    let current=c.query_row("SELECT id FROM cards INDEXED BY ix_cards_sched WHERE did=?1 LIMIT 1",[id],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_some();
    if current { return Ok(true); }
    Ok(c.query_row("SELECT id FROM cards INDEXED BY idx_cards_odid WHERE odid!=0 AND odid=?1 LIMIT 1",[id],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_some())
}
fn needs_scheduling(a: &DeckConfigMessage,b: &DeckConfigMessage) -> bool {
    a.new_card_insert_order!=b.new_card_insert_order
        || !a.learn_steps.iter().map(|n|n.to_bits()).eq(b.learn_steps.iter().map(|n|n.to_bits()))
        || !a.relearn_steps.iter().map(|n|n.to_bits()).eq(b.relearn_steps.iter().map(|n|n.to_bits()))
}

fn deck_readback(b: &Backend,ctx: &Context,d: &Deck) -> Result<Value> {
    let DeckKind::Normal(n)=&d.kind.kind else { return Err(invalid()); };
    if n.desired_retention.is_some_and(|n|!n.is_finite()) { return Err(unsupported()); }
    let mut hash=RecordHash::new(b"deck");
    hash.part(&d.id.0.to_le_bytes());hash.part(d.name.as_bytes());
    hash.part(&d.mtime.0.to_le_bytes());hash.part(&d.usn.0.to_le_bytes());
    hash.part(&d.common.to_bytes());hash.part(&d.kind.to_bytes());
    Ok(json!({"deck_id":d.id.0.to_string(),"name":d.name.replace('\u{1f}',"::"),"preset_id":n.config_id.to_string(),
        "new_limit":n.new_limit,"review_limit":n.review_limit,"desired_retention":n.desired_retention.map(retention_value).transpose()?,
        "new_limit_today":n.new_limit_today.as_ref().map(|n|json!({"limit":n.limit,"day":n.today})),
        "review_limit_today":n.review_limit_today.as_ref().map(|n|json!({"limit":n.limit,"day":n.today})),
        "revision":hash.finish(b,ctx)?}))
}
fn check_deck_name(d: &Deck) -> Result<()> {
    // D13's normalization can rename descendants. Leave that operation to the
    // organization path; never perform a partial rename as an options edit.
    let normalized=d.name.split('\u{1f}').map(|s| {
        let s=s.chars().filter(|c|!c.is_ascii_control()).collect::<String>().nfc().collect::<String>();
        let s=s.trim_matches(|c:char|c.is_whitespace() || c==':');
        if s.is_empty() { "blank".into() } else { s.to_owned() }
    }).collect::<Vec<_>>().join("\u{1f}");
    if d.name!=normalized { return Err(unsupported()); } Ok(())
}
fn save_deck(c: &Connection, old: &Deck, d: &Deck, s: &Stamp) -> Result<bool> {
    check_deck_name(d)?;
    if old.kind.to_bytes()==d.kind.to_bytes() { return Ok(false); }
    c.execute("UPDATE decks SET kind=?1,mtime_secs=?2,usn=?3 WHERE id=?4",
        params![d.kind.to_bytes().as_ref(),s.seconds(),s.usn,d.id.0]).map_err(sql_error)?;
    Ok(true)
}
fn assign_decks(b: &Backend,c: &Connection,ctx: &Context,preset_id: i64,ids: &[i64],s: &Stamp) -> Result<(usize,Vec<Value>)> {
    let mut decks=Vec::new(); let mut bytes=0usize;
    for id in ids {
        let d=read::deck(c,*id)?.ok_or_else(||Error::new("not_found"))?;
        if !matches!(&d.kind.kind,DeckKind::Normal(_)) { return Err(invalid()); }
        check_deck_name(&d)?;
        if matches!(&d.kind.kind,DeckKind::Normal(n) if n.config_id!=preset_id) && has_cards(c,*id)? { return Err(unsupported()); }
        bytes+=d.name.len()+d.common.to_bytes().len()+d.kind.to_bytes().len();
        if bytes>super::super::MAX_PAGE_WORK_BYTES { return Err(too_large()); }
        decks.push(d);
    }
    let mut changed=0; let mut back=Vec::new();
    for old in decks {
        let mut d=old.clone();
        if let DeckKind::Normal(n)=&mut d.kind.kind { n.config_id=preset_id; }
        changed+=save_deck(c,&old,&d,s)? as usize;
        back.push(deck_readback(b,ctx,&read::deck(c,d.id.0)?.ok_or_else(unsupported)?)?);
    }
    Ok((changed,back))
}
fn edit_preset(b: &Backend,c: &Connection,ctx: &Context,p: &DeckConfig,name: Option<&str>,settings: Option<&Value>,s: &Stamp) -> Result<Value> {
    let base=if settings.is_some() {p.for_use()} else {p.clone()};
    let mut next=base.clone();
    if let Some(name)=name { next.name=name.to_owned(); }
    if let Some(settings)=settings { patch_settings(settings,&mut next.config)?; }
    let decks=users(c,p.id.0)?;
    let changed=base.name!=next.name || !base.config.same_content(&next.config);
    if needs_scheduling(&base.config,&next.config) {
        for deck in &decks {
            if has_cards(c,input::id(deck)?)? { return Err(unsupported()); }
        }
    }
    let mut targets=Vec::new();
    let factory=DeckConfigMessage::builtin_defaults();
    if settings.is_some_and(|v|v.get("desired_retention").is_some()) {
        for id in &decks {
            let id=input::id(id)?;
            let d=read::deck(c,id)?.ok_or_else(unsupported)?;
            let DeckKind::Normal(n)=&d.kind.kind else { return Err(unsupported()); };
            let missing=n.config_id!=p.id.0;
            if missing || n.desired_retention.unwrap_or(base.config.desired_retention)
                !=n.desired_retention.unwrap_or(next.config.desired_retention) {
                let fields=if missing {&factory} else {&*next.config};
                targets.push((d,fields));
            }
        }
    }
    let replay=memory::plan(b,c,ctx,&targets,s)?;
    if changed {
        c.execute("UPDATE deck_config SET name=?1,config=?2,mtime_secs=?3,usn=?4 WHERE id=?5",
            params![next.name,next.config.to_bytes().as_ref(),s.seconds(),s.usn,next.id.0]).map_err(sql_error)?;
    }
    replay.apply(c,s)?;
    let live=preset(c,p.id.0)?;
    let mut out=outcome(changed as usize+replay.changed(),(!changed) as usize,json!({"preset_ids":[p.id.0.to_string()],"deck_ids":decks}),
        json!({"presets_changed":changed as usize,"decks_using_preset":decks.len(),"decks_changed":0}),preset_readback(b,ctx,&live)?);
    replay.counts(&mut out);
    Ok(out)
}
pub(super) fn execute(b: &Backend,c: &Connection,ctx: &Context,name: &str,args: &Value,s: &Stamp) -> Result<Value> {
    match name {
        "manage_presets"=>manage(b,c,ctx,args,s),
        "update_deck_options"=>deck_options(b,c,ctx,args,s),
        "update_scheduling_preferences"=>preferences(c,args,s),
        _=>Err(Error::new("unknown_tool")),
    }
}
fn manage(b: &Backend,c: &Connection,ctx: &Context,args: &Value,s: &Stamp) -> Result<Value> {
    let m=object(args,&["mode","preset_id","source_preset_id","name","settings","deck_ids"])?;
    let mode=text(required(m,"mode")?,16)?;
    match mode {
        "create"|"clone"=>{
            object(args,if mode=="create" { &["mode","name","settings"] } else { &["mode","name","source_preset_id","settings","deck_ids"] })?;
            let name=name_text(required(m,"name")?)?;
            let selected=m.get("deck_ids").map(ids).transpose()?;
            let cfg=if mode=="clone" {
                let p=preset(c,id(required(m,"source_preset_id")?)?)?;
                if let Some(v)=m.get("settings") {
                    let base=p.for_use();
                    let mut next=base.config.clone();
                    patch_settings(v,&mut next)?;
                    if base.config.same_content(&next) { p.config } else { next }
                } else { p.config }
            } else {
                let mut defaults=DeckConfigMessage::builtin_defaults();
                defaults.set_fsrs_params_6(vec![0.212,1.2931,2.3065,8.2956,6.4133,0.8334,3.0194,0.001,1.8722,0.1666,0.796,1.4835,0.0614,0.2629,1.6483,0.6014,1.8729,0.5425,0.0912,0.0658,0.1542]);
                let mut cfg=ProtoBlob::new(defaults);
                if let Some(v)=m.get("settings") { patch_settings(v,&mut cfg)?; }
                cfg
            };
            let id=write::allocate(c,"deck_config",s.now)?;
            // P4/P5 never implicitly assign decks. A missing preset reference is
            // live state too: inserting at its ID would silently switch that
            // deck away from P3's default fallback without a deck write.
            // Keep I2/I3 allocation exact and refuse instead of skipping IDs.
            if all_decks(c)?.iter().any(|d|matches!(&d.kind.kind,DeckKind::Normal(n) if n.config_id==id)) {
                return Err(unsupported());
            }
            c.execute("INSERT INTO deck_config(id,name,mtime_secs,usn,config) VALUES(?1,?2,?3,?4,?5)",params![id,name,s.seconds(),s.usn,cfg.to_bytes().as_ref()]).map_err(sql_error)?;
            let mut back=preset_readback(b,ctx,&preset(c,id)?)?;
            let mut counts=json!({"presets_created":1,"decks_changed":0});
            let selected=selected.unwrap_or_default();
            let changed=if m.contains_key("deck_ids") {
                let (changed,decks)=assign_decks(b,c,ctx,id,&selected,s)?;
                back["decks"]=json!(decks);
                counts["decks_selected"]=json!(selected.len());
                counts["decks_changed"]=json!(changed);
                changed
            } else { 0 };
            Ok(outcome(1+changed,selected.len()-changed,json!({"preset_ids":[id.to_string()],"deck_ids":selected.iter().map(i64::to_string).collect::<Vec<_>>()}),counts,back))
        },
        "rename"|"update"=>{
            object(args,if mode=="rename" { &["mode","preset_id","name"] } else { &["mode","preset_id","settings"] })?;
            let p=preset(c,id(required(m,"preset_id")?)?)?;
            let name=if mode=="rename" { Some(name_text(required(m,"name")?)?) } else { None };
            let settings=if mode=="update" { Some(required(m,"settings")?) } else { None };
            edit_preset(b,c,ctx,&p,name,settings,s)
        },
        "assign"=>{
            object(args,&["mode","preset_id","deck_ids"])?;
            let p=preset(c,id(required(m,"preset_id")?)?)?;
            let ids=ids(required(m,"deck_ids")?)?;
            let (changed,back)=assign_decks(b,c,ctx,p.id.0,&ids,s)?;
            Ok(outcome(changed,ids.len()-changed,json!({"deck_ids":ids.iter().map(i64::to_string).collect::<Vec<_>>(),"preset_ids":[p.id.0.to_string()]}),json!({"decks_changed":changed,"decks_selected":ids.len()}),json!(back)))
        },
        _=>Err(invalid()),
    }
}
fn deck_options(b: &Backend,c: &Connection,ctx: &Context,args: &Value,s: &Stamp) -> Result<Value> {
    let m=object(args,&["deck_id","scope","preset_id","settings","clear"])?;
    let id=id(required(m,"deck_id")?)?;
    let d=read::deck(c,id)?.ok_or_else(||Error::new("not_found"))?;
    let DeckKind::Normal(normal)=&d.kind.kind else { return Err(invalid()); };
    match text(required(m,"scope")?,16)? {
        "preset"=>{
            object(args,&["deck_id","scope","preset_id","settings"])?;
            let pid=super::id(required(m,"preset_id")?)?;
            if normal.config_id!=pid { return Err(super::super::conflict()); }
            edit_preset(b,c,ctx,&preset(c,pid)?,None,Some(required(m,"settings")?),s)
        },
        "deck"=>{
            object(args,&["deck_id","scope","settings","clear"])?;
            let mut next=d.clone();
            let DeckKind::Normal(n)=&mut next.kind.kind else { return Err(invalid()); };
            let mut touched=std::collections::BTreeSet::new();
            if let Some(v)=m.get("settings") {
                let settings=object(v,&["new_limit","review_limit","desired_retention"])?;
                if settings.is_empty() { return Err(invalid()); }
                for (key,v) in settings {
                    touched.insert(key.as_str());
                    match key.as_str() {
                        "new_limit"=>n.new_limit=Some(uint(v,0,9999)? as u32),
                        "review_limit"=>n.review_limit=Some(uint(v,0,9999)? as u32),
                        "desired_retention"=>n.desired_retention=Some(float(v,0.7,0.99)?),
                        _=>return Err(invalid()),
                    }
                }
            }
            if let Some(v)=m.get("clear") {
                for v in array(v,3)? {
                    let key=text(v,32)?;
                    if !touched.insert(key) { return Err(invalid()); }
                    match key { "new_limit"=>n.new_limit=None,"review_limit"=>n.review_limit=None,"desired_retention"=>n.desired_retention=None,_=>return Err(invalid()) }
                }
            }
            if touched.is_empty() { return Err(invalid()); }
            let mut targets=Vec::new();
            let fields;
            if let DeckKind::Normal(n)=&next.kind.kind {
                if touched.contains("desired_retention") {
                    let present=c.query_row("SELECT id FROM deck_config WHERE id=?1",[normal.config_id],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_some();
                    fields=if present {(*preset(c,normal.config_id)?.for_use().config).clone()}
                        else {DeckConfigMessage::builtin_defaults()};
                    if !present || normal.desired_retention.unwrap_or(fields.desired_retention)!=n.desired_retention.unwrap_or(fields.desired_retention) {
                        targets.push((next.clone(),&fields));
                    }
                }
            }
            check_deck_name(&next)?;
            let replay=memory::plan(b,c,ctx,&targets,s)?;
            let changed=save_deck(c,&d,&next,s)?;
            replay.apply(c,s)?;
            let mut out=outcome(changed as usize+replay.changed(),(!changed) as usize,json!({"deck_ids":[id.to_string()]}),json!({"decks_changed":changed as usize}),deck_readback(b,ctx,&read::deck(c,id)?.ok_or_else(unsupported)?)?);
            replay.counts(&mut out);
            Ok(out)
        },
        _=>Err(invalid()),
    }
}

fn preferences(c: &Connection,args: &Value,s: &Stamp) -> Result<Value> {
    let m=object(args,&["learn_ahead_minutes","load_balancer_enabled"])?;
    if m.is_empty() { return Err(invalid()); }
    let seconds=match m.get("learn_ahead_minutes") {
        Some(v)=>uint(v,0,999)?*60,
        None=>config(c,"collapseTime")?.and_then(|v|v.as_u64()).filter(|n|*n<=u32::MAX as u64).unwrap_or(1200),
    };
    let balance=match m.get("load_balancer_enabled") {
        Some(v)=>boolean(v)?, None=>config(c,"loadBalancerEnabled")?.and_then(|v|v.as_bool()).unwrap_or(true),
    };
    let mut keys=Vec::new();
    if set_config(c,"collapseTime",&json!(seconds),s)? { keys.push("collapseTime"); }
    if set_config(c,"loadBalancerEnabled",&json!(balance),s)? { keys.push("loadBalancerEnabled"); }
    Ok(outcome(keys.len(),2-keys.len(),json!({"config_keys":keys}),json!({"config_keys_changed":keys.len()}),
        json!({"learn_ahead_seconds":config(c,"collapseTime")?,"load_balancer_enabled":config(c,"loadBalancerEnabled")?})))
}

#[cfg(test)]
#[path = "options_retention_tests.rs"]
mod retention_tests;
