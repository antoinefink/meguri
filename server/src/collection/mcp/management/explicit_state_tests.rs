// SPDX-License-Identifier: MIT
//! Integration coverage across selection, targeted staging and journal replay.
use super::*;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig},deck::{DeckCommon,DeckKindMessage,DeckKind,NormalDeck}};
use std::os::unix::fs::OpenOptionsExt;

struct Fixed;
impl WriteRuntime for Fixed {
    fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
    fn guid_random_u64(&self)->Result<u64> {panic!("state actions allocate no identity")}
    fn random_position(&self,_:u32)->Result<u32> {panic!("state actions allocate no position")}
}
struct Auth(Context);
impl Authority for Auth {
    type Guard=();
    fn context(&self)->&Context {&self.0}
    fn admit(&self,_:bool)->Result<()> {Ok(())}
    fn recheck(&self,_:&())->Result<()> {Ok(())}
}
struct Fixture {dir:tempfile::TempDir,path:std::path::PathBuf,c:Connection,b:Backend,a:Auth,stages:usize}
fn snapshot(c:&Connection)->String {tokens::shape(&images::capture(c).unwrap()).unwrap()}
fn ids(count:i64)->Vec<String> {(1..=count).map(|id|id.to_string()).collect()}
fn arguments(count:i64,state:&str)->Value {json!({"card_ids":ids(count),"state":state})}
impl Fixture {
    fn new(count:i64)->Self {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("source.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path,1_700_000_000,1).unwrap();
        let c=crate::collection::schema::open_mcp(&path,true).unwrap();
        c.execute("INSERT INTO notetypes VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO fields VALUES(1,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{Generated}}".into();
        c.execute("INSERT INTO templates VALUES(1,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)",rusqlite::params![ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().as_ref()]).unwrap();
        let tx=c.unchecked_transaction().unwrap();
        for id in 1..=count {
            tx.execute("INSERT INTO notes VALUES(?1,?2,1,0,0,'',?2,'',0,0,'')",rusqlite::params![id,format!("generated{id}")]).unwrap();
            tx.execute("INSERT INTO cards VALUES(?1,?1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
        }
        tx.commit().unwrap();
        Self {dir,path,c,b:Backend::new([41;32]),a:Auth(Context {account:"generated-state".into(),publication:"1:0:generated-state".into()}),stages:0}
    }
    fn binding(&self)->journal::Binding {journal::Binding {context:self.a.0.clone(),grant:"generated-state".into()}}
    fn large_card_data(&self)->String {
        let data=json!({"cd":"x".repeat(65_527)}).to_string();
        assert_eq!(data.len(),65_536);
        // Nine valid payloads exceed the discarded chunk's readback budget,
        // while their before/after images stay inside the journal budget.
        self.c.execute("UPDATE cards SET data=?1 WHERE id<=9",[&data]).unwrap();
        data
    }
    fn preview(&mut self,name:&str,args:Value)->Result<journal::Plan> {
        self.stages+=1;
        let path=self.dir.path().join(format!("stage-{}.anki2",self.stages));
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        let before=snapshot(&self.c);
        let dependencies=targeted::stage(&mut self.c,&path,name,&args,Fixed.now_millis()?)?;
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();let staged=snapshot(&c);
        let plan=targeted::prepare(&self.b,&mut c,self.binding(),name.into(),args,dependencies,&Fixed);
        assert_eq!(snapshot(&c),staged,"preview rolls back the staged collection, including failures");
        assert_eq!(snapshot(&self.c),before,"preview never writes to the source");
        plan
    }
    fn apply_replay(&self,plan:&journal::Plan) {
        let j=journal::Journal::open(&self.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(plan).unwrap();
        let first=self.b.apply_management(&self.path,&self.a,&j,&self.binding(),&id,"generated-state-replay").unwrap();
        assert_eq!(first["effects"],plan.result);
        let after=snapshot(&self.c);
        assert_eq!(self.b.apply_management(&self.path,&self.a,&j,&self.binding(),&id,"generated-state-replay").unwrap(),first);
        assert_eq!(snapshot(&self.c),after);
    }
}

#[test]
fn large_explicit_state_matches_search_summary_and_replays_at_the_limit() {
    for count in [101,1000] {
        let mut f=Fixture::new(count);
        f.c.execute("UPDATE cards SET queue=-1 WHERE id=?1",[count]).unwrap();
        let args=arguments(count,"suspend");
        let plan=f.preview("set_card_state",args.clone()).unwrap();
        let search=f.preview("set_card_state",json!({"search":{"search":"deck:Generated"},"state":"suspend"})).unwrap();
        assert_eq!(plan.result,search.result);
        assert_eq!(plan.arguments,args);
        assert_eq!(plan.result["changed"],count-1);assert_eq!(plan.result["unchanged"],1);
        assert_eq!(plan.result["selected_cards"],count);assert_eq!(plan.result["selected_targets"],count);
        assert_eq!(plan.result["counts"]["cards_updated"],count-1);
        assert_eq!(plan.result["sample"],json!(ids(20)));
        assert_eq!(plan.result["readback"],json!({}));assert_eq!(plan.result["readback_sample_only"],true);
        assert_eq!(plan.result["selection_revision"],targeted::selection_revision(&f.c,"set_card_state",&args,Fixed.now_millis().unwrap(),&(1..=count).collect::<Vec<_>>()).unwrap());
        targeted::check_plan(&f.c,&plan).unwrap();
        f.apply_replay(&plan);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE queue=-1",[],|r|r.get::<_,i64>(0)).unwrap(),count);
    }
}

#[test]
fn selected_state_large_data_uses_one_stamp_and_replays_with_one_stamp_remaining() {
    for search in [false,true] {
        let mut f=Fixture::new(121);let data=f.large_card_data();let now=Fixed.now_millis().unwrap();
        let usn=i32::MAX-1;
        f.c.execute("UPDATE col SET usn=?1,mod=?2",rusqlite::params![usn,now]).unwrap();
        let args=if search {json!({"search":{"search":"deck:Generated"},"state":"suspend"})}else{arguments(121,"suspend")};
        let plan=f.preview("set_card_state",args).unwrap();
        assert_eq!(plan.result["changed"],121);assert_eq!(plan.result["unchanged"],0);
        assert_eq!(plan.result["counts"]["cards_updated"],121);
        assert_eq!(plan.result["readback"],json!({}));assert_eq!(plan.result["losses"]["total"],0);
        targeted::check_plan(&f.c,&plan).unwrap();f.apply_replay(&plan);
        assert_eq!(f.c.query_row("SELECT usn,mod FROM col WHERE id=1",[],|r|Ok((r.get::<_,i32>(0)?,r.get::<_,i64>(1)?))).unwrap(),(usn+1,now+1));
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE queue=-1 AND usn=?1 AND mod=?2",rusqlite::params![usn,now/1000],|r|r.get::<_,i64>(0)).unwrap(),121);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE id<=9 AND data=?1",[&data],|r|r.get::<_,i64>(0)).unwrap(),9);
    }
}

#[test]
fn selected_state_large_data_noop_uses_no_stamps_and_replays_when_exhausted() {
    for search in [false,true] {
        let mut f=Fixture::new(121);f.large_card_data();
        f.c.execute_batch("UPDATE cards SET queue=-1; UPDATE col SET usn=2147483647,mod=9223372036854775807").unwrap();
        let before=snapshot(&f.c);
        let args=if search {json!({"search":{"search":"deck:Generated"},"state":"suspend"})}else{arguments(121,"suspend")};
        let plan=f.preview("set_card_state",args).unwrap();
        assert_eq!(plan.result["changed"],0);assert_eq!(plan.result["unchanged"],121);
        assert_eq!(plan.result["counts"]["cards_updated"],0);
        assert!(plan.changes.is_empty());assert_eq!(plan.expected_revision,plan.post_revision);
        targeted::check_plan(&f.c,&plan).unwrap();f.apply_replay(&plan);
        assert_eq!(snapshot(&f.c),before);
    }
}

#[test]
fn explicit_atomic_state_binds_intermediate_revision_and_replays() {
    let mut f=Fixture::new(121);
    let usn=f.c.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get::<_,i32>(0)).unwrap();
    let plan=f.preview("atomic_plan",json!({"actions":[
        {"action":"set_card_state","arguments":arguments(121,"suspend")},
        {"action":"set_card_state","arguments":arguments(121,"unbury")}
    ]})).unwrap();
    assert_eq!(plan.result["changed"],242);
    let actions=plan.result["actions"].as_array().unwrap();
    for action in actions {assert_eq!(action["effects"]["selected_cards"],121);assert_eq!(action["effects"]["changed"],121);}
    assert_ne!(actions[0]["effects"]["selection_revision"],actions[1]["effects"]["selection_revision"]);
    targeted::check_plan(&f.c,&plan).unwrap();f.apply_replay(&plan);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE queue=0",[],|r|r.get::<_,i64>(0)).unwrap(),121);
    assert_eq!(f.c.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get::<_,i32>(0)).unwrap(),usn+2);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE usn=?1",[usn+1],|r|r.get::<_,i64>(0)).unwrap(),121);
}

#[test]
fn small_explicit_state_keeps_complete_original_results_for_every_state() {
    for count in [1,100] {
        let mut f=Fixture::new(count);
        f.c.execute_batch("UPDATE cards SET queue=CASE WHEN id%2=0 THEN -1 ELSE -3 END").unwrap();
        for state in ["suspend","unsuspend","bury","unbury"] {
            let args=arguments(count,state);
            let original=super::super::prepare_using(&f.b,&f.c,f.binding(),"set_card_state".into(),args.clone(),None,&Fixed,
                |b,c,ctx,name,args,r|super::super::super::organization::execute(b,c,ctx,name,args,r)).unwrap();
            let plan=f.preview("set_card_state",args).unwrap();
            assert_eq!(plan.result,original.result);
            assert_eq!(plan.result["results"].as_array().unwrap().len(),count as usize);
            assert_eq!(plan.result["readback"]["cards"].as_array().unwrap().len(),count as usize);
            assert!(plan.result.get("selection_revision").is_none());
            assert_eq!(tokens::shape(&plan.changes).unwrap(),tokens::shape(&original.changes).unwrap());
        }
    }
}

#[test]
fn explicit_state_rejects_1001_duplicates_aliases_and_invalid_ids_across_chunks() {
    let mut f=Fixture::new(1001);let before=snapshot(&f.c);
    let mut cases=vec![arguments(1001,"suspend")];
    for bad in ["1","01","0","9223372036854775808","invalid"] {
        let mut args=arguments(121,"suspend");args["card_ids"][120]=json!(bad);cases.push(args);
    }
    for args in cases {
        for atomic in [false,true] {
            let (name,args)=if atomic {("atomic_plan",json!({"actions":[
                {"action":"set_card_state","arguments":arguments(1,"bury")},
                {"action":"set_card_state","arguments":args}
            ]}))}else{("set_card_state",args.clone())};
            assert_eq!(f.preview(name,args).err().unwrap().code,"invalid_input");
            assert_eq!(snapshot(&f.c),before);
        }
    }
    for name in ["move_cards","set_card_flags","forget_cards","set_due_date"] {
        assert_eq!(super::super::domain(name).unwrap().2["properties"]["card_ids"]["maxItems"],100);
    }
}

#[test]
fn late_missing_or_invalid_card_rolls_back_all_chunks_and_prior_atomic_actions() {
    for malformed in [false,true] {
        let mut f=Fixture::new(121);
        if malformed {f.c.execute_batch("UPDATE cards SET queue=9 WHERE id=121").unwrap();}
        else {f.c.execute_batch("DELETE FROM cards WHERE id=121").unwrap();}
        let before=snapshot(&f.c);
        for atomic in [false,true] {
            let args=arguments(121,"suspend");
            let (name,args)=if atomic {("atomic_plan",json!({"actions":[
                {"action":"set_card_state","arguments":arguments(1,"bury")},
                {"action":"set_card_state","arguments":args}
            ]}))}else{("set_card_state",args)};
            assert_eq!(f.preview(name,args).err().unwrap().code,if malformed {"unsupported_collection"}else{"not_found"});
            assert_eq!(snapshot(&f.c),before);
        }
    }
}

#[test]
fn explicit_state_late_target_drift_conflicts_before_any_apply_effect() {
    for atomic in [false,true] {
        let mut f=Fixture::new(121);let args=arguments(121,"suspend");
        let (name,args)=if atomic {("atomic_plan",json!({"actions":[
            {"action":"set_card_state","arguments":arguments(1,"bury")},
            {"action":"set_card_state","arguments":args}
        ]}))}else{("set_card_state",args)};
        let plan=f.preview(name,args).unwrap();
        f.c.execute_batch("UPDATE cards SET due=99 WHERE id=121").unwrap();let before=snapshot(&f.c);
        assert_eq!(targeted::check_plan(&f.c,&plan).unwrap_err().code,"conflict");
        let j=journal::Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();
        assert_eq!(f.b.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-state-drift").unwrap_err().code,"conflict");
        assert_eq!(snapshot(&f.c),before);
    }
}
