// SPDX-License-Identifier: MIT
//! Positional card metadata and literal, namespaced field columns.
use super::*;

const METADATA: &[&str] = &[
    "card_id", "note_id", "deck_id", "current_deck_id", "note_type_id", "state",
    "type", "queue", "state_basis", "effective_queue", "due", "due_unit", "home_due",
    "home_due_unit", "interval", "interval_unit", "lapses", "stability", "difficulty", "retrievability",
    "template_ordinal",
];

pub(super) fn columns(args: &Value) -> Result<Vec<String>> {
    let mut columns = METADATA.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    if let Some(names) = args["fields"].as_array() {
        for name in names { columns.push(format!("fields.{}", name.as_str().ok_or_else(invalid)?)); }
    }
    Ok(columns)
}

pub(super) fn row(mut card: Value, args: &Value) -> Result<Value> {
    let card = card.as_object_mut().ok_or_else(unsupported)?;
    let fields = card.remove("fields").ok_or_else(unsupported)?;
    let mut values = Vec::with_capacity(METADATA.len() + args["fields"].as_array().map_or(0, Vec::len));
    for key in METADATA { values.push(card.remove(*key).ok_or_else(unsupported)?); }
    if !card.is_empty() { return Err(unsupported()); }
    if let Some(names) = args["fields"].as_array() {
        for name in names { values.push(fields[name.as_str().ok_or_else(invalid)?].clone()); }
    }
    Ok(json!(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_rejects_unexpected_metadata() {
        let args = json!({});
        let mut card = serde_json::Map::new();
        for key in METADATA { card.insert((*key).into(), Value::Null); }
        card.insert("fields".into(), json!({}));
        assert_eq!(row(Value::Object(card.clone()), &args).unwrap().as_array().unwrap().len(), METADATA.len());
        card.insert("unexpected".into(), Value::Null);
        assert_eq!(row(Value::Object(card), &args).unwrap_err().code, "unsupported_collection");
    }
}
