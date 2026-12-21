// SPDX-License-Identifier: MIT
//! Shared note rows for object, positional and projected-file output. Only one
//! bounded response and one record are retained; text pages measure JSON escapes.
use super::*;

pub(super) fn note_values(note: &read::StoredNote, nt: &Notetype, args: &Value) -> Result<Vec<Value>> {
    let raw = note.fields.split('\u{1f}').collect::<Vec<_>>();
    if raw.len() != nt.fields.len() {
        return Err(unsupported());
    }
    let mut values = vec![json!(note.id.to_string()), json!(note.mid.to_string())];
    if let Some(names) = args["fields"].as_array() {
        for name in names {
            let name = name.as_str().ok_or_else(invalid)?;
            values.push(match nt.fields.iter().position(|f| f.name == name) {
                Some(i) => json!(if args["include_html"] == true { raw[i].to_owned() } else { plain_text(raw[i]) }),
                None => Value::Null,
            });
        }
    }
    Ok(values)
}

pub(super) fn note_object(values: Vec<Value>, args: &Value) -> Result<Value> {
    let mut values = values.into_iter();
    let note_id = values.next().ok_or_else(unsupported)?;
    let note_type_id = values.next().ok_or_else(unsupported)?;
    let mut fields = serde_json::Map::new();
    if let Some(names) = args["fields"].as_array() {
        for (name, value) in names.iter().zip(values) {
            fields.insert(name.as_str().ok_or_else(invalid)?.into(), value);
        }
    }
    let row = json!({"note_id": note_id, "note_type_id": note_type_id, "fields": fields});
    let bytes=size(&row)?;
    if bytes>MAX_RECORD_BYTES {return Err(result_size_error(bytes,MAX_RECORD_BYTES));}
    Ok(row)
}

fn columns(args: &Value, table: bool) -> Result<Vec<String>> {
    let mut columns = vec!["note_id".into(), "note_type_id".into()];
    if let Some(names) = args["fields"].as_array() {
        for name in names {
            let name = name.as_str().ok_or_else(invalid)?;
            columns.push(if table { format!("fields.{name}") } else { name.to_owned() });
        }
    }
    Ok(columns)
}

fn file_header(args: &Value, format: &str) -> Result<String> {
    Ok(if format == "csv" { csv_row(&columns(args, false)?) } else { String::new() })
}

fn file_record(values: Vec<Value>, args: &Value, format: &str) -> Result<String> {
    // Preserve the established projected-download record bound for both files
    // and text pages, independent of the outer response's escaping overhead.
    let row = note_object(values, args)?;
    if format == "csv" {
        let mut cells = vec![row["note_id"].as_str().ok_or_else(unsupported)?.to_owned(),
            row["note_type_id"].as_str().ok_or_else(unsupported)?.to_owned()];
        for name in args["fields"].as_array().ok_or_else(invalid)? {
            cells.push(row["fields"][name.as_str().ok_or_else(invalid)?].as_str().unwrap_or("").to_owned());
        }
        Ok(csv_row(&cells))
    } else {
        let mut line = serde_json::to_string(&row).map_err(|_| unsupported())?;
        line.push('\n');
        Ok(line)
    }
}

struct PageOutput {
    value: Value,
    format: String,
    count: usize,
    bytes: usize,
}

impl PageOutput {
    fn new(args: &Value, observation: &Observation) -> Result<Self> {
        let format = args["output"].as_str().unwrap_or("").to_owned();
        let mut value = json!({"matching_count": ROWS, "collection_revision": observation.revision,
            "next_cursor": null});
        match format.as_str() {
            "" => value["notes"] = json!([]),
            "table" => {
                value["columns"] = json!(columns(args, true)?);
                value["rows"] = json!([]);
            }
            "csv" | "jsonl" => {
                if !args["fields"].is_array() { return Err(invalid()); }
                value["data"] = json!(if observation.after == 0 { file_header(args, &format)? } else { String::new() });
            }
            _ => return Err(invalid()),
        }
        if !format.is_empty() {
            value["format"] = json!(format);
            value["row_count"] = json!(0);
        }
        // Include columns/header and the entire empty envelope. Reserve the
        // signed continuation and decimal counter growth before admitting rows.
        let bytes = if format.is_empty() { TOKEN_RESERVE + 4096 } else { size(&value)? + TOKEN_RESERVE + 32 };
        if bytes > MAX_RESULT_BYTES { return Err(result_size_error(MAX_RESULT_BYTES + 1, MAX_RESULT_BYTES)); }
        Ok(Self { value, format, count: 0, bytes })
    }

    fn push(&mut self, values: Vec<Value>, args: &Value) -> Result<bool> {
        let text = matches!(self.format.as_str(), "csv" | "jsonl");
        let row = match self.format.as_str() {
            "" => note_object(values, args)?,
            "table" => {
                let row = json!(values);
                let bytes=size(&row)?;
                if bytes>MAX_RECORD_BYTES {return Err(result_size_error(bytes,MAX_RECORD_BYTES));}
                row
            }
            _ => json!(file_record(values, args, &self.format)?),
        };
        let extra = if text {
            // Appending strings shares the two outer JSON quotes, but every
            // quote, backslash, newline and control byte must still be escaped.
            size(&row)?.checked_sub(2).ok_or_else(unsupported)?
        } else {
            size(&row)? + usize::from(self.format.is_empty() || self.count != 0)
        };
        if self.bytes + extra > MAX_RESULT_BYTES {
            if self.count == 0 { return Err(result_size_error(self.bytes + extra, MAX_RESULT_BYTES)); }
            return Ok(false);
        }
        if text {
            let Value::String(data) = &mut self.value["data"] else { return Err(unsupported()); };
            data.push_str(row.as_str().ok_or_else(unsupported)?);
        } else {
            let key = if self.format == "table" { "rows" } else { "notes" };
            self.value[key].as_array_mut().ok_or_else(unsupported)?.push(row);
        }
        self.count += 1;
        self.bytes += extra;
        Ok(true)
    }

    fn finish(mut self, backend: &Backend, ctx: &Context, observation: &Observation, total: usize, more: bool) -> Result<Value> {
        self.value["matching_count"] = json!(total);
        if !self.format.is_empty() { self.value["row_count"] = json!(self.count); }
        if more {
            self.value["next_cursor"] = json!(backend.page_token(ctx, "search_notes", &observation.shape, 0,
                observation.now * 65536 + observation.after + self.count as i64)?);
        }
        Backend::result_json(&self.value)?;
        Ok(self.value)
    }
}

pub(super) fn search(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _clock = ScanClock::new();
    let _scope = super::super::super::card_search::SearchScope::streaming();
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "search_notes", args)?;
    let timing = super::super::super::history::Timing::read(c, observation.now)?;
    let p = predicate(c, args, &timing)?;
    let mut candidates = ids(c, &p, true)?;
    work.charge(candidates.len() * 8 + filter_work(args))?;
    let filters = Filters::new(args)?;
    if args["order"] == "newest_first" { candidates.reverse(); }
    let mut total = 0;
    let mut out = PageOutput::new(args, &observation)?;
    let mut more = false;
    let limit = args["limit"].as_u64().unwrap_or(PAGE as u64) as usize;
    for id in candidates {
        let note = work.load(c, id)?;
        let nt = &work.types[&note.mid];
        if !filters.note_matches(&note, nt)? { continue; }
        let offset = total;
        total += 1;
        if offset < observation.after as usize { continue; }
        if out.count == limit || more { more = true; continue; }
        if !out.push(note_values(&note, nt, args)?, args)? { more = true; }
    }
    if observation.after as usize > total { return Err(invalid()); }
    let value = out.finish(backend, ctx, &observation, total, more)?;
    work.check()?;
    Ok(value)
}

pub(super) fn download(backend: &Backend, c: &Connection, ctx: &Context, args: &Value, writer: &mut impl Write) -> Result<(usize, String)> {
    let _clock = ScanClock::new();
    let _scope = super::super::super::card_search::SearchScope::streaming();
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "download_notes", args)?;
    let timing = super::super::super::history::Timing::read(c, observation.now)?;
    let p = predicate(c, args, &timing)?;
    let mut candidates = ids(c, &p, true)?;
    work.charge(candidates.len() * 8 + filter_work(args))?;
    let filters = Filters::new(args)?;
    if args["order"] == "newest_first" { candidates.reverse(); }
    let format = args["format"].as_str().ok_or_else(invalid)?;
    let mut bytes = 0;
    let mut count = 0;
    write_file(writer, &file_header(args, format)?, &mut bytes)?;
    for id in candidates {
        let note = work.load(c, id)?;
        let nt = &work.types[&note.mid];
        if !filters.note_matches(&note, nt)? { continue; }
        write_file(writer, &file_record(note_values(&note, nt, args)?, args, format)?, &mut bytes)?;
        count += 1;
    }
    work.check()?;
    Ok((count, observation.revision))
}

#[cfg(test)]
mod tests;
