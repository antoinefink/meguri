// SPDX-License-Identifier: MIT
use super::*;
#[path = "../../src/mcp_transport/mcp_read_fixture.rs"]
mod generated;

// Independent acceptance inventory: never derive expected names from the
// production registry, which could omit the same tool on both sides.
const EXPECTED_MANAGEMENT_TOOLS: [&str; 31] = [
    "preview_changes", "apply_changes", "get_operation", "list_operations", "undo_operation",
    "create_notes", "edit_notes", "delete_notes", "find_and_replace", "generate_cards", "manage_empty_cards",
    "import_notes", "manage_tags", "merge_notes",
    "create_deck", "update_deck", "move_decks", "delete_decks", "move_cards",
    "set_card_flags", "set_card_state", "forget_cards", "manage_filtered_deck",
    "create_note_type", "update_note_type", "update_deck_options", "manage_presets",
    "update_scheduling_preferences", "reposition_cards", "set_due_date", "atomic_plan",
];

#[tokio::test]
async fn new_read_registry_is_exact_and_dispatches_real_data_on_both_revisions() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let account=h.path().join("state/accounts").join(identity["id"].as_str().unwrap());
    let pointer=std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|line|line.strip_prefix("generation=")).unwrap();
    let path=account.join("generations").join(generation).join("collection.anki2");
    let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();generated::populate(&db);
    let before:(i64,i64)=db.query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    for revision in ["2026-07-28","2025-11-25"] {
        let request=|method:&str,params:Value| {
            let mut body=json!({"jsonrpc":"2.0","id":"generated-read","method":method,"params":params});
            let mut request=c.post(format!("{}/mcp",h.base)).bearer_auth(access).header("mcp-protocol-version",revision);
            if revision=="2026-07-28" {
                body["params"]["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
                    "io.modelcontextprotocol/clientInfo":{"name":"Generated read fixture","version":"1"},
                    "io.modelcontextprotocol/clientCapabilities":{}});
                request=request.header("mcp-method",method);
                if method=="tools/call" {request=request.header("mcp-name",body["params"]["name"].as_str().unwrap());}
            }
            request.json(&body)
        };
        let list:Value=request("tools/list",json!({})).send().await.unwrap().json().await.unwrap();
        let tools=list["result"]["tools"].as_array().unwrap();
        let actual:std::collections::BTreeSet<_>=tools.iter().map(|t|t["name"].as_str().unwrap()).collect();
        let management:std::collections::BTreeSet<_>=EXPECTED_MANAGEMENT_TOOLS.into_iter().collect();
        assert_eq!(management.len(),31);
        assert_eq!(generated::EXPECTED_TOOLS.len(),if cfg!(meguri_native_server) {32}else{27});
        let mut expected:std::collections::BTreeSet<_>=generated::EXPECTED_TOOLS.iter().copied().collect();
        assert!(expected.is_disjoint(&management));
        expected.extend(management.iter().copied());
        assert_eq!(tools.len(),expected.len());
        assert_eq!(actual,expected);
        for name in &management {
            let tool=tools.iter().find(|t|t["name"].as_str()==Some(*name)).unwrap();
            assert_eq!(tool["securitySchemes"],json!([{"type":"oauth2","scopes":["collection:read","collection:write"]}]));
            assert_eq!(tool["_meta"]["securitySchemes"],tool["securitySchemes"]);
            assert_eq!(tool["inputSchema"]["type"],"object");
        }
        let empty_cards=tools.iter().find(|t|t["name"]=="manage_empty_cards").unwrap();
        let schema=&empty_cards["inputSchema"];
        assert_eq!(schema["additionalProperties"],false);
        assert_eq!(schema["required"],json!(["note_ids"]));
        assert_eq!(schema["properties"]["note_ids"]["type"],"array");
        assert_eq!(schema["properties"]["note_ids"]["minItems"],1);
        assert_eq!(schema["properties"]["note_ids"]["maxItems"],50);
        assert_eq!(schema["properties"]["note_ids"]["uniqueItems"],true);
        assert_eq!(schema["properties"]["note_ids"]["items"]["type"],"string");
        assert_eq!(schema["properties"]["keep_notes"]["type"],"boolean");
        assert!(schema["properties"].get("plan_id").is_none());
        assert!(schema["properties"].get("request_id").is_none());
        let denied=request("tools/call",json!({"name":"manage_empty_cards","arguments":{"note_ids":[generated::BIG_ID]}}))
            .send().await.unwrap();
        assert_eq!(denied.status(),200);
        let mut expected_denial=json!({"jsonrpc":"2.0","id":"generated-read","result":{
            "isError":true,"content":[{"type":"text","text":"Additional collection permission required"}],
            "_meta":{"mcp/www_authenticate":[format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\", error=\"insufficient_scope\", error_description=\"Additional collection permission required\"")]}}});
        if revision=="2026-07-28" {
            expected_denial["result"]["resultType"]=json!("complete");
            expected_denial["result"]["_meta"]["io.modelcontextprotocol/protocolVersion"]=json!(revision);
        }
        assert_eq!(denied.json::<Value>().await.unwrap(),expected_denial);
        for args in [json!({}),json!({"note_ids":[]}),json!({"note_ids":[1]}),
            json!({"note_ids":["1","1"]}),json!({"note_ids":(1..=51).map(|id|id.to_string()).collect::<Vec<_>>()}),
            json!({"note_ids":["1"],"keep_notes":null}),json!({"note_ids":["1"],"keep_notes":"true"}),
            json!({"note_ids":["1"],"card_ids":["2"]}),json!({"note_ids":["1"],"account_id":"other"}),
            json!({"note_ids":["1"],"plan_id":"supplied"}),json!({"note_ids":["1"],"request_id":"supplied"})] {
            for (name,arguments) in [("manage_empty_cards",args.clone()),
                ("preview_changes",json!({"action":"manage_empty_cards","arguments":args}))] {
                let rejected=request("tools/call",json!({"name":name,"arguments":arguments})).send().await.unwrap();
                assert_eq!(rejected.status(),200);
                assert_eq!(rejected.json::<Value>().await.unwrap(),json!({"jsonrpc":"2.0","id":"generated-read",
                    "error":{"code":-32602,"message":"Use the tool's published argument names and types. Omit optional values instead of sending null.",
                        "data":{"reason":"invalid_arguments"}}}));
            }
        }
        // Send duplicate members as bytes; constructing a Value would erase
        // the evidence before the server's strict parser can inspect it.
        for arguments in [r#"{"note_ids":["1"],"note_ids":["2"]}"#,
            r#"{"note_ids":["1"],"keep_notes":true,"keep_notes":false}"#] {
            let mut envelope=json!({"jsonrpc":"2.0","id":"generated-read","method":"tools/call",
                "params":{"name":"manage_empty_cards","arguments":"duplicate_fixture"}});
            if revision=="2026-07-28" {envelope["params"]["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
                "io.modelcontextprotocol/clientInfo":{"name":"Generated read fixture","version":"1"},
                "io.modelcontextprotocol/clientCapabilities":{}});}
            let raw=serde_json::to_string(&envelope).unwrap().replace("\"duplicate_fixture\"",arguments);
            let rejected=request("tools/call",json!({"name":"manage_empty_cards","arguments":{}}))
                .body(raw).send().await.unwrap();
            assert_eq!(rejected.status(),400);
            assert_eq!(rejected.json::<Value>().await.unwrap(),json!({"jsonrpc":"2.0","id":null,
                "error":{"code":-32600,
                    "message":"Send a JSON-RPC 2.0 request object with a supported method and a string or integer id.",
                    "data":{"reason":"invalid_envelope"}}}));
        }
        if revision=="2026-07-28" {assert_eq!(list["result"]["ttlMs"],0);assert_eq!(list["result"]["cacheScope"],"private");}
        else {assert!(list["result"].get("ttlMs").is_none());assert!(list["result"].get("cacheScope").is_none());}
        let mut calls=generated::calls();
        #[cfg(meguri_native_server)]
        calls.push(("download_notes",json!({"format":"jsonl","fields":["Front"],"deck_id":"1"})));
        for tool in tools {let name=tool["name"].as_str().unwrap();if name.starts_with("get_") && generated::EXPECTED_TOOLS.contains(&name) && !calls.iter().any(|(n,_)|*n==name) {
            calls.push((generated::EXPECTED_TOOLS.iter().copied().find(|n|*n==name).unwrap(),generated::required_args(&tool["inputSchema"])));
        }}
        for (name,args) in calls {
            let reply=request("tools/call",json!({"name":name,"arguments":args})).send().await.unwrap();assert_eq!(reply.status(),200,"{name}");
            let reply:Value=reply.json().await.unwrap();assert_eq!(reply["result"]["isError"],false,"{name}: {reply}");
            let data=&reply["result"]["structuredContent"];
            assert_eq!(*data,serde_json::from_str::<Value>(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap());
            match name {
                #[cfg(meguri_native_server)]
                "download_notes"=> {
                    assert_eq!(data["filename"],"notes.jsonl");assert_eq!(data["content_type"],"application/x-ndjson");
                    let endpoint=format!("{}/api/mcp/collection-download",h.base);
                    let token=data["download_token"].as_str().unwrap();
                    assert!(!data["download_url"].as_str().unwrap().contains(token));
                    let file=c.get(&endpoint).bearer_auth(token).send().await.unwrap();assert_eq!(file.status(),200);
                    assert_eq!(file.headers()["content-type"],"application/x-ndjson");
                    let text=file.text().await.unwrap();let rows=text.lines().map(|line|serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
                    assert_eq!(rows.len(),1);assert_eq!(rows[0]["note_id"],generated::BIG_ID);
                    assert_eq!(c.get(&endpoint).bearer_auth(token).send().await.unwrap().status(),401);
                },
                "get_cards"=>{assert_eq!(data["cards"][0]["card_id"],generated::BIG_ID);assert_eq!(data["missing_card_ids"],json!(["77"]));},
                "get_deck"=>{assert_eq!(data["parent_deck_id"],"1");assert_eq!(data["stored_home_card_count"],1);},
                "get_note_type"=>assert_eq!(data["templates"][0]["back"],"<script>inert()</script>{{Back}}"),
                "list_tags"=>assert_eq!(data["tags"][0]["note_count"],2),
                "find_duplicates"=>assert_eq!(data["groups"][0]["note_ids"].as_array().unwrap().len(),2),
                "check_collection"=>{assert_eq!(data["findings"],json!([]));assert!(data["next_cursor"].is_null());},
                "validate_note_type"=>{assert_eq!(data["valid"],true);assert_eq!(data["issues"],json!([]));},
                "get_capabilities"=>{
                    assert_eq!(data["granted_scopes"],json!(["collection:read"]));
                    let entries=data["tools"].as_array().unwrap();
                    assert_eq!(entries.len(),expected.len());
                    let capabilities:std::collections::BTreeSet<_>=entries.iter()
                        .map(|t|t["name"].as_str().unwrap()).collect();
                    assert_eq!(capabilities,expected);
                },
                _=>{},
            }
        }
        for args in [json!({"card_ids":[1]}),json!({"card_ids":["1","1"]}),json!({"card_ids":["01"]}),json!({"card_ids":["9223372036854775808"]}),json!({"card_ids":["1"],"account":"other"})] {
            let reply:Value=request("tools/call",json!({"name":"get_cards","arguments":args})).send().await.unwrap().json().await.unwrap();assert!(reply.get("error").is_some());
        }
    }
    let after:(i64,i64)=db.query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(after,before);
    drop(db);h.stop().await;
}
