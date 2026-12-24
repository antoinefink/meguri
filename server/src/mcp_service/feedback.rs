// SPDX-License-Identifier: MIT
//! `send_feedback` (M17): stores and logs an agent's words, never the collection.
use super::*;
use crate::{config::LogLevel, mcp_transport::{Caller, activity, inputs::{FEEDBACK_CHARS, SendFeedback}}, storage::feedback};
use std::io::Write;

const TURN_WAIT: Duration = Duration::from_secs(2);

fn record(caller: &Caller, category: &str, tool: Option<&str>, stored: bool, message: &str) -> String {
    format!("mcp_feedback {caller} category={category} tool={} stored={stored} message={}",
        tool.unwrap_or("none"), activity::log_text(message, FEEDBACK_CHARS))
}
impl McpService {
    pub(super) async fn send_feedback(&self, authority: oauth::Authority, input: SendFeedback) -> Result<()> {
        let level = self.service.config.log_level;
        let entry = feedback::Entry {
            account: authority.account_id().into(), client: authority.client_id().into(),
            category: input.category(), message: activity::printable(&input.message, true), tool: input.tool,
        };
        let caller = Caller::new(authority.client_id(), authority.grant_id());
        let (category, tool, message) = (entry.category, entry.tool.clone(), entry.message.clone());
        // Writers take turns before using one of the shared metadata slots, so a
        // looping agent cannot crowd out sign-in or sync. The wait is short
        // because each waiter also holds an MCP admission slot. Neither the MCP
        // queue nor the publication barrier is involved, so feedback about a
        // busy collection still gets through.
        let result = match tokio::time::timeout(TURN_WAIT, self.feedback.lock()).await {
            Ok(_turn) => self.service.metadata.files(move |root|
                feedback::insert(&feedback::path(root), &entry, || check_oauth(root, &authority, false))).await,
            Err(_) => Err(Error::new("busy")),
        };
        let refused = result.as_ref().is_err_and(|e| matches!(e.code, "invalid_token" | "insufficient_scope"));
        if level != LogLevel::Off && !refused {
            let _ = writeln!(std::io::stderr().lock(), "{}", record(&caller, category, tool.as_deref(), result.is_ok(), &message));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_is_one_line_with_the_agent_text_quoted() {
        let caller = Caller { client:"generated".into(), connection:"0000000a".into() };
        assert_eq!(record(&caller, "bug", Some("get_cards"), true, "Two\nlines \"quoted\""),
            r#"mcp_feedback connection=0000000a client="generated" category=bug tool=get_cards stored=true message="Two lines \"quoted\"""#);
        assert_eq!(record(&caller, "other", None, false, "x"), r#"mcp_feedback connection=0000000a client="generated" category=other tool=none stored=false message="x""#);
    }
}
