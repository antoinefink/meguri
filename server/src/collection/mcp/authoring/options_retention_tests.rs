// SPDX-License-Identifier: MIT
//! Generated fixtures for persisted native memory-only FSRS replay.
use super::*;
use meguri_model::proto::deck::{DeckCommon,DeckKindMessage,NormalDeck,FilteredDeck};
use rusqlite::types::Value as SqlValue;

struct Runtime;
impl WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(300_000_000) }
    fn guid_random_u64(&self) -> Result<u64> { Ok(42) }
    fn random_position(&self,_: u32) -> Result<u32> { Ok(12) }
}
struct Fixture { c: Connection,b: Backend,ctx: Context }
impl Fixture {
    fn new() -> Self {
        let c=Connection::open_in_memory().unwrap();
        super::super::super::super::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,1,1,1,18,0,0,0,'','','','','')",[]).unwrap();
        let cfg=ProtoBlob::new(DeckConfigMessage::builtin_defaults());
        c.execute("INSERT INTO deck_config VALUES(1,'Generated retention preset',0,0,?1)",[cfg.to_bytes().as_ref()]).unwrap();
        let f=Self {c,b:Backend::new([43;32]),ctx:Context {account:"generated-retention".into(),publication:"generated-retention".into()}};
        f.deck(1,1,None);
        f
    }
    fn deck(&self,id: i64,preset: i64,retention: Option<f32>) {
        let mut normal=NormalDeck::default();normal.config_id=preset;normal.desired_retention=retention;
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal)));
        let common=ProtoBlob::new(DeckCommon::default());
        self.c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,format!("Generated {id}"),common.to_bytes().as_ref(),kind.to_bytes().as_ref()]).unwrap();
    }
    fn filtered(&self,id: i64) {
        self.deck(id,1,None);
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default())));
        self.c.execute("UPDATE decks SET kind=?1 WHERE id=?2",params![kind.to_bytes().as_ref(),id]).unwrap();
    }
    fn card(&self,id: i64,did: i64,odid: i64,kind: i64,queue: i64,history: bool) {
        // Options admission does not read notes or render card data. Retain
        // opaque scheduling bytes to detect any accidental rewrite.
        self.c.execute("INSERT INTO cards VALUES(?1,1,?2,0,9,0,?3,?4,50,10,2500,9,3,0,0,?5,5,'opaque retention card')",
            params![id,did,kind,queue,odid]).unwrap();
        if history {
            // Even manual/unrated history counts as nonempty for memory::plan.
            self.c.execute("INSERT INTO revlog VALUES(?1,?1,0,0,10,7,2500,100,4)",[id]).unwrap();
        }
    }
    fn call(&self,name: &str,args: Value,commit: bool) -> Result<Value> {
        let tx=self.c.unchecked_transaction().unwrap();
        let out=super::super::execute(&self.b,&tx,&self.ctx,name,&args,&Runtime)?;
        if commit {tx.commit().unwrap();} else {tx.rollback().unwrap();}
        Ok(out)
    }
    fn rows(&self,table: &str) -> Vec<Vec<SqlValue>> {
        let mut q=self.c.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
        let rows=q.query_map([],|r|(0..r.as_ref().column_count()).map(|i|r.get::<_,SqlValue>(i)).collect()).unwrap();
        rows.map(|r|r.unwrap()).collect()
    }
    fn snapshot(&self) -> Vec<Vec<Vec<SqlValue>>> {
        ["col","decks","deck_config","cards","revlog","config","graves"].into_iter().map(|t|self.rows(t)).collect()
    }
    fn refused(&self,name: &str,args: Value,code: &str) {
        let before=self.snapshot();
        for commit in [false,true] {
            assert_eq!(self.call(name,args.clone(),commit).unwrap_err().code,code,"{name}/{args}/{commit}");
            assert_eq!(self.snapshot(),before);
        }
    }
    fn replayed(&self,name: &str,args: Value) -> Value {
        let before=self.snapshot();let cards=self.rows("cards");let revlog=self.rows("revlog");
        let preview=self.call(name,args.clone(),false).unwrap();
        assert_eq!(self.snapshot(),before,"preview is read-only");
        let applied=self.call(name,args,true).unwrap();assert_eq!(preview,applied);
        assert_eq!(self.rows("revlog"),revlog);
        let after=self.rows("cards");assert_eq!(cards.len(),after.len());
        for (old,new) in cards.iter().zip(&after) {
            for i in 0..old.len() {
                if ![4,5,17].contains(&i) {assert_eq!(old[i],new[i],"scheduling/opaque column {i}");}
            }
        }
        applied
    }
    fn data(&self,id: i64)->meguri_model::card_data::CardData {
        let text:String=self.c.query_row("SELECT data FROM cards WHERE id=?1",[id],|r|r.get(0)).unwrap();
        meguri_model::card_data::CardData::parse(&text)
    }
    fn log(&self,at: i64,cid: i64,rating: i64,ivl: i64,factor: i64,kind: i64) {
        self.c.execute("INSERT INTO revlog VALUES(?1,?2,0,?3,?4,7,?5,100,?6)",params![at,cid,rating,ivl,factor,kind]).unwrap();
    }
    fn config(&self,edit: impl FnOnce(&mut DeckConfigMessage)) {
        let mut p=preset(&self.c,1).unwrap();edit(&mut p.config);
        self.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[p.config.to_bytes().as_ref()]).unwrap();
    }
    fn accepted(&self,name: &str,args: Value) -> Value {
        let before=self.snapshot();let cards=self.rows("cards");let revlog=self.rows("revlog");
        let preview=self.call(name,args.clone(),false).unwrap();
        assert_eq!(self.snapshot(),before);
        let applied=self.call(name,args,true).unwrap();
        assert_eq!(preview,applied);
        assert_eq!(self.rows("cards"),cards);assert_eq!(self.rows("revlog"),revlog);
        applied
    }
}
fn shared(manage: bool,settings: Value) -> (&'static str,Value) {
    if manage { ("manage_presets",json!({"mode":"update","preset_id":"1","settings":settings})) }
    else { ("update_deck_options",json!({"deck_id":"1","scope":"preset","preset_id":"1","settings":settings})) }
}
fn local(retention: f64)->Value {json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":retention}})}
fn expected(state: fsrs::MemoryState,retention:f32)->meguri_model::card_data::CardData {
    let mut d=meguri_model::card_data::CardData::default();
    d.memory_state=Some(meguri_model::card_data::MemoryState {stability:state.stability,difficulty:state.difficulty});
    d.desired_retention=Some(retention);d.decay=Some(0.1542);d
}
fn model()->fsrs::FSRS {fsrs::FSRS::new(&[]).unwrap()}

#[test]
fn new_and_empty_histories_are_skipped_while_studied_cards_replay_even_with_fsrs_off() {
    for filtered in [false,true] {
        let f=Fixture::new();
        f.c.execute("INSERT INTO config VALUES('fsrs',0,0,?1)",[b"false".as_slice()]).unwrap();
        let did=if filtered {f.filtered(2);2} else {1};let odid=if filtered {1} else {0};
        f.card(101,did,odid,0,-1,true);
        f.card(102,did,odid,2,-2,false);
        f.card(103,did,odid,3,-3,false);
        f.log(1_000,103,3,-60,2500,0); // Complete learning history.
        f.log(86_401_000,103,3,7,2500,1);
        let skipped=f.rows("cards")[..2].to_vec();
        let r=f.replayed("update_deck_options",local(0.92));
        assert_eq!(r["changed"],2);assert_eq!(r["counts"]["cards_processed"],1);assert_eq!(r["counts"]["cards_changed"],1);
        assert_eq!(f.rows("cards")[..2],skipped);
        let state=model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:3,delta_t:0},fsrs::FSRSReview {rating:3,delta_t:1}]},None).unwrap();
        assert!(f.data(103).same_memory_values(&expected(state,0.92)));
        let stamp:(i64,i64)=f.c.query_row("SELECT mod,usn FROM cards WHERE id=103",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(stamp,(300_000,0));
        let r=f.replayed("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}));
        assert_eq!(r["counts"]["cards_changed"],1);
        assert!(f.data(103).same_memory_values(&expected(state,0.9)));
        let before=f.snapshot();let r=f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}),true).unwrap();
        assert_eq!(r["changed"],0);assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn shared_edits_through_both_tools_use_effective_home_deck_overrides() {
    for manage in [false,true] {
        let f=Fixture::new();f.deck(2,1,Some(0.85));f.deck(3,1,None);f.filtered(4);
        for (id,did,home) in [(101,1,0),(102,4,2),(103,4,3)] {
            f.card(id,did,home,2,-1,false);f.log(id*1000,id,3,10,2500,1);
        }
        let untouched=f.rows("cards")[1].clone();
        let (tool,args)=shared(manage,json!({"desired_retention":0.94,"new_per_day":35}));
        let r=f.replayed(tool,args);
        assert_eq!(r["changed"],3);assert_eq!(r["affected"]["deck_ids"],json!(["1","2","3"]));
        assert_eq!(r["counts"]["cards_processed"],2);assert_eq!(r["counts"]["cards_changed"],2);
        assert_eq!(r["counts"]["decks_using_preset"],3);assert_eq!(f.rows("cards")[1],untouched);
        let state=model().memory_state_from_sm2(2.5,10.0,0.9).unwrap();
        assert!(f.data(101).same_memory_values(&expected(state,0.94)));
        assert!(f.data(103).same_memory_values(&expected(state,0.94)));
        let r=f.replayed("update_deck_options",json!({"deck_id":"2","scope":"deck","clear":["desired_retention"]}));
        assert_eq!(r["counts"]["cards_changed"],1);assert!(f.data(102).same_memory_values(&expected(state,0.94)));
    }
}

#[test]
fn effective_equality_does_not_replay_or_rewrite_cards() {
    let f=Fixture::new();f.card(101,1,0,2,-1,true);
    for args in [local(0.9),json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]})] {
        let r=f.accepted("update_deck_options",args);assert_eq!(r["counts"]["cards_processed"],0);
    }
}

#[test]
fn partial_sm2_histories_use_historical_retention_and_difficulty_conversion() {
    for (factor,ivl) in [(2500,10),(0,15),(1100,10),(100,-86_400)] {
        let f=Fixture::new();f.card(101,1,0,2,2,false);f.log(1000,101,3,ivl,factor,1);
        let r=f.replayed("update_deck_options",local(0.94));assert_eq!(r["counts"]["cards_processed"],1);
        let ease=if factor==0 {2.5} else {factor as f32/1000.0};
        let mut state=model().memory_state_from_sm2(ease,ivl.max(1) as f32,0.9).unwrap();
        if ease<=1.1 {state.difficulty=(ease-0.1)*9.0+1.0;}
        assert!(f.data(101).same_memory_values(&expected(state,0.94)));
    }
    let f=Fixture::new();f.card(101,1,0,2,2,false);
    f.log(1000,101,3,10,2500,1);f.log(86_401_000,101,2,15,2500,1);
    f.replayed("update_deck_options",local(0.94));
    let initial=model().memory_state_from_sm2(2.5,10.0,0.9).unwrap();
    let state=model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:2,delta_t:1}]},Some(initial)).unwrap();
    assert!(f.data(101).same_memory_values(&expected(state,0.94)));
}

#[test]
fn replay_respects_resets_latest_learning_runs_cram_and_unrated_history() {
    let f=Fixture::new();f.card(101,1,0,2,2,false);
    f.log(1000,101,4,-60,2500,0);f.log(2000,101,3,7,2500,1);
    f.log(3000,101,0,0,0,4); // Reset removes all earlier memory.
    f.log(4000,101,1,-60,2500,0);f.log(5000,101,4,10,0,3); // Cram does not break the run.
    f.log(6000,101,2,-60,2500,0);f.log(7000,101,0,0,2500,5);
    f.replayed("update_deck_options",local(0.94));
    let state=model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:1,delta_t:0},fsrs::FSRSReview {rating:2,delta_t:0}]},None).unwrap();
    assert!(f.data(101).same_memory_values(&expected(state,0.94)));
    let f=Fixture::new();f.card(101,1,0,2,2,false);
    f.log(1000,101,4,-60,2500,0);f.log(2000,101,3,7,2500,1);
    f.log(3000,101,0,0,0,4);f.log(4000,101,3,10,0,3);
    f.c.execute("UPDATE cards SET data='{\"s\":2,\"d\":5,\"lrt\":2}'",[]).unwrap();
    let r=f.replayed("update_deck_options",local(0.94));assert_eq!(r["counts"]["cards_processed"],1);
    let data=f.data(101);assert!(data.memory_state.is_none());assert_eq!(data.last_review_secs,Some(2));assert_eq!(data.desired_retention,Some(0.94));
}

#[test]
fn cutoff_uses_strict_partial_boundary_and_complete_final_learning_exception() {
    for final_learning in [false,true] {
        let f=Fixture::new();f.config(|p|p.ignore_revlogs_before_date="1970-01-02".into());
        f.card(101,1,0,2,2,false);f.log(1000,101,3,-60,2500,0);
        if !final_learning {
            f.log(86_400_000,101,4,9,2500,1); // Equal cutoff: excluded partial seed.
            f.log(172_800_000,101,2,12,2500,1);
        }
        f.replayed("update_deck_options",local(0.94));
        let state=if final_learning {
            model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:3,delta_t:0}]},None).unwrap()
        } else {model().memory_state_from_sm2(2.5,12.0,0.9).unwrap()};
        assert!(f.data(101).same_memory_values(&expected(state,0.94)));
    }
    // Learning exactly at cutoff retains its complete initial state.
    let f=Fixture::new();f.config(|p|p.ignore_revlogs_before_date="1970-1-2".into());f.card(101,1,0,2,2,false);
    f.log(86_400_000,101,4,-60,2500,0);f.log(86_401_000,101,0,0,2500,5);
    f.replayed("update_deck_options",local(0.94));
    let state=model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:4,delta_t:0}]},None).unwrap();
    assert!(f.data(101).same_memory_values(&expected(state,0.94)));
}

#[test]
fn historical_retention_is_editable_alone_and_used_when_desired_retention_also_changes() {
    for manage in [false,true] {
        let f=Fixture::new();f.card(101,1,0,2,2,false);f.log(1000,101,3,10,2500,1);
        let (tool,args)=shared(manage,json!({"historical_retention":0.8}));
        let r=f.accepted(tool,args);assert_eq!(r["counts"]["cards_processed"],0);
        let (tool,args)=shared(manage,json!({"historical_retention":0.85,"desired_retention":0.94}));
        f.replayed(tool,args);
        let state=model().memory_state_from_sm2(2.5,10.0,0.85).unwrap();
        assert!(f.data(101).same_memory_values(&expected(state,0.94)));
    }
}

#[test]
fn memory_codec_rounding_preserves_opaque_fields_and_skips_identical_rounded_values() {
    let f=Fixture::new();f.card(101,1,0,2,2,false);f.log(1000,101,3,10,2500,1);
    f.c.execute("ALTER TABLE cards ADD COLUMN generated_future BLOB DEFAULT X'00FF'",[]).unwrap();
    f.c.execute("UPDATE cards SET data=?1",[r#"{"pos":42,"lrt":9,"cd":"{\"x\":1}","future":{"v":[1, 2]}}"#]).unwrap();
    f.replayed("update_deck_options",local(0.94));
    let data=f.data(101);assert_eq!(data.new_position,Some(42));assert_eq!(data.last_review_secs,Some(9));
    assert_eq!(data.custom_data(),Some("{\"x\":1}"));assert_eq!(data.unknown_keys().collect::<Vec<_>>(),vec![("future","{\"v\":[1, 2]}")]);
    // Force another native refresh via a missing previous preset, while the
    // effective retention and factory model still produce the same rounded data.
    f.c.execute("DELETE FROM decks WHERE id=1",[]).unwrap();f.deck(1,77,None);
    let before=f.rows("cards");let r=f.replayed("update_deck_options",local(0.94));
    assert_eq!(r["counts"]["cards_processed"],1);assert_eq!(r["counts"]["cards_changed"],0);assert_eq!(f.rows("cards"),before);
}

#[test]
fn missing_presets_use_factory_values_instead_of_edited_preset_one() {
    let f=Fixture::new();f.config(|p|p.historical_retention=0.7);f.deck(2,77,Some(0.85));f.filtered(3);
    f.card(101,3,2,2,-3,false);f.log(1000,101,3,10,2500,1);
    let (tool,args)=shared(true,json!({"desired_retention":0.94}));f.replayed(tool,args);
    let state=model().memory_state_from_sm2(2.5,10.0,0.9).unwrap();
    assert!(f.data(101).same_memory_values(&expected(state,0.85)));
}

#[test]
fn unrelated_preset_edits_leave_missing_preset_cards_unchanged() {
    for manage in [false,true] {
        let f=Fixture::new();f.deck(2,77,None);f.deck(3,78,Some(0.85));f.filtered(4);
        for (id,did,home) in [(101,2,0),(102,4,3)] {
            f.card(id,did,home,2,2,false);f.log(id*1000,id,3,10,2500,1);
        }
        for settings in [json!({"new_per_day":35}),json!({"historical_retention":0.92}),json!({"review_order":1})] {
            let (tool,args)=shared(manage,settings);let r=f.accepted(tool,args);
            assert_eq!(r["counts"]["cards_processed"],0);assert_eq!(r["counts"]["cards_changed"],0);
            assert_eq!(r["counts"]["skipped_preset_ids"],json!([]));assert!(r["memory_input_revision"].is_null());
        }
    }
}

#[test]
fn current_deck_visitors_keep_their_original_home_retention() {
    let f=Fixture::new();f.deck(2,1,None);f.card(101,1,2,2,2,false);f.log(1000,101,3,10,2500,1);
    let r=f.accepted("update_deck_options",local(0.94));assert_eq!(r["counts"]["cards_processed"],0);
    let r=f.replayed("update_deck_options",json!({"deck_id":"2","scope":"deck","settings":{"desired_retention":0.94}}));
    assert_eq!(r["counts"]["cards_changed"],1);assert_eq!(f.data(101).desired_retention,Some(0.94));
}

#[test]
fn invalid_cutoff_refuses_empty_new_and_historyless_decks_without_writes() {
    for cutoff in ["1970-02-30","garbage"] {
        for card in [None,Some((0,false)),Some((0,true)),Some((2,false))] {
            for (tool,args) in [
                ("update_deck_options",local(0.94)),
                shared(false,json!({"desired_retention":0.95,"new_per_day":35})),
                shared(true,json!({"desired_retention":0.95,"new_per_day":35})),
            ] {
                let f=Fixture::new();f.config(|p|p.ignore_revlogs_before_date=cutoff.into());
                if let Some((kind,history))=card {f.card(101,1,0,kind,kind,history);}
                f.refused(tool,args,"unsupported_collection");
            }
        }
    }
}

#[test]
fn invalid_cutoff_and_ratings_roll_back_all_settings_and_studied_cards() {
    let f=Fixture::new();f.card(101,1,0,2,2,true);f.config(|p|p.ignore_revlogs_before_date="1970-02-30".into());
    f.refused("update_deck_options",local(0.93),"unsupported_collection");
    f.deck(2,1,None);f.card(102,2,0,2,2,true);
    let (tool,args)=shared(true,json!({"desired_retention":0.95,"new_per_day":35}));f.refused(tool,args,"unsupported_collection");
    f.config(|p|p.ignore_revlogs_before_date=String::new());
    f.card(103,1,0,2,2,false);f.log(1000,103,255,1,2500,0); // Invalid model rating, after one valid card.
    f.refused("update_deck_options",local(0.93),"unsupported_collection");
}

#[test]
fn unsupported_parameters_skip_native_replay_without_blocking_the_option_edit() {
    for params in [vec![1.0;22],vec![f32::NAN;21]] {
        let f=Fixture::new();f.card(101,1,0,2,2,true);f.config(|p| {
            p.set_fsrs_params_6(params);p.ignore_revlogs_before_date="garbage".into();
        });
        let r=f.accepted("update_deck_options",local(0.94));assert_eq!(r["counts"]["cards_processed"],0);assert_eq!(r["counts"]["skipped_preset_ids"],json!(["1"]));
    }
}

#[test]
fn stored_type_and_revlog_numeric_tolerances_follow_the_model() {
    let f=Fixture::new();f.card(101,1,0,256,0,true);
    f.accepted("update_deck_options",local(0.94)); // Low byte: New.
    f.c.execute("UPDATE cards SET type=257",[]).unwrap(); // Learning, manual-only history.
    let r=f.replayed("update_deck_options",local(0.93));assert_eq!(r["counts"]["cards_changed"],1);assert!(f.data(101).memory_state.is_none());
    f.c.execute("UPDATE cards SET type=4",[]).unwrap();f.refused("update_deck_options",local(0.92),"unsupported_collection");
    let f=Fixture::new();f.card(101,1,0,2,2,false);f.log(1000,101,3,10,2500,257);
    f.c.execute("UPDATE revlog SET ivl=10.9,lastIvl=-7.8,time='ignored duration'",[]).unwrap();
    f.replayed("update_deck_options",local(0.94));
    let state=model().memory_state_from_sm2(2.5,10.0,0.9).unwrap();assert!(f.data(101).same_memory_values(&expected(state,0.94)));
}

#[test]
fn revlog_usn_accepts_all_integers_and_keeps_raw_values_in_the_witness() {
    for usn in [i64::MIN,i32::MIN as i64-1,i32::MAX as i64+1,1i64<<32,i64::MAX] {
        let f=Fixture::new();f.card(101,1,0,2,2,true);
        let before=f.call("update_deck_options",local(0.94),false).unwrap();
        f.c.execute("UPDATE revlog SET usn=?1",[usn]).unwrap();
        let after=f.replayed("update_deck_options",local(0.94));
        assert_eq!(before["readback"],after["readback"]);assert_eq!(before["counts"],after["counts"]);
        assert_eq!(after["counts"]["cards_changed"],1);
        assert_ne!(before["memory_input_revision"],after["memory_input_revision"]);
    }
}

#[test]
fn real_card_mod_reads_as_a_sqlite_integer() {
    for modified in [1.5f64,-1.5] {
        let f=Fixture::new();f.card(101,1,0,2,2,true);
        f.c.execute("UPDATE cards SET mod=?1",[modified as i64]).unwrap();
        let integer=f.call("update_deck_options",local(0.94),false).unwrap();
        f.c.execute("UPDATE cards SET mod=?1",[modified]).unwrap();
        assert_eq!(f.c.query_row("SELECT typeof(mod) FROM cards",[],|r|r.get::<_,String>(0)).unwrap(),"real");
        let real=f.replayed("update_deck_options",local(0.94));
        assert_eq!(real,integer);assert_eq!(real["counts"]["cards_changed"],1);
        f.c.execute("UPDATE cards SET mod=?1,data=zeroblob(1048577)",[modified]).unwrap();
        f.refused("update_deck_options",local(0.93),"result_too_large");
    }
}

#[test]
fn invalid_stored_scalars_refuse_atomically_after_a_valid_card() {
    for (table,column,value) in [
        ("revlog","ease",-1i64),("revlog","ease",256),
        ("revlog","factor",-1),("revlog","factor",u32::MAX as i64+1),
    ] {
        let f=Fixture::new();for id in [101,102] {f.card(id,1,0,2,2,true);}
        f.c.execute(&format!("UPDATE {table} SET {column}=?1 WHERE id=102"),[value]).unwrap();
        let (tool,args)=shared(true,json!({"desired_retention":0.94,"new_per_day":35}));
        f.refused(tool,args,"unsupported_collection");
    }
    for (table,column) in [("cards","type"),("cards","odid"),("cards","mod"),("revlog","usn")] {
        for value in [SqlValue::Real(1.5),SqlValue::Text("invalid".into()),SqlValue::Blob(vec![1])] {
            if table=="cards" && column=="mod" && matches!(&value,SqlValue::Real(_)) {continue;}
            let f=Fixture::new();for id in [101,102] {f.card(id,1,0,2,2,true);}
            f.c.execute(&format!("UPDATE {table} SET {column}=?1 WHERE id=102"),[value]).unwrap();
            f.refused("update_deck_options",local(0.94),"unsupported_collection");
            // Measured per-cell size takes precedence over scalar validation.
            f.c.execute("UPDATE cards SET data=zeroblob(1048577) WHERE id=102",[]).unwrap();
            f.refused("update_deck_options",local(0.94),"result_too_large");
        }
    }
}

#[test]
fn nontext_card_data_is_preserved_when_skipped_and_refused_when_updated() {
    for data in [SqlValue::Blob(b"opaque".to_vec()),SqlValue::Integer(3),SqlValue::Real(1.5),SqlValue::Null] {
        for (kind,history) in [(0,true),(2,false),(2,true)] {
            let f=Fixture::new();f.card(101,1,0,2,2,true);f.card(102,1,0,kind,kind,history);
            f.c.execute_batch("ALTER TABLE cards DROP COLUMN data; ALTER TABLE cards ADD COLUMN data;
                UPDATE cards SET data='opaque retention card';").unwrap();
            f.c.execute("UPDATE cards SET data=?1 WHERE id=102",[&data]).unwrap();
            if kind==2 && history {
                let (tool,args)=shared(true,json!({"desired_retention":0.94,"new_per_day":35}));
                f.refused(tool,args,"unsupported_collection");
            } else {
                let before=f.rows("cards")[1].clone();
                f.replayed("update_deck_options",local(0.94));
                assert_eq!(f.rows("cards")[1],before);
            }
        }
    }
}

#[test]
fn step_order_and_assignment_guards_still_refuse_populated_decks() {
    let f=Fixture::new();f.card(101,1,0,0,0,false);
    for settings in [json!({"learn_steps":"2m"}),json!({"relearn_steps":"2m"}),json!({"new_card_insert_order":1}),json!({"desired_retention":0.94,"learn_steps":"2m"})] {
        let (tool,args)=shared(true,settings);f.refused(tool,args,"unsupported_collection");
    }
    f.c.execute("INSERT INTO deck_config SELECT 2,'Generated alternate',0,0,config FROM deck_config WHERE id=1",[]).unwrap();
    f.refused("manage_presets",json!({"mode":"assign","preset_id":"2","deck_ids":["1"]}),"unsupported_collection");
}

#[test]
fn missing_or_incompatible_indexes_fail_closed_without_writes() {
    for ddl in ["DROP INDEX ix_cards_sched", "DROP INDEX idx_cards_odid", "DROP INDEX ix_revlog_cid",
        "DROP INDEX ix_revlog_cid; CREATE INDEX ix_revlog_cid ON revlog(cid) WHERE ease>0",
        "DROP INDEX ix_revlog_cid; CREATE INDEX ix_revlog_cid ON revlog(cid,ease)",
        "DROP INDEX idx_cards_odid; CREATE INDEX idx_cards_odid ON cards(odid) WHERE type=0",
        "DROP INDEX ix_cards_sched; CREATE INDEX ix_cards_sched ON cards(did) WHERE type=0"] {
        let f=Fixture::new();f.card(101,1,0,2,2,false);f.c.execute_batch(ddl).unwrap();let before=f.snapshot();
        assert!(f.call("update_deck_options",local(0.94),true).is_err(),"{ddl}");assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn more_than_ten_thousand_studied_cards_persist_successfully_in_shared_decks() {
    let f=Fixture::new();f.deck(2,1,None);
    let tx=f.c.unchecked_transaction().unwrap();
    for i in 1..=12_000i64 {
        let did=if i%2==0 {2}else{1};
        tx.execute("INSERT INTO cards VALUES(?1,1,?2,0,0,0,2,2,50,10,2500,9,3,0,0,0,0,'{}')",params![i,did]).unwrap();
        tx.execute("INSERT INTO revlog VALUES(?1,?2,0,3,10,7,2500,100,1)",params![i*1000,i]).unwrap();
    }
    tx.commit().unwrap();let (tool,args)=shared(true,json!({"desired_retention":0.94}));
    let r=f.replayed(tool,args);assert_eq!(r["counts"]["cards_processed"],12_000);assert_eq!(r["counts"]["cards_changed"],12_000);
    let state=model().memory_state_from_sm2(2.5,10.0,0.9).unwrap();
    for id in [1,6000,12000] {assert!(f.data(id).same_memory_values(&expected(state,0.94)));}
}

#[test]
fn oversized_inputs_and_histories_fail_atomically() {
    let f=Fixture::new();f.card(101,1,0,2,2,true);
    f.c.execute("UPDATE cards SET data=zeroblob(1048577)",[]).unwrap();
    assert_eq!(f.call("update_deck_options",local(0.94),false).unwrap_err().mcp_size,Some((1048577,1048576,"bytes")));
    f.refused("update_deck_options",local(0.94),"result_too_large");
    f.c.execute("UPDATE cards SET data='{}'",[]).unwrap();
    f.c.execute("UPDATE revlog SET time=zeroblob(1048577)",[]).unwrap();
    assert_eq!(f.call("update_deck_options",local(0.94),false).unwrap_err().mcp_size,Some((1048577,1048576,"bytes")));
    f.refused("update_deck_options",local(0.94),"result_too_large");
}

#[test]
fn history_witness_detects_drift_that_leaves_recomputed_memory_identical() {
    let f=Fixture::new();f.card(101,1,0,2,2,true); // Manual/unrated: no memory.
    let preview=f.call("update_deck_options",local(0.94),false).unwrap();
    f.c.execute("UPDATE revlog SET lastIvl=8",[]).unwrap();
    let changed=f.call("update_deck_options",local(0.94),false).unwrap();
    assert_eq!(preview["readback"],changed["readback"]);assert_eq!(preview["counts"],changed["counts"]);
    assert_ne!(preview["memory_input_revision"],changed["memory_input_revision"],"frozen management result equality must reject stale history");
}

#[test]
fn duration_witness_distinguishes_storage_types_without_changing_memory() {
    let f=Fixture::new();f.card(101,1,0,2,2,true);
    // Uploaded schemas may permit null durations; replay tolerates them too.
    f.c.execute_batch("ALTER TABLE revlog DROP COLUMN time; ALTER TABLE revlog ADD COLUMN time;").unwrap();
    let mut witnesses=Vec::new();let mut previous:Option<Value>=None;
    for duration in [SqlValue::Text("same bytes".into()),SqlValue::Blob(b"same bytes".to_vec()),
        SqlValue::Real(2.0),SqlValue::Blob(2.0f64.to_bits().to_le_bytes().to_vec()),
        SqlValue::Null,SqlValue::Blob(b"null".to_vec()),SqlValue::Integer(2)] {
        f.c.execute("UPDATE revlog SET time=?1",[duration]).unwrap();
        let preview=f.call("update_deck_options",local(0.94),false).unwrap();
        if let Some(old)=previous {
            assert_eq!(preview["readback"],old["readback"]);assert_eq!(preview["counts"],old["counts"]);
        }
        let witness=preview["memory_input_revision"].clone();
        assert!(!witnesses.contains(&witness));witnesses.push(witness);previous=Some(preview);
    }
}

#[test]
fn history_witness_includes_effective_retention_bits_even_when_rounding_agrees() {
    let f=Fixture::new();f.deck(2,77,Some(0.85));f.card(101,2,0,2,2,true);
    let (tool,args)=shared(true,json!({"desired_retention":0.94}));
    let preview=f.call(tool,args.clone(),false).unwrap();
    f.c.execute("DELETE FROM decks WHERE id=2",[]).unwrap();
    f.deck(2,77,Some(f32::from_bits(0.85f32.to_bits()+1)));
    let changed=f.call(tool,args,false).unwrap();
    assert_eq!(preview["readback"],changed["readback"]);assert_eq!(preview["counts"],changed["counts"]);
    assert_ne!(preview["memory_input_revision"],changed["memory_input_revision"]);
}

#[test]
fn descriptors_advertise_memory_replay_and_preserved_scheduling_restrictions() {
    for (name,description,_) in descriptors().into_iter().filter(|(name,_,_)|*name!="update_scheduling_preferences") {
        assert!(description.contains("FSRS memory"),"{name}");assert!(description.contains("cards_processed/cards_changed"),"{name}");
        assert!(!description.contains("10000"),"{name}");assert!(description.contains("step/order"),"{name}");
    }
}

#[test]
fn server_day_clock_uses_synced_offset_for_elapsed_review_days() {
    // NOW=300000 seconds, next rollover UTC=360000. Moving the fixed offset
    // two hours east gives next=352800; these reviews straddle that boundary.
    for (offset,delta) in [(0,1),(-120,0)] {
        let f=Fixture::new();f.card(101,1,0,2,2,false);
        f.c.execute("INSERT INTO config VALUES('localOffset',0,0,?1)",[offset.to_string().as_bytes()]).unwrap();
        assert_eq!(super::super::super::history::Timing::read(&f.c,300_000).unwrap().next,if offset==0 {360_000}else{352_800});
        f.log(267_000_000,101,3,-60,2500,0);f.log(275_000_000,101,3,7,2500,1);
        f.replayed("update_deck_options",local(0.94));
        let state=model().memory_state(fsrs::FSRSItem {reviews:vec![fsrs::FSRSReview {rating:3,delta_t:0},fsrs::FSRSReview {rating:3,delta_t:delta}]},None).unwrap();
        assert!(f.data(101).same_memory_values(&expected(state,0.94)),"offset {offset}");
    }
}

#[test]
fn older_parameter_lists_use_the_pinned_crates_conversion_and_native_decay() {
    let parameters=[0.212f32,1.2931,2.3065,8.2956,6.4133,0.8334,3.0194,0.001,1.8722,0.1666,0.796,1.4835,0.0614,0.2629,1.6483,0.6014,1.8729,0.5425,0.0912,0.0658,0.1542];
    for (tag,len) in [(0x1au8,17),(0x2a,19),(0x32,21)] {
        let prefix=parameters.get(..len).unwrap();
        let f=Fixture::new();f.card(101,1,0,2,2,false);f.log(1000,101,3,10,2500,1);
        let mut bytes=DeckConfigMessage::builtin_defaults().encode();
        bytes.extend([tag,(len*4) as u8]);for p in prefix {bytes.extend(p.to_le_bytes());}
        f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[&bytes]).unwrap();
        let before=preset(&f.c,1).unwrap().config.to_bytes().into_owned();
        f.replayed("update_deck_options",local(0.94));
        let state=fsrs::FSRS::new(prefix).unwrap().memory_state_from_sm2(2.5,10.0,0.9).unwrap();
        let mut desired=expected(state,0.94);desired.decay=Some(if len==21 {parameters[20]}else{0.5});
        assert!(f.data(101).same_memory_values(&desired),"parameter count {len}");
        assert_eq!(preset(&f.c,1).unwrap().config.to_bytes(),before);
    }
}

#[test]
fn excessive_single_card_history_refuses_before_writing() {
    let f=Fixture::new();f.card(101,1,0,2,2,false);
    f.c.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<250001) INSERT INTO revlog SELECT i,101,0,0,0,0,2500,0,4 FROM n").unwrap();
    let cards=f.rows("cards");let decks=f.rows("decks");let col=f.rows("col");
    for commit in [false,true] {
        let e=f.call("update_deck_options",local(0.94),commit).unwrap_err();
        assert_eq!(e.mcp_size,Some((250001,250000,"history_rows")));
        assert_eq!(f.rows("cards"),cards);assert_eq!(f.rows("decks"),decks);assert_eq!(f.rows("col"),col);
        assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),250001);
    }
}

#[test]
fn durable_management_replay_rejects_stale_history_and_commits_the_current_plan() {
    use crate::collection::mcp::{Authority,management::{self,journal}};
    use meguri_model::proto::notetype::{NotetypeConfig,FieldConfig,TemplateConfig};
    use std::os::unix::fs::OpenOptionsExt;
    struct Auth(Context);
    impl Authority for Auth {
        type Guard=();fn context(&self)->&Context {&self.0}
        fn admit(&self,_:bool)->Result<()> {Ok(())}
        fn recheck(&self,_:&())->Result<()> {Ok(())}
    }
    let f=Fixture::new();f.card(101,1,0,2,2,true);
    f.c.execute_batch("INSERT INTO notes VALUES(1,'generated-retention-note',10,0,0,'','generated retention',0,0,0,'');
        UPDATE cards SET data='{}'; UPDATE revlog SET time='ignored duration';").unwrap();
    f.c.execute("INSERT INTO notetypes VALUES(10,'Generated retention type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
    f.c.execute("INSERT INTO fields VALUES(10,0,'Front',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
    let mut template=TemplateConfig::default();template.q_format="{{Front}}".into();template.a_format="{{FrontSide}}".into();
    f.c.execute("INSERT INTO templates VALUES(10,0,'Generated retention card',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("generated.sqlite");
    std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
    crate::collection::schema::snapshot(&f.c,&path).unwrap();
    let mut staged=crate::collection::schema::open_mcp(&path,true).unwrap();
    let auth=Auth(f.ctx.clone());let binding=journal::Binding {context:f.ctx.clone(),grant:"generated-retention-grant".into()};
    let j=journal::Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let plan=management::prepare(&f.b,&mut staged,binding.clone(),"update_deck_options".into(),local(0.94),None,&Runtime).unwrap();
    let plan_id=j.insert_plan(&plan).unwrap();
    // No collection-stamp or card change: only an ignored history value drifts.
    staged.execute("UPDATE revlog SET time=CAST(time AS BLOB)",[]).unwrap();
    let before=staged.query_row("SELECT data FROM cards WHERE id=101",[],|r|r.get::<_,String>(0)).unwrap();
    let e=f.b.apply_management(&path,&auth,&j,&binding,&plan_id,"generated-stale-retention").unwrap_err();
    assert_eq!(e.code,"conflict");
    assert_eq!(staged.query_row("SELECT data FROM cards WHERE id=101",[],|r|r.get::<_,String>(0)).unwrap(),before);
    assert!(j.replay(&binding,"generated-stale-retention").unwrap().is_none());
    let plan=management::prepare(&f.b,&mut staged,binding.clone(),"update_deck_options".into(),local(0.94),None,&Runtime).unwrap();
    let id=j.insert_plan(&plan).unwrap();let r=f.b.apply_management(&path,&auth,&j,&binding,&id,"generated-current-retention").unwrap();
    assert_eq!(r["status"],"committed");assert_eq!(r["effects"],plan.result);
    let text=staged.query_row("SELECT data FROM cards WHERE id=101",[],|r|r.get::<_,String>(0)).unwrap();
    assert_eq!(meguri_model::card_data::CardData::parse(&text).desired_retention,Some(0.94));
    for (tool,args,request) in [
        ("update_deck_options",local(0.92),"generated-decimal-deck"),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.92,"historical_retention":0.92}}),"generated-decimal-preset"),
    ] {
        let plan=management::prepare(&f.b,&mut staged,binding.clone(),tool.into(),args,None,&Runtime).unwrap();
        let id=j.insert_plan(&plan).unwrap();let stored=j.plan(&binding,&id).unwrap();
        assert_eq!(stored.result,plan.result,"journal serialization preserves exact result equality");
        let preview=stored.preview(&id).unwrap();let readback=&preview["effects"]["readback"];
        let settings=readback.get("settings").unwrap_or(readback);
        assert_eq!(settings["desired_retention"],json!(0.92));
        assert_eq!(serde_json::to_string(&settings["desired_retention"]).unwrap(),"0.92");
        if tool=="manage_presets" {
            assert_eq!(settings["historical_retention"],json!(0.92));
            assert_eq!(serde_json::to_string(&settings["historical_retention"]).unwrap(),"0.92");
        }
        let receipt=f.b.apply_management(&path,&auth,&j,&binding,&id,request).unwrap();
        assert_eq!(receipt["effects"],plan.result);
        assert_eq!(f.b.apply_management(&path,&auth,&j,&binding,&id,request).unwrap(),receipt);
        assert_eq!(j.replay(&binding,request).unwrap().unwrap().receipt().unwrap(),receipt);
    }
}
