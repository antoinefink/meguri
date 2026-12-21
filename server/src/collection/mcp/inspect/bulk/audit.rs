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

pub(in crate::collection::mcp::inspect) fn audit(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _scope = super::super::super::card_search::SearchScope::new(true);
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "audit_cards", args)?;
    let timing = super::super::super::history::Timing::read(c, observation.now)?;
    let options = Matching::new(args);
    let filters = RenderedFilters::new(args)?;
    let checks = audit_checks(args);
    let front_selector = args["front_selector"].as_str().map(Selector::parse).transpose()?;
    let p = predicate(c, args, &timing)?;
    let candidates = ids(c, &p, false)?;
    work.charge(candidates.len() * 8)?;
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
        work.charge(64)?;
        let (nid, ordinal, deck_id, flag): (i64, i64, i64, i64) = card_query.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql_error)?;
        let mut identity = Identity { card: id, note: nid, deck: deck_id, note_type: None, template: None };
        let note = match work.load(c, nid) {
            Ok(note) => note,
            Err(error) if matches!(error.code,"unsupported_collection" | "not_found") => { excluded(&mut report,&identity,"skipped","invalid_note_or_type")?; continue; }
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
        let (mut fields, media_fields) = match audit_fields(&note, nt, names, missing_names, options) {
            Ok(fields) => fields,
            Err(error) if error.code == "result_too_large" => return Err(error),
            Err(_) => { excluded(&mut report,&identity,"skipped","field_layout_mismatch")?; continue; }
        };
        if !filters.fields_match(&fields) { continue; }
        let ordinal = match u16::try_from(ordinal) {
            Ok(ordinal) => ordinal, Err(_) => { excluded(&mut report,&identity,"skipped","invalid_template_ordinal")?; continue; }
        };
        if args["answer_fields"].is_object() && explicit.is_none() {
            excluded(&mut report,&identity,"unreliable","uncovered_template_answer_field")?; continue;
        }
        let mut deck_bytes = 0;
        if let std::collections::btree_map::Entry::Vacant(entry) = deck_cache.entry(deck_id) {
            let deck: Option<Option<String>> = deck_query.query_row([deck_id], |r| r.get(0)).optional().map_err(sql_error)?;
            let name = deck.flatten().map(|name| meguri_model::deck::human_name(&name));
            deck_bytes = 64 + name.as_ref().map_or(0, String::len);
            entry.insert(name);
        }
        // Release the type borrow before charging newly retained deck data.
        let nt_id = note.mid;
        work.charge(deck_bytes)?;
        let nt = &work.types[&nt_id];
        let deck = match &deck_cache[&deck_id] {
            Some(name) => name,
            None => { excluded(&mut report,&identity,"skipped","missing_or_oversized_deck")?; continue; }
        };
        let (preview, answer_html, _parser_work, answer_fields) = match previews::audit(nt,&note.fields,&note.tags,ordinal,deck,flag,id) {
            Ok(value) => value, Err(()) => { work.charge(0)?; excluded(&mut report,&identity,"skipped","renderer_limit_or_unsupported_layout")?; continue; }
        };
        let nt = &work.types[&note.mid];
        if checks.contains(&"answer_visible_on_front") && explicit.is_none() {
            fields.extend(audit_fields(&note,nt,&answer_fields.iter().cloned().collect(),&BTreeSet::new(),options)?.0);
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = css_cache.entry(note.mid) {
            let css = Css::new(&nt.config.css)?;
            work.charge(css.work_bytes())?;
            entry.insert(css);
        }
        let front_html = preview["front"].as_str().ok_or_else(unsupported)?;
        let back_html = preview["back"].as_str().ok_or_else(unsupported)?;
        // Stored input is charged by Work::load. The renderer separately caps
        // parser/expansion operations per card; its internal copy accounting is
        // not another cumulative input charge. Count actual expanded bytes once.
        work.charge(front_html.len()+back_html.len()+answer_html.len())?;
        let css = &css_cache[&note.mid];
        let front_doc = Document::new(front_html,css)?;
        let back_doc = Document::new(back_html,css)?;
        let answer_doc = if answer_html == back_html { None } else { Some(Document::with_back_styles(&answer_html,css,&back_doc)?) };
        // Trees are released after this card, not retained across the audit.
        let transient = front_doc.work_bytes() + back_doc.work_bytes() + answer_doc.as_ref().map_or(0, Document::work_bytes);
        if transient > 16 * 1024 * 1024 { return Err(too_large()); }
        let documents = [&front_doc, &back_doc, answer_doc.as_ref().unwrap_or(&back_doc)];
        let mut uncertain = BTreeSet::new();
        if let Some(warnings) = preview["warnings"].as_array() {
            uncertain.extend(warnings.iter().filter_map(Value::as_str).filter(|s| !matches!(*s,"untrusted_html_css_requires_sandbox" | "audio_not_played")).map(str::to_owned));
        }
        for document in &documents { uncertain.extend(document.warnings.iter().cloned()); }
        if !uncertain.is_empty() { report.record(&identity,"unreliable",&uncertain.into_iter().collect::<Vec<_>>(),vec![],None)?; continue; }
        let front_text = front_doc.text(None,options)?;
        let back_text = back_doc.text(None,options)?;
        let answer_text = match &answer_doc { Some(doc) => doc.text(None,options)?, None => back_text.clone() };
        let sides = [front_text, back_text, answer_text];
        let Some(mut evidence_out) = filters.matches(&documents,&sides,&fields,details)? else { report.record(&identity,"reliable",&[],vec![],None)?; continue; };
        let front = if front_selector.is_some() { documents[0].text(front_selector.as_ref(),options)? } else { sides[0].clone() };
        let mut issues = vec![];
        let mut answer_missing = false;
        for check in &checks {
            let mut item = None;
            let found = match *check {
                "empty_front" => sides[0].is_empty() && !documents[0].media(),
                "empty_back" => sides[2].is_empty() && !documents[2].media(),
                "missing_fields" => {
                    let missing = missing_names.iter().find(|name| fields.get(*name).is_none_or(String::is_empty) && !media_fields.contains(*name));
                    if let Some(name) = missing { item = Some(evidence(check,"field",Some(name),"",None,options)); true } else { false }
                }
                "answer_visible_on_front" => {
                    let answer = explicit.and_then(|name| fields.get(name));
                    answer_missing = if explicit.is_some() { answer.is_none_or(String::is_empty) } else { sides[2].is_empty() };
                    if let Some(answer) = answer
                        && let Some(span) = options.find(&front,answer,"contains") {
                        item = Some(evidence(check,"front",explicit,&front,Some(span),options));
                    } else if explicit.is_none() {
                        if let Some(span) = options.find(&front,&sides[2],"contains") {
                            let field = answer_fields.iter().filter(|name| fields.get(*name).is_some_and(|value| value == &sides[2])).collect::<Vec<_>>();
                            let field = if field.len() == 1 { Some(field[0].as_str()) } else { None };
                            item = Some(evidence(check,"front",field,&front,Some(span),options));
                        } else {
                            for name in &answer_fields {
                                if let Some(value) = fields.get(name)
                                    && value.chars().count() >= options.minimum && options.find(&sides[2],value,"contains").is_some()
                                    && let Some(span) = options.find(&front,value,"contains") {
                                    item = Some(evidence(check,"front",Some(name),&front,Some(span),options)); break;
                                }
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
            if answer_missing { excluded(&mut report,&identity,"unreliable",if explicit.is_some() {"missing_or_empty_answer_field"} else {"missing_or_empty_answer"})?; }
            else { report.record(&identity,"reliable",&[],vec![],None)?; }
            continue;
        }
        if issues.is_empty() { issues.push("rendered_predicates".into()); }
        report.record(&identity,"matched",&issues,evidence_out,Some(&sides))?;
        work.charge(0)?;
    }
    work.charge(0)?;
    report.finish(backend,ctx,&observation,args)
}
