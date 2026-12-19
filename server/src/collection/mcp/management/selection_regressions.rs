// SPDX-License-Identifier: MIT
use super::*;

struct Fixed;
impl WriteRuntime for Fixed {
    fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
    fn guid_random_u64(&self)->Result<u64> {panic!("empty selections draw no randomness")}
    fn random_position(&self,_:u32)->Result<u32> {panic!("empty selections draw no positions")}
}
fn fixture()->Connection {
    use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck,FilteredDeck}};
    let c=Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    c.execute_batch(include_str!("../../schema.sql")).unwrap();
    c.execute("INSERT INTO col VALUES(1,1700000000,10,5,18,0,7,0,'','','','','')",[]).unwrap();
    for (id,kind) in [(1,DeckKind::Normal(NormalDeck::default())),(2,DeckKind::Filtered(FilteredDeck::default()))] {
        c.execute("INSERT INTO decks VALUES(?1,?2,3,4,?3,?4)",rusqlite::params![id,format!("Generated {id}"),ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(kind)).to_bytes().as_ref()]).unwrap();
    }
    for key in ["setDueBrowser","setDueReviewer"] {
        c.execute("INSERT INTO config VALUES(?1,4,3,?2)",rusqlite::params![key,b"\"7\"".as_slice()]).unwrap();
    }
    c
}
fn preview(c:&Connection,name:&str,args:Value)->Result<journal::Plan> {
    let binding=journal::Binding {context:Context {account:"generated-selection".into(),publication:"generated-publication".into()},grant:"generated-grant".into()};
    super::super::prepare_using(&Backend::new([37;32]),c,binding,name.into(),args,None,&Fixed,
        |b,c,ctx,n,args,r|super::super::execute_domain(b,c,ctx,n,args,r))
}
fn state(c:&Connection)->String {tokens::shape(&images::capture(c).unwrap()).unwrap()}

#[test]
fn empty_searches_validate_non_target_arguments_also_in_atomic_plans() {
    let c=fixture();let before=state(&c);
    let search=json!({"search":"cid:999"});
    let cases=[
        ("move_cards",json!({"search":search,"deck_id":"999"}),"not_found"),
        ("move_cards",json!({"search":search,"deck_id":"2"}),"invalid_input"),
        ("manage_tags",json!({"search":search,"mode":"apply","tags":["x ".repeat(257)]}),"invalid_input"),
        ("manage_tags",json!({"search":search,"mode":"remove","tags":["x\u{3000}".repeat(128),"x\u{3000}".repeat(129)]}),"invalid_input"),
        // Character-count schema limits do not replace the input byte limit.
        ("manage_tags",json!({"search":search,"mode":"remove","tags":["x\u{3000}".repeat(257)]}),"invalid_input"),
        // Normalization expands empty components beyond the canonical limit.
        ("manage_tags",json!({"search":search,"mode":"apply","tags":["::".repeat(150)]}),"invalid_input"),
        ("set_due_date",json!({"search":search,"days":"4294967296","context":"browser"}),"invalid_input"),
        ("set_due_date",json!({"search":search,"days":"0-4294967296!"}),"invalid_input"),
    ];
    for (name,args,code) in cases {
        for atomic in [false,true] {
            let (action,input)=if atomic {("atomic_plan",json!({"actions":[
                {"action":"set_due_date","arguments":{"search":search,"days":"2","context":"browser"}},
                {"action":name,"arguments":args}
            ]}))}else{(name,args.clone())};
            assert_eq!(preview(&c,action,input).err().unwrap().code,code,"{name}, atomic={atomic}");
            assert_eq!(state(&c),before);
        }
    }
}

#[test]
fn valid_empty_search_previews_never_register_tags() {
    let c=fixture();let before=state(&c);let search=json!({"search":"cid:999"});
    let mut actions=vec![];
    for (name,args) in [
        ("move_cards",json!({"search":search,"deck_id":"1"})),
        ("manage_tags",json!({"search":search,"mode":"apply","tags":["Generated::New"]})),
        ("manage_tags",json!({"search":search,"mode":"remove","tags":["Generated"]})),
    ] {
        let plan=preview(&c,name,args.clone()).unwrap();
        assert_eq!(plan.result["changed"],0);assert_eq!(plan.result["selected_targets"],0);
        assert!(plan.changes.is_empty());assert_eq!(state(&c),before);
        actions.push(json!({"action":name,"arguments":args}));
    }
    let plan=preview(&c,"atomic_plan",json!({"actions":actions})).unwrap();
    assert_eq!(plan.result["changed"],0);assert!(plan.changes.is_empty());assert_eq!(state(&c),before);
}

#[test]
fn loss_summary_counts_every_card_and_bounds_only_the_sample() {
    let mut losses=Losses::default();
    for first in (0..100).step_by(20) {
        losses.add(&json!((first..first+20).map(|id|json!({"card_id":id.to_string(),"replaced_scheduling":true,"review_history_deleted":false,"memory_state_removed":false})).collect::<Vec<_>>())).unwrap();
    }
    let value=losses.value();
    assert_eq!(value["total"],100);
    assert_eq!(value["totals"]["replaced_scheduling"],100);
    assert_eq!(value["totals"]["review_history_deleted"],0);
    assert_eq!(value["totals"]["memory_state_removed"],0);
    assert_eq!(value["sample"].as_array().unwrap().len(),20);
    assert_eq!(value["sample"][19]["card_id"],"19");
}

#[test]
fn organization_losses_keep_exact_scalar_and_identity_counts() {
    let mut losses=Losses::default();
    for first in (0..100).step_by(20) {
        losses.add(&json!({"repetitions":20,"lapses":3,"review_history":0,"scheduling_reset_card_ids":(first..first+20).map(|id|id.to_string()).collect::<Vec<_>>()})).unwrap();
    }
    let value=losses.value();
    assert_eq!(value["total"],215);
    assert_eq!(value["totals"]["repetitions"],100);
    assert_eq!(value["totals"]["lapses"],15);
    assert_eq!(value["totals"]["scheduling_reset_card_ids"],100);
    assert_eq!(value["sample"].as_array().unwrap().len(),20);
}

#[test]
fn empty_due_search_matches_explicit_empty_context_changes_day_and_counts() {
    for context in [None,Some("browser"),Some("reviewer")] {
        for days in ["7","5-2!","4294967295"] {
            let c=fixture();let before=state(&c);
            let mut args=json!({"days":days,"spread":true});
            if let Some(context)=context {args["context"]=json!(context);}
            let mut explicit=args.clone();explicit["card_ids"]=json!([]);
            let direct=preview(&c,"set_due_date",explicit).unwrap();
            args["search"]=json!({"search":"cid:999"});
            let selected=preview(&c,"set_due_date",args.clone()).unwrap();
            assert_eq!(selected.result["day"],direct.result["day"]);
            assert!(selected.result["day"]["today"].is_u64());
            assert_eq!(selected.result["counts"],direct.result["counts"]);
            assert_eq!(selected.result["changed"],direct.result["changed"]);
            assert_eq!(selected.result["unchanged"],direct.result["unchanged"]);
            assert_eq!(selected.result["selected_targets"],0);
            assert_eq!(selected.result["counts"]["target_cards"],0);
            assert_eq!(selected.result["counts"]["review_log_rows"],0);
            assert_eq!(selected.result["counts"]["config_rows"],u64::from(context.is_some() && days!="7"));
            assert_eq!(tokens::shape(&selected.changes).unwrap(),tokens::shape(&direct.changes).unwrap());
            assert_eq!(state(&c),before);
            let atomic=preview(&c,"atomic_plan",json!({"actions":[{"action":"set_due_date","arguments":args}]})).unwrap();
            assert_eq!(atomic.result["actions"][0]["effects"],selected.result);
            assert_eq!(tokens::shape(&atomic.changes).unwrap(),tokens::shape(&direct.changes).unwrap());
            assert_eq!(state(&c),before);
        }
    }
}
