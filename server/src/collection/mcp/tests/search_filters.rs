// SPDX-License-Identifier: MIT
use super::*;
use std::{sync::Arc, time::{Duration, Instant}};

fn ids(page: &SearchResult) -> Vec<String> { page.notes.iter().map(|n|n.note_id.clone()).collect() }
fn search(f: &Fixture, input: SearchInput) -> SearchResult {
    f.backend.search_notes(&f.path,&f.access,input).unwrap()
}
fn index(f: &Fixture) -> Arc<SearchIndex> {
    let tx=f.db.unchecked_transaction().unwrap();
    Arc::new(SearchIndex::build(&tx,Instant::now()+Duration::from_secs(60)).unwrap())
}
fn cursor_page(f: &Fixture, cursor: &str) -> tokens::Page {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let payload=URL_SAFE_NO_PAD.decode(cursor.split_once('.').unwrap().0).unwrap();
    let page:tokens::Page=serde_json::from_slice(&payload).unwrap();
    f.backend.page(Some(cursor),&f.access.context,"search_notes",&page.shape).unwrap().unwrap()
}
fn traverse(mut fetch: impl FnMut(Option<String>) -> SearchResult) -> (Vec<String>,bool) {
    let mut cursor=None;let mut seen=Vec::new();let mut incomplete=false;
    for _ in 0..1000 {
        let page=fetch(cursor.clone());
        if page.scan_incomplete { assert!(page.next_cursor.is_some());incomplete=true; }
        seen.extend(ids(&page));
        if page.next_cursor.is_none() { return (seen,incomplete); }
        assert_ne!(cursor,page.next_cursor);cursor=page.next_cursor;
    }
    panic!("bounded generated traversal must exhaust");
}
fn metadata_fixture() -> Fixture {
    let f=Fixture::deck_search();
    f.db.execute_batch("INSERT INTO notetypes SELECT 11,'Other generated type',mtime_secs,usn,config FROM notetypes WHERE id=10;
        INSERT INTO fields SELECT 11,ord,name,config FROM fields WHERE ntid=10;
        INSERT INTO templates SELECT 11,ord,name,mtime_secs,usn,config FROM templates WHERE ntid=10;
        UPDATE notes SET mid=11,mod=0;
        UPDATE notes SET mid=10,mod=id-1990 WHERE id IN (2000,2002,2004);").unwrap();
    f
}
fn filters() -> SearchInput {
    SearchInput {note_type_id:Some("10".into()),added_since:Some("1970-01-01T00:00:02Z".into()),
        added_before:Some("1970-01-01T00:00:02.005Z".into()),edited_since:Some("1970-01-01T00:00:10Z".into()),
        edited_before:Some("1970-01-01T00:00:15Z".into()),..Default::default()}
}

#[test]
fn filter_combinations_and_orders_traverse_each_driver_without_skips() {
    // Streamed, derived, cold scoped SQL, and forced global keyset fallback.
    for driver in 0..4 {
        let mut f=metadata_fixture();
        if driver==3 { f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap(); }
        let derived=(driver==1).then(||index(&f));
        if driver>=2 {
            let budget=read::DeckBudget::install(&mut f.db).unwrap();
            assert_eq!(read::deck_candidates(&f.db,2,read::IdWindow::default(),SearchOrder::NewestFirst,&budget).unwrap().is_some(),driver==2);
        }
        for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
            for mask in if driver==1 {1..8} else {0..4} {
                // The streamed driver has no deck. Derived requests exercise
                // complete text, tag and deck postings, alone and combined.
                let request=SearchInput {order:Some(order),limit:Some(1),
                    deck_id:(driver>=2 || driver==1 && mask&4!=0).then(||"2".into()),
                    query:(mask&1!=0).then(||"Needle [a.b] deck:1".into()),
                    tag:(mask&2!=0).then(||"chosen".into()),..filters()};
                let (seen,_)=traverse(|cursor| {
                    f.backend.search_notes_with_index(&f.path,&f.access,SearchInput {cursor,..request.clone()},|_| {
                        if let Some(ref i)=derived {assert!(i.candidates(request.deck_id.as_deref().map(|d|d.parse().unwrap()),request.tag.as_deref(),request.query.as_deref()).is_some());}
                        derived.clone()
                    }).unwrap()
                });
                let expected=match order {SearchOrder::OldestFirst=>vec!["2000","2002","2004"],SearchOrder::NewestFirst=>vec!["2004","2002","2000"]};
                assert_eq!(seen,expected,"driver {driver}, mask {mask}, order {order:?}");
            }
        }
        // note_type_id alone (the deck is the driver selector for scoped paths).
        for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
            let request=SearchInput {note_type_id:Some("10".into()),order:Some(order),
                deck_id:(driver!=0).then(||"2".into()),limit:Some(2),..Default::default()};
            let (seen,incomplete)=traverse(|cursor| f.backend.search_notes_with_index(&f.path,&f.access,
                SearchInput {cursor,..request.clone()},|_|derived.clone()).unwrap());
            let expected=match order {SearchOrder::OldestFirst=>vec!["2000","2002","2004"],SearchOrder::NewestFirst=>vec!["2004","2002","2000"]};
            assert_eq!(seen,expected);
            if driver==3 && order==SearchOrder::OldestFirst {assert!(incomplete);}
        }
    }
}

#[test]
fn exact_millisecond_second_edges_and_normalized_cursor_shapes() {
    let f=metadata_fixture();
    for (since,before,expected) in [
        ("1970-01-01T00:00:02.000999999Z","1970-01-01T00:00:02.004999999Z",vec!["2000","2002"]),
        ("1970-01-01T01:00:02.002000001+01:00","1970-01-01T00:00:02.004Z",vec!["2002"]),
        ("1970-01-01T00:00:02.004Z","1970-01-01T00:00:02.005Z",vec!["2004"]),
    ] {
        assert_eq!(ids(&search(&f,SearchInput {added_since:Some(since.into()),added_before:Some(before.into()),..filters()})),expected);
    }
    for (since,before,expected) in [
        ("1970-01-01T00:00:10.999999999Z","1970-01-01T00:00:14.999999999Z",vec!["2000","2002"]),
        ("1970-01-01T00:00:12Z","1970-01-01T00:00:14Z",vec!["2002"]),
        ("1970-01-01T00:00:14Z","1970-01-01T00:00:15Z",vec!["2004"]),
    ] {
        assert_eq!(ids(&search(&f,SearchInput {edited_since:Some(since.into()),edited_before:Some(before.into()),..filters()})),expected);
    }
    for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
        let base=SearchInput {order:Some(order),limit:Some(1),..filters()};
        let first=search(&f,base.clone());let cursor=first.next_cursor.unwrap();
        for change in [serde_json::json!({"query":"Needle"}),serde_json::json!({"deck_id":"2"}),serde_json::json!({"tag":"chosen"}),
            serde_json::json!({"note_type_id":"11"}),serde_json::json!({"added_since":"1970-01-01T00:00:02.001Z"}),
            serde_json::json!({"added_before":"1970-01-01T00:00:02.006Z"}),serde_json::json!({"edited_since":"1970-01-01T00:00:11Z"}),
            serde_json::json!({"edited_before":"1970-01-01T00:00:16Z"}),serde_json::json!({"order":if order==SearchOrder::OldestFirst {"newest_first"} else {"oldest_first"}})] {
            let mut value=serde_json::to_value(&base).unwrap();
            // Serialize omits no optional members, whereas parsing forbids null.
            value.as_object_mut().unwrap().retain(|_,v|!v.is_null());
            value["cursor"]=serde_json::json!(cursor);
            value.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let input:SearchInput=serde_json::from_value(value).unwrap();
            assert_eq!(f.backend.search_notes(&f.path,&f.access,input).unwrap_err().code,"invalid_input");
        }
        let normalized=search(&f,SearchInput {cursor:Some(cursor),added_since:Some("1970-01-01T01:00:02.000999999+01:00".into()),
            edited_before:Some("1970-01-01T00:00:15.999999999Z".into()),..base});
        assert_eq!(ids(&normalized),["2002"]);
    }
    for value in [serde_json::json!({"added_since":"bad"}),serde_json::json!({"edited_since":"1970-01-01"}),
        serde_json::json!({"added_since":"1970-01-01T00:00:02Z","added_before":"1970-01-01T00:00:01Z"}),
        serde_json::json!({"edited_since":"1970-01-01T00:00:01Z","edited_before":"1970-01-01T00:00:01.999Z"}),
        serde_json::json!({"note_type_id":"0"})] {
        assert_eq!(f.backend.search_notes(&f.path,&f.access,serde_json::from_value(value).unwrap()).unwrap_err().code,"invalid_input");
    }
}

#[test]
fn unfiltered_listing_metadata_only_scan_budget_and_narrowed_primary_key() {
    let f=metadata_fixture();
    for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
        let limits=read::ScanLimits {candidates:2,bytes:0,duration:Duration::from_secs(60)};
        let (seen,incomplete)=traverse(|cursor|f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,
            SearchInput {cursor,order:Some(order),limit:Some(3),..Default::default()},limits).unwrap());
        let mut expected:Vec<String>=f.db.prepare(&format!("SELECT id FROM notes ORDER BY id {}",order.sql())).unwrap()
            .query_map([],|r|Ok(r.get::<_,i64>(0)?.to_string())).unwrap().map(|r|r.unwrap()).collect();
        assert_eq!(seen,expected);assert!(incomplete);
        // No text filter: even a zero text budget visits every candidate in one
        // page, rather than consuming one row per page through byte stops.
        let all=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,
            SearchInput {order:Some(order),note_type_id:Some("999".into()),..Default::default()},
            read::ScanLimits {candidates:1000,bytes:0,..limits}).unwrap();
        assert!(all.notes.is_empty());assert!(all.next_cursor.is_none());assert!(!all.scan_incomplete);
        expected.retain(|id|["2000","2002","2004"].contains(&id.as_str()));
        // Rows below the range hold an invalid note type that every driver must skip.
        f.db.execute("UPDATE notes SET mid='generated-invalid-mid' WHERE id<2000",[]).unwrap();
        let page=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,
            SearchInput {order:Some(order),..filters()},read::ScanLimits {candidates:5,bytes:0,..limits}).unwrap();
        assert_eq!(ids(&page),expected);assert!(page.next_cursor.is_none());assert!(!page.scan_incomplete);
        f.db.execute("UPDATE notes SET mid=11 WHERE id<2000",[]).unwrap();
    }
}

#[test]
fn metadata_filters_precede_full_record_and_layout_reads() {
    let f=metadata_fixture();
    // All nonmatching metadata rows have invalid layouts and fields that could
    // not be decoded as text. Matching rows still have authoritative limits.
    f.db.execute("UPDATE notes SET mid=999,flds=x'ff',mod=0 WHERE mid!=10",[]).unwrap();
    for driver in 0..4 {
        if driver==3 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        let derived=(driver==1).then(||index(&f));
        if let Some(ref i)=derived {assert!(i.candidates(Some(2),None,None).is_some());}
        let request=SearchInput {deck_id:(driver!=0).then(||"2".into()),note_type_id:Some("10".into()),..Default::default()};
        let fetch=|input|f.backend.search_notes_with_index(&f.path,&f.access,input,|_|derived.clone()).unwrap();
        let page=fetch(request.clone());
        // The global fallback can stop before the late matches; traverse it.
        let (seen,_)=traverse(|cursor|fetch(SearchInput {cursor,..request.clone()}));
        assert_eq!(seen,["2000","2002","2004"]);
        if driver<3 {assert_eq!(ids(&page),seen);}
    }
    f.db.execute("UPDATE notes SET mod='generated-invalid-mod' WHERE id=2000",[]).unwrap();
    assert_eq!(f.backend.search_notes(&f.path,&f.access,filters()).unwrap_err().code,"unsupported_collection");
}

#[test]
fn timestamps_are_derived_without_changing_revisions_and_omit_out_of_range() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    let before=f.exact("1000");let stamp=f.stamp();
    assert_eq!(before.added_at.as_deref(),Some("1970-01-01T00:00:01.000Z"));
    assert_eq!(before.edited_at.as_deref(),Some("1970-01-01T00:00:01Z"));
    let page=search(&f,SearchInput::default());assert_eq!(page.notes[0],before);assert_eq!(f.stamp(),stamp);
    let stored=read::stored_note(&f.db,1000).unwrap().unwrap();let nt=read::notetype(&f.db,10).unwrap();
    assert_eq!(before.revision,f.backend.revision(&f.access.context,&read::revision_state(stored.state,&nt)).unwrap());
    for (id,modified,added,edited) in [
        (253_402_300_799_999i64,253_402_300_799i64,Some("9999-12-31T23:59:59.999Z"),Some("9999-12-31T23:59:59Z")),
        (253_402_300_800_000,253_402_300_800,None,None),
        (i64::MAX,-1,None,None),
    ] {
        f.db.execute("INSERT INTO notes SELECT ?1,printf('generated-%d',?1),mid,?2,usn,tags,flds,sfld,csum,flags,data FROM notes WHERE id=1000",params![id,modified]).unwrap();
        let note=f.exact(&id.to_string());assert_eq!(note.added_at.as_deref(),added);assert_eq!(note.edited_at.as_deref(),edited);
        let json=serde_json::to_value(note).unwrap();assert_eq!(json.get("added_at").is_some(),added.is_some());assert_eq!(json.get("edited_at").is_some(),edited.is_some());
    }
    for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
        let (seen,_)=traverse(|cursor|search(&f,SearchInput {order:Some(order),limit:Some(1),cursor,..Default::default()}));
        let mut expected=vec!["1000".to_owned(),"253402300799999".into(),"253402300800000".into(),i64::MAX.to_string()];
        if order==SearchOrder::NewestFirst {expected.reverse();}assert_eq!(seen,expected);
    }
}

#[test]
fn byte_fit_continuation_in_both_orders_through_every_driver() {
    for driver in 0..4 {
        let f=Fixture::new();let text="\"".repeat(120000);
        for id in 1000..1003 { f.create(&text,vec!["chosen".into()],id).unwrap(); }
        if driver==3 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        let derived=(driver==1).then(||index(&f));
        for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
            let request=SearchInput {order:Some(order),deck_id:(driver!=0).then(||"1".into()),
                query:Some("\"".into()),tag:Some("chosen".into()),note_type_id:Some("10".into()),..Default::default()};
            let first=f.backend.search_notes_with_index(&f.path,&f.access,request.clone(),|_|derived.clone()).unwrap();
            assert_eq!(first.notes.len(),2);assert!(!first.scan_incomplete);
            let last=f.backend.search_notes_with_index(&f.path,&f.access,SearchInput {cursor:first.next_cursor.clone(),..request},|_|derived.clone()).unwrap();
            assert!(!last.scan_incomplete);assert!(last.next_cursor.is_none());
            let mut seen=ids(&first);seen.extend(ids(&last));
            assert_eq!(seen,match order {SearchOrder::OldestFirst=>vec!["1000","1001","1002"],SearchOrder::NewestFirst=>vec!["1002","1001","1000"]});
        }
    }
}

#[test]
fn scoped_candidate_caps_and_tiny_streamed_stops_preserve_both_directions() {
    for driver in 0..3 {
        let f=metadata_fixture();
        if driver==2 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        let derived=(driver==0).then(||index(&f));
        for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
            let (seen,incomplete)=traverse(|cursor| f.backend.search_notes_with_index(&f.path,&f.access,
                SearchInput {deck_id:Some("1".into()),note_type_id:Some("999".into()),order:Some(order),cursor,..Default::default()},
                |_|derived.clone()).unwrap());
            assert!(seen.is_empty());assert!(incomplete,"driver {driver}, {order:?}");
        }
    }
    let f=metadata_fixture();
    for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
        for limits in [
            read::ScanLimits {candidates:1,bytes:usize::MAX,duration:Duration::from_secs(60)},
            read::ScanLimits {candidates:1000,bytes:0,duration:Duration::from_secs(60)},
            read::ScanLimits {candidates:1000,bytes:usize::MAX,duration:Duration::ZERO},
        ] {
            let (seen,incomplete)=traverse(|cursor|f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,
                SearchInput {order:Some(order),cursor,query:Some("Needle".into()),..filters()},limits).unwrap());
            assert_eq!(seen,match order {SearchOrder::OldestFirst=>vec!["2000","2002","2004"],SearchOrder::NewestFirst=>vec!["2004","2002","2000"]});
            assert!(incomplete);
        }
    }
}

#[test]
fn added_interval_is_applied_before_candidates_in_all_four_drivers() {
    for driver in 0..4 {
        let mut f=metadata_fixture();
        let derived=(driver==1).then(||index(&f));
        if driver==3 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        f.db.execute("UPDATE notes SET mid='generated-invalid-mid' WHERE id<2002 OR id>=2004",[]).unwrap();
        for order in [SearchOrder::OldestFirst,SearchOrder::NewestFirst] {
            let request=SearchInput {order:Some(order),deck_id:(driver!=0).then(||"2".into()),
                added_since:Some("1970-01-01T00:00:02.002Z".into()),added_before:Some("1970-01-01T00:00:02.004Z".into()),..filters()};
            if driver==2 {
                let budget=read::DeckBudget::install(&mut f.db).unwrap();
                let selected=read::deck_candidates(&f.db,2,read::IdWindow {lower:2001,upper:2003},order,&budget).unwrap().unwrap();
                assert_eq!(selected,match order {SearchOrder::OldestFirst=>vec![2002,2003],SearchOrder::NewestFirst=>vec![2003,2002]});
            }
            let page=f.backend.search_notes_with_index(&f.path,&f.access,request,|_|derived.clone()).unwrap();
            assert_eq!(ids(&page),["2002"]);assert!(page.next_cursor.is_none());assert!(!page.scan_incomplete);
        }
    }
}

#[test]
fn metadata_only_stream_keeps_raw_size_and_full_matching_record_limits() {
    let f=metadata_fixture();
    let large="x".repeat(MAX_RECORD_BYTES+1);
    f.db.execute("UPDATE notes SET flds=?1 WHERE id=2001",[large]).unwrap();
    let request=||SearchInput {added_since:Some("1970-01-01T00:00:02Z".into()),..filters()};
    assert_eq!(ids(&search(&f,request())),["2000","2002","2004"]);
    // Metadata rejection avoids full-record limits; the same row selected as a
    // match still fails before returning fields, and oversized raw rows fail.
    assert_eq!(f.backend.search_notes(&f.path,&f.access,SearchInput {note_type_id:Some("11".into()),
        edited_since:None,edited_before:None,..request()}).unwrap_err().code,"result_too_large");
    f.db.execute("UPDATE notes SET data=?1 WHERE id=2001",["x".repeat(MAX_OBJECT_BYTES+1)]).unwrap();
    assert_eq!(f.backend.search_notes(&f.path,&f.access,request()).unwrap_err().code,"result_too_large");
}

#[test]
fn exact_lookup_refuses_every_other_search_member() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    for extra in [serde_json::json!({"query":"generated"}),serde_json::json!({"deck_id":"1"}),serde_json::json!({"tag":"chosen"}),
        serde_json::json!({"note_type_id":"10"}),serde_json::json!({"order":"oldest_first"}),serde_json::json!({"limit":20}),
        serde_json::json!({"cursor":"generated"}),serde_json::json!({"added_since":"1970-01-01T00:00:00Z"}),
        serde_json::json!({"added_before":"1970-01-01T00:00:02Z"}),serde_json::json!({"edited_since":"1970-01-01T00:00:00Z"}),
        serde_json::json!({"edited_before":"1970-01-01T00:00:02Z"})] {
        let mut value=extra;value["note_id"]=serde_json::json!("1000");
        assert_eq!(f.backend.search_notes(&f.path,&f.access,serde_json::from_value(value).unwrap()).unwrap_err().code,"invalid_input");
    }
}

#[test]
fn streamed_byte_stop_defers_noninteger_metadata_until_the_next_page() {
    for column in ["mid","mod"] {
        let f=Fixture::new();
        for id in 1000..1002 {f.create("generated",vec![],id).unwrap();}
        f.db.execute(&format!("UPDATE notes SET {column}='generated-invalid-metadata' WHERE id=1001"),[]).unwrap();
        let bytes=usize::try_from(f.db.query_row::<i64,_,_>("SELECT octet_length(flds)+octet_length(tags) FROM notes WHERE id=1000",[],|r|r.get(0)).unwrap()).unwrap();
        let request=SearchInput {query:Some("generated".into()),..Default::default()};
        let limits=read::ScanLimits {candidates:10,bytes,duration:Duration::from_secs(60)};
        let first=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,request.clone(),limits).unwrap();
        assert_eq!(ids(&first),["1000"]);assert!(first.scan_incomplete);
        let cursor=first.next_cursor.unwrap();assert_eq!(cursor_page(&f,&cursor).after,1000);
        let error=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,
            SearchInput {cursor:Some(cursor),..request.clone()},limits).unwrap_err();
        assert_eq!((error.code,error.mcp_detail),("unsupported_collection",Some(Detail::SqliteAccess)));
        // A partly used budget that the invalid row would exceed also stops first.
        let partial=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,request.clone(),
            read::ScanLimits {bytes:bytes+1,..limits}).unwrap();
        assert_eq!(ids(&partial),["1000"]);assert!(partial.scan_incomplete);
        // With spare work capacity the same row is examined on the first page.
        let error=f.backend.test_search_notes_with_scan_limits(&f.path,&f.access,request,
            read::ScanLimits {bytes:usize::MAX,..limits}).unwrap_err();
        assert_eq!((error.code,error.mcp_detail),("unsupported_collection",Some(Detail::SqliteAccess)));
    }
}

#[test]
fn scoped_metadata_candidate_refuses_noninteger_mod_with_or_without_edited_bounds() {
    for driver in 0..3 {
        let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
        let derived=(driver==1).then(||index(&f));
        if driver==2 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        for value in [rusqlite::types::Value::Text("generated-invalid-mod".into()),
            rusqlite::types::Value::Real(1.5),rusqlite::types::Value::Blob(vec![0xff])] {
            f.db.execute("UPDATE notes SET mod=?1 WHERE id=1000",[value]).unwrap();
            for edited in [false,true] {
                for note_type in [false,true] {
                    let request=SearchInput {deck_id:Some("1".into()),note_type_id:note_type.then(||"10".into()),
                        edited_since:edited.then(||"1970-01-01T00:00:00Z".into()),..Default::default()};
                    let error=f.backend.search_notes_with_index(&f.path,&f.access,request,|_|derived.clone()).unwrap_err();
                    assert_eq!((error.code,error.mcp_detail),("unsupported_collection",Some(Detail::SqliteAccess)));
                }
            }
        }
    }
}

#[test]
fn newest_first_extreme_ids_and_epoch_added_bounds_through_every_driver() {
    for driver in 0..4 {
        let mut f=Fixture::new();f.create("generated",vec!["chosen".into()],1).unwrap();
        f.db.execute("INSERT INTO notes SELECT ?1,'generated-max',mid,mod,usn,tags,flds,sfld,csum,flags,data FROM notes WHERE id=1",[i64::MAX]).unwrap();
        f.db.execute("INSERT INTO cards SELECT ?1,?1,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=1",[i64::MAX]).unwrap();
        let derived=(driver==1).then(||index(&f));
        if driver==3 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        if driver>=2 {
            let budget=read::DeckBudget::install(&mut f.db).unwrap();
            let selected=read::deck_candidates(&f.db,1,read::IdWindow::default(),SearchOrder::NewestFirst,&budget).unwrap();
            if driver==2 {assert_eq!(selected.unwrap(),[i64::MAX,1]);} else {assert!(selected.is_none());}
        }
        let request=SearchInput {order:Some(SearchOrder::NewestFirst),limit:Some(1),
            deck_id:(driver>=2).then(||"1".into()),tag:(driver==1).then(||"chosen".into()),
            added_since:Some("1970-01-01T00:00:00Z".into()),..Default::default()};
        let fetch=|input|f.backend.search_notes_with_index(&f.path,&f.access,input,|_|derived.clone()).unwrap();
        let first=fetch(request.clone());assert_eq!(ids(&first),[i64::MAX.to_string()]);
        let page=cursor_page(&f,first.next_cursor.as_deref().unwrap());assert_eq!(page.after,i64::MAX);
        let last=fetch(SearchInput {cursor:first.next_cursor,..request.clone()});
        assert_eq!(ids(&last),["1"]);assert!(last.next_cursor.is_none());assert!(!last.scan_incomplete);
        // Explicitly resume after ID 1 to exercise upper=0 without underflow.
        let exhausted=f.backend.page_token(&f.access.context,"search_notes",&page.shape,0,1).unwrap();
        let empty=fetch(SearchInput {cursor:Some(exhausted),..request.clone()});
        assert!(empty.notes.is_empty());assert!(empty.next_cursor.is_none());assert!(!empty.scan_incomplete);
        let empty=fetch(SearchInput {added_before:Some("1970-01-01T00:00:00.001Z".into()),..request});
        assert!(empty.notes.is_empty());assert!(empty.next_cursor.is_none());assert!(!empty.scan_incomplete);
    }
}

#[test]
fn newest_first_scoped_work_byte_stop_keeps_the_unexamined_note() {
    for driver in 0..3 {
        let mut f=Fixture::new();f.create(&"x".repeat(120000),vec![],1000).unwrap();
        f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1020)
            INSERT INTO notes SELECT n.id,printf('generated-%d',n.id),mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000;
            WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1020)
            INSERT INTO cards SELECT n.id,n.id,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM n CROSS JOIN cards WHERE cards.id=1000;").unwrap();
        let matching=format!("needle{}\u{1f}generated answer\u{1f}","x".repeat(119994));
        f.db.execute("UPDATE notes SET flds=?1 WHERE id=1020 OR id<=1003",[matching]).unwrap();
        let derived=(driver==0).then(||index(&f));
        if let Some(ref i)=derived {assert!(i.candidates(Some(1),None,Some("needle")).is_some());}
        if driver==2 {f.db.execute_batch("DROP INDEX ix_cards_sched").unwrap();}
        if driver!=0 {
            let budget=read::DeckBudget::install(&mut f.db).unwrap();
            assert_eq!(read::deck_candidates(&f.db,1,read::IdWindow::default(),SearchOrder::NewestFirst,&budget).unwrap().is_some(),driver==1);
        }
        let bytes=usize::try_from(f.db.query_row::<i64,_,_>("SELECT octet_length(flds)+octet_length(tags) FROM notes WHERE id=1020",[],|r|r.get(0)).unwrap()).unwrap();
        let examined=MAX_PAGE_WORK_BYTES/bytes;assert_eq!(examined,17);
        let request=SearchInput {deck_id:Some("1".into()),query:Some("needle".into()),
            order:Some(SearchOrder::NewestFirst),limit:Some(50),..Default::default()};
        let fetch=|input|f.backend.search_notes_with_index(&f.path,&f.access,input,|_|derived.clone()).unwrap();
        let first=fetch(request.clone());assert_eq!(ids(&first),["1020"]);assert!(first.scan_incomplete);
        let cursor=first.next_cursor.unwrap();assert_eq!(cursor_page(&f,&cursor).after,1020-examined as i64+1);
        let last=fetch(SearchInput {cursor:Some(cursor),..request});
        assert_eq!(ids(&last),["1003","1002","1001","1000"]);
        assert!(last.next_cursor.is_none());assert!(!last.scan_incomplete);
    }
}

#[test]
fn newest_first_cursors_move_between_completed_postings_and_cold_drivers() {
    for deck in [false,true] {
        for warm_first in [false,true] {
            let f=metadata_fixture();
            let mut derived=warm_first.then(||index(&f));
            let request=SearchInput {deck_id:deck.then(||"2".into()),query:Some("Needle [a.b] deck:1".into()),
                tag:Some("chosen".into()),order:Some(SearchOrder::NewestFirst),limit:Some(1),..filters()};
            let first=f.backend.search_notes_with_index(&f.path,&f.access,request.clone(),|_|derived.clone()).unwrap();
            assert_eq!(ids(&first),["2004"]);assert!(!first.scan_incomplete);
            if derived.is_none() {derived=Some(index(&f));}
            assert!(derived.as_ref().unwrap().candidates(deck.then_some(2),Some("chosen"),request.query.as_deref()).is_some());
            let second=f.backend.search_notes_with_index(&f.path,&f.access,
                SearchInput {cursor:first.next_cursor,..request.clone()},|_|if warm_first {None} else {derived.clone()}).unwrap();
            assert_eq!(ids(&second),["2002"]);assert!(!second.scan_incomplete);
            let (rest,_)=traverse(|cursor|f.backend.search_notes_with_index(&f.path,&f.access,
                SearchInput {cursor:cursor.or_else(||second.next_cursor.clone()),..request.clone()},|_|derived.clone()).unwrap());
            assert_eq!(rest,["2000"]);
        }
    }
}

#[test]
fn newest_first_cold_deck_vm_interrupt_falls_back_from_the_current_cursor() {
    let mut f=Fixture::deck_search();
    let request=SearchInput {deck_id:Some("2".into()),query:Some("Needle [a.b] deck:1".into()),
        order:Some(SearchOrder::NewestFirst),limit:Some(1),..Default::default()};
    let budget=read::DeckBudget::install(&mut f.db).unwrap();
    assert_eq!(read::deck_candidates(&f.db,2,read::IdWindow::default(),SearchOrder::NewestFirst,&budget).unwrap().unwrap(),[2004,2003,2002,2001,2000]);
    let first=search(&f,request.clone());assert_eq!(ids(&first),["2004"]);
    let cursor=first.next_cursor.unwrap();assert_eq!(cursor_page(&f,&cursor).after,2004);
    // Keep suitable indexes, but exceed the VM budget with orphan cards so
    // partial scoped IDs must be discarded on the continuation transaction.
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(10000) UNION ALL SELECT id+1 FROM n WHERE id<39999)
        INSERT INTO cards SELECT n.id,99999,2,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,0,flags,data FROM n CROSS JOIN cards WHERE cards.id=2001;").unwrap();
    {
        let tx=f.db.transaction().unwrap();
        assert!(read::deck_candidates(&tx,2,read::IdWindow {lower:0,upper:2003},SearchOrder::NewestFirst,&budget).unwrap().is_none());
        // Interruption must disarm the handler before ordinary/fallback work.
        let sum:i64=tx.query_row("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<20000) SELECT sum(x) FROM n",[],|r|r.get(0)).unwrap();
        assert_eq!(sum,200010000);tx.commit().unwrap();
    }
    let (seen,_)=traverse(|next|search(&f,SearchInput {cursor:next.or_else(||Some(cursor.clone())),..request.clone()}));
    assert_eq!(seen,["2002","2000"]);
}
