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
fn single_tag_preview_and_live_replay_ignore_unrelated_large_registry_tags() {
    for (tag,expected) in [("selected","selected"),("tree::leaf","Tree::leaf")] {
        let mut f=Fixture::new(1);
        let unrelated=format!("z{}","x".repeat(2048));
        f.c.execute("INSERT INTO tags VALUES(?1,0,0,NULL)",[&unrelated]).unwrap();
        if tag=="tree::leaf" {f.c.execute_batch("INSERT INTO tags VALUES('Tree',0,0,NULL),('TREE::Registered',0,0,NULL);").unwrap();}
        let plan=f.preview("manage_tags",json!({"search":{"search":"nid:1"},"mode":"apply","tags":[tag]}));
        check_plan(&f.c,&plan).unwrap();
        assert!(!undo_eligible(&plan)); // New registry rows remain ineligible.
        f.commit(&plan,"generated-single-tag-replay");
        assert_eq!(f.c.query_row("SELECT tags FROM notes WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),format!(" generated {expected} "));
        assert_eq!(f.c.query_row("SELECT octet_length(tag) FROM tags WHERE tag=?1",[&unrelated],|r|r.get::<_,i64>(0)).unwrap(),unrelated.len() as i64);
    }
}

#[test]
fn matching_large_tag_witness_reports_measured_bytes_before_materializing() {
    let mut f=Fixture::new(1);
    let descendant=format!("Selected::{}","é".repeat(600));
    f.c.execute("INSERT INTO tags VALUES(?1,0,0,NULL)",[&descendant]).unwrap();
    let path=f.file("large-tag.anki2");
    let e=stage(&mut f.c,&path,"manage_tags",&json!({"search":{"search":"nid:1"},"mode":"apply","tags":["selected"]}),NOW).unwrap_err();
    assert_eq!(e.mcp_size,Some((descendant.len() as u64,1024,"bytes")));
    assert_eq!(std::fs::metadata(path).unwrap().len(),0);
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
    f.c.execute_batch("ALTER TABLE config ADD COLUMN __mg_stale BLOB;").unwrap();
    assert_eq!(check_plan(&f.c,&undo).unwrap_err().code,"conflict");
    f.c.execute_batch("ALTER TABLE config DROP COLUMN __mg_stale;").unwrap();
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

fn save_generated_filtered(c:&Connection,terms:Vec<meguri_model::proto::deck::SearchTerm>) {
    let mut definition=meguri_model::proto::deck::FilteredDeck::default();
    definition.reschedule=true;definition.search_terms=terms;
    c.execute("UPDATE decks SET kind=?1 WHERE id=2",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(definition))).to_bytes().as_ref()]).unwrap();
}
fn generated_members(c:&Connection)->Vec<i64> {
    c.prepare("SELECT id FROM cards WHERE did=2 ORDER BY id").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn saved_browse_history_searches_rebuild_with_combination_negation_and_odd_ease() {
    for (search,expected) in [
        ("rated:7:1",vec![1,2]),
        ("\"rated:7:1\"",vec![1,2]),
        ("-rated:7:1",vec![3,4,5,6]),
        ("-\"rated:7:1\"",vec![3,4,5,6]),
        ("(rated:7:1 or rated:1:3) -rated:1:1",vec![1,2,3]),
        ("rated:0",vec![3,5]),
        ("rated:4294967295:1",vec![1,2]),
    ] {
        let mut f=Fixture::new(7);
        let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();
        let cutoff=(timing.next-7*86400)*1000;let today=(timing.next-86400)*1000;
        f.c.execute_batch("UPDATE cards SET type=2,queue=2; UPDATE cards SET queue=-1 WHERE id=7;").unwrap();
        for (id,card,ease) in [(cutoff,1,1),(today-1,2,1),(today,3,3),(today+1,4,0),(today+2,5,5),(today+3,6,-1),(timing.next*1000+1,7,1)] {
            f.c.execute("INSERT INTO revlog VALUES(?1,?2,0,?3,10,9,2500,0,1)",rusqlite::params![id,card,ease]).unwrap();
        }
        save_generated_filtered(&f.c,vec![meguri_model::proto::deck::SearchTerm::new(search.into(),10,2)]);
        let plan=f.preview("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"}));
        assert_eq!(plan.result["filtered"]["gathered"],expected.len(),"{search}");
        check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-saved-history");
        assert_eq!(generated_members(&f.c),expected,"{search}");
    }
}

#[test]
fn filtered_history_witnesses_are_deduplicated_and_order_zero_keeps_candidate_maxima() {
    for order in [0,2] {
        let mut f=Fixture::new(3);
        let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();let cutoff=(timing.next-7*86400)*1000;
        f.c.execute_batch("UPDATE cards SET type=2,queue=2,ivl=id; UPDATE cards SET did=2,odid=1,odue=1 WHERE id=1; UPDATE cards SET queue=-1 WHERE id=3;
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<120001) INSERT INTO revlog SELECT i,3,0,1,10,9,2500,0,1 FROM n;").unwrap();
        for i in 0..10 {f.c.execute("INSERT INTO revlog VALUES(?1,1,0,1,10,9,2500,0,1)",[cutoff+i]).unwrap();}
        f.c.execute("INSERT INTO revlog VALUES(?1,2,0,1,10,9,2500,0,1)",[cutoff+100]).unwrap();
        // A later manual entry affects order 0, but cannot witness rated:.
        f.c.execute("INSERT INTO revlog VALUES(?1,1,0,0,10,9,2500,0,4)",[cutoff+1000]).unwrap();
        save_generated_filtered(&f.c,vec![meguri_model::proto::deck::SearchTerm::new("rated:7:1 rated:+7:01".into(),1,order)]);
        let args=json!({"mode":"rebuild","deck_id":"2"});let path=f.file("history-projection.anki2");
        let dependencies=stage(&mut f.c,&path,"manage_filtered_deck",&args,NOW).unwrap();
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
        let logs=c.prepare("SELECT id FROM revlog ORDER BY id").unwrap().query_map([],|r|r.get::<_,i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(logs,if order==0 {vec![cutoff+9,cutoff+100,cutoff+1000]}else{vec![cutoff+9,cutoff+100]});
        let plan=prepare(&f.b,&mut c,f.binding(),"manage_filtered_deck".into(),args,dependencies,&Clock(NOW)).unwrap();
        check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-minimal-history");
        assert_eq!(generated_members(&f.c),vec![if order==0 {2}else{1}]);
    }
}

#[test]
fn added_boundaries_and_rated_exclusions_replay_the_same_filtered_set() {
    for (search,indices) in [("added:7",vec![2,3]),("added:0",vec![3]),("added:7 -rated:7:1",vec![2])] {
        let mut f=Fixture::new(4);
        let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();let cutoff=(timing.next-7*86400)*1000;
        let ids=[cutoff-1,cutoff,cutoff+1,(timing.next-86400)*1000+1];
        for (i,id) in ids.iter().enumerate() {f.c.execute("UPDATE cards SET id=?1 WHERE id=?2",rusqlite::params![id,i as i64+1]).unwrap();}
        f.c.execute("INSERT INTO revlog VALUES(?1,?2,0,1,10,9,2500,0,1)",rusqlite::params![cutoff,ids[3]]).unwrap();
        let expected=indices.into_iter().map(|i|ids[i]).collect::<Vec<_>>();
        let p=super::super::super::card_search::compile(&f.c,&json!({"search":search}),&timing).unwrap();
        assert_eq!(p.ids(&f.c,0,10,"c.id").unwrap(),expected);
        save_generated_filtered(&f.c,vec![meguri_model::proto::deck::SearchTerm::new(search.into(),10,2)]);
        let plan=f.preview("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"}));
        check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-added-boundary");
        assert_eq!(generated_members(&f.c),expected);
    }
}

#[test]
fn disabled_filtered_terms_are_skipped_before_parsing_even_in_order_zero() {
    for order in [0,2] {
        let mut f=Fixture::new(1);
        save_generated_filtered(&f.c,vec![
            meguri_model::proto::deck::SearchTerm::new("(rated:invalid".into(),0,order),
            meguri_model::proto::deck::SearchTerm::new("is:new".into(),1,2),
        ]);
        let plan=f.preview("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"}));
        check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-disabled-term");
        assert_eq!(generated_members(&f.c),vec![1]);
    }
}

#[test]
fn negated_history_write_selector_keeps_sibling_truth_in_the_projection() {
    let mut f=Fixture::new(2);
    let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();
    f.c.execute_batch("UPDATE cards SET nid=1 WHERE id=2;").unwrap();
    f.c.execute("INSERT INTO revlog VALUES(?1,2,0,1,10,9,2500,0,1)",[(timing.next-86400)*1000]).unwrap();
    let plan=f.preview("set_card_state",json!({"search":{"search":"-rated:7:1"},"state":"suspend"}));
    assert_eq!(plan.result["selected_cards"],1);
    check_plan(&f.c,&plan).unwrap();f.commit(&plan,"generated-history-selector");
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),-1);
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}

#[test]
fn synced_offset_due_preview_shares_clock_and_rejects_changed_inputs() {
    for key in ["localOffset","lastUnburied"] {
        let mut f=Fixture::new(1);
        f.c.execute("INSERT OR REPLACE INTO config VALUES('localOffset',0,0,?1)",[b"-120".as_slice()]).unwrap();
        let timing=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();
        let plan=f.preview("set_due_date",json!({"search":{"search":"is:new"},"days":"1"}));
        assert_eq!(plan.result["day"]["today"],timing.today);
        assert_eq!(plan.result["day"]["next_day_at"],timing.next);
        assert_eq!(plan.result["day"]["basis"],"synced_local_offset");
        assert_eq!(plan.result["day"]["utc_offset_seconds"],7200);
        super::check_plan(&f.c,&plan).unwrap();
        f.c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)",rusqlite::params![key,b"1".as_slice()]).unwrap();
        let changes=f.c.total_changes();
        assert_eq!(super::check_plan(&f.c,&plan).unwrap_err().code,"conflict");
        assert_eq!(f.c.total_changes(),changes);
    }
}

#[test]
fn existing_manual_bury_without_marker_stays_inactive_until_next_local_day() {
    let mut f=Fixture::new(1);
    f.c.execute("INSERT OR REPLACE INTO config VALUES('localOffset',0,0,?1)",[b"-60".as_slice()]).unwrap();
    f.c.execute("UPDATE cards SET type=2,queue=2,due=0",[]).unwrap();
    f.c.execute("DELETE FROM config WHERE key='lastUnburied'",[]).unwrap();
    let plan=f.preview("set_card_state",json!({"card_ids":["1"],"state":"bury"}));
    f.commit(&plan,"generated-bury-clock");
    let changes=f.c.total_changes();
    let today=super::super::super::history::Timing::read(&f.c,NOW/1000).unwrap();
    let later=super::super::super::history::Timing::read(&f.c,NOW/1000+86400).unwrap();
    for (t,ids) in [(&today,vec![]),(&later,vec![1])] {
        let p=super::super::super::card_search::compile(&f.c,&json!({"search":"is:due"}),t).unwrap();
        assert_eq!(p.ids(&f.c,0,10,"c.id").unwrap(),ids);
    }
    assert_eq!(f.c.total_changes(),changes);
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),-3);
}
