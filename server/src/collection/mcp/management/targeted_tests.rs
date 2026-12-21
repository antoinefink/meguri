// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig},deck::{DeckCommon,DeckKindMessage,DeckKind,NormalDeck}};
use std::os::unix::fs::OpenOptionsExt;
struct Fixed;
impl WriteRuntime for Fixed {
    fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
    fn guid_random_u64(&self)->Result<u64> {Ok(7)}
    fn random_position(&self,_:u32)->Result<u32> {Ok(1)}
}
struct Auth(Context);
impl Authority for Auth {
    type Guard=();fn context(&self)->&Context {&self.0}
    fn admit(&self,_:bool)->Result<()> {Ok(())}fn recheck(&self,_:&())->Result<()> {Ok(())}
}
struct Fixture {dir:tempfile::TempDir,path:std::path::PathBuf,c:Connection,b:Backend,a:Auth}
impl Fixture {
    fn new(count:i64)->Self {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("source.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path,1_700_000_000,1).unwrap();
        let c=crate::collection::schema::open_mcp(&path,true).unwrap();c.pragma_update(None,"max_page_count",1_000_000).unwrap();
        c.execute("INSERT INTO notetypes VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO fields VALUES(1,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{Generated}}".into();
        c.execute("INSERT INTO templates VALUES(1,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
        for id in [1,2] {c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",rusqlite::params![id,format!("Generated {id}"),ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().as_ref()]).unwrap();}
        let tx=c.unchecked_transaction().unwrap();
        for id in 1..=count {
            tx.execute("INSERT INTO notes VALUES(?1,?2,1,0,0,' generated ',?2,'',0,0,'')",rusqlite::params![id,format!("generated{id}")]).unwrap();
            tx.execute("INSERT INTO cards VALUES(?1,?1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
        }
        tx.commit().unwrap();
        Self {dir,path,c,b:Backend::new([3;32]),a:Auth(Context {account:"generated".into(),publication:"1:0:generated".into()})}
    }
    fn binding(&self)->journal::Binding {journal::Binding {context:self.a.0.clone(),grant:"generated".into()}}
    fn preview(&mut self,name:&str,args:Value)->journal::Plan {
        let path=self.dir.path().join(format!("stage-{}.anki2",name));
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        let dependencies=targeted::stage(&mut self.c,&path,name,&args,Fixed.now_millis().unwrap()).unwrap();
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
        targeted::prepare(&self.b,&mut c,self.binding(),name.into(),args,dependencies,&Fixed).unwrap()
    }
}
#[test]
fn targeted_preview_ignores_120000_old_logs_and_over_16_mib_unrelated_content() {
    let mut f=Fixture::new(1);
    f.c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<120001) INSERT INTO revlog SELECT i,1,0,3,10,9,2500,0,1 FROM n;").unwrap();
    f.c.execute("INSERT INTO notes VALUES(999,'generated-large',1,0,0,'',?1,'',0,0,'')",["x".repeat(17*1024*1024)]).unwrap();
    let bytes:i64=f.c.query_row("SELECT page_count*page_size FROM pragma_page_count(),pragma_page_size()",[],|r|r.get(0)).unwrap();
    assert!(bytes>16*1024*1024);
    let before:(i64,i64)=f.c.query_row("SELECT (SELECT count(*) FROM revlog),(SELECT octet_length(flds) FROM notes WHERE id=999)",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    let plan=f.preview("set_card_state",json!({"search":{"search":"is:new"},"state":"suspend"}));
    assert!(plan.changes.iter().all(|c|matches!(c.layout.table.as_str(),"cards"|"col")));
    assert!(plan.changes.len()<=2);targeted::check_plan(&f.c,&plan).unwrap();
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
    let first=f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-replay").unwrap();
    let replay=f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-replay").unwrap();assert_eq!(first,replay);
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),-1);
    assert_eq!(before,f.c.query_row("SELECT (SELECT count(*) FROM revlog),(SELECT octet_length(flds) FROM notes WHERE id=999)",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap());
}
#[test]
fn same_count_swap_without_stamp_change_rejects_before_any_write() {
    let mut f=Fixture::new(3);f.c.execute_batch("UPDATE cards SET queue=-1 WHERE id=3").unwrap();
    let plan=f.preview("set_card_state",json!({"search":{"search":"is:new -is:suspended"},"state":"suspend"}));
    f.c.execute_batch("UPDATE cards SET queue=-1 WHERE id=1;UPDATE cards SET queue=0 WHERE id=3").unwrap();
    assert_eq!(targeted::check_plan(&f.c,&plan).unwrap_err().code,"conflict");
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
    assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-swap").unwrap_err().code,"conflict");
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}
#[test]
fn tagging_800_notes_deduplicates_siblings_and_900_due_changes_add_only_new_logs() {
    let mut f=Fixture::new(900);
    f.c.execute_batch("INSERT INTO cards SELECT id+10000,nid,did,1,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id<=800").unwrap();
    let plan=f.preview("manage_tags",json!({"search":{"search":"nid:1,2"},"mode":"apply","tags":["generated::selected"]}));
    assert_eq!(plan.result["selected_cards"],4);assert_eq!(plan.result["selected_targets"],2);
    let path=f.dir.path().join("tag800.anki2");std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
    let args=json!({"search":{"search":"prop:lapses=0 -nid:801,802,803,804,805,806,807,808,809,810,811,812,813,814,815,816,817,818,819,820,821,822,823,824,825,826,827,828,829,830,831,832,833,834,835,836,837,838,839,840,841,842,843,844,845,846,847,848,849,850,851,852,853,854,855,856,857,858,859,860,861,862,863,864,865,866,867,868,869,870,871,872,873,874,875,876,877,878,879,880,881,882,883,884,885,886,887,888,889,890,891,892,893,894,895,896,897,898,899,900"},"mode":"apply","tags":["generated::selected"]});
    let deps=targeted::stage(&mut f.c,&path,"manage_tags",&args,Fixed.now_millis().unwrap()).unwrap();let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
    let tags=targeted::prepare(&f.b,&mut c,f.binding(),"manage_tags".into(),args,deps,&Fixed).unwrap();assert_eq!(tags.result["selected_targets"],800);
    // Exclude siblings from the due search; every selected card adds one manual log.
    f.c.execute_batch("UPDATE cards SET queue=-1 WHERE id>10000").unwrap();
    let now=Fixed.now_millis().unwrap();
    for id in [now,now+900] {
        f.c.execute("INSERT INTO revlog VALUES(?1,1,0,3,7,7,2500,100,1)",[id]).unwrap();
    }
    let due=f.preview("set_due_date",json!({"search":{"search":"deck:\"Generated 1\" -is:suspended","numeric_fields":[]},"days":"1-30","spread":true}));
    assert_eq!(due.result["selected_cards"],900); // exceeds the old 100-card cap
    assert_eq!(due.result["review_log_rows"],900);
    assert_eq!(due.changes.iter().filter(|c|c.layout.table=="revlog").count(),900);
    assert!(due.changes.iter().filter(|c|c.layout.table=="revlog").all(|c|c.before.is_none()));
    let today=due.result["day"]["today"].as_i64().unwrap();
    for change in due.changes.iter().filter(|ch|ch.layout.table=="cards") {
        let after=change.after.as_ref().unwrap();
        let value=|name:&str|match &after[change.layout.columns.iter().position(|n|n==name).unwrap()] {
            images::Atom::Integer(n)=>*n,_=>panic!("integer card column"),
        };
        assert_eq!(value("due"),today+1+(value("id")-1)%30,"spread continues across chunk boundaries");
    }
    let logs=due.changes.iter().filter(|ch|ch.layout.table=="revlog").map(|ch|match ch.after.as_ref().unwrap().first().unwrap() {
        images::Atom::Integer(id)=>*id,_=>panic!("integer review identity"),
    }).collect::<BTreeSet<_>>();
    assert_eq!(logs,(now+901..=now+1800).collect());
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&due).unwrap();
    let receipt=f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-due-chunks").unwrap();
    assert_eq!(receipt["effects"],due.result);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),902);
    let distribution=f.c.prepare("SELECT due,count(*) FROM cards WHERE id<=900 GROUP BY due ORDER BY due").unwrap()
        .query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(distribution,(1..=30).map(|day|(today+day,30)).collect::<Vec<_>>());
    assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-due-chunks").unwrap(),receipt);

}
#[test]
fn atomic_plan_rolls_back_all_actions_and_binds_each_search() {
    let mut f=Fixture::new(4);
    let plan=f.preview("atomic_plan",json!({"actions":[
        {"action":"move_cards","arguments":{"search":{"search":"is:new"},"deck_id":"2"}},
        {"action":"set_card_state","arguments":{"search":{"search":"deck:\"Generated 2\""},"state":"suspend"}}
    ]}));
    assert_eq!(plan.result["actions"][0]["effects"]["selected_cards"],4);assert_eq!(plan.result["actions"][1]["effects"]["selected_cards"],4);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=1 AND queue=0",[],|r|r.get::<_,i64>(0)).unwrap(),4);
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
    f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-atomic").unwrap();
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=2 AND queue=-1",[],|r|r.get::<_,i64>(0)).unwrap(),4);
}

#[test]
fn atomic_plan_rechecks_later_search_membership_before_the_first_effect() {
    let mut f=Fixture::new(4);
    f.c.execute_batch("UPDATE notes SET flds=CAST(id AS TEXT)").unwrap();
    let plan=f.preview("atomic_plan",json!({"actions":[
        {"action":"move_cards","arguments":{"search":{"search":"is:new"},"deck_id":"2"}},
        {"action":"set_card_state","arguments":{"search":{"search":"deck:\"Generated 2\"","numeric_fields":[{"field":"Generated","operator":"<=","value":2}]},"state":"suspend"}}
    ]}));
    assert_eq!(plan.result["actions"][1]["effects"]["selected_cards"],2);
    f.c.execute_batch("UPDATE notes SET flds=CASE id WHEN 2 THEN '3' ELSE '2' END WHERE id IN (2,3)").unwrap();
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
    assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-atomic-stale").unwrap_err().code,"conflict");
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=1 AND queue=0",[],|r|r.get::<_,i64>(0)).unwrap(),4);
}

#[test]
fn targeted_expiry_refuses_apply_and_flag_undo_preserves_unrelated_rows() {
    let mut f=Fixture::new(1);
    let mut plan=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":3}));
    let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();
    plan.expires=crate::accounts::now();let id=j.insert_plan(&plan).unwrap();
    assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-expired").unwrap_err().code,"conflict");
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    plan.expires=crate::accounts::now()+PLAN_SECONDS;let id=j.insert_plan(&plan).unwrap();
    f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-flag-undo").unwrap();
    f.c.execute_batch("INSERT INTO notes VALUES(999,'generated-unrelated',1,0,0,'','unrelated','',0,0,'opaque')").unwrap();
    assert!(targeted::check_undo(&f.c,&plan).unwrap());
    let binding=f.binding();
    let undo=super::prepare(&f.b,&mut f.c,binding,"undo_operation".into(),json!({}),Some(plan.changes.clone()),&Fixed).unwrap();
    let id=j.insert_plan(&undo).unwrap();
    f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-compensating-undo").unwrap();
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.c.query_row("SELECT flds,data FROM notes WHERE id=999",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),("unrelated".into(),"opaque".into()));
}

mod template_selection {
    use super::*;

    fn untouched(c:&Connection)->Vec<Vec<rusqlite::types::Value>> {
        let mut q=c.prepare("SELECT * FROM cards WHERE ord!=1 OR nid>250 ORDER BY id").unwrap();
        let columns=q.column_count();
        q.query_map([],|r|(0..columns).map(|i|r.get(i)).collect()).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn generated_250_tagged_exercise_cards_suspend_through_targeted_preview_and_apply_without_siblings() {
        let mut f=Fixture::new(253);
        f.c.execute_batch("INSERT INTO templates SELECT ntid,1,'Exercise',mtime_secs,usn,config FROM templates WHERE ord=0;
            INSERT INTO templates SELECT ntid,2,'Exercises',mtime_secs,usn,config FROM templates WHERE ord=0;
            UPDATE notes SET tags=' generated::exercise::selected ' WHERE id<=250;
            INSERT INTO cards SELECT id+10000,nid,did,1,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards;
            INSERT INTO cards SELECT id+20000,nid,did,2,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id<=250;
            UPDATE cards SET did=2,odid=1,odue=due,due=-100000 WHERE (ord=1 AND nid%3=0) OR (ord=0 AND nid%5=0);").unwrap();
        let mut filtered=meguri_model::proto::deck::FilteredDeck::default();filtered.reschedule=true;
        f.c.execute("UPDATE decks SET kind=?1 WHERE id=2",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(filtered))).to_bytes().into_owned()]).unwrap();
        let args=json!({"search":{"search":"tag:generated::exercise::selected card:Exercise"},"state":"suspend"});
        let expected=(10001..=10250).collect::<Vec<i64>>();
        let selected=super::super::super::card_search::selection(&f.c,&args["search"],Fixed.now_millis().unwrap()/1000).unwrap();
        assert_eq!(selected,expected);
        let before=untouched(&f.c);
        let plan=f.preview("set_card_state",args);
        assert_eq!(plan.result["selected_cards"],250);assert_eq!(plan.result["selected_targets"],250);
        assert_eq!(plan.result["selection_digest"],tokens::shape(&expected).unwrap());
        let changed=plan.changes.iter().filter(|ch|ch.layout.table=="cards").map(|ch|match ch.key.first() {
            Some(images::Atom::Integer(id))=>*id,_=>panic!("integer card key"),
        }).collect::<BTreeSet<_>>();
        assert_eq!(changed,expected.iter().copied().collect());
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE queue=-1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        targeted::check_plan(&f.c,&plan).unwrap();
        let j=journal::Journal::open(&f.dir.path().join("template-journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
        let receipt=f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-250-template-suspend").unwrap();
        assert_eq!(receipt["effects"],plan.result);
        assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-250-template-suspend").unwrap(),receipt);
        let suspended=f.c.prepare("SELECT id FROM cards WHERE queue=-1 ORDER BY id").unwrap()
            .query_map([],|r|r.get::<_,i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(suspended,expected);assert_eq!(untouched(&f.c),before);
    }

    #[test]
    fn template_ordinal_swap_with_equal_count_rejects_apply_before_effects() {
        let mut f=Fixture::new(1);
        f.c.execute_batch("UPDATE notes SET tags=' generated::exercise::selected ';
            INSERT INTO templates SELECT ntid,1,'Exercise',mtime_secs,usn,config FROM templates WHERE ord=0;
            INSERT INTO cards SELECT 2,nid,did,1,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards;").unwrap();
        let plan=f.preview("set_card_state",json!({"search":{"search":"tag:generated::exercise::selected card:Exercise"},"state":"suspend"}));
        assert_eq!(plan.result["selected_cards"],1);
        f.c.execute_batch("UPDATE cards SET ord=CASE ord WHEN 0 THEN 1 ELSE 0 END;").unwrap();
        assert_eq!(targeted::check_plan(&f.c,&plan).unwrap_err().code,"conflict");
        let j=journal::Journal::open(&f.dir.path().join("template-journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
        assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-template-swap").unwrap_err().code,"conflict");
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE queue=-1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }

    #[test]
    fn template_search_does_not_expand_filtered_deck_persistence_contract() {
        for search in ["card:Exercise","card:1",r#""card:Exercise""#,"-card:Exercise","(cid:1 OR card:Exercise)"] {
            let mut f=Fixture::new(1);
            let args=json!({"mode":"create","name":"Generated Filtered","search":search,"order":2});
            let path=f.dir.path().join("filtered-template.anki2");
            std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
            let dependencies=targeted::stage(&mut f.c,&path,"manage_filtered_deck",&args,Fixed.now_millis().unwrap()).unwrap();
            let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
            let error=targeted::prepare(&f.b,&mut c,f.binding(),"manage_filtered_deck".into(),args,dependencies,&Fixed).err().unwrap();
            assert_eq!(error.code,"invalid_input","{search}");
            assert_eq!(f.c.query_row("SELECT count(*) FROM decks",[],|r|r.get::<_,i64>(0)).unwrap(),2);
            assert_eq!(f.c.query_row("SELECT queue FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
    }
}
