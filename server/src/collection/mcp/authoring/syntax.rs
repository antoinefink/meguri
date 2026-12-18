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
    // Keep authoring's parse cap and error precedence. Cloze generation never
    // reads templates; malformed standard fronts require no cards.
    if nt.config.kind!=1 {
        for t in &nt.templates {
            match parse(&t.config.q_format) {
                Ok(_)=>(),Err(e) if e.code=="invalid_input"=>(),Err(e)=>return Err(e),
            }
        }
    }
    Ok(super::super::generation::required(nt,fields,tags).difference(existing).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use meguri_model::{notetype::{NotetypeField,NotetypeTemplate},
        proto::notetype::{FieldConfig,NotetypeConfig,TemplateConfig}};

    fn fixture(kind: i32, names: &[&str], fronts: &[&str]) -> Notetype {
        let mut config=NotetypeConfig::default();config.kind=kind;
        Notetype {id:1.into(),name:"Generated syntax".into(),mtime:meguri_model::time::EpochSecs(0),
            usn:meguri_model::usn::Usn(0),config:ProtoBlob::new(config),
            fields:names.iter().enumerate().map(|(i,name)|NotetypeField {
                ord:i as u32,name:(*name).into(),config:ProtoBlob::new(FieldConfig::default()),prior_ord:None,
            }).collect(),
            templates:fronts.iter().enumerate().map(|(i,front)| {
                let mut config=TemplateConfig::default();config.q_format=(*front).into();
                // The back must remain irrelevant to missing-card analysis.
                config.a_format="{{#broken}}".into();
                NotetypeTemplate {ord:i as u32,name:format!("Generated {i}"),
                    mtime:meguri_model::time::EpochSecs(0),usn:meguri_model::usn::Usn(0),
                    config:ProtoBlob::new(config),prior_ord:None}
            }).collect()}
    }
    fn check(nt: &Notetype, fields: &str, tags: &str, expected: &[u16]) {
        let required=super::super::super::generation::required(nt,fields,tags);
        assert_eq!(required,expected.iter().copied().collect(),"{fields:?}, {tags:?}");
        for mask in 0..8 {
            let existing=[0,1,499].into_iter().enumerate().filter(|(i,_)|mask & (1<<i)!=0)
                .map(|(_,n)|n).chain([u16::MAX]).collect::<BTreeSet<_>>();
            let count=expected.iter().filter(|&&n|!existing.contains(&n)).count();
            assert_eq!(missing_cards(nt,fields,tags,&existing).unwrap(),count);
        }
    }

    #[test]
    fn generated_standard_vectors_preserve_e1_sections_specials_and_existing_ordinals() {
        let nt=fixture(0,&["A","B"],&["{{A}}","{{^A}}{{B}}{{/A}}","{{#Tags}}{{B}}{{/Tags}}",
            "<!--{{B}}-->","{{#B}}{{B}}","{{=<% %>=}}<%text:B%>","{{Deck}}","{{FrontSide}}",
            "{{#A}}literal{{/A}}","{{#B}}{{A}}{{/A}}"]);
        let empty=["","\t\n\x0b\x0c\r ","<br>","</BR />","<div> </div>\n"];
        let nonempty=["&nbsp;","\u{a0}","\u{3000}","<span></span>","<!-- -->","<br  >","<br\t>","<br/ >","<div class=\"x\">","value"];
        for (values,is_empty) in [(&empty[..],true),(&nonempty[..],false)] {
            for value in values {
                for tags in [""," generated "] {
                    let mut expected=if is_empty {vec![1,5,6]} else {vec![0,5,6]};
                    if !tags.is_empty() {expected.push(2);expected.sort_unstable();}
                    check(&nt,&format!("{value}\u{1f}answer"),tags,&expected);
                }
            }
        }
        for name in ["Type","Deck","Subdeck","Card","CardFlag","CardID","Tags","FrontSide"] {
            let front=format!("{{{{{name}}}}}");
            let nt=fixture(0,&[name],&[&front]);
            check(&nt,""," generated ",&[]);
            check(&nt,"value","",&[0]);
        }
    }

    #[test]
    fn generated_cloze_vectors_ignore_fronts_and_preserve_number_union_and_depth_cap() {
        let nt=fixture(1,&["A","B"],&["{{#broken}}"]);
        for (fields,expected) in [
            ("{{c2::a {{c4::b}}}}\u{1f}{{c1,3::list}} {{c500,501,999::once}}",vec![0,1,2,3,499]),
            ("plain\u{1f}{{c2::extra}}",vec![1]),
            ("{{c0::label}} {{c65536::overflow}} {{c1::open",vec![]),
            ("{{c2::unfinished {{c4::nested}}}\u{1f}{{c500::x}}",vec![499]),
            ("{{c0::{{c3::nested}}}} {{c65535::maximum}}",vec![2,499]),
            ("{{c1,1,0,2,65536::list}}",vec![0,1]),
        ] {check(&nt,fields,"",&expected);}
        let nested=(1..=12).map(|n|format!("{{{{c{n}::")).collect::<String>()+"value"+&"}}".repeat(12);
        check(&nt,&nested,"",&(0..10).collect::<Vec<_>>());
    }

    #[test]
    fn authoring_keeps_parse_limit_error_order_and_cloze_template_bypass() {
        let existing=BTreeSet::new();
        for (prefix,token) in [("","{{A}}"),("{{=<% %>=}}","<%A%>")] {
            let at_limit=format!("{prefix}{}",token.repeat(8192));
            let nt=fixture(0,&["A"],&[&at_limit]);
            check(&nt,"value","",&[0]);
            let over_limit=format!("{at_limit}{token}");
            let nt=fixture(0,&["A"],&[&over_limit]);
            assert_eq!(missing_cards(&nt,"value","",&existing).unwrap_err().code,"result_too_large");
            let commented=format!("{prefix}<!--{}-->{token}",token.repeat(8193));
            check(&fixture(0,&["A"],&[&commented]),"value","",&[0]);
            check(&fixture(1,&["A"],&[&over_limit]),"{{c2::x}}","",&[1]);
        }
        let over_limit="{{A}}".repeat(8193);
        check(&fixture(0,&["A"],&[&format!("{{{{/A}}}}{over_limit}")]),"value","",&[]);
        let nt=fixture(0,&["A"],&[&format!("{over_limit}{{{{/A}}}}")]);
        assert_eq!(missing_cards(&nt,"value","",&existing).unwrap_err().code,"result_too_large");
        let nt=fixture(0,&["A"],&[&"{{#A}}".repeat(8192)]);
        check(&nt,"value","",&[]);
    }
}
