// SPDX-License-Identifier: MIT
use super::*;

pub(super) struct Identity {
    pub card: i64, pub note: i64, pub deck: i64,
    pub note_type: Option<i64>, pub template: Option<(u32, String)>,
}
impl Identity {
    fn json(&self) -> Value {
        json!({"card_id":self.card.to_string(),"note_id":self.note.to_string(),"deck_id":self.deck.to_string(),
            "note_type_id":self.note_type.map(|id| id.to_string()),"template_name":self.template.as_ref().map(|(_, name)| name)})
    }
}
#[derive(Default, serde::Serialize)]
struct Counts { examined_count: usize, matched_count: usize, skipped_count: usize, unreliable_count: usize }
impl Counts {
    fn add(&mut self, status: &str) {
        self.examined_count += 1;
        match status { "matched" => self.matched_count += 1, "skipped" => self.skipped_count += 1, "unreliable" => self.unreliable_count += 1, _ => () }
    }
}
pub(super) struct Report {
    answer_source_counts: BTreeMap<String, usize>,
    check_counts: BTreeMap<String, usize>, check_exclusion_counts: BTreeMap<String, BTreeMap<String, usize>>,
    counts: Counts, reasons: BTreeMap<String, usize>, groups: BTreeMap<(String, String), (Value, Counts)>, dimensions: Vec<String>,
    excluded: bool, details: bool, example_limit: usize, limit: usize, after: usize,
    group_bytes: usize, example_bytes: usize, selected: usize, items: Vec<Value>, ids: Vec<Value>, examples: Vec<Value>, bytes: usize, full: bool,
}
impl Report {
    pub fn new(args: &Value, after: i64) -> Self {
        Self { answer_source_counts: BTreeMap::new(), check_counts: audit_checks(args).into_iter().map(|check|(check.to_owned(),0)).collect(), check_exclusion_counts: BTreeMap::new(), counts: Counts::default(), reasons: BTreeMap::new(), groups: BTreeMap::new(),
            dimensions: args["group_by"].as_str().map(|dimension| vec![dimension.to_owned()]).unwrap_or_default(),
            excluded: args["page_mode"] == "excluded", details: args["include_details"] == true,
            example_limit: args["example_limit"].as_u64().unwrap_or(5) as usize,
            limit: args["limit"].as_u64().unwrap_or(PAGE as u64) as usize, after: after as usize,
            group_bytes: 0, example_bytes: 0, selected: 0, items: vec![], ids: vec![], examples: vec![], bytes: 0, full: false }
    }
    pub fn answer_source(&mut self, source: &str) {
        *self.answer_source_counts.entry(source.to_owned()).or_default() += 1;
    }
    pub fn exclude_check(&mut self, check: &str, reason: &str) {
        *self.check_exclusion_counts.entry(check.to_owned()).or_default().entry(reason.to_owned()).or_default() += 1;
    }
    pub fn record(&mut self, identity: &Identity, status: &str, reasons: &[String], evidence: Vec<Value>, sides: Option<&[String; 3]>) -> Result<()> {
        self.counts.add(status);
        let reasons = reasons.iter().cloned().collect::<BTreeSet<_>>();
        if matches!(status, "skipped" | "unreliable") {
            for reason in &reasons { *self.reasons.entry(reason.clone()).or_default() += 1; }
            for check in self.check_counts.keys().filter(|check| matches!(check.as_str(),"answer_visible_on_front" | "answer_hidden_on_front")) {
                for reason in &reasons {
                    *self.check_exclusion_counts.entry(check.clone()).or_default().entry(reason.clone()).or_default() += 1;
                }
            }
        } else if status == "matched" {
            for reason in &reasons {
                if let Some(count) = self.check_counts.get_mut(reason) { *count += 1; }
            }
        }
        for dimension in &self.dimensions {
            let keys = match dimension.as_str() {
                "deck" => vec![identity.deck.to_string()],
                "note_type" => vec![identity.note_type.map_or("unknown".into(), |id| id.to_string())],
                "template" => vec![identity.template.as_ref().map_or("unknown".into(), |(ord, _)| format!("{}:{ord}",identity.note_type.unwrap_or(0)))],
                "reason" => reasons.iter().cloned().collect(),
                _ => return Err(invalid()),
            };
            for key in keys {
                let group_key = (dimension.clone(), key.clone());
                if !self.groups.contains_key(&group_key) && self.groups.len() >= 512 { return Err(Error::too_large((self.groups.len()+1) as u64,512,"groups")); }
                if !self.groups.contains_key(&group_key) {
                    let value = match dimension.as_str() {
                        "deck" => json!({"deck_id":identity.deck.to_string()}),
                        "note_type" => json!({"note_type_id":identity.note_type.map(|id|id.to_string())}),
                        "template" => json!({"note_type_id":identity.note_type.map(|id|id.to_string()),"template_name":identity.template.as_ref().map(|(_,name)|name)}),
                        _ => json!({"reason":key}),
                    };
                    self.group_bytes += size(&value)? + key.len() + 64;
                    if self.group_bytes > 96 * 1024 { return Err(result_size_error(self.group_bytes,96 * 1024)); }
                    self.groups.insert(group_key.clone(),(value,Counts::default()));
                }
                self.groups.get_mut(&group_key).ok_or_else(unsupported)?.1.add(status);
            }
        }
        if status == "matched" && self.examples.len() < self.example_limit
            && let Some(sides) = sides {
            let mut example = identity.json();
            example["checks"] = json!(reasons.iter().filter(|s| s.as_str() != "rendered_predicates").collect::<Vec<_>>());
            for (key, text) in ["front_text","back_text","answer_only_text"].iter().zip(sides) {
                example[*key] = json!(text.chars().take(240).collect::<String>());
                example[format!("{key}_truncated")] = json!(text.chars().count() > 240);
            }
            self.example_bytes += size(&example)? + 1;
            if self.example_bytes > 96 * 1024 { return Err(result_size_error(self.example_bytes,96 * 1024)); }
            self.examples.push(example);
        }
        let selected = if self.excluded { matches!(status,"skipped" | "unreliable") } else { status == "matched" };
        if !selected { return Ok(()); }
        let offset = self.selected;
        self.selected += 1;
        if offset < self.after || self.full { return Ok(()); }
        if self.ids.len() == self.limit { self.full = true; return Ok(()); }
        let mut item = if self.excluded || self.details { identity.json() } else { Value::Null };
        if self.excluded { item["status"] = json!(status); item["reasons"] = json!(reasons); }
        else if self.details { item["evidence"] = json!(evidence); }
        let n = if self.excluded || self.details { size(&item)? } else { 0 } + size(&json!(identity.card.to_string()))? + 2;
        // Keep rows bounded during scanning. Finish uses the completed groups,
        // examples and envelope to remove trailing rows before signing the page.
        if self.bytes + n + TOKEN_RESERVE + 4096 > MAX_RESULT_BYTES {
            if self.ids.is_empty() { return Err(result_size_error(self.bytes+n+TOKEN_RESERVE+4096,MAX_RESULT_BYTES)); }
            self.full = true; return Ok(());
        }
        self.bytes += n;
        self.ids.push(json!(identity.card.to_string()));
        if self.excluded || self.details { self.items.push(item); }
        Ok(())
    }
    pub fn finish(mut self, backend: &Backend, ctx: &Context, observation: &Observation, args: &Value) -> Result<Value> {
        if self.after > self.selected { return Err(invalid()); }
        let mut groups = vec![];
        for ((dimension, key), (mut value, counts)) in self.groups {
            value["group_by"] = json!(dimension); value["key"] = json!(key);
            value["examined_count"] = json!(counts.examined_count); value["matched_count"] = json!(counts.matched_count);
            value["skipped_count"] = json!(counts.skipped_count); value["unreliable_count"] = json!(counts.unreliable_count);
            value["reliable_count"] = json!(counts.examined_count - counts.skipped_count - counts.unreliable_count);
            groups.push(value);
        }
        let metadata_bytes = size(&json!(groups))?.max(size(&json!(self.examples))?);
        if metadata_bytes > 96 * 1024 { return Err(result_size_error(metadata_bytes,96 * 1024)); }
        let mut result = json!({"matching_count":self.counts.matched_count,"matched_count":self.counts.matched_count,
            "examined_count":self.counts.examined_count,"skipped_count":self.counts.skipped_count,
            "unreliable_count":self.counts.unreliable_count,"excluded_count":self.counts.skipped_count+self.counts.unreliable_count,
            "reliable_count":self.counts.examined_count-self.counts.skipped_count-self.counts.unreliable_count,
            "collection_revision":observation.revision,"next_cursor":null,"reason_counts":self.reasons,"examples":self.examples,
            "page_total":self.selected,"returned_count":self.ids.len(),
            "answer_source_counts":self.answer_source_counts,
            "check_counts":self.check_counts,"check_exclusion_counts":self.check_exclusion_counts,
            "page_mode":if self.excluded {"excluded"}else{"matched"},
            "matching_card_ids":[],
            "answer_basis":if args["answer_field"].is_string() {"explicit_named_field"} else if args["answer_fields"].is_object() {"template_named_fields"} else if args["answer_selector"].is_string() {"explicit_answer_selector"} else {"unique_nonempty_answer_element_or_complete_answer_only_text"},
            "answer_guidance":"Inference uses a unique nonempty .answer element, else complete answer_only text. No field fragments are inferred. For explanations or ambiguous layouts, supply answer_field, answer_fields or a unique answer_selector.",
            "rendering_basis":if audit_checks(args).contains(&"answer_hidden_on_front") {
                "bounded_inert_html_css_visible_and_hidden_text; no_browser_layout; media_not_played"
            } else { "bounded_inert_html_css_visible_text; no_browser_layout; media_not_played" }});
        if !self.dimensions.is_empty() { result["groups"] = json!(groups); }
        // Include an actual signed continuation in the envelope budget even
        // when all current rows fit: metadata may still force a shorter page.
        let original_next = self.after + self.ids.len();
        if !self.ids.is_empty() {
            result["next_cursor"] = json!(backend.page_token(ctx,"audit_cards",&observation.shape,0,observation.now * 65536 + original_next as i64)?);
        }
        // The metadata can grow after the first page row. Size its final value
        // once, then trim only the page tail; continuation resumes at that row.
        let envelope = size(&result)? + TOKEN_RESERVE + 64;
        let mut page_bytes = self.bytes;
        while envelope + page_bytes > MAX_RESULT_BYTES {
            let id = self.ids.pop().ok_or_else(||result_size_error(envelope+page_bytes,MAX_RESULT_BYTES))?;
            let item = if self.excluded || self.details { self.items.pop() } else { None };
            page_bytes = page_bytes.saturating_sub(size(&id)? + 2 + item.as_ref().map(size).transpose()?.unwrap_or(0));
        }
        if self.ids.is_empty() && self.selected > self.after { return Err(result_size_error(envelope+page_bytes,MAX_RESULT_BYTES)); }
        let next = self.after + self.ids.len();
        if next >= self.selected { result["next_cursor"] = Value::Null; }
        else if next != original_next {
            result["next_cursor"] = json!(backend.page_token(ctx,"audit_cards",&observation.shape,0,observation.now * 65536 + next as i64)?);
        }
        result["returned_count"] = json!(self.ids.len());
        if !self.excluded { result["matching_card_ids"] = json!(self.ids); }
        if self.excluded { result["exclusions"] = json!(self.items); }
        else if self.details { result["details"] = json!(self.items); }
        let actual = size(&result)? + TOKEN_RESERVE;
        if actual > MAX_RESULT_BYTES { return Err(result_size_error(actual,MAX_RESULT_BYTES)); }
        Ok(result)
    }
}
