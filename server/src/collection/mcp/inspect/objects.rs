// SPDX-License-Identifier: MIT
use super::*;

fn display_name(name:&str)->String {name.replace('\u{1f}',"::")}
impl Backend {
    pub(super) fn deck_info(&self,c:&Connection,ctx:&Context,id:i64)->Result<Value> {
        let d=read::deck(c,id)?.ok_or_else(||Error::new("not_found"))?;
        let parent=d.name.rsplit_once('\u{1f}').map(|(p,_)|p);
        let parent_id=parent.map(|p|c.query_row("SELECT id FROM decks WHERE name=?1 COLLATE unicase",[p],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)).transpose()?.flatten();
        let mut state=object_state("deck");hash_query(c,&mut state,"SELECT id,name,mtime_secs,usn,common,kind FROM decks WHERE id=?1",id)?;
        let mut v=json!({"deck_id":id.to_string(),"name":display_name(&d.name),"parent_deck_id":parent_id.map(|n|n.to_string()),
            "parent_name":parent.map(display_name),"stored_current_card_count":bounded_count(c,"SELECT id FROM cards INDEXED BY ix_cards_sched WHERE did=?1",id)?,
            "stored_home_card_count":bounded_count(c,"SELECT id FROM cards INDEXED BY ix_cards_sched WHERE did=?1 AND odid=0 UNION ALL SELECT id FROM cards INDEXED BY idx_cards_odid WHERE odid=?1 AND odid!=0",id)?,
            "counts_kind":"stored","revision":self.revision(ctx,&state.finalize().into())?});
        match &d.kind.kind {
            DeckKind::Normal(n)=>{
                v["kind"]=json!("normal");v["description"]=json!(n.description);v["description_format"]=json!(if n.markdown_description {"markdown"}else{"html"});
                v["preset_id"]=json!(n.config_id.to_string());
            },
            DeckKind::Filtered(f)=>{
                v["kind"]=json!("filtered");v["filtered_definition"]=json!({"reschedule":f.reschedule,
                    "search_terms":f.search_terms.iter().map(|t|json!({"search":t.search,"limit":t.limit,"order":t.order})).collect::<Vec<_>>(),
                    "preview_again_seconds":f.preview_again_secs,"preview_hard_seconds":f.preview_hard_secs,"preview_good_seconds":f.preview_good_secs});
            },
        }
        checked_record(&v)?;Ok(v)
    }
    pub(super) fn note_type_info(&self,c:&Connection,ctx:&Context,id:i64,compact:bool)->Result<Value> {
        if !record(c,"notetypes",id,"name,config")? {return Err(Error::new("not_found"));}
        let nt=read::notetype(c,id)?;
        if !matches!(nt.config.kind,0|1) {return Err(unsupported());}
        let mut state=object_state("note_type");
        hash_query(c,&mut state,"SELECT id,name,mtime_secs,usn,config FROM notetypes WHERE id=?1",id)?;
        hash_query(c,&mut state,"SELECT ntid,ord,name,config FROM fields WHERE ntid=?1 ORDER BY ord",id)?;
        hash_query(c,&mut state,"SELECT ntid,ord,name,mtime_secs,usn,config FROM templates WHERE ntid=?1 ORDER BY ord",id)?;
        let fields=nt.fields.iter().map(|f|if compact {
            json!({"ordinal":f.ord,"name":f.name,"id":f.config.id.map(|n|n.to_string())})
        } else {json!({"ordinal":f.ord,"name":f.name,
            "options":{"sticky":f.config.sticky,"rtl":f.config.rtl,"font_name":f.config.font_name,"font_size":f.config.font_size,
                "description":f.config.description,"plain_text":f.config.plain_text,"collapsed":f.config.collapsed,
                "exclude_from_search":f.config.exclude_from_search,"prevent_deletion":f.config.prevent_deletion,
                "id":f.config.id.map(|n|n.to_string()),"tag":f.config.tag}})}).collect::<Vec<_>>();
        let templates=nt.templates.iter().map(|t|if compact {
            json!({"ordinal":t.ord,"name":t.name,"front":t.config.q_format,"back":t.config.a_format,
                "browser_front":t.config.q_format_browser,"browser_back":t.config.a_format_browser,
                "target_deck_id":if t.config.target_deck_id<=0 {None}else{Some(t.config.target_deck_id.to_string())},
                "id":t.config.id.map(|n|n.to_string())})
        } else {json!({"ordinal":t.ord,"name":t.name,"front":t.config.q_format,"back":t.config.a_format,
            "options":{"browser_front":t.config.q_format_browser,"browser_back":t.config.a_format_browser,
                "target_deck_id":if t.config.target_deck_id<=0 {None}else{Some(t.config.target_deck_id.to_string())},
                "browser_font_name":t.config.browser_font_name,"browser_font_size":t.config.browser_font_size,
                "id":t.config.id.map(|n|n.to_string())}})}).collect::<Vec<_>>();
        let v=json!({"note_type_id":id.to_string(),"name":nt.name,"kind":if nt.config.kind==0 {"normal"}else{"cloze"},
            "sort_field_ordinal":nt.config.sort_field_idx,"fields":fields,"templates":templates,"css":nt.config.css,
            "latex":{"before":nt.config.latex_pre,"after":nt.config.latex_post,"svg":nt.config.latex_svg},
            "note_count":bounded_count(c,"SELECT id FROM notes INDEXED BY idx_notes_mid WHERE mid=?1",id)?,
            "card_count":bounded_count(c,"SELECT c.id FROM notes n INDEXED BY idx_notes_mid CROSS JOIN cards c INDEXED BY ix_cards_nid ON c.nid=n.id WHERE n.mid=?1",id)?,
            "revision":self.revision(ctx,&state.finalize().into())?});
        checked_record(&v)?;Ok(v)
    }
    pub(super) fn object_page(&self,c:&Connection,ctx:&Context,name:&str,args:&Value,table:&str,key:&str)->Result<Value> {
        let (limit,shape,mut after)=self.start_page(ctx,name,args)?;
        let mut q=c.prepare(&format!("SELECT id FROM {table} WHERE id>?1 ORDER BY id LIMIT ?2")).map_err(sql_error)?;
        let ids=q.query_map(params![after,limit as i64+1],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        let mut work=Work::default();
        let usage=if table=="deck_config" {Some(preset_usage(c,&mut work)?)}else{None};
        let mut out=Vec::new();let mut bytes=0;let mut more=false;
        for id in ids {
            if out.len()==limit {more=true;break;}
            let raw:i64=c.query_row(&format!("SELECT {} FROM {table} WHERE id=?1",if table=="decks" {"coalesce(octet_length(name),0)+coalesce(octet_length(common),0)+coalesce(octet_length(kind),0)"} else {"coalesce(octet_length(name),0)+coalesce(octet_length(config),0)"}),[id],|r|r.get(0)).map_err(sql_error)?;
            work.charge(usize::try_from(raw).map_err(|_|too_large())?)?;
            let v=if table=="decks" {self.deck_info(c,ctx,id)?} else {self.preset(c,ctx,id,usage.as_ref().and_then(|u|u.get(&id)).copied().unwrap_or(0))?};
            if !fits(&out,&v,bytes)? {more=true;break;}
            push(&mut out,v,&mut bytes)?;after=id;
        }
        self.finish_page(ctx,name,&shape,after,key,out,more,false)
    }
    pub(super) fn tags(&self,c:&Connection,ctx:&Context,args:&Value)->Result<Value> {
        let limit=input::limit(args["limit"].as_u64().map(|n|n as usize))?;
        let shape=tokens::shape(&normalized_page(args)?)?;
        let binding=self.name_page(args["cursor"].as_str(),ctx,"list_tags",&shape)?;
        let mut work=Work::default();let mut found=binding.is_none();let mut names=Vec::new();
        // One bounded registry pass resolves the opaque name binding, including
        // the empty canonical name. Every row pays a fixed cost as well as bytes.
        let mut q=c.prepare("SELECT typeof(tag),octet_length(tag),CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags ORDER BY tag COLLATE unicase LIMIT ?1").map_err(sql_error)?;
        let mut rows=q.query([MAX_COUNT_ROWS as i64+1]).map_err(sql_error)?;
        while let Some(r)=rows.next().map_err(sql_error)? {
            if r.get::<_,String>(0).map_err(sql_error)?!="text" {return Err(unsupported());}
            let n=r.get::<_,i64>(1).map_err(sql_error)?;
            if n>1024 {return Err(too_large());}
            work.charge(usize::try_from(n).map_err(|_|too_large())?)?;
            let name=r.get::<_,String>(2).map_err(sql_error)?;
            if !found {
                found=Some(self.name_binding(ctx,"list_tags",&shape,&name)?)==binding;
                continue;
            }
            names.push(name);if names.len()>limit {break;}
        }
        if !found {return Err(conflict());}
        let more=names.len()>limit;names.truncate(limit);
        if names.is_empty() {return Ok(json!({"tags":[],"next_cursor":null}));}
        let mut counts=vec![0i64;names.len()];
        let lookup=names.iter().enumerate().map(|(i,name)|(unicase::UniCase::new(name.as_str()),i)).collect::<std::collections::HashMap<_,_>>();
        let mut notes=c.prepare("SELECT typeof(tags),coalesce(octet_length(tags),0),CASE WHEN octet_length(tags)<=131072 THEN tags END FROM notes LIMIT ?1").map_err(sql_error)?;
        let mut rows=notes.query([MAX_COUNT_ROWS as i64+1]).map_err(sql_error)?;
        while let Some(r)=rows.next().map_err(sql_error)? {
            if r.get::<_,String>(0).map_err(sql_error)?!="text" {return Err(unsupported());}
            work.charge(usize::try_from(r.get::<_,i64>(1).map_err(sql_error)?).map_err(|_|too_large())?)?;
            let tags:Option<String>=r.get(2).map_err(sql_error)?;let tags=tags.ok_or_else(too_large)?;
            let mut seen=std::collections::BTreeSet::new();
            for tag in read::tag_list(&tags) {if let Some(i)=lookup.get(&unicase::UniCase::new(tag.as_str())) {seen.insert(*i);}}
            for i in seen {counts[i]+=1;}
        }
        let mut out=Vec::new();let mut bytes=0;let mut after=None;
        for (tag,count) in names.into_iter().zip(counts) {
            let v=json!({"name":tag,"parent_name":tag.rsplit_once("::").map(|(p,_)|p),"note_count":count,"count_scope":"direct"});
            push(&mut out,v,&mut bytes)?;after=Some(tag);
        }
        Ok(json!({"tags":out,"next_cursor":if more {Some(self.name_page_token(ctx,"list_tags",&shape,after.as_deref().ok_or_else(unsupported)?)?)}else{None}}))
    }
    fn preset_settings(&self,c:&Connection,id:i64)->Result<(Value,Sha256)> {
        if !record(c,"deck_config",id,"name,config")? {return Err(Error::new("not_found"));}
        let mut q=c.prepare("SELECT id,name,mtime_secs,usn,config FROM deck_config WHERE id=?1").map_err(sql_error)?;
        let mut rows=q.query([id]).map_err(sql_error)?;let r=rows.next().map_err(sql_error)?.ok_or_else(unsupported)?;
        let mut state=object_state("preset");hash_row(&mut state,r)?;
        let preset=super::super::super::objects::preset(r).map_err(|_|unsupported())?;
        let (settings,sources)=preset_values(&preset.config)?;
        Ok((json!({"preset_id":id.to_string(),"name":preset.name,"settings":settings,"setting_sources":sources,"step_unit":"minutes"}),state))
    }
    pub(super) fn preset(&self,c:&Connection,ctx:&Context,id:i64,usage:i64)->Result<Value> {
        let (mut value,state)=self.preset_settings(c,id)?;
        value["deck_count"]=json!(usage);value["revision"]=json!(self.revision(ctx,&state.finalize().into())?);
        checked_record(&value)?;Ok(value)
    }
    pub(super) fn deck_options(&self,c:&Connection,ctx:&Context,id:i64)->Result<Value> {
        let d=read::deck(c,id)?.ok_or_else(||Error::new("not_found"))?;
        let DeckKind::Normal(n)=&d.kind.kind else {return Err(invalid());};
        if n.desired_retention.is_some_and(|v|!v.is_finite()) {return Err(unsupported());}
        let exists=|id:i64|c.query_row("SELECT EXISTS(SELECT 1 FROM deck_config WHERE id=?1)",[id],|r|r.get::<_,bool>(0)).map_err(sql_error);
        let missing=!exists(n.config_id)?;
        let effective=if !missing {Some(n.config_id)}else if exists(1)? {Some(1)}else{None};
        let (preset,preset_state)=if let Some(id)=effective {self.preset_settings(c,id)?} else {
            let (settings,sources)=preset_values(&meguri_model::proto::deck_config::DeckConfigMessage::builtin_defaults())?;
            (json!({"settings":settings,"setting_sources":sources}),object_state("builtin_preset"))
        };
        let mut state=object_state("deck_options");state.update(preset_state.finalize());
        // Bind the absent requested preset too: adding it changes the revision.
        hash_query(c,&mut state,"SELECT id,name,mtime_secs,usn,config FROM deck_config WHERE id=?1",n.config_id)?;
        hash_query(c,&mut state,"SELECT id,name,mtime_secs,usn,common,kind FROM decks WHERE id=?1",id)?;
        let mut values=serde_json::Map::new();
        for (key,value) in preset["settings"].as_object().ok_or_else(unsupported)? {
            let source=if effective.is_none() {"builtin_default"}else if preset["setting_sources"][key]=="default" {"default"}else if missing {"fallback_preset"}else{"preset"};
            values.insert(key.clone(),json!({"value":value,"source":source,"preset_id":effective.map(|n|n.to_string())}));
        }
        for (key,override_value) in [("new_per_day",n.new_limit.map(|n|json!(n))),("reviews_per_day",n.review_limit.map(|n|json!(n))),
            ("desired_retention",n.desired_retention.map(retention_value).transpose()?)] {
            if let Some(value)=override_value {values.insert(key.into(),json!({"value":value,"source":"deck","deck_id":id.to_string()}));}
        }
        // Preserve the option lookup API (including fallback preset 1).
        // Scheduling has a separate missing-preset fallback under V1.
        let mut scheduling_values=values.clone();
        if missing {
            let (defaults,_)=preset_values(&meguri_model::proto::deck_config::DeckConfigMessage::builtin_defaults())?;
            for (key,value) in defaults.as_object().ok_or_else(unsupported)? {
                if scheduling_values.get(key).is_none_or(|v|v["source"]!="deck") {
                    scheduling_values.insert(key.clone(),json!({"value":value,"source":"builtin_default"}));
                }
            }
        }
        let today=|limit:&Option<meguri_model::proto::deck::DayLimit>|limit.as_ref().map(|l|json!({"limit":l.limit,"collection_day":l.today}));
        let value=json!({"deck_id":id.to_string(),"stored_preset_id":n.config_id.to_string(),"effective_preset_id":effective.map(|n|n.to_string()),
            "preset_missing":missing,"scheduling_preset_source":if missing {"builtin_default"}else{"preset"},
            "values":values,"scheduling_values":scheduling_values,"today_only":{"new":today(&n.new_limit_today),"review":today(&n.review_limit_today)},
            "study_limits_calculated":false,"revision":self.revision(ctx,&state.finalize().into())?});
        checked_record(&value)?;Ok(value)
    }
    pub(super) fn preferences(&self,c:&Connection,ctx:&Context)->Result<Value> {
        let mut settings=serde_json::Map::new();let mut state=object_state("scheduling_preferences");let mut work=Work::default();
        for (key,default,min,max) in [("rollover",json!(4),0,255),("collapseTime",json!(1200),0,u32::MAX as i64),
            ("timeLim",json!(0),0,u32::MAX as i64),("schedVer",json!(1),1,2),
            ("creationOffset",Value::Null,-1439,1439),("localOffset",json!(0),-1439,1439)] {
            let n:i64=c.query_row("SELECT coalesce((SELECT coalesce(octet_length(val),0) FROM config WHERE key=?1),0)",[key],|r|r.get(0)).map_err(sql_error)?;
            work.charge(usize::try_from(n).map_err(|_|too_large())?)?;
            hash_config(c,&mut state,key)?;
            let valid=typed_config(c,key)?.filter(|v|v.as_i64().is_some_and(|n|(min..=max).contains(&n)));
            let clamped=key=="rollover" && valid.as_ref().and_then(Value::as_i64).is_some_and(|n|n>23);
            let source=if clamped {"clamped"} else if valid.is_some() {"collection"}else{"default"};
            settings.insert(key.into(),json!({"value":if clamped {json!(23)}else{valid.unwrap_or(default)},"source":source}));
        }
        for (key,default) in [("newCardsIgnoreReviewLimit",false),("applyAllParentLimits",false),("loadBalancerEnabled",true),
            ("fsrs",false),("fsrsShortTermWithStepsEnabled",false),("fsrsHealthCheck",true),("fsrsLegacyEvaluate",false),("sched2021",false)] {
            let n:i64=c.query_row("SELECT coalesce((SELECT coalesce(octet_length(val),0) FROM config WHERE key=?1),0)",[key],|r|r.get(0)).map_err(sql_error)?;
            work.charge(usize::try_from(n).map_err(|_|too_large())?)?;
            hash_config(c,&mut state,key)?;
            let valid=typed_config(c,key)?.and_then(|v|v.as_bool());
            settings.insert(key.into(),json!({"value":valid.unwrap_or(default),"source":if valid.is_some() {"collection"}else{"default"}}));
        }
        let value=json!({"settings":settings,"units":{"rollover":"local_hour","collapseTime":"seconds","timeLim":"seconds","creationOffset":"minutes","localOffset":"minutes"},
            "revision":self.revision(ctx,&state.finalize().into())?});checked_record(&value)?;Ok(value)
    }
}
// Formatting at f32 precision avoids widening the binary approximation to
// f64 while retaining every significant digit needed to recover the stored f32.
fn retention_value(value:f32)->Result<Value> {
    if !value.is_finite() {return Err(unsupported());}
    value.to_string().parse::<f64>().map(|n|json!(n)).map_err(|_|unsupported())
}

fn preset_values(raw:&meguri_model::proto::deck_config::DeckConfigMessage)->Result<(Value,Value)> {
        let p=raw.for_use();
        if p.learn_steps.iter().chain(&p.relearn_steps).chain(&p.easy_days_percentages)
            .chain(p.fsrs_params_4()).chain(p.fsrs_params_5()).chain(p.fsrs_params_6()).any(|n|!n.is_finite())
            || !p.seconds_to_show_question.is_finite() || !p.seconds_to_show_answer.is_finite() {return Err(unsupported());}
        let mut sources=serde_json::Map::new();
        macro_rules! settings { ($($f:ident),* $(,)?)=>{{
            let mut values=serde_json::Map::new();$(values.insert(stringify!($f).into(),json!(&p.$f));sources.insert(stringify!($f).into(),json!(if p.$f==raw.$f {"preset"}else{"default"}));)* Value::Object(values)
        }}; }
        let mut settings=settings!(learn_steps,relearn_steps,easy_days_percentages,new_per_day,reviews_per_day,
            initial_ease,easy_multiplier,hard_multiplier,lapse_multiplier,interval_multiplier,maximum_review_interval,
            minimum_lapse_interval,graduating_interval_good,graduating_interval_easy,new_card_insert_order,leech_action,
            leech_threshold,disable_autoplay,cap_answer_time_to_secs,show_timer,skip_question_when_replaying_answer,
            bury_new,bury_reviews,bury_interday_learning,new_mix,interday_learning_mix,new_card_sort_order,review_order,
            new_card_gather_priority,new_per_day_minimum,question_action,desired_retention,stop_timer_on_answer,historical_retention,
            seconds_to_show_question,seconds_to_show_answer,answer_action,wait_for_audio,param_search,ignore_revlogs_before_date);
        settings["desired_retention"]=retention_value(p.desired_retention)?;
        settings["historical_retention"]=retention_value(p.historical_retention)?;
        // Enum read behavior is 0 for an unknown stored code (V4).
        for (field,max) in [("new_card_insert_order",1),("leech_action",1),("new_mix",2),("interday_learning_mix",2),
            ("new_card_sort_order",4),("review_order",12),("new_card_gather_priority",5),("question_action",1),("answer_action",4)] {
            if !settings[field].as_i64().is_some_and(|n|(0..=max).contains(&n)) {settings[field]=json!(0);sources.insert(field.into(),json!("default"));}
        }
        // V6 storage slots are opaque lists: a slot may contain any compatible
        // length (17/19/21), and inspection must also preserve invalid lengths.
        settings["fsrs_params_4"]=json!(p.fsrs_params_4());settings["fsrs_params_5"]=json!(p.fsrs_params_5());settings["fsrs_params_6"]=json!(p.fsrs_params_6());
        settings["later_fsrs_parameters_present"]=json!(p.has_later_fsrs_parameters());
        Ok((settings,Value::Object(sources)))
}
pub(super) fn typed_config(c:&Connection,key:&str)->Result<Option<Value>> {
    let value:Option<Option<Vec<u8>>>=c.query_row("SELECT CASE WHEN typeof(val)='blob' AND octet_length(val)<=524288 THEN val END FROM config WHERE key=?1",[key],|r|r.get(0)).optional().map_err(sql_error)?;
    Ok(value.flatten().and_then(|b|serde_json::from_slice(&b).ok()))
}
fn hash_config(c:&Connection,state:&mut Sha256,key:&str)->Result<()> {
    // Hash bounded persisted storage, including unreadable classes; typed
    // reads still use defaults for those classes and never coerce them.
    let n:Option<i64>=c.query_row("SELECT coalesce(octet_length(val),0) FROM config WHERE key=?1",[key],|r|r.get(0)).optional().map_err(sql_error)?;
    if n.is_some_and(|n|n>MAX_OBJECT_BYTES as i64) {return Err(too_large());}
    hash_query(c,state,"SELECT key,usn,mtime_secs,typeof(val),CASE WHEN octet_length(val)<=524288 THEN val END FROM config WHERE key=?1",key)?;
    Ok(())
}
fn bounded_count(c:&Connection,sql:&str,id:i64)->Result<i64> {
    let n:i64=c.query_row(&format!("SELECT count(*) FROM ({sql} LIMIT {})",MAX_COUNT_ROWS+1),[id],|r|r.get(0)).map_err(sql_error)?;
    if n>MAX_COUNT_ROWS as i64 {Err(too_large())}else{Ok(n)}
}
fn preset_usage(c:&Connection,work:&mut Work)->Result<BTreeMap<i64,i64>> {
    let mut usage=BTreeMap::new();
    let mut q=c.prepare("SELECT id,coalesce(octet_length(name),0)+coalesce(octet_length(common),0)+coalesce(octet_length(kind),0) FROM decks ORDER BY id LIMIT ?1").map_err(sql_error)?;
    let mut rows=q.query([MAX_COUNT_ROWS as i64+1]).map_err(sql_error)?;
    while let Some(r)=rows.next().map_err(sql_error)? {
        work.charge(usize::try_from(r.get::<_,i64>(1).map_err(sql_error)?).map_err(|_|too_large())?)?;
        if let Some(deck)=read::deck(c,r.get(0).map_err(sql_error)?)? {if let DeckKind::Normal(n)=&deck.kind.kind {*usage.entry(n.config_id).or_insert(0)+=1;}}
    }Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_values_preserve_decimal_precision_and_float_representation() {
        assert_eq!(retention_value(0.9).unwrap(),json!(0.9));
        for value in [0.0,1.0,-0.0,10.0,f32::MAX,f32::MIN_POSITIVE] {
            let result=retention_value(value).unwrap();
            assert!(result.is_f64());
            assert_eq!(result.to_string().parse::<f32>().unwrap().to_bits(),value.to_bits());
        }
        for value in [f32::NAN,f32::INFINITY,f32::NEG_INFINITY] {
            assert!(retention_value(value).is_err());
        }
    }
}
