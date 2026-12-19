// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig},deck::{DeckCommon,DeckKindMessage,DeckKind,NormalDeck}};
use std::os::unix::fs::OpenOptionsExt;

const NOW:i64=1_800_000_000_000;
struct Clock(i64);
impl WriteRuntime for Clock {
    fn now_millis(&self)->Result<i64> {Ok(self.0)}
    fn guid_random_u64(&self)->Result<u64> {Ok(7)}
    fn random_position(&self,_:u32)->Result<u32> {Ok(1)}
}
struct Auth(Context);
impl Authority for Auth {
    type Guard=();
    fn context(&self)->&Context {&self.0}
    fn admit(&self,_:bool)->Result<()> {Ok(())}
    fn recheck(&self,_:&())->Result<()> {Ok(())}
}
struct Fixture {dir:tempfile::TempDir,path:std::path::PathBuf,c:Connection,b:Backend,a:Auth}
impl Fixture {
    fn file(&self,name:&str)->std::path::PathBuf {
        let path=self.dir.path().join(name);
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();path
    }
    fn new(count:i64)->Self {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("source.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path,1_700_000_000,1).unwrap();
        let c=crate::collection::schema::open_mcp(&path,true).unwrap();
        c.execute("INSERT INTO notetypes VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO fields VALUES(1,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{Generated}}".into();
        c.execute("INSERT INTO templates VALUES(1,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
        for id in [1,2] {c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",rusqlite::params![id,format!("Generated {id}"),ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().as_ref()]).unwrap();}
        for id in 1..=count {
            c.execute("INSERT INTO notes VALUES(?1,?2,1,0,0,' generated ',?2,'',0,0,'')",rusqlite::params![id,format!("generated{id}")]).unwrap();
            c.execute("INSERT INTO cards VALUES(?1,?1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
        }
        Self {dir,path,c,b:Backend::new([3;32]),a:Auth(Context {account:"generated".into(),publication:"1:0:generated".into()})}
    }
    fn binding(&self)->journal::Binding {journal::Binding {context:self.a.0.clone(),grant:"generated".into()}}
    fn preview(&mut self,name:&str,args:Value)->journal::Plan {
        let path=self.file(&format!("{name}.anki2"));
        let dependencies=stage(&mut self.c,&path,name,&args,NOW).unwrap();
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
        prepare(&self.b,&mut c,self.binding(),name.into(),args,dependencies,&Clock(NOW+86_400_000)).unwrap()
    }
    fn commit(&self,plan:&journal::Plan,request:&str)->Value {
        let j=journal::Journal::open(&self.dir.path().join("journal.sqlite")).unwrap();let id=j.insert_plan(plan).unwrap();
        let first=self.b.apply_management(&self.path,&self.a,&j,&self.binding(),&id,request).unwrap();
        let replay=self.b.apply_management(&self.path,&self.a,&j,&self.binding(),&id,request).unwrap();
        assert_eq!(first,replay);assert_eq!(first["effects"],plan.result);first
    }
}

#[test]
fn selected_and_atomic_due_keep_exact_losses_day_and_full_replay_equivalence() {
    for atomic in [false,true] {
        let mut f=Fixture::new(91);
        f.c.execute_batch("UPDATE cards SET queue=-1 WHERE id%2=0;").unwrap();
        let due=json!({"search":{"search":"is:new"},"days":"1-3","spread":true});
        let plan=if atomic {f.preview("atomic_plan",json!({"actions":[{"action":"set_due_date","arguments":due}]}))}
            else {f.preview("set_due_date",due)};
        let result=if atomic {&plan.result["actions"][0]["effects"]}else{&plan.result};
        assert_eq!(plan.tape.now,NOW);
        assert_eq!(result["counts"]["converted_to_review"],91);
        assert_eq!(result["counts"]["reactivated_cards"],45);
        assert_eq!(result["losses"]["total"],91);
        assert_eq!(result["losses"]["totals"]["replaced_scheduling"],91);
        assert_eq!(result["losses"]["sample"].as_array().unwrap().len(),20);
        assert!(result["day"]["today"].is_u64());assert!(result["day"]["next_day_at"].is_i64());
        if atomic {assert_eq!(plan.result["losses"][0]["losses"],result["losses"]);}
        assert!(serde_json::to_vec(&plan.result).unwrap().len()<32*1024);
        f.commit(&plan,"generated-loss-replay");
    }
}

#[test]
fn due_search_and_preparation_share_the_original_selection_clock() {
    let mut f=Fixture::new(2);
    let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();
    f.c.execute("UPDATE cards SET type=2,queue=2,due=?1 WHERE id=1",[i64::from(timing.today)]).unwrap();
    f.c.execute("UPDATE cards SET type=2,queue=2,due=?1 WHERE id=2",[i64::from(timing.today)+1]).unwrap();
    let plan=f.preview("set_card_state",json!({"search":{"search":"is:due"},"state":"suspend"}));
    assert_eq!(plan.result["selected_cards"],1);assert_eq!(plan.tape.now,NOW);
    f.commit(&plan,"generated-clock-replay");
}

#[test]
fn scoped_undo_ignores_large_unrelated_rows_but_rechecks_targets_and_dependencies() {
    let mut f=Fixture::new(2);
    let original=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":3}));
    f.commit(&original,"generated-original");
    f.c.execute_batch("UPDATE cards SET flags=5 WHERE id=2; UPDATE col SET mod=mod+10;").unwrap();
    f.c.execute("INSERT INTO notes VALUES(999,'generated-large',1,0,0,'',?1,'',0,0,'')",["x".repeat(17*1024*1024)]).unwrap();
    f.c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<120001) INSERT INTO revlog SELECT i,2,0,3,10,9,2500,0,1 FROM n;").unwrap();
    let path=f.file("undo.anki2");
    let dependencies=stage_undo(&mut f.c,&path,&original).unwrap();
    let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE id=999",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let undo=prepare_undo(&f.b,&mut c,f.binding(),json!({"operation_id":"generated"}),original.clone(),dependencies,&Clock(NOW+1000)).unwrap();
    check_plan(&f.c,&undo).unwrap();
    f.c.execute_batch("UPDATE cards SET flags=6 WHERE id=1;").unwrap();
    assert_eq!(check_plan(&f.c,&undo).unwrap_err().code,"conflict");
    f.c.execute_batch("UPDATE cards SET flags=3 WHERE id=1; UPDATE decks SET mtime_secs=mtime_secs+1 WHERE id=1;").unwrap();
    assert_eq!(check_plan(&f.c,&undo).unwrap_err().code,"conflict");
    f.c.execute_batch("UPDATE decks SET mtime_secs=mtime_secs-1 WHERE id=1;").unwrap();
    f.commit(&undo,"generated-undo-replay");
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),5);
}

#[test]
fn tag_removal_even_in_nested_atomic_never_enters_partial_staging() {
    let mut f=Fixture::new(1);
    let remove=json!({"search":{"search":"is:new"},"mode":"remove","tags":["generated"]});
    for (index,(action,args)) in [("manage_tags",remove.clone()),("atomic_plan",json!({"actions":[{"action":"atomic_plan","arguments":{"actions":[{"action":"manage_tags","arguments":remove}]}}]}))].into_iter().enumerate() {
        assert!(mandatory_backup(action,&args));
        let path=f.file(&format!("refused-{index}.anki2"));
        assert_eq!(stage(&mut f.c,&path,action,&args,NOW).unwrap_err().code,"unsupported_collection");
        assert_eq!(std::fs::metadata(path).unwrap().len(),0);
    }
}

#[test]
fn filtered_staging_copies_no_history_except_candidate_order_zero_maxima() {
    for order in [0,2] {
        let mut f=Fixture::new(3);
        f.c.execute_batch("UPDATE cards SET type=2,queue=2 WHERE id<=2; UPDATE cards SET queue=-1 WHERE id=3;
            INSERT INTO revlog VALUES(1,1,0,3,10,9,2500,0,1),(2,1,0,3,10,9,2500,0,1),(3,2,0,3,10,9,2500,0,1);
            WITH RECURSIVE n(i) AS (SELECT 4 UNION ALL SELECT i+1 FROM n WHERE i<120001) INSERT INTO revlog SELECT i,3,0,3,10,9,2500,0,1 FROM n;").unwrap();
        let path=f.file("filtered.anki2");let args=json!({"mode":"create","name":"Generated Filtered","search":"is:review","limit":2,"order":order});
        let dependencies=stage(&mut f.c,&path,"manage_filtered_deck",&args,NOW).unwrap();
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
        let ids=c.prepare("SELECT id FROM revlog ORDER BY id").unwrap().query_map([],|r|r.get::<_,i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(ids,if order==0 {vec![2,3]}else{vec![]});
        let plan=prepare(&f.b,&mut c,f.binding(),"manage_filtered_deck".into(),args,dependencies,&Clock(NOW)).unwrap();
        check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-filtered-replay");
        // Rebuild must recover the stored order/search, with no supplied definition.
        let rebuild=f.preview("manage_filtered_deck",json!({"mode":"rebuild","deck_id":plan.result["readback"]["decks"][0]["deck_id"]}));
        check_plan(&f.c,&rebuild).unwrap();
    }
}

#[test]
fn empty_due_search_still_reports_day_and_zero_losses() {
    let mut f=Fixture::new(1);
    let plan=f.preview("set_due_date",json!({"search":{"search":"cid:999"},"days":"1"}));
    assert_eq!(plan.result["selected_cards"],0);assert_eq!(plan.result["losses"]["total"],0);
    assert_eq!(plan.result["counts"]["converted_to_review"],0);
    assert_eq!(plan.result["counts"]["reactivated_cards"],0);
    assert!(plan.result["day"]["today"].is_u64());assert!(plan.changes.is_empty());
    f.commit(&plan,"generated-empty-replay");
}

#[test]
fn bounded_filtered_projection_refuses_instead_of_truncating_sources() {
    let mut f=Fixture::new(1);
    f.c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i+1 FROM n WHERE i<50001) INSERT INTO cards SELECT i,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}' FROM n;").unwrap();
    let path=f.file("too-many.anki2");
    let e=stage(&mut f.c,&path,"manage_filtered_deck",&json!({"mode":"create","name":"Generated Filtered","search":"is:new","order":2}),NOW).unwrap_err();
    assert_eq!(e.mcp_size,Some((50_001,50_000,"rows")));
    assert_eq!(std::fs::metadata(path).unwrap().len(),0);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),50_001);
}
