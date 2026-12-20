// SPDX-License-Identifier: MIT
//! Disposable fixtures for the retention-only admission path. No scheduler
//! approximation: accepted calls must leave every card and revlog byte intact.
use super::*;
use meguri_model::proto::deck::{DeckCommon,DeckKindMessage,NormalDeck,FilteredDeck};
use rusqlite::types::Value as SqlValue;

struct Runtime;
impl WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(100_000) }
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

#[test]
fn populated_retention_set_and_clear_skip_new_and_empty_histories_including_filtered_home() {
    for filtered in [false,true] {
        let f=Fixture::new();
        let did=if filtered {f.filtered(2);2} else {1};let odid=if filtered {1} else {0};
        f.card(101,did,odid,0,-1,true); // New with history is still skipped.
        for (i,kind,queue) in [(102,1,1),(103,2,-2),(104,3,-3)] {f.card(i,did,odid,kind,queue,false);}
        let r=f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.92,"new_limit":35}}));
        assert_eq!(r["changed"],1);assert_eq!(r["readback"]["new_limit"],35);
        assert_eq!(r["readback"]["desired_retention"].as_f64().unwrap() as f32,0.92f32);
        let r=f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}));
        assert_eq!(r["changed"],1);assert!(r["readback"]["desired_retention"].is_null());
        let before=f.snapshot();
        assert_eq!(f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}),true).unwrap()["changed"],0);
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn populated_shared_retention_uses_both_tools_and_reports_every_affected_deck() {
    for manage in [false,true] {
        let f=Fixture::new();f.deck(2,1,None);f.filtered(3);
        f.card(101,1,0,0,0,true);f.card(102,3,2,2,-1,false);
        let (tool,args)=shared(manage,json!({"desired_retention":0.94,"new_per_day":35}));
        let r=f.accepted(tool,args);
        assert_eq!(r["changed"],1);assert_eq!(r["affected"]["deck_ids"],json!(["1","2"]));
        assert_eq!(r["counts"]["decks_using_preset"],2);assert_eq!(r["counts"]["decks_changed"],0);
        assert_eq!(r["readback"]["settings"]["desired_retention"].as_f64().unwrap() as f32,0.94f32);
    }
}

#[test]
fn effective_override_equality_allows_history_without_card_changes() {
    let f=Fixture::new();f.card(101,1,0,2,-1,true);
    f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.9}}));
    f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}));
    for manage in [false,true] {
        let f=Fixture::new();f.deck(2,1,Some(0.85));f.filtered(3);
        f.card(101,1,0,0,0,false);f.card(102,3,2,2,-1,true);
        let (tool,args)=shared(manage,json!({"desired_retention":0.94}));
        let r=f.accepted(tool,args);
        assert_eq!(r["affected"]["deck_ids"],json!(["1","2"]));
        // The effective override survives a shared edit unchanged.
        let d=read::deck(&f.c,2).unwrap().unwrap();
        assert!(matches!(&d.kind.kind,DeckKind::Normal(n) if n.desired_retention==Some(0.85)));
    }
}

#[test]
fn nonnew_history_refuses_local_shared_and_filtered_retention_changes_atomically() {
    for kind in [1,2,3] {
        for filtered in [false,true] {
            let f=Fixture::new();f.deck(2,1,None);
            let did=if filtered {f.filtered(3);3} else {2};let odid=if filtered {2} else {0};
            f.card(101,1,0,0,0,false);f.card(102,did,odid,kind,-1,true);
            for manage in [false,true] {
                let (tool,args)=shared(manage,json!({"desired_retention":0.94,"new_per_day":35}));
                f.refused(tool,args,"unsupported_collection");
            }
            f.refused("update_deck_options",json!({"deck_id":"2","scope":"deck","settings":{"desired_retention":0.94,"new_limit":35}}),"unsupported_collection");
            f.c.execute("DELETE FROM decks WHERE id=2",[]).unwrap();f.deck(2,1,Some(0.94));
            f.refused("update_deck_options",json!({"deck_id":"2","scope":"deck","clear":["desired_retention"],"settings":{"review_limit":35}}),"unsupported_collection");
        }
    }
}

#[test]
fn shared_history_is_safe_only_while_the_home_override_is_effective() {
    let f=Fixture::new();f.deck(2,1,Some(0.85));f.filtered(3);f.card(101,3,2,2,-3,true);
    let (tool,args)=shared(true,json!({"desired_retention":0.94}));f.accepted(tool,args);
    f.refused("update_deck_options",json!({"deck_id":"2","scope":"deck","clear":["desired_retention"]}),"unsupported_collection");
    // Missing previous presets qualify for native refresh even with an override.
    f.c.execute("DELETE FROM decks WHERE id=2",[]).unwrap();f.deck(2,77,Some(0.85));
    let (tool,args)=shared(true,json!({"desired_retention":0.93}));f.refused(tool,args,"unsupported_collection");
    f.refused("update_deck_options",json!({"deck_id":"2","scope":"deck","settings":{"desired_retention":0.9}}),"unsupported_collection");
}

#[test]
fn current_deck_visitors_do_not_override_their_original_home_retention() {
    let f=Fixture::new();f.deck(2,1,None);f.card(101,1,2,2,2,true);
    f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.94}}));
    f.refused("update_deck_options",json!({"deck_id":"2","scope":"deck","settings":{"desired_retention":0.94}}),"unsupported_collection");
}

#[test]
fn stored_card_types_follow_model_decoding_and_unreadable_types_fail_closed() {
    let f=Fixture::new();f.card(101,1,0,256,0,true); // Low byte: New.
    f.accepted("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.94}}));
    for kind in [257,4] { // Low byte: Learning, then unreadable.
        f.c.execute("UPDATE cards SET type=?1",[kind]).unwrap();
        f.refused("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.93}}),"unsupported_collection");
    }
}

#[test]
fn other_scheduling_guards_still_refuse_even_new_cards_with_no_history() {
    let f=Fixture::new();f.card(101,1,0,0,0,false);
    for settings in [json!({"learn_steps":"2m"}),json!({"relearn_steps":"2m"}),
        json!({"new_card_insert_order":1}),json!({"historical_retention":0.8}),
        json!({"desired_retention":0.94,"learn_steps":"2m"})] {
        let (tool,args)=shared(true,settings);f.refused(tool,args,"unsupported_collection");
    }
    f.c.execute("INSERT INTO deck_config SELECT 2,'Generated alternate',0,0,config FROM deck_config WHERE id=1",[]).unwrap();
    f.refused("manage_presets",json!({"mode":"assign","preset_id":"2","deck_ids":["1"]}),"unsupported_collection");
}

#[test]
fn missing_or_incompatible_indexes_fail_closed_without_writes() {
    for ddl in ["DROP INDEX ix_cards_sched", "DROP INDEX idx_cards_odid", "DROP INDEX ix_revlog_cid",
        "DROP INDEX ix_revlog_cid; CREATE INDEX ix_revlog_cid ON revlog(cid) WHERE ease>0",
        "DROP INDEX idx_cards_odid; CREATE INDEX idx_cards_odid ON cards(odid) WHERE type=0",
        "DROP INDEX ix_cards_sched; CREATE INDEX ix_cards_sched ON cards(did) WHERE type=0"] {
        let f=Fixture::new();f.card(101,1,0,2,2,false);f.c.execute_batch(ddl).unwrap();
        let before=f.snapshot();
        assert!(f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.94}}),true).is_err(),"{ddl}");
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn candidate_budget_is_bounded_and_shared_across_decks() {
    for shared_impact in [false,true] {
        let f=Fixture::new();if shared_impact {f.deck(2,1,None);}
        let tx=f.c.unchecked_transaction().unwrap();
        for i in 1..=MAX_RETENTION_CARDS {
            let did=if shared_impact && i>MAX_RETENTION_CARDS/2 {2} else {1};
            tx.execute("INSERT INTO cards VALUES(?1,1,?2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,'')",params![i as i64,did]).unwrap();
        }
        tx.commit().unwrap();
        let (tool,args)=if shared_impact {shared(true,json!({"desired_retention":0.94}))}
            else {("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.94}}))};
        // Exactly the budget is admissible. One additional New card must not
        // turn an incomplete inspection into proof that recompute is safe.
        f.call(tool,args.clone(),false).unwrap();
        f.card(MAX_RETENTION_CARDS as i64+1,1,0,0,0,false);
        f.refused(tool,args.clone(),"result_too_large");
        let error=f.call(tool,args,false).unwrap_err();
        assert_eq!(error.mcp_size,Some((10_001,10_000,"cards")));
    }
}

#[test]
fn blocked_tool_descriptors_direct_callers_to_app_deck_options() {
    for (name,description,_) in descriptors().into_iter().filter(|(name,_,_)|*name!="update_scheduling_preferences") {
        assert!(description.contains("app's Deck Options"),"{name}");
        assert!(description.contains("FSRS recomputation"),"{name}");
    }
}
