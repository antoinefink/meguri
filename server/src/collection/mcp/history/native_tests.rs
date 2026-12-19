// SPDX-License-Identifier: MIT
use super::*;
use std::cell::Cell;

struct ReadAccess {
    context: Context,
    admissions: Cell<usize>,
    checks: Cell<usize>,
    revoked: Cell<bool>,
}
impl ReadAccess {
    fn new() -> Self {
        Self { context:context(),admissions:Cell::new(0),checks:Cell::new(0),revoked:Cell::new(false) }
    }
}
impl crate::collection::mcp::Authority for ReadAccess {
    type Guard=();
    fn context(&self) -> &Context { &self.context }
    fn admit(&self,write:bool) -> Result<()> {
        assert!(!write);
        self.admissions.set(self.admissions.get()+1);
        Ok(())
    }
    fn recheck(&self,_:&()) -> Result<()> {
        self.checks.set(self.checks.get()+1);
        if self.revoked.get() { Err(Error::new("permission_denied")) } else { Ok(()) }
    }
}

#[test]
fn native_read_tool_aggregates_large_generated_collection_through_transaction_budget() {
    let c=fixture();
    let now:i64=c.query_row("SELECT unixepoch()",[],|r|r.get(0)).unwrap();
    let timing=Timing::read(&c,now).unwrap();
    c.execute("WITH RECURSIVE n(id) AS (VALUES(1) UNION ALL SELECT id+1 FROM n WHERE id<23000)
        INSERT INTO cards SELECT id,id,1,0,0,0,2,2,?1,21,2500,0,0,0,0,0,0,'' FROM n",
        [i64::from(timing.today)+1]).unwrap();
    // Future events fold into today; this remains stable across UTC rollover.
    c.execute("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<180005)
        INSERT INTO revlog SELECT ?1+i,(i%23000)+1,0,3,7,7,500,100,1 FROM n",
        [(now+DAY)*1000]).unwrap();
    let counts:(i64,i64)=c.query_row("SELECT (SELECT count(*) FROM cards),(SELECT count(*) FROM revlog)",[],
        |r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(counts,(23000,180006));
    let file=tempfile::NamedTempFile::new().unwrap();
    c.execute("VACUUM main INTO ?1",[file.path().to_str().unwrap()]).unwrap();
    drop(c);
    let backend=backend();let access=ReadAccess::new();
    let expected=json!({"reviews":180006,"rated_reviews":180006,"answer_time_ms":18_000_600,
        "manual_events":0,"rescheduled_events":0,
        "retention":{"passed":180006,"failed":0,"ratio":1.0}});
    for name in ["get_collection_stats","get_study_activity"] {
        let out=backend.read_tool(file.path(),&access,name,json!({"days":2})).unwrap();
        assert_eq!(out["exact"],true);assert_eq!(out["activity"],expected);
        if name=="get_collection_stats" {
            assert_eq!(out["cards"],23000);assert_eq!(out["notes_with_cards"],23000);
            assert_eq!(out["including_inactive"]["mature"],23000);
        } else {
            assert_eq!(out["buckets"][1]["reviews"],180006);
        }
    }
    let forecast=backend.read_tool(file.path(),&access,"get_due_forecast",json!({"days":2})).unwrap();
    assert_eq!(forecast["exact"],true);assert_eq!(forecast["overdue_cards"],0);
    assert_eq!(forecast["buckets"].as_array().unwrap().iter()
        .map(|b|b["cards"].as_u64().unwrap()).sum::<u64>(),23000);
    for name in ["get_review_history","get_card_history"] {
        let args=if name=="get_card_history" {json!({"card_id":"1","limit":2})} else {json!({"limit":2})};
        let page=backend.read_tool(file.path(),&access,name,args).unwrap();
        assert_eq!(page["events"].as_array().unwrap().len(),2);
        assert!(page["next_cursor"].is_string());
    }
    assert_eq!(access.admissions.get(),5);assert_eq!(access.checks.get(),5);
    assert_eq!(backend.read_tool(file.path(),&access,"get_collection_stats",json!({"days":0}))
        .unwrap_err().code,"invalid_input");
    assert_eq!(access.admissions.get(),5);
    access.revoked.set(true);
    assert_eq!(backend.read_tool(file.path(),&access,"get_due_forecast",json!({"days":2}))
        .unwrap_err().code,"permission_denied");
    assert_eq!(access.admissions.get(),6);assert_eq!(access.checks.get(),6);
}

#[test]
fn native_transaction_budget_expands_only_the_named_collection_reads() {
    let c=fixture();let file=tempfile::NamedTempFile::new().unwrap();
    c.execute("VACUUM main INTO ?1",[file.path().to_str().unwrap()]).unwrap();drop(c);
    let backend=backend();let access=ReadAccess::new();
    for name in ["get_review_history","get_card_history","get_collection_stats","get_study_activity",
        "get_due_forecast","search_cards","search_cards_advanced","count_cards","simulate_workload",
        "get_sync_status","get_cards","check_collection"] {
        // Recursive generation exceeds the ordinary 2M-instruction allowance
        // without relying on machine speed or a wall-clock timeout.
        let result=backend.transaction_inner(file.path(),&access,false,false,Some(name),|c,_| {
            c.query_row("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<180000)
                SELECT sum(i) FROM n",[],|r|r.get::<_,i64>(0)).map_err(sql_error)
        },None);
        if matches!(name,"get_sync_status"|"get_cards"|"check_collection") {
            assert_eq!(result.unwrap_err().code,"result_too_large","{name}");
        } else {
            assert_eq!(result.unwrap(),16_200_090_000,"{name}");
        }
    }
}

#[test]
fn exact_native_aggregates_cover_twenty_three_thousand_cards_and_six_hundred_thousand_events() {
    let c=fixture();
    c.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1) UNION ALL SELECT id+1 FROM n WHERE id<23000)
        INSERT INTO cards SELECT id,id,1,0,0,0,2,2,31,21,2500,0,0,0,0,0,0,'' FROM n;").unwrap();
    // 100001 groups of six known events: three rated reviews (including a
    // nonrescheduling cram), one unrated review, one manual, one rescheduled.
    // Only the learning success and review failure are retention eligible.
    c.execute("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<600005)
        INSERT INTO revlog SELECT ?1+i,(i%23000)+1,0,
            CASE i%6 WHEN 0 THEN 3 WHEN 1 THEN 1 WHEN 2 THEN 0 WHEN 3 THEN 3 ELSE 0 END,
            7,7,CASE i%6 WHEN 3 THEN 0 ELSE 500 END,60000,i%6 FROM n",
        [(NEXT-3600)*1000]).unwrap();
    review(&c,(NEXT-DAY-3600)*1000,1,1,1,7,123,500);
    review(&c,(NEXT-2*DAY+1)*1000,1,5,0,0,0,0);
    // This whole second is outside B3's two-day range, including its millis.
    review(&c,(NEXT-2*DAY)*1000+999,1,1,1,7,999,500);
    // Deleted-card history and future rows still count in collection scope.
    review(&c,(NEXT+DAY)*1000,999999,0,3,7,7,500);
    let changes=c.total_changes();
    let expected=json!({"reviews":400006,"rated_reviews":300005,"answer_time_ms":24_000_240_130_u64,
        "manual_events":100001,"rescheduled_events":100002,
        "retention":{"passed":100002,"failed":100002,"ratio":0.5}});
    let stats=run(&c,"get_collection_stats",json!({"days":2}));
    assert_eq!(stats["exact"],true);
    assert_eq!(stats["cards"],23000);assert_eq!(stats["notes_with_cards"],23000);
    assert_eq!(stats["including_inactive"]["mature"],23000);
    assert_eq!(stats["activity"],expected);
    let activity=run(&c,"get_study_activity",json!({"days":2}));
    assert_eq!(activity["exact"],true);assert_eq!(activity["activity"],expected);
    assert_eq!(activity["buckets"][0],json!({"day_offset":-1,"reviews":1,"rated_reviews":1,
        "answer_time_ms":123,"manual_events":0,"rescheduled_events":1,
        "retention":{"passed":0,"failed":1,"ratio":0.0}}));
    assert_eq!(activity["buckets"][1]["reviews"],400005);
    assert_eq!(activity["buckets"][1]["retention"]["passed"],100002);
    assert_eq!(activity["buckets"][1]["retention"]["failed"],100001);
    let forecast=run(&c,"get_due_forecast",json!({"days":2}));
    assert_eq!(forecast["buckets"],json!([{"day_offset":0,"cards":0},{"day_offset":1,"cards":23000}]));
    assert_eq!(c.total_changes(),changes);
}

#[test]
fn sparse_card_pages_seek_the_index_before_limiting_candidates() {
    use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
    let mut c=fixture();
    c.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<500002)
        INSERT INTO revlog SELECT id,2,0,3,7,7,500,100,1 FROM n;").unwrap();
    review(&c,0,BIG,1,3,7,100,500);
    review(&c,1,BIG,1,3,7,100,500);
    review(&c,i64::MAX,BIG,1,3,7,100,500);
    let ticks=Arc::new(AtomicUsize::new(0));let hook=ticks.clone();
    // A rowid scan of half a million unrelated reviews cannot fit this SQL
    // instruction allowance. Index metadata and three sought rows fit easily.
    c.progress_handler(100,Some(move ||hook.fetch_add(1,Ordering::Relaxed)>=1000)).unwrap();
    for name in ["get_card_history","get_review_history"] {
        let mut args=json!({"card_id":BIG.to_string(),"limit":2});
        let first=run(&c,name,args.clone());
        assert_eq!(first["events"].as_array().unwrap().iter().map(|e|e["review_id"].clone())
            .collect::<Vec<_>>(),vec![json!(i64::MAX.to_string()),json!("1")]);
        assert!(first.get("scan_incomplete").is_none());
        args["cursor"]=first["next_cursor"].clone();assert!(args["cursor"].is_string());
        let last=run(&c,name,args);
        assert_eq!(last["events"].as_array().unwrap().len(),1);
        assert_eq!(last["events"][0]["review_id"],"0");assert!(last["next_cursor"].is_null());
    }
    assert!(ticks.load(Ordering::Relaxed)<1000);
    c.progress_handler(0,None::<fn()->bool>).unwrap();
}

#[test]
fn native_sql_filters_preserve_kind_normalization_and_current_or_original_decks() {
    let c=fixture();
    card(&c,1,4,1,2,2,31,31,7);card(&c,2,2,0,2,2,31,0,7);card(&c,3,3,0,2,2,31,0,7);
    for (id,cid,kind) in [(1,1,260),(2,2,-252),(3,3,4),(4,1,6),(5,2,256),(6,2,1)] {
        review(&c,id,cid,kind,3,7,100,500);
    }
    review(&c,7,2,1,3,7,100,500);
    c.execute("UPDATE revlog SET type=1.5 WHERE id=7",[]).unwrap();
    for (kind,expected) in [(4,vec!["2","1"]),(0,vec!["7","5","4"])] {
        let mut args=json!({"deck_id":"1","include_descendants":true,"kind":kind,"limit":1,
            "start_time_ms":"1","end_time_ms":"8"});
        let mut found=Vec::new();
        loop {
            let page=run(&c,"get_review_history",args.clone());
            assert!(page.get("scan_incomplete").is_none());
            found.extend(page["events"].as_array().unwrap().iter().map(|e|e["review_id"].as_str().unwrap().to_string()));
            if page["next_cursor"].is_null() {break;}
            args["cursor"]=page["next_cursor"].clone();
        }
        assert_eq!(found,expected);
    }
    assert_eq!(run(&c,"get_review_history",json!({"card_id":"1","kind":4}))["events"][0]["review_id"],"1");
}

#[test]
fn unsuitable_or_missing_card_indexes_keep_sparse_scans_bounded_and_resumable() {
    for index in ["", "CREATE INDEX ix_revlog_cid ON revlog(cid,type)",
        "CREATE INDEX ix_revlog_cid ON revlog(cid) WHERE cid=2",
        "CREATE INDEX ix_revlog_cid ON revlog(cid COLLATE NOCASE)",
        "CREATE INDEX ix_revlog_cid ON revlog((cid+0))"] {
        let c=fixture();
        review(&c,1,BIG,1,3,7,100,500);
        c.execute("WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<?1)
            INSERT INTO revlog SELECT id,2,0,3,7,7,500,100,1 FROM n",[PAGE_WORK as i64+2]).unwrap();
        c.execute_batch("DROP INDEX ix_revlog_cid").unwrap();
        if !index.is_empty() {c.execute_batch(index).unwrap();}
        assert!(!card_history_index(&c).unwrap());
        let first=run(&c,"get_card_history",json!({"card_id":BIG.to_string()}));
        assert_eq!(first["events"],json!([]));assert_eq!(first["scan_incomplete"],true);
        assert!(first["next_cursor"].is_string());
        let last=run(&c,"get_card_history",json!({"card_id":BIG.to_string(),"cursor":first["next_cursor"]}));
        assert_eq!(last["events"].as_array().unwrap().len(),1);
        assert_eq!(last["events"][0]["review_id"],"1");assert!(last["next_cursor"].is_null());
    }
}

#[test]
fn native_descriptors_and_default_history_pages_match_the_effective_limits() {
    let c=fixture();for n in 1..=PAGE_DEFAULT+1 {review(&c,n,1,1,3,7,100,500);}
    let out=run(&c,"get_review_history",json!({}));
    assert_eq!(out["events"].as_array().unwrap().len(),PAGE_DEFAULT as usize);
    assert!(out["next_cursor"].is_string());
    for (name,description,schema) in descriptors() {
        if name.ends_with("history") {
            assert_eq!(schema["properties"]["limit"]["maximum"],PAGE_MAX);
            assert_eq!(schema["properties"]["limit"]["default"],PAGE_DEFAULT);
            assert!(description.contains("10000 keyset candidates"));
        } else if name!="get_sync_status" {assert!(description.contains("2500000 examined rows"));}
    }
}
