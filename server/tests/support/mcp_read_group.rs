// SPDX-License-Identifier: MIT
use super::*;
#[path = "../../src/mcp_transport/mcp_read_fixture.rs"]
mod generated;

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
        let native=meguri_sync_server::mcp_transport::descriptors::descriptors();
        let mut expected:std::collections::BTreeSet<_>=generated::EXPECTED_TOOLS.iter().copied().collect();
        expected.extend(native.iter().filter(|d|d["securitySchemes"][0]["scopes"].as_array().unwrap().iter()
            .any(|scope|scope=="collection:manage")).map(|d|d["name"].as_str().unwrap()));
        assert_eq!(tools.len(),expected.len());
        assert_eq!(actual,expected);
        if revision=="2026-07-28" {assert_eq!(list["result"]["ttlMs"],0);assert_eq!(list["result"]["cacheScope"],"private");}
        else {assert!(list["result"].get("ttlMs").is_none());}
        let mut calls=generated::calls();
        for tool in tools {let name=tool["name"].as_str().unwrap();if name.starts_with("get_") && generated::EXPECTED_TOOLS.contains(&name) && !calls.iter().any(|(n,_)|*n==name) {
            calls.push((generated::EXPECTED_TOOLS.iter().copied().find(|n|*n==name).unwrap(),generated::required_args(&tool["inputSchema"])));
        }}
        for (name,args) in calls {
            let reply=request("tools/call",json!({"name":name,"arguments":args})).send().await.unwrap();assert_eq!(reply.status(),200,"{name}");
            let reply:Value=reply.json().await.unwrap();assert_eq!(reply["result"]["isError"],false,"{name}: {reply}");
            let data=&reply["result"]["structuredContent"];
            assert_eq!(*data,serde_json::from_str::<Value>(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap());
            match name {
                "get_cards"=>{assert_eq!(data["cards"][0]["card_id"],generated::BIG_ID);assert_eq!(data["missing_card_ids"],json!(["77"]));},
                "get_deck"=>{assert_eq!(data["parent_deck_id"],"1");assert_eq!(data["stored_home_card_count"],1);},
                "get_note_type"=>assert_eq!(data["templates"][0]["back"],"<script>inert()</script>{{Back}}"),
                "list_tags"=>assert_eq!(data["tags"][0]["note_count"],2),
                "find_duplicates"=>assert_eq!(data["groups"][0]["note_ids"].as_array().unwrap().len(),2),
                "check_collection"=>{assert_eq!(data["findings"],json!([]));assert!(data["next_cursor"].is_null());},
                "validate_note_type"=>{assert_eq!(data["valid"],true);assert_eq!(data["issues"],json!([]));},
                "get_capabilities"=>{
                    assert_eq!(data["granted_scopes"],json!(["collection:read"]));
                    let capabilities:std::collections::BTreeSet<_>=data["tools"].as_array().unwrap().iter()
                        .map(|t|t["name"].as_str().unwrap()).collect();
                    assert_eq!(capabilities,actual);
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
