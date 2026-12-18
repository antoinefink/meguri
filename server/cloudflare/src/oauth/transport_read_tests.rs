// SPDX-License-Identifier: MIT
//! Worker HTTP dispatch against a private, generated schema-18 database.
use super::*;
#[path = "../../../src/mcp_transport/mcp_read_fixture.rs"]
mod generated;
use std::os::unix::fs::OpenOptionsExt;

#[test]
fn worker_registry_and_real_read_dispatch_cover_both_revisions() {
    let c = super::super::tests::setup();
    super::super::tests::grant(&c, false);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("generated.anki2");
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    crate::collection::schema::create_blank(&path, 123, 456).unwrap();
    let db = crate::collection::schema::open(&path, true).unwrap();
    generated::populate(&db);
    c.execute("UPDATE accounts SET current=?1", [path.to_str().unwrap()])
        .unwrap();
    c.execute_batch("CREATE TABLE data_settings(id INTEGER PRIMARY KEY,token_key BLOB NOT NULL);
        CREATE TABLE stages(id TEXT PRIMARY KEY,account TEXT,generation INTEGER,epoch INTEGER,expires INTEGER,route TEXT);
        INSERT INTO stages VALUES('generated-stage','owner',1,1,60000,'/mcp');").unwrap();
    c.execute(
        "INSERT INTO data_settings VALUES(1,?1)",
        [[8u8; 32].as_slice()],
    )
    .unwrap();
    let access = super::super::tests::secret(11);
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [hash(&access, "invalid_token").unwrap()],
    )
    .unwrap();
    for revision in SUPPORTED_REVISIONS {
        let mut req = web::Request {
            method: "POST".into(),
            path: "/mcp".into(),
            query: String::new(),
            origin: super::super::tests::ORIGIN.into(),
            headers: BTreeMap::from([
                ("content-type".into(), "application/json".into()),
                ("mcp-protocol-version".into(), revision.into()),
                ("authorization".into(), format!("Bearer {access}")),
            ]),
        };
        let mut invoke = |method: &str, params: Value| {
            let mut body =
                json!({"jsonrpc":"2.0","id":"generated-read","method":method,"params":params});
            if revision == SUPPORTED_REVISIONS[0] {
                body["params"]["_meta"] = json!({(wire::VERSION):revision,
                    (wire::CLIENT_INFO):{"name":"Generated read fixture","version":"1"},(wire::CLIENT_CAPABILITIES):{}});
                req.headers.insert("mcp-method".into(), method.into());
                req.headers.remove("mcp-name");
                if method == "tools/call" {
                    req.headers.insert(
                        "mcp-name".into(),
                        body["params"]["name"].as_str().unwrap().into(),
                    );
                }
            }
            let response = handle(
                &c,
                &req,
                &serde_json::to_vec(&body).unwrap(),
                1000,
                "generated-stage",
            )
            .unwrap();
            assert_eq!(response.status, 200);
            serde_json::from_slice::<Value>(&response.body).unwrap()
        };
        let list = invoke("tools/list", json!({}));
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(
            tools
                .iter()
                .map(|t| t["name"].as_str().unwrap())
                .collect::<std::collections::BTreeSet<_>>(),
            generated::EXPECTED_TOOLS.iter().copied().collect()
        );
        if revision == SUPPORTED_REVISIONS[0] {
            assert_eq!(list["result"]["ttlMs"], 0);
            assert_eq!(list["result"]["cacheScope"], "private");
        } else {
            assert!(list["result"].get("ttlMs").is_none());
        }
        let mut calls = generated::calls();
        for tool in tools {
            assert_eq!(tool["securitySchemes"], tool["_meta"]["securitySchemes"]);
            let name = tool["name"].as_str().unwrap();
            if name.starts_with("get_") && !calls.iter().any(|(n, _)| *n == name) {
                calls.push((
                    generated::EXPECTED_TOOLS
                        .iter()
                        .copied()
                        .find(|n| *n == name)
                        .unwrap(),
                    generated::required_args(&tool["inputSchema"]),
                ));
            }
        }
        for (name, args) in calls {
            let result = invoke("tools/call", json!({"name":name,"arguments":args}));
            assert_eq!(result["result"]["isError"], false, "{name}: {result}");
            let value = &result["result"]["structuredContent"];
            assert_eq!(
                *value,
                serde_json::from_str::<Value>(
                    result["result"]["content"][0]["text"].as_str().unwrap()
                )
                .unwrap()
            );
            match name {
                "get_cards" => {
                    assert_eq!(value["cards"][0]["card_id"], generated::BIG_ID);
                    assert_eq!(value["missing_card_ids"], json!(["77"]));
                }
                "get_deck" => {
                    assert_eq!(value["parent_deck_id"], "1");
                    assert_eq!(value["stored_home_card_count"], 1);
                }
                "get_note_type" => assert_eq!(
                    value["templates"][0]["back"],
                    "<script>inert()</script>{{Back}}"
                ),
                "list_tags" => assert_eq!(value["tags"][0]["note_count"], 2),
                "get_capabilities" => {
                    assert_eq!(value["granted_scopes"], json!(["collection:read"]));
                    assert_eq!(value["modes"]["direct_attachments"], false);
                }
                _ => {}
            }
        }
        let caps = invoke(
            "tools/call",
            json!({"name":"get_capabilities","arguments":{}}),
        );
        let values = &caps["result"]["structuredContent"]["tools"];
        assert_eq!(values.as_array().unwrap().len(), tools.len());
        assert!(
            values
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["input_schema"].is_object())
        );
        assert!(
            values
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == "create_note")
                .unwrap()["input_schema"]["properties"]
                .get("files")
                .is_none()
        );
        c.execute("UPDATE cf_oauth_grants SET write_scope=1", [])
            .unwrap();
        let caps = invoke(
            "tools/call",
            json!({"name":"get_capabilities","arguments":{}}),
        );
        assert_eq!(
            caps["result"]["structuredContent"]["granted_scopes"],
            json!(["collection:read", "collection:write"])
        );
        c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
            .unwrap();
        let caps = invoke(
            "tools/call",
            json!({"name":"get_capabilities","arguments":{}}),
        );
        assert_eq!(
            caps["result"]["structuredContent"]["granted_scopes"],
            json!(["collection:read", "collection:write", "collection:manage"])
        );
        c.execute("DELETE FROM cf_oauth_management", []).unwrap();
        c.execute("UPDATE cf_oauth_grants SET write_scope=0", [])
            .unwrap();
        for args in [
            json!({"card_ids":[1]}),
            json!({"card_ids":["1","1"]}),
            json!({"card_ids":["01"]}),
            json!({"card_ids":["1"],"account":"other"}),
        ] {
            assert!(
                invoke("tools/call", json!({"name":"get_cards","arguments":args}))
                    .get("error")
                    .is_some()
            );
        }
    }
    // Reads do not mutate a collection, and ended authority cannot reenter it.
    let stamp: (i64, i64) = db
        .query_row("SELECT mod,usn FROM col", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(stamp, (0, 0));
    c.execute("UPDATE cf_oauth_grants SET revoked=1", [])
        .unwrap();
    let req = web::Request {
        method: "POST".into(),
        path: "/mcp".into(),
        query: String::new(),
        origin: super::super::tests::ORIGIN.into(),
        headers: BTreeMap::from([
            ("content-type".into(), "application/json".into()),
            ("authorization".into(), format!("Bearer {access}")),
        ]),
    };
    let result=handle(&c,&req,br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_deck","arguments":{"deck_id":"1"}}}"#,1000,"generated-stage").unwrap();
    assert_eq!(result.status, 401);
}
