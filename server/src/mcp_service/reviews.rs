// SPDX-License-Identifier: MIT
//! `submit_reviews` (M18): the authority, publication and receipts of one call.
use super::*;
use crate::{collection::mcp::study::{recovery, submit}, mcp_transport::inputs::SubmitReviews};

impl McpService {
    pub(super) async fn submit_reviews(&self, authority: oauth::Authority, input: SubmitReviews) -> Result<serde_json::Value> {
        let submission = input.checked().ok_or(Error::new("invalid_input"))?;
        // An interrupted call may have left an intent. Its repeat must learn
        // the outcome instead of being refused by it.
        let settle = |root: &DataRoot, original: &oauth::Authority| recovery::settle(root, original.account_id(), original.data_epoch());
        self.execute_prepared(authority, true, false, None, settle, move |_, path, a| {
            let root = &a.held.root;
            let generation = recovery::generation(root, a.original.account_id(), a.original.data_epoch())?;
            submit::run(path, &root.state().join("study.sqlite"), &generation, a, &submission, Runtime.now_millis()?)
        }).await
    }
}
