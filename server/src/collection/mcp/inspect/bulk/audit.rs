// SPDX-License-Identifier: MIT
use super::*;
use matching::{Matching, evidence};
use rendered::RenderedFilters;
use report::{Identity, Report};
use visible::{Css, Document, Selector};

struct CachedNames {
    key: (i64, i64), names: BTreeSet<String>, missing_names: BTreeSet<String>,
}

fn audit_fields(note: &read::StoredNote, nt: &Notetype, names: &BTreeSet<String>, missing_names: &BTreeSet<String>, options: Matching) -> Result<(BTreeMap<String, String>, BTreeSet<String>)> {
    let raw = note.fields.split('\u{1f}').collect::<Vec<_>>();
    if raw.len() != nt.fields.len() { return Err(unsupported()); }
    let mut fields = BTreeMap::new();
    let mut media = BTreeSet::new();
    for (field, value) in nt.fields.iter().zip(raw).filter(|(field, _)| names.contains(&field.name)) {
        let text = options.field(value);
        if text.is_empty() && missing_names.contains(&field.name) && visible::field_has_media(value)? {
            media.insert(field.name.clone());
        }
        fields.insert(field.name.clone(), text);
    }
    Ok((fields, media))
}
fn excluded(report: &mut Report, identity: &Identity, status: &str, reason: &str) -> Result<()> {
    report.record(identity, status, &[reason.to_owned()], vec![], None)
}

pub(crate) fn audit(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _clock = ScanClock::new();
    let _scope = super::super::super::card_search::SearchScope::streaming();
    limits::set_audit_progress(0);
    let mut examined = 0;
    audit_inner(backend, c, ctx, args, &mut examined)
        .map_err(|error| error.with_mcp_progress(examined))
}

fn audit_inner(backend: &Backend, c: &Connection, ctx: &Context, args: &Value, examined: &mut u64) -> Result<Value> {
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "audit_cards", args)?;
    let timing = super::super::super::history::Timing::read(c, observation.now)?;
    let options = Matching::new(args);
    let answer_options = Matching::answer(args);
    let checks = audit_checks(args);
    let front_selector = args["front_selector"].as_str().map(Selector::parse).transpose()?;
    let answer_selector = args["answer_selector"].as_str().map(Selector::parse).transpose()?;
    let inferred_selector = Selector::parse(".answer")?;
    let exposure = checks.iter().any(|check| matches!(*check, "answer_visible_on_front" | "answer_hidden_on_front"));
    let p = predicate(c, args, &timing)?;
    let candidates = ids(c, &p, false)?;
    work.charge(candidates.len() * 8 + filter_work(args))?;
    let filters = RenderedFilters::new(args)?;
    let mut css_cache = BTreeMap::<i64, Css>::new();
    let mut report = Report::new(args, observation.after);
    let details = args["include_details"] == true;
    let filter_names = filters.fields();
    let requested_missing: Option<BTreeSet<String>> = args["missing_fields"].as_array()
        .map(|names| names.iter().filter_map(Value::as_str).map(str::to_owned).collect());
    let mut name_cache: Option<CachedNames> = None;
    let mut deck_cache = BTreeMap::new();
    let mut card_query = c.prepare("SELECT nid,ord,CASE WHEN odid!=0 THEN odid ELSE did END,flags&7 FROM cards WHERE id=?1").map_err(sql_error)?;
    let mut deck_query = c.prepare("SELECT CASE WHEN octet_length(name)<=4096 THEN name END FROM decks WHERE id=?1").map_err(sql_error)?;
    for id in candidates {
        work.check()?;
        (|| -> Result<()> {
            let (nid, ordinal, deck_id, flag): (i64, i64, i64, i64) = card_query.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql_error)?;
            let mut identity = Identity { card: id, note: nid, deck: deck_id, note_type: None, template: None };
            let note = match work.load(c, nid) {
                Ok(note) => note,
                Err(error) if matches!(error.code,"unsupported_collection" | "not_found") => { excluded(&mut report,&identity,"skipped","invalid_note_or_type")?; return Ok(()); }
                Err(error) => return Err(error),
            };
            identity.note_type = Some(note.mid);
            let nt = &work.types[&note.mid];
            let template = if nt.config.kind == 1 { nt.templates.first() } else { nt.templates.iter().find(|t| i64::from(t.ord) == ordinal) };
            identity.template = template.map(|t| (t.ord,t.name.clone()));
            let explicit = args["answer_field"].as_str().or_else(|| identity.template.as_ref().and_then(|(_,name)| args["answer_fields"][name].as_str()));
            // Reuse the current layout without retaining one copy of all field
            // names for every (possibly invalid) ordinal in a large collection.
            if name_cache.as_ref().is_none_or(|cached| cached.key != (note.mid, ordinal)) {
                let missing_names = if checks.contains(&"missing_fields") {
                    requested_missing.clone().unwrap_or_else(|| nt.fields.iter().map(|f| f.name.clone()).collect())
                } else { BTreeSet::new() };
                let mut names = filter_names.clone();
                if let Some(name) = explicit { names.insert(name.to_owned()); }
                names.extend(missing_names.iter().cloned());
                name_cache = Some(CachedNames { key: (note.mid, ordinal), names, missing_names });
            }
            let CachedNames { names, missing_names, .. } = name_cache.as_ref().ok_or_else(unsupported)?;
            let (fields, media_fields) = match audit_fields(&note, nt, names, missing_names, options) {
                Ok(fields) => fields,
                Err(error) if error.code == "result_too_large" => return Err(error),
                Err(_) => { excluded(&mut report,&identity,"skipped","field_layout_mismatch")?; return Ok(()); }
            };
            if !filters.fields_match(&fields) { return Ok(()); }
            let ordinal = match u16::try_from(ordinal) {
                Ok(ordinal) => ordinal, Err(_) => { excluded(&mut report,&identity,"skipped","invalid_template_ordinal")?; return Ok(()); }
            };
            if args["answer_fields"].is_object() && explicit.is_none() {
                excluded(&mut report,&identity,"unreliable","uncovered_template_answer_field")?; return Ok(());
            }
            let mut deck_bytes = 0;
            if let std::collections::btree_map::Entry::Vacant(entry) = deck_cache.entry(deck_id) {
                let deck: Option<Option<String>> = deck_query.query_row([deck_id], |r| r.get(0)).optional().map_err(sql_error)?;
                let name = deck.flatten().map(|name| meguri_model::deck::human_name(&name));
                deck_bytes = 128 + name.as_ref().map_or(0, |name|name.len()*2);
                entry.insert(name);
            }
            // Release the type borrow before charging newly retained deck data.
            let nt_id = note.mid;
            work.charge(deck_bytes)?;
            let nt = &work.types[&nt_id];
            let deck = match &deck_cache[&deck_id] {
                Some(name) => name,
                None => { excluded(&mut report,&identity,"skipped","missing_or_oversized_deck")?; return Ok(()); }
            };
            let (preview, answer_html, _parser_work, _answer_fields) = match previews::audit(nt,&note.fields,&note.tags,ordinal,deck,flag,id) {
                Ok(value) => value, Err(()) => { work.charge(0)?; excluded(&mut report,&identity,"skipped","renderer_limit_or_unsupported_layout")?; return Ok(()); }
            };
            let nt = &work.types[&note.mid];
            if let std::collections::btree_map::Entry::Vacant(entry) = css_cache.entry(note.mid) {
                let css = Css::new(&nt.config.css)?;
                work.charge(css.work_bytes()+128)?;
                entry.insert(css);
            }
            let front_html = preview["front"].as_str().ok_or_else(unsupported)?;
            let back_html = preview["back"].as_str().ok_or_else(unsupported)?;
            // Per-card expansion and DOM scratch were reserved before note load.
            // Renderer parser/expansion limits remain independent for every card.
            work.check()?;
            let css = &css_cache[&note.mid];
            let front_doc = Document::new(front_html,css)?;
            let back_doc = Document::new(back_html,css)?;
            let answer_doc = if answer_html == back_html { None } else { Some(Document::with_back_styles(&answer_html,css,&back_doc)?) };
            // Trees are released after this card, not retained across the audit.
            let transient = front_doc.work_bytes() + back_doc.work_bytes() + answer_doc.as_ref().map_or(0, Document::work_bytes);
            if transient > 16 * 1024 * 1024 { return Err(Error::too_large(transient as u64, 16 * 1024 * 1024, "working_set_bytes")); }
            let documents = [&front_doc, &back_doc, answer_doc.as_ref().unwrap_or(&back_doc)];
            let mut uncertain = BTreeSet::new();
            if let Some(warnings) = preview["warnings"].as_array() {
                uncertain.extend(warnings.iter().filter_map(Value::as_str).filter(|s| !matches!(*s,"untrusted_html_css_requires_sandbox" | "audio_not_played")).map(str::to_owned));
            }
            for document in &documents { uncertain.extend(document.warnings.iter().cloned()); }
            if !uncertain.is_empty() { report.record(&identity,"unreliable",&uncertain.into_iter().collect::<Vec<_>>(),vec![],None)?; return Ok(()); }
            let front_text = front_doc.text(None,options)?;
            let back_text = back_doc.text(None,options)?;
            let answer_text = match &answer_doc { Some(doc) => doc.text(None,options)?, None => back_text.clone() };
            let sides = [front_text, back_text, answer_text];
            let Some(mut evidence_out) = filters.matches(&documents,&sides,&fields,details)? else { report.record(&identity,"reliable",&[],vec![],None)?; return Ok(()); };
            let front = if checks.contains(&"answer_visible_on_front") && front_selector.is_some() { documents[0].text(front_selector.as_ref(),options)? } else { sides[0].clone() };
            let hidden = if checks.contains(&"answer_hidden_on_front") { front_doc.hidden_text(front_selector.as_ref(),options)? } else { vec![] };
            let (answer, answer_source, answer_reason) = if !exposure {
                (String::new(), "unused", None)
            } else if let Some(name) = explicit {
                let text = fields.get(name).cloned().unwrap_or_default();
                let reason = text.is_empty().then_some("missing_or_empty_answer_field");
                (text, if args["answer_field"].is_string() { "explicit_named_field" } else { "template_named_fields" }, reason)
            } else if let Some(selector) = &answer_selector {
                let (count, text) = documents[2].answer_selection(selector,false,options)?;
                let reason = if count > 1 { Some("ambiguous_answer_selector") }
                    else if count == 0 || text.is_empty() { Some("missing_or_empty_answer_selector") } else { None };
                (text, "explicit_answer_selector", reason)
            } else {
                let (count, text) = documents[2].answer_selection(&inferred_selector,true,options)?;
                if count == 1 { (text, "inferred_answer_element", None) }
                else { (sides[2].clone(), "complete_answer_only_text", sides[2].is_empty().then_some("missing_or_empty_answer")) }
            };
            if exposure { report.answer_source(answer_source); }
            let mut issues = vec![];
            for check in &checks {
                let mut item = None;
                let found = match *check {
                    "empty_front" => sides[0].is_empty() && !documents[0].media(),
                    "empty_back" => sides[2].is_empty() && !documents[2].media(),
                    "missing_fields" => {
                        let missing = missing_names.iter().find(|name| fields.get(*name).is_none_or(String::is_empty) && !media_fields.contains(*name));
                        if let Some(name) = missing { item = Some(evidence(check,"field",Some(name),"",None,options)); true } else { false }
                    }
                    "answer_visible_on_front" | "answer_hidden_on_front" => {
                        if let Some(reason) = answer_reason {
                            if details { evidence_out.push(json!({"check":check,"status":"excluded","reason":reason,"answer_source":answer_source})); }
                        } else {
                            let source = if *check == "answer_hidden_on_front" { "front_hidden" } else { "front" };
                            let texts = if *check == "answer_hidden_on_front" { hidden.as_slice() } else { std::slice::from_ref(&front) };
                            for text in texts {
                                if let Some(span) = answer_options.find(text,&answer,"contains") {
                                    let mut value = evidence(check,source,explicit,text,Some(span),answer_options);
                                    value["answer_source"] = json!(answer_source);
                                    if let Some(selector) = args["answer_selector"].as_str() { value["answer_selector"] = json!(selector); }
                                    item = Some(value);
                                    break;
                                }
                            }
                        }
                        item.is_some()
                    }
                    _ => false,
                };
                if found {
                    issues.push((*check).to_owned());
                    if details { evidence_out.push(item.unwrap_or_else(|| evidence(check,if *check == "empty_front" {"front"} else {"answer_only"},None,"",None,options))); }
                }
            }
            if !checks.is_empty() && issues.is_empty() {
                if let Some(reason) = answer_reason { excluded(&mut report,&identity,"unreliable",reason)?; }
                else { report.record(&identity,"reliable",&[],vec![],None)?; }
                return Ok(());
            }
            if let Some(reason) = answer_reason {
                for check in &checks {
                    if matches!(*check,"answer_visible_on_front" | "answer_hidden_on_front") { report.exclude_check(check,reason); }
                }
            }
            if issues.is_empty() { issues.push("rendered_predicates".into()); }
            report.record(&identity,"matched",&issues,evidence_out,Some(&sides))?;
            Ok(())
        })()?;
        *examined += 1;
        limits::set_audit_progress(*examined);
        work.check()?;
    }
    work.charge(0)?;
    let value = report.finish(backend,ctx,&observation,args)?;
    work.check()?;
    Ok(value)
}
