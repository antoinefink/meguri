// SPDX-License-Identifier: MIT
//! Preset clone options through native management preview, apply and journal.
use super::*;
use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage};

fn fixture() -> Fixture {
    let f=Fixture::new();
    let mut config=ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned();
    config.extend_from_slice(&[0xc0,0x0c,0x07,0xfa,0x0f,0x03,0xff,0x00,0x80]);
    f.c.execute("INSERT INTO deck_config VALUES(1,'Generated source',0,0,?1)",[config]).unwrap();
    for id in [1,2,3] {
        let mut normal=NormalDeck::default();normal.config_id=1;
        f.c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,format!("Generated {id}"),
            ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),
            ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().as_ref()]).unwrap();
    }
    f
}
fn arguments() -> Value {
    json!({"mode":"clone","source_preset_id":"1","name":"Configured clone",
        "settings":{"new_per_day":42,"learn_steps":"2m","desired_retention":0.85},"deck_ids":["3","2"]})
}
fn preview(f:&Fixture,args:Value) -> Result<journal::Plan> {
    let mut staged=crate::collection::schema::open_mcp(&f.path,true).unwrap();
    prepare(&f.backend,&mut staged,f.binding(),"manage_presets".into(),args,None,&Fixed)
}

#[test]
fn clone_with_settings_and_decks_previews_applies_and_replays_after_restart() {
    let f=fixture();let before=f.state();let p=preview(&f,arguments()).unwrap();
    assert_eq!(f.state(),before);
    let view=p.preview(&"p".repeat(43)).unwrap();
    assert_eq!(view["status"],"preview");assert_eq!(view["apply_allowed"],true);
    assert_eq!(view["full_sync_required"],false);assert_eq!(view["backup_required"],false);
    let effects=&view["effects"];
    assert_eq!(effects["changed"],3);assert_eq!(effects["unchanged"],0);
    assert_eq!(effects["counts"],json!({"presets_created":1,"decks_selected":2,"decks_changed":2}));
    assert_eq!(effects["affected"],json!({"preset_ids":["1700000000000"],"deck_ids":["3","2"]}));
    assert_eq!(effects["readback"]["preset_id"],"1700000000000");
    assert_eq!(effects["readback"]["decks"][0]["deck_id"],"3");
    assert_eq!(effects["readback"]["decks"][1]["deck_id"],"2");
    assert_eq!(p.changes.iter().filter(|ch|ch.layout.table=="deck_config").count(),1);
    assert_eq!(p.changes.iter().filter(|ch|ch.layout.table=="decks").count(),2);
    assert!(p.changes.iter().all(|ch|matches!(ch.layout.table.as_str(),"deck_config"|"decks"|"col")));
    let source:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get(0)).unwrap();
    let source_deck=read::deck(&f.c,1).unwrap().unwrap();
    let j=f.journal();let id=j.insert_plan(&p).unwrap();
    let receipt=f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"preset-clone-options").unwrap();
    assert_eq!(receipt["status"],"committed");assert_eq!(&receipt["effects"],effects);
    let saved:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=1700000000000",[],|r|r.get(0)).unwrap();
    let saved=ProtoBlob::<DeckConfigMessage>::decode(&saved).unwrap();
    let source_config=ProtoBlob::<DeckConfigMessage>::decode(&source).unwrap();
    assert_eq!(saved.new_per_day,42);assert_eq!(saved.learn_steps,vec![2.0]);assert_eq!(saved.desired_retention,0.85);
    assert_eq!(saved.unknown_fields(),source_config.unknown_fields());assert_eq!(saved.other(),source_config.other());
    assert_eq!(f.c.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),source);
    assert_eq!(read::deck(&f.c,1).unwrap().unwrap().kind.to_bytes(),source_deck.kind.to_bytes());
    for id in [3,2] {
        let d=read::deck(&f.c,id).unwrap().unwrap();
        let DeckKind::Normal(n)=&d.kind.kind else {panic!()};assert_eq!(n.config_id,1_700_000_000_000);
    }
    let state=f.state();drop(j);let restarted=f.journal();let backend=Backend::new([8;32]);
    assert_eq!(backend.apply_management(&f.path,&f.a,&restarted,&f.binding(),&id,"preset-clone-options").unwrap(),receipt);
    assert_eq!(f.state(),state);
    assert!(backend.apply_management(&f.path,&f.a,&restarted,&f.binding(),&id,"preset-clone-consumed").is_err());
    assert_eq!(f.state(),state);
}

#[test]
fn clone_management_preview_rejects_bad_settings_or_any_nonempty_target_atomically() {
    let f=fixture();let before=f.state();
    let mut bad=arguments();bad["settings"]=json!({"new_per_day":10000});
    assert_eq!(preview(&f,bad).err().unwrap().code,"invalid_input");assert_eq!(f.state(),before);
    let mut bad=arguments();bad["deck_ids"]=json!(["2","1"]);
    assert_eq!(preview(&f,bad).err().unwrap().code,"unsupported_collection");assert_eq!(f.state(),before);
    let mut bad=arguments();bad["deck_ids"]=json!(["2","999"]);
    assert_eq!(preview(&f,bad).err().unwrap().code,"not_found");assert_eq!(f.state(),before);
    let p=preview(&f,arguments()).unwrap();assert_eq!(p.result["changed"],3);assert_eq!(f.state(),before);
}

#[test]
fn clone_management_apply_refuses_changed_source_or_new_target_cards_without_partial_effects() {
    for change in ["source","target","filtered_home","allocation"] {
        let f=fixture();let p=preview(&f,arguments()).unwrap();let j=f.journal();let id=j.insert_plan(&p).unwrap();
        match change {
            "source"=>{
                let mut config=ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned();
                config.extend_from_slice(&[0xc0,0x0c,0x08]);
                f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[config]).unwrap();
            },
            "target"=>{f.c.execute("UPDATE cards SET did=2 WHERE id=1",[]).unwrap();},
            "filtered_home"=>{f.c.execute("UPDATE cards SET odid=2 WHERE id=1",[]).unwrap();},
            "allocation"=>{
                f.c.execute("INSERT INTO deck_config SELECT 1700000000000,'Occupied allocation',mtime_secs,usn,config FROM deck_config WHERE id=1",[]).unwrap();
            },
            _=>unreachable!(),
        }
        let before=f.state();
        let expected=if matches!(change,"target"|"filtered_home") {"unsupported_collection"} else {"conflict"};
        assert_eq!(f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"preset-clone-stale").unwrap_err().code,expected,"{change}");
        assert_eq!(f.state(),before,"{change}");assert!(j.replay(&f.binding(),"preset-clone-stale").unwrap().is_none());
        assert!(j.plan(&f.binding(),&id).is_ok());
    }
}
