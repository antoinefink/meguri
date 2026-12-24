// SPDX-License-Identifier: MIT
//! `send_feedback` through the real grant checks and store (M17).
use super::*;
use transport::Backend as _;

fn feedback(arguments: serde_json::Value) -> transport::ToolCall {
    transport::inputs::parse("send_feedback",arguments.as_object().unwrap().clone()).unwrap()
}
#[tokio::test]
async fn a_read_grant_stores_feedback_while_the_collection_is_busy_and_an_ended_grant_cannot() {
    let f=Fixture::new(false).await;
    let bridge=McpService::new(f.service.clone());
    let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
    let before=f.snapshot();
    let gate=f.service.mcp_publication_barrier(&authority).await.unwrap();
    let held=gate.enter().await;
    let secret="A".repeat(43);
    let output=tokio::time::timeout(Duration::from_secs(60),bridge.dispatch(authority.clone(),feedback(json!({"message":format!("Line one\n\u{1b}[2J {secret}"),"category":"missing","tool":"get_deck"})))).await.expect("feedback waited for the collection")
        .unwrap_or_else(|_|panic!("feedback refused"));
    assert_eq!(serde_json::to_value(output).unwrap(),json!({"status":"recorded"}));
    drop(held);
    let turn=bridge.feedback.lock().await;
    assert!(matches!(bridge.dispatch(authority.clone(),feedback(json!({"message":"queued"}))).await,
        Err(transport::DispatchFailure::Tool(transport::ToolFailure::Busy))));
    drop(turn);
    let path=storage::feedback::path(&f.service.metadata.owner());
    let rows=|| -> Vec<(String,String,String,Option<String>,String)> {
        let db=rusqlite::Connection::open(&path).unwrap();
        let mut q=db.prepare("SELECT account,client,category,tool,message FROM mcp_feedback ORDER BY id").unwrap();
        q.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().map(|r|r.unwrap()).collect()
    };
    let expected=vec![(authority.account_id().to_owned(),"https://chatgpt.com/oauth/client.json".to_owned(),
        "missing".to_owned(),Some("get_deck".to_owned()),"Line one\n [2J [redacted]".to_owned())];
    assert_eq!(rows(),expected);
    assert_eq!(f.snapshot(),before);
    f.service.metadata.run(|c|{c.execute("UPDATE oauth_grants SET revoked=1",[])?;Ok(())}).await.unwrap();
    assert!(matches!(bridge.dispatch(authority,feedback(json!({"message":"late"}))).await,Err(transport::DispatchFailure::Challenge(_))));
    assert_eq!(rows(),expected);
}

/// Runs this test again in a child process whose stderr is the server log.
#[tokio::test]
async fn feedback_is_logged_once_unless_logging_is_off_or_the_grant_has_ended() {
    const CHILD:&str="MEGURI_MCP_FEEDBACK_CHILD";
    let Ok(level)=std::env::var(CHILD) else {
        for level in ["off","info","debug"] {
            let output=std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact",concat!(module_path!(),"::feedback_is_logged_once_unless_logging_is_off_or_the_grant_has_ended").split_once("::").unwrap().1,"--nocapture"])
                .env(CHILD,level).output().unwrap();
            let stderr=String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(),"{stderr}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            let lines:Vec<_>=stderr.lines().filter(|l|l.contains("mcp_feedback")||l.contains("generated words")).collect();
            if level=="off" {assert!(lines.is_empty(),"{stderr}");continue;}
            assert_eq!(lines.len(),1,"{stderr}");
            assert!(lines[0].starts_with("mcp_feedback connection="));
            assert!(lines[0].ends_with(r#" client="https://chatgpt.com/oauth/client.json" category=other tool=none stored=true message="generated words""#),"{}",lines[0]);
        }
        return;
    };
    let f=Fixture::at(false,crate::config::LogLevel::parse(&level).unwrap()).await;
    let bridge=McpService::new(f.service.clone());
    let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
    assert!(bridge.dispatch(authority.clone(),feedback(json!({"message":"generated\nwords"}))).await.is_ok());
    f.service.metadata.run(|c|{c.execute("UPDATE oauth_grants SET revoked=1",[])?;Ok(())}).await.unwrap();
    assert!(bridge.dispatch(authority,feedback(json!({"message":"late generated words"}))).await.is_err());
}
