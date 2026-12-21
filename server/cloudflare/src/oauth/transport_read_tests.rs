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
        if revision == SUPPORTED_REVISIONS[0] {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            let encoded = format!("=?base64?{}?=", STANDARD.encode(apps::RESOURCE_URI));
            let other = format!("=?base64?{}?=", STANDARD.encode("ui://meguri/other.html"));
            let body = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":"resource-header",
                "method":"resources/read","params":{"uri":apps::RESOURCE_URI,"_meta":{
                    (wire::VERSION):revision,(wire::CLIENT_INFO):{"name":"Fixture","version":"1"},
                    (wire::CLIENT_CAPABILITIES):{}}}}))
            .unwrap();
            req.headers
                .insert("mcp-method".into(), "resources/read".into());
            for (name, accepted) in [
                (None, false),
                (Some("ui://meguri/other.html"), false),
                (Some("=?base64?invalid?="), false),
                (Some(other.as_str()), false),
                (Some(apps::RESOURCE_URI), true),
                (Some(encoded.as_str()), true),
            ] {
                req.headers.remove("mcp-name");
                if let Some(name) = name {
                    req.headers.insert("mcp-name".into(), name.into());
                }
                let response = handle(&c, &req, &body, 1000, "generated-stage").unwrap();
                assert_eq!(response.status, if accepted { 200 } else { 400 });
                let value: Value = serde_json::from_slice(&response.body).unwrap();
                if accepted {
                    assert_eq!(value["result"]["contents"][0]["text"], apps::HTML);
                    assert_eq!(value["result"]["ttlMs"], 0);
                    assert_eq!(value["result"]["cacheScope"], "private");
                } else {
                    assert_eq!(value["error"]["code"], -32020);
                }
            }
            for params in [json!({}), json!({"uri":null}), json!({"uri":42})] {
                let mut params = params;
                params["_meta"] = json!({(wire::VERSION):revision,
                    (wire::CLIENT_INFO):{"name":"Fixture","version":"1"},(wire::CLIENT_CAPABILITIES):{}});
                let body = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":"invalid-uri",
                    "method":"resources/read","params":params}))
                .unwrap();
                for name in [
                    None,
                    Some("=?base64?invalid?="),
                    Some(apps::RESOURCE_URI),
                    Some(encoded.as_str()),
                ] {
                    req.headers.remove("mcp-name");
                    if let Some(name) = name {
                        req.headers.insert("mcp-name".into(), name.into());
                    }
                    let response = handle(&c, &req, &body, 1000, "generated-stage").unwrap();
                    let malformed = name.is_none() || name == Some("=?base64?invalid?=");
                    assert_eq!(response.status, if malformed { 400 } else { 200 });
                    let value: Value = serde_json::from_slice(&response.body).unwrap();
                    assert_eq!(
                        value["error"]["code"],
                        if malformed { -32020 } else { -32602 }
                    );
                }
            }
        }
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
                } else if method == "resources/read" {
                    req.headers.insert(
                        "mcp-name".into(),
                        body["params"]["uri"]
                            .as_str()
                            .unwrap_or(apps::RESOURCE_URI)
                            .into(),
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
        let identity = if revision == SUPPORTED_REVISIONS[0] {
            invoke("server/discover", json!({}))
        } else {
            invoke(
                "initialize",
                json!({"protocolVersion":revision,"capabilities":{},"clientInfo":{"name":"Fixture","version":"1"}}),
            )
        };
        assert_eq!(
            identity["result"]["capabilities"],
            json!({"tools":{},"resources":{}})
        );
        let resources = invoke("resources/list", json!({}));
        assert_eq!(
            resources["result"]["resources"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            resources["result"]["resources"][0]["uri"],
            apps::RESOURCE_URI
        );
        let resource = invoke("resources/read", json!({"uri":apps::RESOURCE_URI}));
        assert_eq!(resource["result"]["contents"][0]["text"], apps::HTML);
        assert_eq!(
            resource["result"]["contents"][0]["mimeType"],
            apps::MIME_TYPE
        );
        let templates = invoke("resources/templates/list", json!({}));
        assert_eq!(templates["result"]["resourceTemplates"], json!([]));
        for value in [&resources, &templates, &resource] {
            if revision == SUPPORTED_REVISIONS[0] {
                assert_eq!(value["result"]["ttlMs"], 0);
                assert_eq!(value["result"]["cacheScope"], "private");
            } else {
                for key in ["ttlMs", "cacheScope"] {
                    assert!(value["result"].get(key).is_none());
                }
            }
        }
        assert_eq!(
            invoke(
                "resources/read",
                json!({"uri":"ui://meguri/card-preview-v1.html?x=1"})
            )["error"]["code"],
            -32002
        );
        for (method, args) in [
            ("resources/read", json!({})),
            ("resources/read", json!({"uri":null})),
            ("resources/read", json!({"uri":42})),
            (
                "resources/read",
                json!({"uri":apps::RESOURCE_URI,"extra":true}),
            ),
            ("resources/list", json!({"cursor":"invented"})),
            ("resources/templates/list", json!({"cursor":"invented"})),
        ] {
            assert_eq!(invoke(method, args)["error"]["code"], -32602);
        }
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
            if matches!(name, "get_cards" | "validate_notes") {
                assert_eq!(tool["_meta"]["ui"]["resourceUri"], apps::RESOURCE_URI);
            } else {
                assert!(tool["_meta"].get("ui").is_none());
            }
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
            if matches!(name, "get_cards" | "validate_notes") {
                assert_eq!(
                    result["result"]["_meta"]["ui"]["resourceUri"],
                    apps::RESOURCE_URI
                );
                let previews = value["card_previews"].as_array().unwrap();
                assert!(!previews.is_empty() && previews.len() <= 5);
                for preview in previews {
                    for key in ["front", "back", "css", "template_name"] {
                        assert!(preview[key].is_string());
                    }
                    assert!(preview["template_ordinal"].is_u64());
                    if name == "get_cards" {
                        assert_eq!(preview["card_id"], generated::BIG_ID);
                    } else {
                        assert_eq!(preview["note_index"], 0);
                    }
                }
            } else {
                assert!(result["result"]["_meta"].get("ui").is_none());
            }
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
        for (name, base) in [
            ("get_capabilities", json!({})),
            ("get_note_type", json!({"note_type_id":"10"})),
        ] {
            let descriptor = tools.iter().find(|t| t["name"] == name).unwrap();
            assert_eq!(
                descriptor["inputSchema"]["properties"]["compact"]["type"],
                "boolean"
            );
            assert_eq!(
                descriptor["securitySchemes"][0]["scopes"],
                json!(["collection:read"])
            );
            let full = invoke("tools/call", json!({"name":name,"arguments":base}));
            let mut args = base.clone();
            args["compact"] = json!(true);
            let compact = invoke("tools/call", json!({"name":name,"arguments":args}));
            assert_eq!(compact["result"]["isError"], false);
            let full = &full["result"]["structuredContent"];
            let small = &compact["result"]["structuredContent"];
            assert_eq!(
                *small,
                serde_json::from_str::<Value>(
                    compact["result"]["content"][0]["text"].as_str().unwrap()
                )
                .unwrap()
            );
            assert!(small.to_string().len() < full.to_string().len());
            if name == "get_capabilities" {
                for key in ["catalog", "limits", "modes", "granted_scopes"] {
                    assert_eq!(small[key], full[key]);
                }
                let full_tools = full["tools"].as_array().unwrap();
                let small_tools = small["tools"].as_array().unwrap();
                assert!(!full_tools.is_empty());
                assert_eq!(small_tools.len(), full_tools.len());
                for (small, full) in small_tools.iter().zip(full_tools) {
                    assert_eq!(small["name"], full["name"]);
                    assert_eq!(small["required_scopes"], full["required_scopes"]);
                    assert!(small.get("input_schema").is_none());
                }
                assert!(small["tools"].as_array().unwrap().iter().all(|t| !matches!(
                    t["name"].as_str(),
                    Some("audit_cards" | "download_notes" | "count_cards")
                )));
            } else {
                assert_eq!(small["revision"], full["revision"]);
                assert_eq!(small["templates"][0]["back"], full["templates"][0]["back"]);
                assert!(small["fields"][0].get("options").is_none());
            }
            for bad in [json!(null), json!(1), json!("true")] {
                args["compact"] = bad;
                let invalid = invoke("tools/call", json!({"name":name,"arguments":args}));
                assert_eq!(invalid["error"]["code"], -32602);
            }
        }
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
            json!(["collection:read", "collection:write"])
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
    for (method, params) in [
        ("resources/list", json!({})),
        ("resources/templates/list", json!({})),
        ("resources/read", json!({"uri":apps::RESOURCE_URI})),
    ] {
        let body =
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
                .unwrap();
        assert_eq!(
            handle(&c, &req, &body, 1000, "generated-stage")
                .unwrap()
                .status,
            401
        );
    }
}

#[test]
fn expired_resource_bearers_are_challenged_before_unknown_resource_lookup() {
    let c = super::super::tests::setup();
    super::super::tests::grant(&c, false);
    let access = super::super::tests::secret(11);
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',999,0)",
        [hash(&access, "invalid_token").unwrap()],
    )
    .unwrap();
    for revision in SUPPORTED_REVISIONS {
        for uri in [apps::RESOURCE_URI, "ui://meguri/unknown-private-resource"] {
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
            let mut params = json!({"uri":uri});
            if revision == SUPPORTED_REVISIONS[0] {
                params["_meta"] = json!({(wire::VERSION):revision,
                    (wire::CLIENT_INFO):{"name":"Fixture","version":"1"},(wire::CLIENT_CAPABILITIES):{}});
                req.headers
                    .insert("mcp-method".into(), "resources/read".into());
                req.headers.insert("mcp-name".into(), uri.into());
            }
            let body = serde_json::to_vec(
                &json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":params}),
            )
            .unwrap();
            let response = handle(&c, &req, &body, 1000, "generated-stage").unwrap();
            assert_eq!(response.status, 401);
            assert!(response.headers["www-authenticate"].contains("invalid_token"));
            assert!(!String::from_utf8_lossy(&response.body).contains(uri));
        }
    }
}
