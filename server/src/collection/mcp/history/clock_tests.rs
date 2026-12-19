// SPDX-License-Identifier: MIT
use super::*;

#[test]
fn synced_offsets_winter_summer_and_exact_modern_and_legacy_rollover() {
    let c=fixture();
    // Created January 15, 2030 at 04:00 +01:00. Summer's synced
    // offset is independent of that creation offset.
    c.execute("UPDATE col SET crt=1894676400",[]).unwrap();
    setting(&c,"creationOffset",json!(-60));
    for (west,boundary,expected) in [(-60,1894762800,1),(-120,1910397600,182),
        (480,1894795200,1),(-345,1894745700,1)] {
        setting(&c,"localOffset",json!(west));
        for modern in [true,false] {
            if modern {setting(&c,"creationOffset",json!(-60));}
            else {c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();}
            let before=dump(&c);let changes=c.total_changes();
            let earlier=Timing::read(&c,boundary-1).unwrap();
            let exact=Timing::read(&c,boundary).unwrap();
            let later=Timing::read(&c,boundary+1).unwrap();
            // Legacy's creation date under -08:00 is January 14.
            let day=expected+u32::from(!modern && west==480);
            assert_eq!((earlier.today,earlier.next),(day-1,boundary));
            assert_eq!((exact.today,exact.next),(day,if modern {boundary+DAY}else{boundary}));
            assert_eq!((later.today,later.next),(day,boundary+DAY));
            assert_eq!(exact.value()["utc_offset_seconds"],-west*60);
            assert_eq!(exact.value()["basis"],"synced_local_offset");
            assert_eq!(dump(&c),before);assert_eq!(c.total_changes(),changes);
        }
    }
    // The creation date still uses creationOffset; legacy uses localOffset.
    c.execute("UPDATE col SET crt=1894660200",[]).unwrap();
    setting(&c,"localOffset",json!(-120));setting(&c,"creationOffset",json!(-60));
    assert_eq!(Timing::read(&c,1906509600).unwrap().today,138);
    c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();
    assert_eq!(Timing::read(&c,1906509600).unwrap().today,137);
}

#[test]
fn synced_offset_defaults_bounds_and_read_only_activity_cutoff() {
    let c=fixture();
    let baseline=Timing::read(&c,NOW).unwrap();
    for v in [json!(-1440),json!(1440),json!(2147483648_i64),json!("-60"),
        json!(-60.0),json!(true),json!(null)] {
        setting(&c,"localOffset",v);
        let t=Timing::read(&c,NOW).unwrap();
        assert_eq!((t.today,t.next),(baseline.today,baseline.next));
        assert_eq!(t.value()["basis"],"server_utc");
        assert_eq!(t.value()["utc_offset_seconds"],0);
    }
    for west in [-1439,0,1439] {
        setting(&c,"localOffset",json!(west));
        assert_eq!(Timing::read(&c,NOW).unwrap().value()["utc_offset_seconds"],-west*60);
    }
    c.execute("UPDATE config SET val='-60' WHERE key='localOffset'",[]).unwrap();
    assert_eq!(Timing::read(&c,NOW).unwrap().value()["basis"],"server_utc");
    setting(&c,"localOffset",json!(-120));
    // One B3 day starts just AFTER next-86400; changing the offset moves
    // the window by two hours without altering any history rows.
    review(&c,(NEXT-DAY-3600)*1000,1,1,3,7,100,500);
    let before=dump(&c);let changes=c.total_changes();
    let out=run(&c,"get_study_activity",json!({"days":1}));
    assert_eq!(out["activity"]["reviews"],1);
    assert_eq!(out["day_boundary"]["next_day_at_seconds"],(NEXT-7200).to_string());
    assert_eq!(dump(&c),before);assert_eq!(c.total_changes(),changes);
    for instant in [-1,253_402_300_800] {
        assert_eq!(Timing::read(&c,instant).unwrap_err().code,"unsupported_collection");
    }
}

#[test]
fn effective_burials_follow_marker_and_preserve_manual_same_day_state_without_writes() {
    let c=fixture();
    for (id,kind,queue,due,odid,odue) in [
        (1,2,-2,29,0,0),(2,2,-3,30,0,0),(3,1,-2,NOW,0,0),
        (4,3,-3,29,0,0),(5,0,-2,1,0,0),(6,2,-1,29,0,0),
        (7,2,-3,30,0,0),(8,2,-3,30,0,0),(9,2,-3,30,0,0),
        (10,2,-2,-100000,1,30)] {
        card(&c,id,if odid==0 {1}else{4},odid,kind,queue,due,odue,21);
    }
    c.execute("UPDATE cards SET mod=?1 WHERE id=7",[NEXT-DAY]).unwrap();
    c.execute("UPDATE cards SET mod=?1 WHERE id=8",[NOW+DAY]).unwrap();
    c.execute("UPDATE cards SET mod='unknown' WHERE id=9",[]).unwrap();
    for (marker,expired) in [(Some(json!(29)),true),(Some(json!(30)),false),
        (Some(json!(37)),false),(Some(json!(38)),true),(Some(json!(u32::MAX)),true),
        (None,true),(Some(json!("30")),true),(Some(json!(-1)),true),
        (Some(json!(30.0)),true),(Some(json!(4294967296_u64)),true)] {
        c.execute("DELETE FROM config WHERE key='lastUnburied'",[]).unwrap();
        if let Some(marker)=marker {setting(&c,"lastUnburied",marker);}
        let before=dump(&c);let changes=c.total_changes();
        let out=run(&c,"get_collection_stats",json!({}));
        assert_eq!(out["cards"],10);
        assert_eq!(out["stored_excluding_inactive"]["buried"],9);
        assert_eq!(out["excluding_inactive"]["buried"],if expired {3}else{9});
        assert_eq!(out["excluding_inactive"]["mature"],if expired {3}else{0});
        assert_eq!(out["excluding_inactive"]["new"],u64::from(expired));
        assert_eq!(out["excluding_inactive"]["learning"],u64::from(expired));
        assert_eq!(out["excluding_inactive"]["relearning"],u64::from(expired));
        assert_eq!(out["excluding_inactive"]["suspended"],1);
        assert_eq!(out["including_inactive"]["mature"],7);
        assert_eq!(out["including_inactive"]["buried"],0);
        assert_eq!(out["effective_excluding_inactive"],out["excluding_inactive"]);
        assert!(out["card_count_rules"].is_object());
        assert_eq!(out["burial_policy"]["d7_expired"],expired);
        let forecast=run(&c,"get_due_forecast",json!({"days":1}));
        assert_eq!(forecast["overdue_cards"],if expired {2}else{0});
        assert_eq!(forecast["buckets"][0]["cards"],if expired {3}else{0});
        assert_eq!(dump(&c),before);assert_eq!(c.total_changes(),changes);
    }
}

#[test]
fn exact_legacy_rollover_does_not_restore_new_manual_burials() {
    let c=fixture();
    c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();
    setting(&c,"lastUnburied",json!(29));
    let now=NEXT-DAY;let t=Timing::read(&c,now).unwrap();
    assert_eq!(t.next,now);
    assert_eq!(t.effective_queue(2,-3,30,Some(now)), -3);
    assert_eq!(t.effective_queue(2,-3,30,Some(now-1)),2);
    assert_eq!(t.effective_queue(1,-2,1_000_000_000,Some(now)),3);
    assert_eq!(t.effective_queue(3,-2,1_000_000_001,Some(now)),1);
    assert_eq!(t.effective_queue(2,-1,30,Some(0)),-1);
    // D7's seven-day comparison must not wrap at u32::MAX.
    c.execute("UPDATE col SET crt=?1",[now+DAY]).unwrap();
    setting(&c,"lastUnburied",json!(u32::MAX));
    let t=Timing::read(&c,now).unwrap();
    assert_eq!(t.today,u32::MAX);assert!(!t.burials_expired());
}
