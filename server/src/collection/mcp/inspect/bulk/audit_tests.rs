// SPDX-License-Identifier: MIT
use super::tests::Fixture;
use super::*;
use meguri_model::proto::{ProtoBlob, notetype::NotetypeConfig};

fn css(f: &Fixture, text: &str) {
    let mut config = NotetypeConfig::default(); config.css = text.into();
    f.c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
}
fn audit(f: &Fixture, mut args: Value) -> Value {
    args["template_name"] = json!("Forward");
    f.run("audit_cards",args).unwrap()
}
#[test]
fn unicode_spanish_options_short_answers_and_word_boundaries() {
    let f = Fixture::new(5);
    f.fields(1,"¿si o no?","sí","");
    f.fields(2,"silla","sí","");
    f.fields(3,"SÍ, quizá","sí","");
    f.fields(4,"¿a?","a","");
    f.fields(5,"maíz","a","");
    let args = json!({"answer_field":"Back","accent_sensitive":false,"include_details":true});
    let result = audit(&f,args.clone());
    assert_eq!(result["matching_card_ids"],json!(["10001","10003","10004"]));
    assert_eq!(result["details"][0]["evidence"][0]["matched_text"],"SI");
    assert_eq!(result["details"][0]["evidence"][0]["whole_word"],true);
    let mut sensitive = args.clone(); sensitive["accent_sensitive"] = json!(true);
    assert_eq!(audit(&f,sensitive)["matching_card_ids"],json!(["10003","10004"]));
    let mut sensitive = args.clone(); sensitive["case_sensitive"] = json!(true);
    assert_eq!(audit(&f,sensitive)["matching_card_ids"],json!(["10001","10004"]));
    let mut partial = args; partial["whole_word"] = json!(false);
    assert_eq!(audit(&f,partial)["matched_count"],5);
    let options = matching::Matching::new(&json!({"whole_word":true}));
    for text in ["niño","3a","a3","a\u{301}","\u{301}a"] {
        assert!(options.find(text,"a","contains").is_none(),"{text}");
    }
    assert!(options.find("(a)","a","contains").is_some());
}
#[test]
fn inferred_answers_accept_short_words_and_never_use_explanation_fragments() {
    let f = Fixture::new(2);
    f.template("{{Front}}","{{FrontSide}}<hr>{{Back}}<p>Generated explanation</p>");
    f.fields(1,"Choose a or b","a",""); f.fields(2,"Choose sí or no","sí","");
    for args in [json!({}),json!({"whole_word":false})] {
        assert_eq!(audit(&f,args)["matched_count"],0);
    }
    f.template("{{Front}}","{{FrontSide}}<hr><span class=answer>{{Back}}</span><p>Generated explanation</p>");
    let result = audit(&f,json!({}));
    assert_eq!(result["matched_count"],2);
    assert_eq!(result["unreliable_count"],0);
    f.fields(1,"alphabet","a","");
    assert_eq!(audit(&f,json!({}))["matching_card_ids"],json!(["10002"]));
    assert_eq!(audit(&f,json!({"whole_word":false}))["matched_count"],2);
    assert_eq!(audit(&f,json!({"answer_field":"Back"}))["matching_card_ids"],json!(["10002"]));
    // Complete answer-only text also accepts one-character answers.
    f.template("{{Front}}","{{FrontSide}}<hr>{{Back}}");
    f.fields(1,"a or b","a","");
    assert_eq!(audit(&f,json!({}))["matched_count"],2);
}
#[test]
fn template_mapping_is_exact_and_uncovered_templates_are_pageable() {
    let f = Fixture::new(2);
    f.fields(1,"a","a",""); f.fields(2,"b","b","");
    let mut args = json!({"answer_fields":{"Forward":"Back"},"include_details":true,"group_by":"template","limit":1});
    let first = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(first["matched_count"],2); assert_eq!(first["unreliable_count"],2);
    assert_eq!(first["reason_counts"]["uncovered_template_answer_field"],2);
    assert_eq!(first["check_exclusion_counts"]["answer_visible_on_front"]["uncovered_template_answer_field"],2);
    assert_eq!(first["answer_basis"],"template_named_fields");
    args["cursor"] = first["next_cursor"].clone();
    assert_eq!(f.run("audit_cards",args.clone()).unwrap()["matching_card_ids"],json!(["10002"]));
    args.as_object_mut().unwrap().remove("cursor"); args.as_object_mut().unwrap().remove("include_details"); args["page_mode"] = json!("excluded");
    let first = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(first["exclusions"][0]["card_id"],"100001");
    assert_eq!(first["exclusions"][0]["template_name"],"Sibling");
    assert_eq!(first["exclusions"][0]["reasons"],json!(["uncovered_template_answer_field"]));
    args["cursor"] = first["next_cursor"].clone();
    assert_eq!(f.run("audit_cards",args).unwrap()["exclusions"][0]["card_id"],"100002");
    assert!(first["groups"].as_array().unwrap().iter().any(|g|g["template_name"] == "Sibling" && g["unreliable_count"] == 2));
    assert_eq!(audit(&f,json!({"answer_fields":{"Forward":"Absent"}}))["reason_counts"]["missing_or_empty_answer_field"],2);
}
#[test]
fn simple_css_hides_only_matching_subtrees_and_keeps_siblings_and_voids() {
    let f = Fixture::new(5);
    css(&f,".unused {display:none} .group.variant .hint {visibility:hidden} #secret {display:none} span.hide {display:none} @font-face {font-family:generated;src:url(inert)} @media print {.unused {color:red}}");
    f.fields(1,"<div class='group variant'><span class=hint>sí</span><span>no</span></div>","sí","");
    f.fields(2,"<div class=group><span class=hint>sí</span></div>","sí","");
    f.fields(3,"<span id=secret>sí</span><span>sí</span><br><img src=inert.png><hr>","sí","");
    f.fields(4,"<div style='DISPLAY: none !important'><b>sí</b></div><i>no</i>","sí","");
    f.fields(5,"<span class=hide>sí</span><div class=hide>sí</div>","sí","");
    let result = audit(&f,json!({"answer_field":"Back","whole_word":true,"include_details":true}));
    assert_eq!(result["matching_card_ids"],json!(["10002","10003","10005"]));
    assert_eq!(result["unreliable_count"],0); assert_eq!(result["reliable_count"],5);
    assert_eq!(result["examples"][0]["front_text"],"SÍ");
    css(&f,".not_used {display:none}");
    assert_eq!(audit(&f,json!({"checks":["missing_fields"],"missing_fields":["Other"]}))["unreliable_count"],0);
}
#[test]
fn shared_visibility_applies_to_back_answer_only_and_restricted_raw_tree_selectors() {
    let f = Fixture::new(2);
    css(&f,".gone {display:none}");
    f.template("<div class='group variant'>{{Front}}</div><p class=other>sí</p>","{{FrontSide}}<hr><span class=gone>{{Back}}</span><span class=hint>{{Other}}</span>");
    f.fields(1,"<span class=hint>sí</span>","invisible","visible");
    f.fields(2,"<span class=hint>no</span>","invisible","visible");
    let result = audit(&f,json!({"rendered_queries":[{"side":"front","selector":"div.group.variant span.hint","pattern":"sí"}],"include_details":true}));
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["details"][0]["evidence"][0]["matched_text"],"SÍ");
    let result = audit(&f,json!({"rendered_comparisons":[{"left":"answer_only","left_selector":"span.hint","operator":"equals","right_field":"Other"}]}));
    assert_eq!(result["matched_count"],2);
    assert_eq!(result["examples"][0]["answer_only_text"],"VISIBLE");
    assert_eq!(audit(&f,json!({"rendered_queries":[{"side":"back","pattern":"invisible"}]}))["matched_count"],0);
    assert_eq!(audit(&f,json!({"answer_field":"Other","front_selector":".group.variant .hint"}))["matched_count"],0);
    f.fields(1,"<span class=hint>sí</span>","invisible","sí");
    assert_eq!(audit(&f,json!({"answer_field":"Other","front_selector":".group.variant .hint"}))["matching_card_ids"],json!(["10001"]));
    // Selectors see case-preserved raw attributes; text options cannot change them.
    assert_eq!(audit(&f,json!({"rendered_queries":[{"side":"front","selector":".GROUP","pattern":"sí"}]}))["matched_count"],0);
}
#[test]
fn answer_only_keeps_styles_from_frontside_without_keeping_its_text() {
    let f = Fixture::new(1);
    css(&f, ".unused {visibility:hidden}");
    f.template("<style>.answer{display:none}</style>{{Front}}", "{{FrontSide}}<div class=answer>{{Back}}</div>");
    f.fields(1, "Venus", "Venus", "");
    let result = audit(&f, json!({"include_details":true}));
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["reason_counts"]["missing_or_empty_answer"], 1);
    let result = audit(&f, json!({"checks":["empty_back"],"include_details":true}));
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["unreliable_count"], 0);
    assert_eq!(result["examples"][0]["front_text"], "VENUS");
    assert_eq!(result["examples"][0]["back_text"], "VENUS");
    assert_eq!(result["examples"][0]["answer_only_text"], "");
    assert_eq!(audit(&f, json!({"rendered_queries":[{"side":"answer_only","pattern":"Venus"}]}))["matched_count"], 0);
    // Both FrontSide and answer-local embedded rules remain bounded at 256;
    // answer-local rules must not be appended to the borrowed sheet again.
    f.template("<style>.answer{display:none}</style>{{Front}}",
        "{{FrontSide}}<style>{{Other}}</style><div class=answer>{{Back}}</div>");
    f.fields(1, "Venus", "Venus", &".unused{display:none}".repeat(255));
    assert_eq!(audit(&f, json!({"checks":["empty_back"]}))["matched_count"], 1);
}
#[test]
fn answer_only_inherits_unsupported_embedded_style_media_warning() {
    let css = visible::Css::new("").unwrap();
    let back = visible::Document::new("<style media=print>.answer{display:none}</style>question", &css).unwrap();
    let answer = visible::Document::with_back_styles("<div class=answer>answer</div>", &css, &back).unwrap();
    assert!(back.warnings.contains("unsupported_hiding_css"));
    assert!(answer.warnings.contains("unsupported_hiding_css"));
    let back = visible::Document::new("<style media=print>.answer{color:red}</style>question", &css).unwrap();
    let answer = visible::Document::with_back_styles("answer", &css, &back).unwrap();
    assert!(back.warnings.is_empty());
    assert!(answer.warnings.is_empty());
}
#[test]
fn unsupported_visibility_dynamic_and_malformed_html_are_explained_without_execution() {
    let f = Fixture::new(1); f.fields(1,"sí","sí","");
    for (style, reason) in [(".hint:hover {display:none}","unsupported_hiding_css"),
        ("@media print {.hint {display:none}}","unsupported_hiding_css"),
        (".card {display:block;display:none}","visibility_cascade_conflict"),
        (".hint {visibility:var(--visible)}","unsupported_hiding_css")] {
        css(&f,style);
        let result = audit(&f,json!({"page_mode":"excluded"}));
        assert_eq!(result["unreliable_count"],1,"{style}");
        assert!(result["exclusions"][0]["reasons"].as_array().unwrap().contains(&json!(reason)),"{result}");
    }
    css(&f,"");
    for (html, reason) in [("<script>if (a < b) change()</script>sí","dynamic_or_visual_visibility"),
        ("<div><span>sí</div>","malformed_html"), ("<div style='display:var(--x)'>sí</div>","unsupported_hiding_css")] {
        f.fields(1,html,"sí","");
        let result = audit(&f,json!({"page_mode":"excluded"}));
        assert_eq!(result["unreliable_count"],1); assert!(result["exclusions"][0]["reasons"].as_array().unwrap().contains(&json!(reason)));
    }
}
#[test]
fn embedded_css_details_inert_content_and_media_preserve_text_semantics() {
    let f = Fixture::new(1);
    f.fields(1,"<style>.hide{display:none}</style><details><summary>Visible</summary><summary>closed</summary><b>closed</b></details><template>inert</template><noscript>inert</noscript><span class=hide>hidden</span><div>Ve<b>nu</b>s</div><div>next</div><img src=inert><input><wbr><source>","Venus","");
    let result = audit(&f,json!({"rendered_queries":[{"side":"front","pattern":"Visible Venus next"}]}));
    assert_eq!(result["matched_count"],1); assert_eq!(result["unreliable_count"],0);
    f.fields(1,"<details open><summary>Visible</summary><b>open</b></details>","open","");
    assert_eq!(audit(&f,json!({}))["matched_count"],1);
    f.fields(1,"<img hidden src=inert>","<img style='display:none' src=inert>","");
    assert_eq!(audit(&f,json!({"checks":["empty_front","empty_back"]}))["matched_count"],1);
}
#[test]
fn comparison_operators_options_and_negation_apply_to_fields_and_sides() {
    let f = Fixture::new(4); f.template("{{Front}}","{{Back}}");
    f.fields(1,"Árbol","arbol",""); f.fields(2,"Árboles","arbol","");
    f.fields(3,"un árbol","ARBOL",""); f.fields(4,"<br>","<i></i>","");
    for (op, ids) in [("contains",vec!["10001","10003"]),("equals",vec!["10001"]),
        ("starts_with",vec!["10001"]),("ends_with",vec!["10001","10003"])] {
        let args = json!({"accent_sensitive":false,"whole_word":true,"rendered_comparisons":[{"left":"front","operator":op,"right_field":"Back"}],"include_details":true});
        let result = audit(&f,args.clone()); assert_eq!(result["matching_card_ids"],json!(ids),"{op}");
        assert_eq!(result["details"][0]["evidence"][0]["right_field"],"Back");
        let mut negated = args; negated["rendered_comparisons"][0]["negate"] = json!(true);
        assert_eq!(audit(&f,negated)["matched_count"],3-ids.len());
        let result = audit(&f,json!({"accent_sensitive":false,"whole_word":true,
            "rendered_lengths":[{"side":"front","operator":">=","value":0}],
            "field_comparisons":[{"left":"Front","operator":op,"right":"Back"}]}));
        assert_eq!(result["matching_card_ids"],json!(ids));
    }
    assert_eq!(audit(&f,json!({"case_sensitive":true,"accent_sensitive":false,
        "rendered_comparisons":[{"left_field":"Back","operator":"equals","right":"front"}]}))["matched_count"],0);
    let result = audit(&f,json!({"rendered_comparisons":[{"left_field":"Absent","operator":"equals","right":"front","negate":true}]}));
    assert_eq!(result["matched_count"],0);
    let result = audit(&f,json!({"rendered_lengths":[{"side":"front","operator":">=","value":0}],
        "field_comparisons":[{"left":"Front","operator":"equals","right":"Back","negate":true}],"include_details":true}));
    assert_eq!(result["matched_count"],3);
}
#[test]
fn rendered_regex_obeys_case_accent_words_and_disallows_empty_match_evidence() {
    let f = Fixture::new(3);
    f.fields(1,"sí","x",""); f.fields(2,"silla","x",""); f.fields(3,"SÍ","x","");
    let args = json!({"whole_word":true,"accent_sensitive":false,"case_sensitive":true,
        "rendered_queries":[{"side":"front","pattern":"si","regex":true}]});
    assert_eq!(audit(&f,args)["matching_card_ids"],json!(["10001"]));
    assert_eq!(audit(&f,json!({"rendered_queries":[{"side":"front","pattern":"^","regex":true}]}))["matched_count"],0);
}

#[test]
fn nullable_regexes_recover_consuming_alternatives_with_original_assertion_context() {
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    for whole_word in [false, true] {
        for (text, pattern, matched) in [
            (".cat", "|cat", "CAT"),
            (".cat", "(?:(?:)|(?:(cat)))", "CAT"),
            (".cat", "(?P<first>cat?)*?", "CAT"),
            (".cat", "(?P<first>(?:|cat))(?P<last>(?:|dog))", "CAT"),
            (".cat", r"(?:\b|cat)", "CAT"),
            ("cat", "(?:^|cat){2}", "CAT"),
            ("cat", "(?:^|cat){2,3}", "CAT"),
            ("cat", "(?:|cat)*?", "CAT"),
            ("cat", "(?:|cat)+?", "CAT"),
            ("cat", r"\A(?:|cat)", "CAT"),
            ("🪐 sí", "(?:|sí)(?:|no)", "SÍ"),
            (".cat", "(?x) (?:|cat) # comment", "CAT"),
        ] {
            f.fields(1, text, "x", "");
            let result = audit(&f, json!({"whole_word":whole_word,"include_details":true,
                "rendered_queries":[{"side":"front","pattern":pattern,"regex":true}]}));
            assert_eq!(result["matched_count"], 1, "{pattern}, whole_word={whole_word}");
            assert_eq!(result["details"][0]["evidence"][0]["matched_text"], matched);
        }
        f.fields(1, ".catx", "x", "");
        for pattern in [r"\A(?:|cat)", r"(?:\b|cat)\b", r"^", r"\b", r"(?:^|\b|$)"] {
            assert_eq!(audit(&f, json!({"whole_word":whole_word,
                "rendered_queries":[{"side":"front","pattern":pattern,"regex":true}]}))["matched_count"], 0, "{pattern}");
        }
        f.fields(1, ".cát", "x", "");
        for accent_sensitive in [false, true] {
            let result = audit(&f, json!({"whole_word":whole_word,"accent_sensitive":accent_sensitive,
                "rendered_queries":[{"side":"front","pattern":"(?:|cat)","regex":true}]}));
            assert_eq!(result["matched_count"], if accent_sensitive { 0 } else { 1 });
        }
        f.fields(1, ".cat", "x", "");
        assert_eq!(audit(&f, json!({"whole_word":whole_word,"case_sensitive":true,
            "rendered_queries":[{"side":"front","pattern":"(?:|CAT)","regex":true}]}))["matched_count"], 0);
    }
}
#[test]
fn nullable_regexes_scan_long_present_and_absent_matches_once() {
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    for whole_word in [false, true] {
        for (suffix, count) in [("", 0), (" cat", 1), ("cat", if whole_word { 0 } else { 1 }), (" catx cat", 1)] {
            f.fields(1, &format!("{}{suffix}", "a".repeat(1500)), "x", "");
            let result = audit(&f, json!({"whole_word":whole_word,"include_details":true,
                "rendered_queries":[{"side":"front","pattern":"|cat","regex":true}]}));
            assert_eq!(result["matched_count"], count, "{suffix:?}, whole_word={whole_word}");
            assert_eq!(result["reliable_count"], 1);
            if count == 1 {
                assert_eq!(result["details"][0]["evidence"][0]["matched_text"], "CAT");
                if whole_word { assert_eq!(result["details"][0]["evidence"][0]["whole_word"], true); }
            }
        }
    }
}
#[test]
fn exclusions_page_both_categories_with_complete_groups_and_cursor_binding() {
    let f = Fixture::new(5);
    f.fields(1,"<script>inert()</script>","x","");
    f.c.execute_batch("UPDATE cards SET ord=-1 WHERE nid=2").unwrap();
    let mut args = json!({"checks":["missing_fields"],"missing_fields":["Other"],"page_mode":"excluded","group_by":"deck","limit":1,"example_limit":0});
    let first = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(first["matched_count"],6); assert_eq!(first["excluded_count"],4);
    assert_eq!(first["skipped_count"],2); assert_eq!(first["unreliable_count"],2);
    assert_eq!(first["examples"],json!([])); assert_eq!(first["exclusions"][0]["card_id"],"10001");
    let decks = first["groups"].as_array().unwrap().iter().filter(|v|v["group_by"]=="deck").collect::<Vec<_>>();
    assert_eq!(decks.iter().map(|g|g["examined_count"].as_u64().unwrap()).sum::<u64>(),10);
    assert_eq!(decks.iter().map(|g|g["matched_count"].as_u64().unwrap()).sum::<u64>(),6);
    for dimension in ["template","note_type","reason"] {
        let mut grouped = args.clone(); grouped["group_by"] = json!(dimension);
        let result = f.run("audit_cards",grouped).unwrap();
        assert_eq!(result["matched_count"],6); assert_eq!(result["excluded_count"],4);
        let groups = result["groups"].as_array().unwrap();
        assert_eq!(groups.iter().map(|g|g["matched_count"].as_u64().unwrap()).sum::<u64>(),6);
        assert_eq!(groups.iter().map(|g|g["skipped_count"].as_u64().unwrap()).sum::<u64>(),2);
    }
    args["cursor"] = first["next_cursor"].clone();
    let second = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(second["exclusions"][0]["card_id"],"10002"); assert_eq!(second["groups"],first["groups"]);
    for (key,value) in [("page_mode",json!("matched")),("whole_word",json!(true)),("include_details",json!(true)),("example_limit",json!(1))] {
        let mut changed = args.clone(); changed[key] = value;
        assert!(f.run("audit_cards",changed).is_err());
    }
    f.c.execute_batch("UPDATE col SET mod=mod+1").unwrap();
    assert!(f.run("audit_cards",args).is_err());
}
#[test]
fn details_use_byte_pages_without_lost_cards_or_truncated_totals() {
    let f = Fixture::new(100);
    let text = "á\"".repeat(150);
    for id in 1..=100 { f.fields(id,&text,&text,""); }
    let mut args = json!({"template_name":"Forward","include_details":true,"example_limit":0,"limit":5000,
        "rendered_queries":vec![json!({"side":"front","pattern":"á"});16]});
    let mut seen = vec![];
    loop {
        let page = f.run("audit_cards",args.clone()).unwrap();
        assert_eq!(page["matched_count"],100);
        assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
        assert_eq!(page["details"].as_array().unwrap().len(),page["matching_card_ids"].as_array().unwrap().len());
        seen.extend(page["matching_card_ids"].as_array().unwrap().iter().cloned());
        if page["next_cursor"].is_null() { break; }
        assert!(seen.len()<100); args["cursor"] = page["next_cursor"].clone();
    }
    assert_eq!(seen,json!((10001..=10100).map(|id|id.to_string()).collect::<Vec<_>>()).as_array().unwrap().clone());
}
#[test]
fn strict_schema_admission_exclusive_operands_options_and_selectors() {
    assert!(audit_schema::schema()["properties"].get("min_answer_length").is_none());
    assert!(!audit_schema::DESCRIPTION.contains("min_answer_length"));
    for value in [json!(null),json!(false),json!(0),json!(1),json!(100),json!(1000001),json!("1")] {
        assert_eq!(Backend::validate_read("audit_cards",&json!({"min_answer_length":value})).unwrap_err().code,"invalid_input");
    }
    for args in [json!({"answer_field":"Back","answer_fields":{"Forward":"Back"}}),json!({"answer_fields":{}}),
        json!({"answer_selector":".answer","answer_field":"Back"}),json!({"answer_selector":".answer","answer_fields":{"Forward":"Back"}}),
        json!({"checks":["empty_back"],"answer_selector":".answer"}),
        json!({"checks":["empty_front"],"answer_fields":{"Forward":"Back"}}),json!({"checks":["empty_front"],"front_selector":".hint"}),
        json!({"example_limit":21}),json!({"example_limit":-1}),
        json!({"page_mode":"all"}),json!({"page_mode":"excluded","include_details":true}),json!({"group_by":["deck","deck"]}),json!({"group_by":"unknown"}),
        json!({"whole_word":1}),json!({"accent_sensitive":null}),json!({"case_sensitive":"yes"}),
        json!({"rendered_comparisons":[{"left":"front","left_field":"Front","operator":"equals","right":"back"}]}),
        json!({"rendered_comparisons":[{"left_field":"Front","left_selector":".hint","operator":"equals","right":"back"}]}),
        json!({"rendered_comparisons":[{"left":"front","operator":"equals"}]}),
        json!({"field_regex":[{"field":"Front","pattern":"["}]}),
    ] { assert!(Backend::validate_read("audit_cards",&args).is_err(),"{args}"); }
    for selector in ["", ".a > .b", ".a + .b", "[hidden]", "div:hover", "div,span", "*", ".a\\.b", ".a .a .a .a .a .a .a .a .a"] {
        for args in [json!({"front_selector":selector}),json!({"answer_selector":selector}),json!({"rendered_queries":[{"side":"front","pattern":"x","selector":selector}]}),
            json!({"rendered_comparisons":[{"left":"front","left_selector":selector,"operator":"equals","right_field":"Back"}]})] {
            assert!(Backend::validate_read("audit_cards",&args).is_err(),"{args}");
        }
    }
    for option in [json!({"whole_word":true}),json!({"answer_fields":{"Forward":"Back"}}),json!({"answer_selector":".answer"}),
        json!({"checks":["answer_hidden_on_front"],"answer_selector":".answer","front_selector":".scope"}),
        json!({"checks":["answer_visible_on_front","answer_hidden_on_front","empty_front","empty_back","missing_fields"]}),
        json!({"include_details":true}),json!({"group_by":"reason"})] {
        Backend::validate_read("audit_cards",&option).unwrap();
        for name in ["search_notes","search_cards"] { assert!(Backend::validate_read(name,&option).is_err()); }
    }
    assert!(Backend::parse_read(br#"{"answer_fields":{"Forward":"Back","Forward":"Other"}}"#).is_err());
    let descriptors = Backend::read_descriptors();
    let (_,description,schema) = descriptors.iter().find(|(name,_,_)|*name=="audit_cards").unwrap();
    for key in ["whole_word","case_sensitive","accent_sensitive","answer_fields","include_details","group_by","page_mode","front_selector","answer_selector"] {
        assert!(schema["properties"].get(key).is_some()); assert!(description.contains(key));
    }
}
#[test]
fn visibility_and_group_limits_fail_instead_of_truncating() {
    let options = matching::Matching::new(&json!({}));
    let empty_css = visible::Css::new("").unwrap();
    assert!(visible::Document::new(&"<div>".repeat(70),&empty_css).is_err());
    assert!(visible::Document::new(&"<br>".repeat(17000),&empty_css).is_err());
    assert!(visible::Css::new(&".a {display:none}".repeat(257)).is_err());
    let mut report = report::Report::new(&json!({"group_by":"deck","example_limit":0}),0);
    for id in 1..=512 { report.record(&report::Identity{card:id,note:id,deck:id,note_type:None,template:None},"reliable",&[],vec![],None).unwrap(); }
    assert!(report.record(&report::Identity{card:513,note:513,deck:513,note_type:None,template:None},"reliable",&[],vec![],None).is_err());
    let doc = visible::Document::new("<div class=raw><span>one</span><div>two</div>three</div>",&empty_css).unwrap();
    assert_eq!(doc.text(Some(&visible::Selector::parse(".raw").unwrap()),options).unwrap(),"ONE TWO THREE");
}

#[test]
fn right_selectors_and_answer_mapping_are_bound_to_continuations() {
    let f = Fixture::new(3);
    f.template("<div class=scope>{{Front}}</div>","<span id=answer>{{Back}}</span><span class=other>{{Other}}</span>");
    let mut args = json!({"template_name":"Forward","limit":1,"rendered_comparisons":[{
        "left_field":"Back","operator":"equals","right":"back","right_selector":"#answer"}]});
    let first = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(first["matched_count"],3);
    args["cursor"] = first["next_cursor"].clone();
    assert_eq!(f.run("audit_cards",args.clone()).unwrap()["matching_card_ids"][0],"10002");
    args["rendered_comparisons"][0]["right_selector"] = json!(".other");
    assert!(f.run("audit_cards",args).is_err());
    let mut args = json!({"template_name":"Forward","limit":1,"answer_fields":{"Forward":"Back"},"front_selector":".scope"});
    let first = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(first["matched_count"],3);
    args["cursor"] = first["next_cursor"].clone();
    let mut changed = args.clone(); changed["front_selector"] = json!(".missing");
    assert!(f.run("audit_cards",changed).is_err());
    args["answer_fields"]["Forward"] = json!("Other"); assert!(f.run("audit_cards",args).is_err());
}

#[test]
fn overlapping_literal_and_regex_matches_keep_actual_unicode_boundary_evidence() {
    let plain = matching::Matching::new(&json!({}));
    let words = matching::Matching::new(&json!({"whole_word":true}));
    assert_eq!(plain.find("aaa", "aa", "ends_with"), Some((1, 3)));
    assert_eq!(plain.find("ababa", "aba", "ends_with"), Some((2, 5)));
    assert_eq!(words.find("xa-a-a", "a-a", "contains"), Some((3, 6)));
    assert_eq!(words.find("éa-a-a", "a-a", "contains"), Some((4, 7)));
    assert_eq!(words.find("catx", "cat", "starts_with"), None);
    assert_eq!(words.find("xcat", "cat", "ends_with"), None);
    for (text, span, expected) in [("(sí)", Some((1, 4)), json!(true)),
        ("símbolo", Some((0, 3)), json!(false)), ("a\u{301}", Some((0, 1)), json!(false)),
        ("🪐 sí!", Some((5, 8)), json!(true)), ("no match", None, Value::Null)] {
        let value = matching::evidence("generated", "front", None, text, span, plain);
        assert_eq!(value["whole_word"], expected, "{text}");
    }
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    for (text, pattern, matched) in [("cat", "ca|cat", "CAT"), ("xa-a-a", "a-a", "A-A"),
        ("xcat cat", "cat", "CAT"), ("cat", "^cat", "CAT"), ("cat", r"\A(cat)", "CAT"),
        ("xcat cat", "(cat)", "CAT"), (".cat", "|cat", "CAT"), ("a..cat", "|cat", "CAT"), ("cat", "(?x) ca|cat # trailing comment", "CAT"), ("🪐 sí", "s|sí", "SÍ")] {
        f.fields(1, text, "x", "");
        let result = audit(&f, json!({"whole_word":true,"include_details":true,
            "rendered_queries":[{"side":"front","pattern":pattern,"regex":true}]}));
        assert_eq!(result["matched_count"], 1, "{pattern}");
        assert_eq!(result["details"][0]["evidence"][0]["matched_text"], matched);
        assert_eq!(result["details"][0]["evidence"][0]["whole_word"], true);
    }
    f.fields(1, "xcat cat", "x", "");
    assert_eq!(audit(&f, json!({"whole_word":true,
        "rendered_queries":[{"side":"front","pattern":"^cat","regex":true}]}))["matched_count"], 0);
    f.fields(1, "Venus", "Venus", "");
    let result = audit(&f, json!({"include_details":true}));
    assert!(result["details"][0]["evidence"][0]["field"].is_null());
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"], "complete_answer_only_text");
    assert_eq!(result["details"][0]["evidence"][0]["whole_word"], true);
    f.fields(1, "Venusian", "Venus", "");
    assert_eq!(audit(&f, json!({"include_details":true}))["matched_count"], 0);
    assert_eq!(audit(&f, json!({"include_details":true,"whole_word":false}))["details"][0]["evidence"][0]["whole_word"], false);
}

#[test]
fn literal_rendered_queries_preserve_angle_brackets_and_selector_fragments_have_boundaries() {
    let f = Fixture::new(1);
    f.fields(1, "&lt;div&gt; a &lt; b &gt; c <textarea><div></textarea><div>one</div>two", "x", "");
    for pattern in ["<div>", "a < b > c", "one two"] {
        let result = audit(&f, json!({"rendered_queries":[{"side":"front","pattern":pattern}]}));
        assert_eq!(result["matched_count"], 1, "{pattern}");
        assert_eq!(result["unreliable_count"], 0);
    }
    f.fields(1, "<span class=piece>cat</span>unselected<span class=piece>dog</span>", "x", "");
    let result = audit(&f, json!({"whole_word":true,"include_details":true,
        "rendered_queries":[{"side":"front","selector":".piece","pattern":"cat dog"}]}));
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["details"][0]["evidence"][0]["matched_text"], "CAT DOG");
    assert_eq!(audit(&f, json!({"rendered_queries":[{"side":"front","selector":".piece","pattern":"catdog"}]}))["matched_count"], 0);
    f.fields(1, "<div>one</div>two <span>a<b>b</b>c</span>", "x", "");
    assert_eq!(audit(&f, json!({"rendered_queries":[{"side":"front","pattern":"one two abc"}]}))["matched_count"], 1);
}

#[test]
fn css_comments_quoted_delimiters_foreign_voids_and_visibility_conflicts_are_explicit() {
    let f = Fixture::new(1);
    for html in ["<span style='/*x*/ display:none'>Venus</span>visible",
        "<span style='content: \";\"; display:none'>Venus</span>visible",
        "<style>.hint {content: \"}\"; display:none}</style><span class=hint>Venus</span>visible",
        "<style>.hint {content: \"/* literal */; }\"; display:none}</style><span class=hint>Venus</span>visible"] {
        f.fields(1, html, "Venus", "");
        let result = audit(&f, json!({"answer_field":"Back"}));
        assert_eq!(result["matched_count"], 0, "{html}");
        assert_eq!(result["unreliable_count"], 0, "{result}");
    }
    for html in ["<svg><path/><circle/></svg>Venus", "<math><mi/></math>Venus"] {
        f.fields(1, html, "Venus", "");
        let result = audit(&f, json!({"answer_field":"Back"}));
        assert_eq!(result["matched_count"], 1, "{result}");
        assert_eq!(result["unreliable_count"], 0);
    }
    for html in ["<div style='visibility:hidden'><span style='visibility:visible'>Venus</span></div>",
        "<div hidden style='display:block'>Venus</div>"] {
        f.fields(1, html, "Venus", "");
        let result = audit(&f, json!({"page_mode":"excluded"}));
        assert_eq!(result["unreliable_count"], 1);
        assert_eq!(result["exclusions"][0]["reasons"], json!(["visibility_cascade_conflict"]));
    }
}

#[test]
fn selector_and_regex_work_is_bounded_per_document_and_card() {
    let css = visible::Css::new(&".unused {display:none}".repeat(100)).unwrap();
    let doc = visible::Document::new(&"<span>visible</span>".repeat(100), &css).unwrap();
    let options = matching::Matching::new(&json!({}));
    assert!(!doc.text(None, options).unwrap().is_empty());
    let selector = visible::Selector::parse(".a .b .c .d .e .f .g .h").unwrap();
    let mut limited = false;
    for _ in 0..20 { if doc.text(Some(&selector), options).is_err() { limited = true; break; } }
    assert!(limited);
    let f = Fixture::new(1);
    let text = "xcat ".repeat(1500);
    let args = json!({"whole_word":true,"include_details":true,
        "rendered_queries":[{"side":"front","pattern":"cat","regex":true}]});
    f.fields(1, &text, "x", "");
    let result = audit(&f, args.clone());
    assert_eq!(result["matched_count"], 0); assert_eq!(result["unreliable_count"], 0);
    f.fields(1, &format!("{text}cat"), "x", "");
    let result = audit(&f, args);
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["details"][0]["evidence"][0]["matched_text"], "CAT");
    assert_eq!(result["details"][0]["evidence"][0]["whole_word"], true);
    // Removing empty paths leaves one scan, even with no consuming match.
    for (text, whole_word) in [("a".repeat(1500), false), (".a".repeat(1500), true)] {
        f.fields(1, &text, "x", "");
        let result = audit(&f, json!({"whole_word":whole_word,
            "rendered_queries":[{"side":"front","pattern":"a.*z|","regex":true}]}));
        assert_eq!(result["matched_count"], 0);
        assert_eq!(result["reliable_count"], 1);
        assert_eq!(f.run("audit_cards", json!({"whole_word":whole_word,
            "rendered_queries":[{"side":"front","pattern":"(?:^|cat){70}","regex":true}]})).unwrap_err().code, "result_too_large");
    }
}

#[test]
fn nullable_regex_queries_retain_aggregate_input_work_limit() {
    let filters = rendered::RenderedFilters::new(&json!({"rendered_queries":[
        {"side":"front","pattern":"|cat","regex":true},
        {"side":"front","pattern":"|cat","regex":true}]})).unwrap();
    let css = visible::Css::new("").unwrap();
    let doc = visible::Document::new("cat", &css).unwrap();
    let sides = [format!("cat{}", "a".repeat(500_000)), String::new(), String::new()];
    assert_eq!(filters.matches(&[&doc, &doc, &doc], &sides, &BTreeMap::new(), false).unwrap_err().code,
        "result_too_large");
}

#[test]
fn final_audit_metadata_closes_byte_pages_without_skipping_rows() {
    let backend = Backend::new([43;32]);
    let ctx = Context { account:"generated-pages".into(), publication:"generated".into() };
    let observation = Observation { revision:"generated-revision".into(), shape:"generated-shape".into(), after:0, now:1700000000 };
    for summaries in [false, true] {
        let mut args = json!({"include_details":true,"limit":5000,"example_limit":0});
        if summaries { args["group_by"] = json!("template"); args["example_limit"] = json!(20); }
        let sides = ["🪐".repeat(240), "🪐".repeat(240), "🪐".repeat(240)];
        let mut seen = vec![];
        let mut pages = 0;
        loop {
            let mut report = report::Report::new(&args, seen.len() as i64);
            for id in 1..=100 {
                let identity = report::Identity {card:id, note:id, deck:1, note_type:Some(10),
                    template:Some((id as u32, format!("Generated {id} {}", "x".repeat(600))))};
                report.record(&identity,"matched",&["answer_visible_on_front".into()],vec![json!({"text":"x".repeat(12000)})],Some(&sides)).unwrap();
            }
            let result = report.finish(&backend,&ctx,&observation,&args).unwrap();
            assert_eq!(result["matched_count"],100);
            let encoded = Backend::result_json(&result).unwrap();
            assert!(encoded.len() + TOKEN_RESERVE <= MAX_RESULT_BYTES);
            if summaries {
                for key in ["groups","examples"] {
                    assert!(size(&result[key]).unwrap() > 50 * 1024);
                    assert!(size(&result[key]).unwrap() <= 96 * 1024);
                }
            } else if pages == 0 { assert!(encoded.len() > MAX_RESULT_BYTES - 64 * 1024); }
            let ids = result["matching_card_ids"].as_array().unwrap(); assert!(!ids.is_empty());
            assert_eq!(ids.len(),result["details"].as_array().unwrap().len());
            seen.extend(ids.iter().cloned()); pages += 1;
            if result["next_cursor"].is_null() { break; }
            let token = backend.page(result["next_cursor"].as_str(),&ctx,"audit_cards",&observation.shape).unwrap().unwrap();
            assert_eq!(token.after % 65536, seen.len() as i64);
            assert!(pages < 10);
        }
        assert!(pages > 1);
        assert_eq!(seen, (1..=100).map(|id|json!(id.to_string())).collect::<Vec<_>>());
    }
}

#[test]
fn large_css_without_visibility_declarations_uses_one_token_stream() {
    let options = matching::Matching::new(&json!({}));
    for prefix in [";".repeat(500_000), "a{}".repeat(300_000)] {
        let style = visible::Css::new(&format!("{prefix}.hide{{display:none}}")).unwrap();
        let doc = visible::Document::new("<span class=hide>secret</span>visible", &style).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.text(None, options).unwrap(), "VISIBLE");
        let doc = visible::Document::new(&format!("<style>{prefix}.hide{{display:none}}</style><b class=hide>secret</b>visible"),
            &visible::Css::new("").unwrap()).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.text(None, options).unwrap(), "VISIBLE");
    }
}

#[test]
fn optional_end_tags_stay_within_list_table_select_and_paragraph_scopes() {
    let style = visible::Css::new("").unwrap();
    let options = matching::Matching::new(&json!({}));
    for (html, text) in [
        ("<ul><li>Outer<ul><li>Inner</li></ul></li></ul>", "OUTER INNER"),
        ("<ol><li>Outer<ol><li>Inner</li></ol></li></ol>", "OUTER INNER"),
        ("<menu><li>Outer<menu><li>Inner</li></menu></li></menu>", "OUTER INNER"),
        ("<table><tr><td><table><tr><td>X</td></tr></table></td></tr></table>", "X"),
        ("<table><tbody><tr><th><table><thead><tr><th>X</th></tr></thead></table></th></tr></tbody></table>", "X"),
        ("<dl><dd><dl><dt>X</dt></dl></dd></dl>", "X"),
        ("<p>a<template><div>b</div></template></p>", "A"),
        ("<ul><li>a<template><li>b</li></template></li></ul>", "A"),
        ("<select><optgroup><option>one<option>two</optgroup><optgroup><option>three</optgroup></select>", "ONETWOTHREE"),
        ("<ul><li>one<li>two</ul>", "ONE TWO"),
        ("<table><tr><td>one<td>two<tr><td>three</table>", "ONE TWO THREE"),
        ("<dl><dt>one<dd>two<dt>three</dl>", "ONE TWO THREE"),
        ("<p>one<p>two", "ONE TWO"),
    ] {
        let doc = visible::Document::new(html, &style).unwrap();
        assert!(doc.warnings.is_empty(), "{html}: {:?}", doc.warnings);
        assert_eq!(doc.text(None, options).unwrap(), text, "{html}");
    }
    let doc = visible::Document::new("<ul class=outer><li>Outer<ul class=inner><li>Inner</li></ul>tail</li></ul>", &style).unwrap();
    assert_eq!(doc.text(Some(&visible::Selector::parse(".inner li").unwrap()), options).unwrap(), "INNER");
    assert_eq!(doc.text(Some(&visible::Selector::parse(".outer .inner").unwrap()), options).unwrap(), "INNER");
}

#[test]
fn long_overlapping_whole_word_literals_remain_exact() {
    let options = matching::Matching::new(&json!({"whole_word":true}));
    let text = "a".repeat(200_000);
    let needle = "a".repeat(100_000);
    assert_eq!(options.find(&text, &needle, "contains"), None);
    let positive = format!("{text} {needle}");
    assert_eq!(options.find(&positive, &needle, "contains"), Some((text.len() + 1, positive.len())));
    let periodic = "aa ".repeat(70_000);
    let needle = format!("{}a", "aa ".repeat(1000));
    assert_eq!(options.find(&periodic, &needle, "contains"), None);
    let positive = format!("{periodic} {needle}");
    assert_eq!(options.find(&positive, &needle, "contains"), Some((periodic.len() + 1, positive.len())));
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    f.fields(1, &"a".repeat(12_000), &"a".repeat(6000), "");
    let result = audit(&f, json!({"whole_word":true,"answer_field":"Back"}));
    assert_eq!(result["matched_count"], 0); assert_eq!(result["reliable_count"], 1);
    assert_eq!(audit(&f, json!({"whole_word":true,
        "rendered_queries":[{"side":"front","pattern":"a".repeat(4096)}]}))["matched_count"], 0);
}

#[test]
fn suffix_regexes_scan_long_cards_without_false_work_overflow() {
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    let text = "generated running other ".repeat(500);
    let args = json!({"whole_word":true,"include_details":true,
        "rendered_queries":[{"side":"front","pattern":"ed|ing|er","regex":true}]});
    f.fields(1, &text, "x", "");
    let result = audit(&f, args.clone());
    assert_eq!(result["matched_count"], 0); assert_eq!(result["reliable_count"], 1);
    f.fields(1, &format!("{text}ing"), "x", "");
    let result = audit(&f, args);
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["details"][0]["evidence"][0]["matched_text"], "ING");
    assert_eq!(result["details"][0]["evidence"][0]["whole_word"], true);
}

#[test]
fn missing_fields_counts_media_only_values_without_changing_text_filters() {
    let f = Fixture::new(10); f.template("{{Front}}", "{{Back}}");
    for (index, value) in ["[sound:generated.mp3]", "<img src=generated.png>", "<audio src=generated.mp3></audio>",
        "<video src=generated.mp4></video>", "<svg><path/></svg>", "<canvas></canvas>", "<IMG src=generated.png>",
        "<br>", "<image src=generated.png>", ""].into_iter().enumerate() {
        // Other is deliberately absent from the rendered card, so raw media
        // presence does not depend on rendering that field or its warnings.
        f.fields(index as i64 + 1, "visible", "x", value);
    }
    for selection in [json!({"checks":["missing_fields"],"missing_fields":["Other"],"include_details":true}),
        json!({"checks":["missing_fields"],"include_details":true})] {
        let result = audit(&f, selection);
        assert_eq!(result["matching_card_ids"], json!(["10008", "10009", "10010"]));
        assert_eq!(result["unreliable_count"], 0);
        assert_eq!(result["details"][0]["evidence"][0]["field"], "Other");
    }
    assert_eq!(audit(&f, json!({"checks":["missing_fields"],"missing_fields":["Absent"]}))["matched_count"], 10);
    assert_eq!(audit(&f, json!({"checks":["missing_fields"],"missing_fields":["Other"],
        "field_regex":[{"field":"Other","pattern":"."}]}))["matched_count"], 0);
    f.fields(1, "<img src=generated.png>", "[sound:generated.mp3]", "text");
    assert_eq!(audit(&f, json!({"checks":["empty_front","empty_back"]}))["matched_count"], 0);
}

#[test]
fn stored_media_scan_ignores_comments_attributes_and_inert_content_but_keeps_hidden_media() {
    for html in ["<!-- <img src=x> -->", "<!-- [sound:x.mp3] -->",
        "<span title=\"<img src=x> [sound:x.mp3]\"></span>",
        "<div data-x='<img src=x> > [sound:x.mp3]'></div>",
        "<script>const text = '<img src=x> [sound:x.mp3]';</script>",
        "<style>/* <img src=x> [sound:x.mp3] */</style>",
        "<textarea><img src=x> [sound:x.mp3]</textarea>",
        "<template><template><img src=x></template>[sound:x.mp3]</template>",
        "<noscript><img src=x>[sound:x.mp3]</noscript>",
        "<iframe><img src=x>[sound:x.mp3]</iframe>",
        "<!-- unclosed <img src=x>[sound:x.mp3]", "[sound:]", "[sound:x.mp3", "<img!>"] {
        assert!(!visible::field_has_media(html).unwrap(), "{html}");
    }
    for html in ["<!-- <img src=x> -->[sound:actual.mp3]", "<!-- [sound:x.mp3] --><IMG src=actual>",
        "<script>'<img src=x>'</script><img src=actual>",
        "<template><img src=x></template>[sound:actual.mp3]",
        "<div title='<img src=x>'><img src=actual></div>",
        "<div hidden><img src=actual></div>", "<img style='display:none' src=actual>",
        "<span style='display:none'>[sound:actual.mp3]</span>"] {
        assert!(visible::field_has_media(html).unwrap(), "{html}");
    }
    assert_eq!(visible::field_has_media(&"<br>".repeat(17_000)).unwrap_err().code, "result_too_large");
    let f = Fixture::new(7); f.template("{{Front}}", "{{Back}}");
    for (index, html) in ["<!-- <img src=x> -->", "<!-- [sound:x.mp3] -->",
        "<!-- <img src=x>[sound:x.mp3] -->", "<!-- <img src=x> --><img src=actual>",
        "<!-- [sound:x.mp3] -->[sound:actual.mp3]", "<img hidden src=actual>",
        "<img style='display:none' src=actual>"].into_iter().enumerate() {
        f.fields(index as i64 + 1, "visible", "x", html);
    }
    let result = audit(&f, json!({"checks":["missing_fields"],"missing_fields":["Other"]}));
    assert_eq!(result["matching_card_ids"], json!(["10001","10002","10003"]));
    assert_eq!(result["unreliable_count"], 0);
    f.fields(1, "visible", "x", &"<br>".repeat(17_000));
    assert_eq!(f.run("audit_cards", json!({"template_name":"Forward",
        "checks":["missing_fields"],"missing_fields":["Other"]})).unwrap_err().code, "result_too_large");
}

#[test]
fn stored_media_scan_accepts_omitted_head_end_without_leaving_nested_inert_content() {
    for html in ["<head><title>metadata</title><body><img src=actual>",
        "<head><meta charset=utf-8><img src=actual>",
        "<head><title>metadata</title>[sound:actual.mp3]",
        "<head><div>[sound:actual.mp3]</div>",
        "<head><template><body><img src=inert></template><img src=actual>",
        "<head><noscript><body>[sound:inert.mp3]</noscript>[sound:actual.mp3]"] {
        assert!(visible::field_has_media(html).unwrap(), "{html}");
    }
    for html in ["<head> \t\n<meta data-x='[sound:inert.mp3]'>",
        "<head><title>[sound:inert.mp3]</title>",
        "<head><style>/* [sound:inert.mp3] */</style>",
        "<head><template><body><img src=inert>[sound:inert.mp3]</template>",
        "<head><noscript><body><img src=inert>[sound:inert.mp3]</noscript>",
        "<template><head><body><img src=inert>[sound:inert.mp3]</template>",
        "<noscript><head>[sound:inert.mp3]</noscript>"] {
        assert!(!visible::field_has_media(html).unwrap(), "{html}");
    }
    let f = Fixture::new(1); f.template("{{Front}}", "{{Back}}");
    for html in ["<head><title>metadata</title><body><img src=actual>", "<head>[sound:actual.mp3]"] {
        f.fields(1, "visible", "x", html);
        let result = audit(&f, json!({"checks":["missing_fields"],"missing_fields":["Other"]}));
        assert_eq!(result["matched_count"], 0);
        assert_eq!(result["reliable_count"], 1);
    }
}

#[test]
fn echoed_examples_are_not_answers_and_inference_falls_back_to_complete_text() {
    let f = Fixture::new(1);
    f.fields(1,"Repeated example sentence","Venus","Repeated example sentence");
    f.template("{{Front}}","{{FrontSide}}<hr>{{Back}}<div>{{Other}}</div>");
    let result = audit(&f,json!({}));
    assert_eq!(result["matched_count"],0);
    assert_eq!(result["reliable_count"],1);
    assert!(result["answer_guidance"].as_str().unwrap().contains("answer_selector"));
    // Neither the echoed example nor an arbitrary explanation fragment is an answer.
    f.fields(1,"Repeated example sentence Venus","Venus","Repeated example sentence");
    assert_eq!(audit(&f,json!({}))["matched_count"],0);
    assert_eq!(audit(&f,json!({"answer_field":"Back"}))["matched_count"],1);
    f.template("{{Front}}","{{FrontSide}}<hr><b class=answer>{{Back}}</b><span class=answer></span><div>{{Other}}</div>");
    let result = audit(&f,json!({"include_details":true}));
    assert_eq!(result["matched_count"],1);
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"],"inferred_answer_element");
    // Multiple nonempty answer elements use the complete text, never one fragment.
    f.template("{{Front}}","{{FrontSide}}<hr><b class=answer>{{Back}}</b><div class=answer>{{Other}}</div>");
    assert_eq!(audit(&f,json!({}))["matched_count"],0);
    f.fields(1,"Venus Repeated example sentence","Venus","Repeated example sentence");
    let result = audit(&f,json!({"include_details":true}));
    assert_eq!(result["matched_count"],1);
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"],"complete_answer_only_text");
}

#[test]
fn explicit_answer_selector_uses_answer_only_and_reports_missing_empty_and_ambiguous() {
    let f = Fixture::new(3);
    f.template("<span class=target>{{Front}}</span>","{{FrontSide}}<hr><div class=answerbox>{{Back}}</div><p>{{Other}}</p>");
    f.fields(1,"Venus","<b class=target>Venus</b>","Explanation");
    f.fields(2,"Venus","<b class=target></b>","Explanation");
    f.fields(3,"Venus","<b class=target>Venus</b><i class=target>Venus</i>","Explanation");
    let args = json!({"answer_selector":".answerbox .target","include_details":true});
    let result = audit(&f,args);
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["unreliable_count"],2);
    assert_eq!(result["reason_counts"]["missing_or_empty_answer_selector"],1);
    assert_eq!(result["reason_counts"]["ambiguous_answer_selector"],1);
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"],"explicit_answer_selector");
    assert_eq!(result["details"][0]["evidence"][0]["answer_selector"],".answerbox .target");
    // FrontSide's target is absent from answer_only; it cannot resolve this selector.
    assert_eq!(audit(&f,json!({"answer_selector":"span.target"}))["reason_counts"]["missing_or_empty_answer_selector"],3);
    let result = audit(&f,json!({"answer_selector":".answerbox .target","page_mode":"excluded","limit":1}));
    assert_eq!(result["page_total"],2);
    assert_eq!(result["exclusions"][0]["card_id"],"10002");
    assert_eq!(result["exclusions"][0]["reasons"],json!(["missing_or_empty_answer_selector"]));
    let next = audit(&f,json!({"answer_selector":".answerbox .target","page_mode":"excluded","limit":1,"cursor":result["next_cursor"]}));
    assert_eq!(next["exclusions"][0]["reasons"],json!(["ambiguous_answer_selector"]));
    assert_eq!(audit(&f,json!({"answer_selector":".ANSWERBOX .target"}))["unreliable_count"],3);
}

#[test]
fn hidden_and_visible_checks_are_opt_in_independent_and_share_selection_options() {
    let f = Fixture::new(5);
    css(&f,".scope .secret{display:none}");
    f.fields(1,"<div class=scope><span class=secret>SÍ</span>no</div>","sí","");
    f.fields(2,"<div class=scope><span style='visibility:hidden'>si</span>sí</div>","sí","");
    f.fields(3,"<div class=scope><span hidden>si</span>no</div>","sí","");
    f.fields(4,"<div class=scope><span hidden>silla</span>no</div>","sí","");
    f.fields(5,"<div class=scope>no</div><span hidden>sí</span>","sí","");
    let args = json!({"answer_field":"Back","accent_sensitive":false,"front_selector":".scope","include_details":true,
        "checks":["answer_visible_on_front","answer_hidden_on_front"]});
    let result = audit(&f,args.clone());
    assert_eq!(result["matching_card_ids"],json!(["10001","10002","10003"]));
    assert_eq!(result["check_counts"]["answer_visible_on_front"],1);
    assert_eq!(result["check_counts"]["answer_hidden_on_front"],3);
    assert_eq!(result["examples"][0]["checks"],json!(["answer_hidden_on_front"]));
    assert_eq!(result["details"][0]["evidence"][0]["source"],"front_hidden");
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"],"explicit_named_field");
    assert_eq!(result["details"][1]["evidence"].as_array().unwrap().len(),2);
    let mut hidden = args.clone(); hidden["checks"] = json!(["answer_hidden_on_front"]);
    assert_eq!(audit(&f,hidden.clone())["matched_count"],3);
    hidden["whole_word"] = json!(false);
    assert_eq!(audit(&f,hidden)["matched_count"],4);
    let mut visible = args; visible.as_object_mut().unwrap().remove("checks");
    assert_eq!(audit(&f,visible)["matching_card_ids"],json!(["10002"]));
}

#[test]
fn hidden_runs_preserve_inline_text_and_never_join_across_visible_or_inert_content() {
    let options = matching::Matching::new(&json!({}));
    let css = visible::Css::new("").unwrap();
    let doc = visible::Document::new("<head>metadata</head><div hidden>Ve<b>nu</b>s</div><span hidden>red</span> visible <span hidden>blue</span><style>.unused{color:red}</style><!--hidden--><template hidden>inert</template><noscript hidden>inert</noscript><script>hidden</script>",&css).unwrap();
    assert_eq!(doc.hidden_text(None,options).unwrap(),vec!["VENUS","RED","BLUE"]);
    assert!(doc.warnings.contains("dynamic_or_visual_visibility"));
    let commented = visible::Document::new("<div hidden>Ve<!-- inert comment -->nus</div>",&css).unwrap();
    assert_eq!(commented.hidden_text(None,options).unwrap(),vec!["VENUS"]);
    let interrupted = visible::Document::new("<div hidden>Ve<template>ignored</template>nus</div>",&css).unwrap();
    assert_eq!(interrupted.hidden_text(None,options).unwrap(),vec!["VE","NUS"]);
    let f = Fixture::new(5);
    f.fields(1,"<span hidden>red</span>visible<span hidden>blue</span>","red blue","");
    f.fields(2,"<span hidden>Ve</span>visible<span hidden>nus</span>","Venus","");
    f.fields(3,"<div hidden>Ve<b hidden>nu</b>s</div>","Venus","");
    f.fields(4,"<span hidden>red</span><span hidden>blue</span>","red blue","");
    f.fields(5,"<span hidden>Ve</span><span hidden>nus</span>","Venus","");
    let args = json!({"checks":["answer_hidden_on_front"],"answer_field":"Back"});
    assert_eq!(audit(&f,args)["matching_card_ids"],json!(["10003"]));
}

#[test]
fn answer_exclusions_remain_accounted_when_another_check_matches() {
    let f = Fixture::new(1); f.fields(1,"Question","","");
    let result = audit(&f,json!({"checks":["answer_visible_on_front","answer_hidden_on_front","empty_back"],
        "answer_selector":".missing","include_details":true}));
    assert_eq!(result["matched_count"],1);
    assert_eq!(result["check_counts"],json!({"answer_visible_on_front":0,"answer_hidden_on_front":0,"empty_back":1}));
    for check in ["answer_visible_on_front","answer_hidden_on_front"] {
        assert_eq!(result["check_exclusion_counts"][check]["missing_or_empty_answer_selector"],1);
    }
    assert_eq!(result["details"][0]["evidence"][0]["status"],"excluded");
    let result = audit(&f,json!({"checks":["answer_visible_on_front","answer_hidden_on_front"],"answer_field":"Absent"}));
    assert_eq!(result["unreliable_count"],1);
    assert_eq!(result["check_exclusion_counts"]["answer_hidden_on_front"]["missing_or_empty_answer_field"],1);
    f.fields(1,"<span style='display:var(--mode)'>answer</span>","answer","");
    let result = audit(&f,json!({"checks":["answer_visible_on_front","answer_hidden_on_front"],"page_mode":"excluded"}));
    assert_eq!(result["unreliable_count"],1);
    assert_eq!(result["check_exclusion_counts"]["answer_hidden_on_front"]["unsupported_hiding_css"],1);
}

#[test]
fn answer_check_exclusions_count_matched_and_unreliable_cards_once_each() {
    let f = Fixture::new(2);
    f.fields(1,"","Venus",""); f.fields(2,"Question","Venus","");
    let result = audit(&f,json!({"checks":["answer_visible_on_front","answer_hidden_on_front","empty_front"],
        "answer_selector":".missing"}));
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["matched_count"],1);
    assert_eq!(result["unreliable_count"],1);
    assert_eq!(result["check_counts"],json!({"answer_visible_on_front":0,"answer_hidden_on_front":0,"empty_front":1}));
    for check in ["answer_visible_on_front","answer_hidden_on_front"] {
        assert_eq!(result["check_exclusion_counts"][check]["missing_or_empty_answer_selector"],2);
    }
    assert_eq!(result["reason_counts"]["missing_or_empty_answer_selector"],1);
}

#[test]
fn exposure_word_defaults_do_not_change_combined_rendered_or_field_filters() {
    let f = Fixture::new(2);
    f.fields(1,"alphabet a","a","alphabet"); f.fields(2,"alphabet","a","alphabet");
    let args = json!({"checks":["answer_visible_on_front"],"answer_field":"Back",
        "rendered_queries":[{"side":"front","pattern":"pha"}],
        "rendered_comparisons":[{"left":"front","operator":"contains","right_field":"Back"}],
        "field_comparisons":[{"left":"Other","operator":"contains","right":"Back"}]});
    assert_eq!(audit(&f,args.clone())["matching_card_ids"],json!(["10001"]));
    let mut substring = args.clone(); substring["whole_word"] = json!(false);
    assert_eq!(audit(&f,substring)["matched_count"],2);
    let mut words = args; words["whole_word"] = json!(true);
    assert_eq!(audit(&f,words)["matched_count"],0);
    f.fields(1,"<span hidden>a</span>alphabet","a","alphabet");
    f.template("{{Front}}","{{FrontSide}}<span class=answer>{{Back}}</span>");
    let result = audit(&f,json!({"checks":["answer_hidden_on_front"],"answer_selector":".answer",
        "rendered_queries":[{"side":"front","pattern":"pha"}],
        "field_comparisons":[{"left":"Other","operator":"contains","right":"Back"}]}));
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["unreliable_count"],0);
}

#[test]
fn short_cloze_answers_remain_valid_without_referenced_field_inference() {
    let f = Fixture::new(1);
    let mut config = NotetypeConfig::default(); config.kind = 1;
    f.c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    f.c.execute_batch("DELETE FROM cards WHERE ord=0; DELETE FROM templates WHERE ord=1").unwrap();
    f.template("{{cloze:Front}} {{Other}}","{{cloze:Front}}");
    f.fields(1,"{{c2::sí}}","","sí");
    let result = audit(&f,json!({"include_details":true}));
    assert_eq!(result["matching_card_ids"],json!(["100001"]));
    assert_eq!(result["unreliable_count"],0);
    assert_eq!(result["details"][0]["evidence"][0]["answer_source"],"complete_answer_only_text");
}

#[test]
fn hidden_answers_cover_all_supported_static_hiding_and_preserve_details_summary() {
    let f = Fixture::new(1);
    css(&f,".transparent{opacity:0}.collapsed{visibility:collapse}.content{content-visibility:hidden}");
    f.template("<div class=scope>{{Front}}</div>","{{FrontSide}}<hr><b class=answer>{{Back}}</b>");
    for html in [
        "<span style='display:none'>Ve<b>nu</b>s</span>",
        "<span style='visibility:hidden'>Venus</span>",
        "<span style='opacity:0'>Venus</span>",
        "<span style='content-visibility:hidden'>Venus</span>",
        "<span style='visibility:collapse'>Venus</span>",
        "<span hidden>Venus</span>",
        "<span class=transparent>Venus</span>",
        "<span class=collapsed>Venus</span>",
        "<span class=content>Venus</span>",
        "<details><summary>Summary</summary><span>Ve<b>nu</b>s</span></details>",
    ] {
        f.fields(1,html,"Venus","");
        let result = audit(&f,json!({"front_selector":".scope","checks":["answer_visible_on_front","answer_hidden_on_front"]}));
        assert_eq!(result["matching_card_ids"],json!(["10001"]),"{html}");
        assert_eq!(result["unreliable_count"],0,"{html}");
        assert_eq!(result["check_counts"]["answer_visible_on_front"],0,"{html}");
        assert_eq!(result["check_counts"]["answer_hidden_on_front"],1,"{html}");
        assert_eq!(result["answer_source_counts"],json!({"inferred_answer_element":1}));
        assert!(result["rendering_basis"].as_str().unwrap().contains("visible_and_hidden_text"));
    }
    for html in ["<details open><summary>Summary</summary>Venus</details>",
        "<details><summary>Venus</summary>Other</details>"] {
        f.fields(1,html,"Venus","");
        let result = audit(&f,json!({"checks":["answer_visible_on_front","answer_hidden_on_front"]}));
        assert_eq!(result["check_counts"]["answer_visible_on_front"],1);
        assert_eq!(result["check_counts"]["answer_hidden_on_front"],0);
    }
}

#[test]
fn hidden_only_selectors_and_multi_candidate_fallback_share_existing_step_budgets() {
    let f = Fixture::new(1);
    let front = format!("{}{{{{Front}}}}{}",
        ('a'..='h').map(|class|format!("<div class={class}>")).collect::<String>(),"</div>".repeat(8));
    f.fields(1,&format!("{}<span hidden>Venus Red</span>","<span>x</span>".repeat(600)),"Venus","Red");
    f.template(&front,"{{FrontSide}}<hr><b class=answer>{{Back}}</b><p>{{Other}}</p>");
    let args = json!({"template_name":"Forward","checks":["answer_hidden_on_front"],
        "front_selector":".a .b .c .d .e .f .g .h","answer_selector":".answer"});
    let result = f.run("audit_cards",args.clone()).unwrap();
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["answer_source_counts"],json!({"explicit_answer_selector":1}));
    // Actually asking for both traversals still exceeds the unchanged budget.
    let mut both = args.clone(); both["checks"] = json!(["answer_visible_on_front","answer_hidden_on_front"]);
    assert_eq!(f.run("audit_cards",both).unwrap_err().code,"result_too_large");
    let back = format!("{{{{FrontSide}}}}<hr>{}<b class=answer>{{{{Back}}}}</b> <div class=answer>{{{{Other}}}}</div>",
        "<span class=answer></span>".repeat(240));
    f.template(&front,&back);
    let mut inferred = args; inferred.as_object_mut().unwrap().remove("answer_selector");
    let result = f.run("audit_cards",inferred).unwrap();
    assert_eq!(result["matching_card_ids"],json!(["10001"]));
    assert_eq!(result["unreliable_count"],0);
    assert_eq!(result["answer_source_counts"],json!({"complete_answer_only_text":1}));
    // Keep the larger candidate scan outside the renderer's 16 KiB side limit.
    let css = visible::Css::new("").unwrap();
    let large = format!("{}<b class=answer>Venus</b> <div class=answer>Red</div>",
        "<span class=answer></span>".repeat(1500));
    let doc = visible::Document::new(&large,&css).unwrap();
    let selector = visible::Selector::parse(".answer").unwrap();
    let options = matching::Matching::new(&json!({}));
    assert_eq!(doc.answer_selection(&selector,true,options).unwrap(),(2,String::new()));
    assert_eq!(doc.text(None,options).unwrap(),"VENUS RED");
}
