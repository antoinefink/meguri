// SPDX-License-Identifier: MIT
//! Inert, iterative T2–T6/T11 analysis; no HTML, filters or scripts execute.
use super::*;
use std::collections::{BTreeMap,BTreeSet};
use meguri_model::{notetype::Notetype, proto::notetype::CardRequirement};

#[derive(Clone)]
struct Tag<'a> { start: usize, end: usize, key: &'a str, prefix: &'a str, marker: Option<char>, cloze: bool }
struct Parsed<'a> { tags: Vec<Tag<'a>>, open: &'static str, close: &'static str }
fn parse(text: &str) -> Result<Parsed<'_>> {
    let directive="{{=<% %>=}}";
    let trimmed=text.trim_start();
    let (open,close,mut at)=if trimmed.starts_with(directive) {
        let rest=trimmed.trim_start_matches(directive);
        ("<%","%>",text.len()-rest.len())
    } else { ("{{","}}",0) };
    let mut tags=Vec::new(); let mut stack=Vec::new();
    // Cache both token candidates: a long comment must not cause quadratic
    // rescanning at every replacement, or vice versa.
    let next_tag=|at:usize| -> Option<(usize,usize)> {
        let start=at+text[at..].find(open)?;
        let end=start+open.len()+text[start+open.len()..].find(close)?;
        Some((start,end))
    };
    let next_comment=|at:usize| -> Option<(usize,usize)> {
        let start=at+text[at..].find("<!--")?;
        Some((start,start+4+text[start+4..].find("-->")?))
    };
    let mut tag=next_tag(at); let mut comment=next_comment(at);
    loop {
        let (start,end,is_comment)=match (tag,comment) {
            (None,None)=>break,
            (Some((s,e)),None)=>(s,e,false), (None,Some((s,e)))=>(s,e,true),
            (Some((ts,te)),Some((cs,ce)))=>if cs<ts {(cs,ce,true)} else {(ts,te,false)},
        };
        if is_comment { at=end+3; } else {
            if tags.len()==8192 { return Err(too_large()); }
            let content=text[start+open.len()..end].trim_start_matches('{').trim();
            let marker=if content.len()>=2 { content.chars().next().filter(|c|matches!(c,'#'|'^'|'/')) } else { None };
            let (key,prefix,cloze)=if let Some(marker)=marker {
                let key=content[1..].trim_start();
                match marker {
                    '/' => if stack.pop()!=Some(key) { return Err(invalid()); },
                    _ => stack.push(key),
                }
                (key,"",false)
            } else {
                let mut pieces=content.rsplitn(2,':');
                let key=pieces.next().unwrap_or("");
                let prefix=pieces.next().map(|p|&content[..p.len()+1]).unwrap_or("");
                let cloze=prefix.trim_end_matches(':').split(':').any(|p|p=="cloze");
                (key,prefix,cloze)
            };
            tags.push(Tag { start,end:end+close.len(),key,prefix,marker,cloze });
            at=end+close.len();
        }
        if tag.is_some_and(|(s,_)|s<at) { tag=next_tag(at); }
        if comment.is_some_and(|(s,_)|s<at) { comment=next_comment(at); }
    }
    if !stack.is_empty() { return Err(invalid()); }
    Ok(Parsed { tags,open,close })
}
fn c_number(key: &str) -> bool {
    key.strip_prefix('c').is_some_and(|s| {
        let s=s.strip_prefix('+').unwrap_or(s);
        !s.is_empty() && s.bytes().all(|b|b.is_ascii_digit()) && s.parse::<u32>().is_ok()
    })
}
fn references<'a>(p: &'a Parsed<'a>) -> impl Iterator<Item=&'a str> {
    p.tags.iter().filter(|t|t.marker.is_none() || (t.marker!=Some('/') && !c_number(t.key))).map(|t|t.key)
}
fn special(key: &str) -> bool { ["FrontSide","Card","CardFlag","Deck","Subdeck","Tags","Type","CardID"].contains(&key) }
fn renders(p: &Parsed<'_>, names: &BTreeSet<&str>, legacy: bool) -> bool {
    let mut active=true; let mut stack=Vec::new(); let mut renders=false;
    for t in &p.tags {
        match t.marker {
            Some('#')|Some('^')=>{
                stack.push(active);
                active=active && if t.marker==Some('^') { legacy || !names.contains(t.key) } else { names.contains(t.key) };
            },
            Some('/')=>active=stack.pop().unwrap_or(false),
            None=>renders |= active && names.contains(t.key),
            _=>(),
        }
    }
    renders
}
pub(super) fn validate(nt: &Notetype) -> Result<()> {
    let mut fronts=Vec::<&str>::new();
    for template in &nt.templates {
        static CARD:std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||regex::Regex::new(r"\{\{\s*Card\s*\}\}").expect("V3 special field"));
        let card=CARD.is_match(&template.config.q_format);
        if !card && fronts.contains(&template.config.q_format.as_str()) { return Err(invalid()); }
        fronts.push(&template.config.q_format);
    }
    for t in &nt.templates {
        let q=parse(&t.config.q_format)?; let a=parse(&t.config.a_format)?;
        if references(&q).next().is_none() { return Err(invalid()); }
        for p in [&q,&a] {
            for key in references(p) {
                if !key.is_empty() && !special(key) && !nt.fields.iter().any(|f|f.name==key) { return Err(invalid()); }
            }
        }
    }
    if nt.config.kind==1 {
        let t=nt.templates.first().ok_or_else(invalid)?;
        for text in [&t.config.q_format,&t.config.a_format] {
            if !parse(text)?.tags.iter().any(|t|t.cloze) { return Err(invalid()); }
        }
    }
    Ok(())
}
pub(super) fn rewrite(text: &str, map: &BTreeMap<String,String>, front: bool, cloze: bool, first: &str) -> Result<String> {
    let p=match parse(text) { Ok(p)=>p,Err(e) if e.code=="invalid_input"=>return Ok(text.to_owned()),Err(e)=>return Err(e) };
    let mut out=String::new(); let mut at=0;
    for t in &p.tags {
        if let Some(new)=map.get(t.key) {
            out.push_str(&text[at..t.start]); out.push_str(p.open);
            if let Some(marker)=t.marker { out.push(marker); } else { out.push_str(t.prefix); }
            out.push_str(new); out.push_str(p.close); at=t.end;
        }
    }
    out.push_str(&text[at..]);
    let fallback=if cloze { !p.tags.iter().any(|t|t.cloze) } else { front && !p.tags.iter().any(|t|t.marker.is_none()) };
    if fallback { out.push_str(p.open);if cloze {out.push_str("cloze:");}out.push_str(first);out.push_str(p.close); }
    if out.len()>MAX_TEXT { return Err(too_large()); } Ok(out)
}
pub(super) fn requirements(nt: &mut Notetype) -> Result<()> {
    let mut budget=0usize;
    let all: BTreeSet<_>=nt.fields.iter().map(|f|f.name.as_str()).collect();
    let mut out=Vec::new();
    for (ord,t) in nt.templates.iter().enumerate() {
        let mut req=nt.config.reqs.get(ord).cloned().unwrap_or_else(CardRequirement::default);
        req.card_ord=ord as u32; req.kind=0; req.field_ords.clear();
        match parse(&t.config.q_format) {
            Ok(p)=>{
                budget=budget.checked_add(p.tags.len().saturating_mul(nt.fields.len()*2+1)).ok_or_else(too_large)?;
                if budget>MAX_ANALYSIS { return Err(too_large()); }
                let any=nt.fields.iter().enumerate().filter(|(_,f)|renders(&p,&BTreeSet::from([f.name.as_str()]),true)).map(|(i,_)|i as u32).collect::<Vec<_>>();
                if !any.is_empty() { req.kind=1;req.field_ords=any; }
                else if renders(&p,&all,true) {
                    let fields=nt.fields.iter().enumerate().filter(|(_,f)| {
                        let mut names=all.clone(); names.remove(f.name.as_str()); !renders(&p,&names,true)
                    }).map(|(i,_)|i as u32).collect::<Vec<_>>();
                    if !fields.is_empty() { req.kind=2;req.field_ords=fields; }
                }
            },
            Err(e) if e.code=="invalid_input"=>(),
            Err(e)=>return Err(e),
        }
        out.push(req);
    }
    nt.config.reqs=out;
    Ok(())
}

/// G3/G4/G7 pre-save count, for G9's already bounded notes with siblings.
pub(super) fn missing_cards(nt: &Notetype,fields: &str,tags: &str,existing: &BTreeSet<u16>) -> Result<usize> {
    let required=if nt.config.kind==1 {
        fields.split('\u{1f}').flat_map(cloze_ordinals).collect::<BTreeSet<_>>()
    } else {
        static EMPTY:std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||regex::Regex::new(
            r"\A(?:[\t\n\x0b\x0c\r ]|</?(?i:br|div) ?/?>)*\z").expect("E1 grammar"));
        let mut names=nt.fields.iter().zip(fields.split('\u{1f}')).filter(|(_,v)|!EMPTY.is_match(v))
            .map(|(f,_)|f.name.as_str()).collect::<BTreeSet<_>>();
        for key in ["Type","Deck","Subdeck","Card","CardFlag","CardID","Tags"] {
            if !nt.fields.iter().any(|f|f.name==key) && (key!="Tags" || !tags.trim().is_empty()) { names.insert(key); }
        }
        let mut ordinals=BTreeSet::new();
        for t in &nt.templates {
            match parse(&t.config.q_format) {
                Ok(p) if renders(&p,&names,false)=>{ordinals.insert(t.ord as u16);},
                Ok(_)=>(),Err(e) if e.code=="invalid_input"=>(),Err(e)=>return Err(e),
            }
        }
        ordinals
    };
    Ok(required.difference(existing).count())
}

// C2–C5: keep only finished cloze trees, union descendants when their parent
// closes, and discard dropped depth-11 markers. Only 500 distinct ordinals fit.
fn cloze_ordinals(text: &str) -> BTreeSet<u16> {
    let mut open=Vec::<BTreeSet<u16>>::new();let mut result=BTreeSet::new();
    let bytes=text.as_bytes();let mut at=0;
    while at<bytes.len() {
        if bytes[at..].starts_with(b"{{c") {
            let start=at+3;let mut end=start;
            while end<bytes.len() && (bytes[end].is_ascii_digit() || bytes[end]==b',') { end+=1; }
            if bytes[end..].starts_with(b"::") {
                let numbers=text[start..end].split(',').filter_map(|s|s.parse::<u16>().ok()).collect::<Vec<_>>();
                if !numbers.is_empty() {
                    if open.len()<10 { open.push(numbers.into_iter().filter(|n|*n>0).map(|n|(n-1).min(499)).collect()); }
                    at=end+2;continue;
                }
            }
        }
        if bytes[at..].starts_with(b"}}") {
            if let Some(done)=open.pop() {
                if let Some(parent)=open.last_mut() { parent.extend(done); } else { result.extend(done); }
            }
            at+=2;
        } else { at+=1; }
    }
    result
}
