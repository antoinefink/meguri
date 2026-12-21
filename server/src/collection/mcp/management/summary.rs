// SPDX-License-Identifier: MIT
//! Bounded write readback with ordered evidence for every omitted entry.
use super::*;

pub(crate) const SAMPLE_IDS: usize = 5;

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all="snake_case")]
pub(crate) enum Readback {
    #[default]
    #[serde(skip)]
    Full,
    Summary,
}
pub(crate) fn schema() -> Value {
    json!({"type":"string","enum":["summary"],"description":"Optional compact counts and bounded ID samples instead of full readback. The frozen plan automatically carries this choice through apply_changes, its durable receipt and identical retries; specify it only here. Omit for the existing full response (reposition_cards automatically summarizes above 100 cards)."})
}

#[derive(Default)]
pub(crate) struct Evidence { digest: Option<String> }
impl Evidence {
    // Chain one entry at a time: never accumulate full note/card readbacks or
    // skipped-row duplicate lists merely to compute compact replay evidence.
    pub(crate) fn push(&mut self, kind: &str, value: &impl Serialize) -> Result<()> {
        self.digest=Some(tokens::shape(&("mcp-write-summary-v1",&self.digest,kind,value))?);
        Ok(())
    }
    pub(crate) fn digest(&self) -> Result<String> {
        tokens::shape(&("mcp-write-summary-v1",&self.digest))
    }
}

#[cfg(test)] mod tests;
