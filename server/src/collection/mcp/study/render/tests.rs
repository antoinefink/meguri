// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{
    ProtoBlob,
    deck::{DeckCommon, DeckKindMessage, NormalDeck},
    deck_config::DeckConfigMessage,
    notetype::{FieldConfig, NotetypeConfig, TemplateConfig},
};
use rusqlite::params;
use std::os::unix::fs::OpenOptionsExt;

struct Fixture {
    _dir: tempfile::TempDir,
    c: Connection,
}
impl Fixture {
    fn new(front: &str, back: &str, question: &str, answer: &str, cloze: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.anki2");
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        crate::collection::schema::create_blank(&path, 1_700_000_000, 1_700_000_000_000).unwrap();
        let c = crate::collection::schema::open(&path, true).unwrap();
        c.pragma_update(None, "max_page_count", 10000).unwrap();
        let mut nt = NotetypeConfig::default();
        nt.kind = i32::from(cloze);
        nt.css = ".card{font-size:20px}@font-face{font-family:custom;src:url(custom.woff2)}".into();
        c.execute(
            "INSERT INTO notetypes VALUES(10,'Synthetic type',0,0,?1)",
            [ProtoBlob::new(nt).to_bytes().into_owned()],
        )
        .unwrap();
        for (ord, name) in [(0, "Front"), (1, "Back")] {
            let mut field = FieldConfig::default();
            field.font_name = "Arial".into();
            field.font_size = 20;
            c.execute(
                "INSERT INTO fields VALUES(10,?1,?2,?3)",
                params![ord, name, ProtoBlob::new(field).to_bytes().into_owned()],
            )
            .unwrap();
        }
        let mut t = TemplateConfig::default();
        t.q_format = question.into();
        t.a_format = answer.into();
        c.execute(
            "INSERT INTO templates VALUES(10,0,'Synthetic card',0,0,?1)",
            [ProtoBlob::new(t).to_bytes().into_owned()],
        )
        .unwrap();
        let mut deck = NormalDeck::default();
        deck.config_id = 1;
        c.execute(
            "INSERT INTO decks VALUES(1,?1,0,0,?2,?3)",
            params![
                "Root\u{1f}Leaf",
                ProtoBlob::new(DeckCommon::default())
                    .to_bytes()
                    .into_owned(),
                ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(deck)))
                    .to_bytes()
                    .into_owned()
            ],
        )
        .unwrap();
        c.execute(
            "INSERT INTO deck_config VALUES(1,'Synthetic preset',0,0,?1)",
            [ProtoBlob::new(DeckConfigMessage::default())
                .to_bytes()
                .into_owned()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO notes VALUES(20,'synthetic',10,0,0,' marked sample ',?1,'',0,0,'')",
            [format!("{front}\u{1f}{back}")],
        )
        .unwrap();
        c.execute(
            "INSERT INTO cards VALUES(30,20,1,0,0,0,0,0,1,0,0,0,0,0,0,0,2,'')",
            [],
        )
        .unwrap();
        Self { _dir: dir, c }
    }
    fn stored_card(&self) -> Card {
        meguri_storage::paging::BorrowedRows(&self.c)
            .card(30.into())
            .unwrap()
            .unwrap()
    }
    fn render(&self) -> Value {
        card(&self.c, &self.stored_card(), 1_700_000_000_000).unwrap()
    }
    fn setting(&self, key: &str, value: Value) {
        self.c.execute("INSERT INTO config VALUES(?1,0,0,?2) ON CONFLICT(key) DO UPDATE SET val=excluded.val",
            params![key, serde_json::to_vec(&value).unwrap()]).unwrap();
    }
}

#[test]
fn stored_templates_specials_frontside_and_scripts_use_shared_pipeline() {
    let f = Fixture::new(
        "<b>prompt</b><img src='photo.png'>",
        "answer",
        "{{Front}}|{{Deck}}|{{Subdeck}}|{{Type}}|{{Card}}|{{CardFlag}}|{{CardID}}|{{Tags}}|{{c1}}<script>window.example=1;</script>",
        "{{FrontSide}}<hr id=answer>{{Back}}",
        false,
    );
    let before = f.c.total_changes();
    let rendered = f.render();
    assert_eq!(f.c.total_changes(), before, "rendering must never write");
    assert_eq!(rendered["card_id"], "30");
    assert_eq!(rendered["note_id"], "20");
    assert_eq!(rendered["flag"], 2);
    assert_eq!(rendered["marked"], true);
    assert_eq!(rendered["note_card_count"], 1);
    assert_eq!(rendered["body_class"], "card card1");
    assert_eq!(rendered["typed_answer"], false);
    let question = rendered["question_html"].as_str().unwrap();
    assert!(
        question.contains("Root::Leaf|Leaf|Synthetic type|Synthetic card|flag2|30|marked sample|1")
    );
    assert!(question.contains("<script>window.example=1;</script>"));
    assert_eq!(
        rendered["answer_html"],
        format!("{question}<hr id=answer>answer")
    );
    assert!(rendered["css"].as_str().unwrap().contains("@font-face"));
    assert_eq!(rendered["media"], json!(["custom.woff2", "photo.png"]));
}

#[test]
fn render_identity_ignores_clock_and_scheduling_but_detects_edits_and_siblings() {
    let f = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    let first = f.render();
    assert_eq!(
        card(&f.c, &f.stored_card(), 99).unwrap()["render_key"],
        first["render_key"]
    );
    f.c.execute(
        "UPDATE cards SET mod=99,usn=7,due=8,ivl=10,reps=3 WHERE id=30",
        [],
    )
    .unwrap();
    assert_eq!(f.render()["render_key"], first["render_key"]);
    f.c.execute("UPDATE notes SET mod=1 WHERE id=20", [])
        .unwrap();
    let edited = f.render();
    assert_ne!(edited["note_revision"], first["note_revision"]);
    assert_ne!(edited["render_key"], first["render_key"]);
    f.c.execute("INSERT INTO cards SELECT 31,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=30", []).unwrap();
    assert_ne!(f.render()["render_key"], edited["render_key"]);
    assert_ne!(f.render()["note_revision"], edited["note_revision"]);
    assert_eq!(f.render()["note_card_count"], 2);
}

#[test]
fn browse_editor_revision_stays_signed_and_separate_from_study_deletion() {
    let f = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    let backend = super::super::super::Backend::new([7; 32]);
    let context = super::super::super::Context {
        account: "synthetic".into(),
        publication: "generation".into(),
    };
    let stored = super::super::super::read::stored_note(&f.c, 20)
        .unwrap()
        .unwrap();
    let nt = super::super::super::read::notetype(&f.c, 10).unwrap();
    let browse = backend.note_result(&context, &stored, &nt).unwrap();
    let state = super::super::super::read::revision_state(stored.state.clone(), &nt);
    assert_eq!(backend.revision(&context, &state).unwrap(), browse.revision);
    assert_ne!(f.render()["note_revision"], browse.revision);
    for other in [
        super::super::super::Context {
            account: "other".into(),
            publication: context.publication.clone(),
        },
        super::super::super::Context {
            account: context.account.clone(),
            publication: "other".into(),
        },
    ] {
        assert_ne!(
            backend.note_result(&other, &stored, &nt).unwrap().revision,
            browse.revision
        );
    }
}

#[test]
fn typed_answers_use_shared_cloze_extraction_and_keep_runtime_markers() {
    let f = Fixture::new(
        "{{c1::a &amp; b}} {{c2::other}}",
        "",
        "{{cloze:Front}}{{type:cloze:Front}}",
        "{{cloze:Front}}<hr id=answer>{{type:cloze:Front}}",
        true,
    );
    let rendered = f.render();
    assert_eq!(rendered["typed_answer"], true);
    assert_eq!(rendered["typed_correct"], "a & b");
    assert_eq!(rendered["typed_mode"], "plain");
    assert_eq!(rendered["typed_case_insensitive"], false);
    assert_eq!(rendered["typed_font"], "Arial");
    assert_eq!(rendered["typed_size"], 20);
    assert!(
        rendered["question_html"]
            .as_str()
            .unwrap()
            .contains("[[type:cloze:Front]]")
    );
    assert!(
        rendered["question_html"]
            .as_str()
            .unwrap()
            .contains("data-cloze=")
    );
    assert!(
        rendered["answer_html"]
            .as_str()
            .unwrap()
            .contains("a &amp; b")
    );
}

#[test]
fn typed_answer_descriptor_retains_combined_modifiers_and_custom_font() {
    for question in ["{{type:nc:ci:Back}}", "{{type:ci:nc:Back}}"] {
        let f = Fixture::new(
            "prompt",
            "<b>Qëvax</b>",
            question,
            "{{FrontSide}}<hr id=answer>{{type:Back}}",
            false,
        );
        let mut field = FieldConfig::default();
        field.font_name = "Qav Serif".into();
        field.font_size = 28;
        f.c.execute(
            "UPDATE fields SET config=?1 WHERE ntid=10 AND ord=1",
            [ProtoBlob::new(field).to_bytes().into_owned()],
        )
        .unwrap();
        let rendered = f.render();
        assert_eq!(rendered["typed_answer"], true);
        assert_eq!(rendered["typed_correct"], "Qëvax");
        assert_eq!(rendered["typed_mode"], "nc");
        assert_eq!(rendered["typed_case_insensitive"], true);
        assert_eq!(rendered["typed_font"], "Qav Serif");
        assert_eq!(rendered["typed_size"], 28);
        assert!(
            rendered["question_html"]
                .as_str()
                .unwrap()
                .contains("[[type:Back]]")
        );
        let first_key = rendered["render_key"].clone();
        f.c.execute(
            "UPDATE fields SET config=?1 WHERE ntid=10 AND ord=1",
            [ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()],
        )
        .unwrap();
        assert_ne!(f.render()["render_key"], first_key);
    }
}

#[test]
fn replay_controls_are_web_owned_and_frontside_keeps_question_indexes() {
    let f = Fixture::new(
        "question [sound:one.mp3][anki:tts lang=en]word[/anki:tts][sound:three.mp3]",
        "answer [sound:back.mp3]",
        "{{Front}}",
        "{{FrontSide}}{{Back}}",
        false,
    );
    let rendered = f.render();
    assert_eq!(
        rendered["audio"]["question"],
        json!([
        {"index":0,"media_name":"one.mp3"}, {"index":1,"media_name":null}, {"index":2,"media_name":"three.mp3"}])
    );
    assert_eq!(
        rendered["audio"]["answer"],
        json!([{"index":0,"media_name":"back.mp3"}])
    );
    let answer = rendered["answer_html"].as_str().unwrap();
    assert!(answer.contains("data-side=\"question\" data-audio-index=\"2\""));
    assert!(answer.contains("data-side=\"answer\" data-audio-index=\"0\""));
    assert!(!answer.contains("pycmd("));
    assert!(!answer.contains("webkit.messageHandlers"));
    assert!(answer.contains("word"));
    let tx = f.c.unchecked_transaction().unwrap();
    let settings = super::super::operations::run(
        &tx,
        1_700_000_000_000,
        0,
        "settings",
        &json!({"changes":{"show_play_buttons":false}}),
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(settings["show_play_buttons"], false);
    let hidden = f.render();
    assert!(
        !hidden["question_html"]
            .as_str()
            .unwrap()
            .contains("replay-button")
    );
    assert!(
        !hidden["answer_html"]
            .as_str()
            .unwrap()
            .contains("replay-button")
    );
    assert_eq!(hidden["audio"], rendered["audio"]);
    assert_ne!(hidden["render_key"], rendered["render_key"]);
}

#[test]
fn play_button_setting_uses_only_the_typed_boolean_and_invalidates_silent_cards() {
    let f = Fixture::new("[sound:one.mp3]", "answer", "{{Front}}", "{{Back}}", false);
    let shown = f.render();
    f.setting("hidePlayButtons", json!(true));
    assert_eq!(f.render()["render_key"], shown["render_key"]);
    for value in [json!(false), json!("true"), json!(1), Value::Null] {
        f.setting("hideAudioPlayButtons", value);
        assert_eq!(f.render()["render_key"], shown["render_key"]);
        assert!(
            f.render()["question_html"]
                .as_str()
                .unwrap()
                .contains("replay-button")
        );
    }
    f.c.execute(
        "UPDATE config SET val='true' WHERE key='hideAudioPlayButtons'",
        [],
    )
    .unwrap();
    assert_eq!(
        f.render()["render_key"],
        shown["render_key"],
        "SQL TEXT is not a typed config value"
    );
    let silent = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    let first = silent.render();
    silent.setting("hideAudioPlayButtons", json!(true));
    assert_ne!(silent.render()["render_key"], first["render_key"]);
}

#[test]
fn review_extra_preserves_frame_markup_scripts_styles_and_discovers_resources() {
    let f = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    let first = f.render();
    let extra = r#"<div id="rx" style="background:url(extra.png)"><img src="extra-photo.png"></div><style>#rx{color:purple}@font-face{font-family:rx;src:url(extra.woff2)}</style><script>window.__rx=(window.__rx||0)+1;</script>"#;
    f.setting("reviewExtra", json!(extra));
    let before = f.c.total_changes();
    let rendered = f.render();
    assert_eq!(f.c.total_changes(), before);
    assert_eq!(
        rendered["review_extra"], extra,
        "frame-only content must remain exactly authored"
    );
    for key in ["question_html", "answer_html", "css"] {
        assert_eq!(rendered[key], first[key]);
    }
    assert_eq!(
        rendered["media"],
        json!([
            "custom.woff2",
            "extra-photo.png",
            "extra.png",
            "extra.woff2"
        ])
    );
    assert_ne!(rendered["render_key"], first["render_key"]);
    let edited = extra.replace("purple", "green");
    f.setting("reviewExtra", json!(edited));
    let updated = f.render();
    assert_eq!(updated["review_extra"], edited);
    assert_ne!(updated["render_key"], rendered["render_key"]);
    assert_eq!(
        f.c.query_row(
            "SELECT mtime_secs FROM config WHERE key='reviewExtra'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn review_extra_requires_a_typed_string_and_shares_the_inert_fallback_budget() {
    let f = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    let first = f.render();
    assert_eq!(first["review_extra"], "");
    for value in [
        json!(true),
        json!(42),
        json!({"html":"<script>run()</script>"}),
        Value::Null,
    ] {
        f.setting("reviewExtra", value);
        assert_eq!(f.render()["review_extra"], "");
        assert_eq!(f.render()["render_key"], first["render_key"]);
    }
    f.c.execute(
        "UPDATE config SET val='\"<div>text storage</div>\"' WHERE key='reviewExtra'",
        [],
    )
    .unwrap();
    assert_eq!(f.render()["render_key"], first["render_key"]);
    for (field, extra) in [
        ("question".into(), "x".repeat(MAX_HTML)),
        (
            "x".repeat(MAX_HTML / 2),
            format!(
                "<style>.card{{color:red}}</style><script>run()</script>{}",
                "x".repeat(MAX_HTML / 2)
            ),
        ),
    ] {
        let f = Fixture::new(&field, "answer", "{{Front}}", "{{Back}}", false);
        f.setting("reviewExtra", json!(extra));
        let rendered = f.render();
        assert!(
            rendered["question_html"]
                .as_str()
                .unwrap()
                .contains("Its text is shown below.")
        );
        assert_eq!(rendered["review_extra"], "");
        assert_eq!(rendered["css"], "");
        assert_eq!(rendered["media"], json!([]));
        f.setting("reviewExtra", json!(format!("{extra}y")));
        assert_ne!(
            f.render()["render_key"],
            rendered["render_key"],
            "fallbacks still bind the captured setting"
        );
    }
}

#[test]
fn occlusion_uses_shared_masks_and_hidden_answer_audio() {
    let f = Fixture::new(
        "{{c1::image-occlusion:rect:left=.1:top=.2:width=.3:height=.4:oi=1}}",
        "{{c1::[sound:mask.mp3]}}",
        "{{cloze:Front}}<div hidden>{{cloze:Back}}</div>",
        "{{cloze:Front}}<div hidden>{{cloze:Back}}</div>",
        true,
    );
    let rendered = f.render();
    assert!(
        rendered["question_html"]
            .as_str()
            .unwrap()
            .contains("data-shape=\"rect\"")
    );
    assert!(
        rendered["answer_html"]
            .as_str()
            .unwrap()
            .contains("cloze-highlight")
    );
    assert_eq!(rendered["audio"]["question"], json!([]));
    assert_eq!(
        rendered["audio"]["answer"],
        json!([{"index":0,"media_name":"mask.mp3"}])
    );
}

#[test]
fn blank_cards_template_errors_and_missing_targets_are_distinct() {
    let blank = Fixture::new("", "answer", "{{Front}}", "{{NoSuchField}}", false).render();
    assert!(
        blank["question_html"]
            .as_str()
            .unwrap()
            .contains("This card’s front shows no field content.")
    );
    assert!(
        !blank["answer_html"]
            .as_str()
            .unwrap()
            .contains("template has an error")
    );
    let error = Fixture::new("question", "answer", "{{Front}}", "{{NoSuchField}}", false).render();
    assert!(
        error["question_html"]
            .as_str()
            .unwrap()
            .contains("The back template has an error:")
    );
    let f = Fixture::new("question", "answer", "{{Front}}", "{{Back}}", false);
    f.c.execute("DELETE FROM templates", []).unwrap();
    assert_eq!(
        card(&f.c, &f.stored_card(), 0).unwrap_err().code,
        "not_found"
    );
}

#[test]
fn oversized_and_amplified_cards_return_bounded_inert_text() {
    for (field, question) in [
        (
            format!("<script>secret()</script><b>{}</b>", "é".repeat(MAX_HTML)),
            "{{Front}}".into(),
        ),
        ("word".repeat(10_000), "{{Front}}".repeat(100)),
    ] {
        let f = Fixture::new(&field, "answer", &question, "{{Back}}", false);
        let rendered = f.render();
        assert!(
            rendered["question_html"]
                .as_str()
                .unwrap()
                .contains("Its text is shown below.")
        );
        assert!(
            !rendered["question_html"]
                .as_str()
                .unwrap()
                .contains("secret()")
        );
        assert_eq!(rendered["media"], json!([]));
        assert_eq!(rendered["css"], "");
        assert!(rendered["question_html"].as_str().unwrap().len() < MAX_HTML);
    }
}

#[test]
fn reverse_templates_and_filtered_cards_use_stored_ordinal_and_home_deck() {
    let f = Fixture::new("prompt", "response", "{{Front}}", "{{Back}}", false);
    let mut t = TemplateConfig::default();
    t.q_format = "{{Back}} {{Deck}}".into();
    t.a_format = "{{Front}}".into();
    f.c.execute(
        "INSERT INTO templates VALUES(10,1,'Reverse',0,0,?1)",
        [ProtoBlob::new(t).to_bytes().into_owned()],
    )
    .unwrap();
    f.c.execute("UPDATE cards SET ord=1,odid=1,did=99 WHERE id=30", [])
        .unwrap();
    let rendered = f.render();
    assert_eq!(rendered["question_html"], "response Root::Leaf");
    assert_eq!(rendered["answer_html"], "prompt");
    assert_eq!(rendered["body_class"], "card card2");
}

#[test]
fn invalid_type_markers_show_shared_warning_and_no_answer_input() {
    let f = Fixture::new(
        "prompt [[type:Missing]]",
        "response",
        "{{Front}}",
        "{{FrontSide}}{{Back}}",
        false,
    );
    let rendered = f.render();
    assert_eq!(rendered["typed_answer"], false);
    assert!(rendered.get("typed_correct").is_none());
    assert!(
        rendered["question_html"]
            .as_str()
            .unwrap()
            .contains("Type answer: unknown field Missing")
    );
    assert!(
        !rendered["answer_html"]
            .as_str()
            .unwrap()
            .contains("[[type:")
    );
}

#[test]
fn hostile_cloze_nesting_falls_back_before_the_renderer_multiplies_it() {
    let nested = |depth: usize, text: &str| {
        format!("{}{text}{}", "{{c1::".repeat(depth), "}}".repeat(depth))
    };
    let render = |front: &str| {
        let f = Fixture::new(front, "", "{{cloze:Front}}", "{{cloze:Front}}", true);
        f.render()["question_html"].as_str().unwrap().to_owned()
    };
    // About 1 GB of front markup if it were rendered first.
    let started = std::time::Instant::now();
    assert!(render(&nested(10, &"&".repeat(20_000))).starts_with("<p>This card is too large"));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    // Ordinary nesting and long single clozes still render.
    assert!(render(&nested(3, "synthetic answer")).contains("class=\"cloze\""));
    assert!(render(&format!("{} {}", nested(1, "one"), "text ".repeat(4_000))).contains("class=\"cloze\""));
}
