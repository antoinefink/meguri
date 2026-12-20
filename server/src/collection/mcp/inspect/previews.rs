// SPDX-License-Identifier: MIT
//! Compact, best-effort template expansion shared by native and Worker reads.
//! HTML/CSS stay untrusted strings: no DOM, script, media or network runtime is
//! involved. The displaying client must allowlist DOM and sandbox styling.
use super::*;
use meguri_model::notetype::Notetype;
use std::collections::BTreeSet;
use std::sync::LazyLock;

const MAX_PREVIEWS:usize=5;
const MAX_INPUT:usize=64*1024;
const MAX_SIDE:usize=16*1024;
const MAX_CSS:usize=16*1024;
const MAX_OUTPUT:usize=96*1024;
pub(super) const MAX_WORK:usize=1024*1024;
const MAX_TOKENS:usize=2048;
const MAX_DEPTH:usize=64;
type Attempt<T>=std::result::Result<T,()>;

#[derive(Default)]
struct Budget {used:usize}
impl Budget {
    fn charge(&mut self,n:usize)->Attempt<()> {
        let used=self.used.checked_add(n).ok_or(())?;
        if used>MAX_WORK {return Err(());}
        self.used=used;Ok(())
    }
    fn append(&mut self,out:&mut String,text:&str)->Attempt<()> {
        // Check before allocating, including repeated fields and FrontSide.
        self.charge(text.len()+1)?;
        if text.len()>MAX_SIDE.saturating_sub(out.len()) {return Err(());}
        out.push_str(text);Ok(())
    }
    fn copy(&mut self,text:&str)->Attempt<String> {
        let mut out=String::new();self.append(&mut out,text)?;Ok(out)
    }
    fn escape(&mut self,text:&str)->Attempt<String> {
        self.charge(text.len())?;
        let mut out=String::new();
        for ch in text.chars() {
            let mut buf=[0;4];
            self.append(&mut out,match ch {
                '&'=>"&amp;",'<'=>"&lt;",'>'=>"&gt;",'\"'=>"&quot;",'\''=>"&#39;",
                _=>ch.encode_utf8(&mut buf),
            })?;
        }
        Ok(out)
    }
}
#[derive(Default)]
struct Warnings {
    codes:Vec<&'static str>,
    cloze_found:bool,
    fields:Option<BTreeSet<String>>,
}
impl Warnings {
    fn add(&mut self,code:&'static str) {
        if !self.codes.contains(&code) {self.codes.push(code);}
    }
}

#[derive(Default)]
pub(super) struct Batch {
    attempted:usize, work:Budget, output:usize, items:Vec<Value>, incomplete:bool,
    pending:Vec<Prepared>,
}
impl Batch {
    fn slot(&mut self)->bool {
        if self.attempted==MAX_PREVIEWS {self.incomplete=true;false}
        else {self.attempted+=1;true}
    }
    fn keep(&mut self,preview:Attempt<Value>) {
        if let Ok(value)=preview {
            if let Ok(bytes)=size(&value) {
                let extra=bytes+usize::from(!self.items.is_empty());
                if extra<=MAX_OUTPUT.saturating_sub(self.output+2) {
                    self.output+=extra;self.items.push(value);return;
                }
            }
        }
        self.incomplete=true;
    }
    pub(super) fn stored(&mut self,c:&Connection,card:&Value,note:&read::StoredNote,nt:&Notetype,flag:i64,css:Option<&str>) {
        if !self.slot() {return;}
        // Reuse dependencies qualified by the ordinary read. Only bounded
        // copies are retained; expansion waits until every SQL read is done.
        let preview=(|| {
            let id=arg_id(card,"card_id").map_err(|_|())?;
            let ordinal=u16::try_from(card["template_ordinal"].as_u64().ok_or(())?).map_err(|_|())?;
            let input=Input {nt,fields:&note.fields,tags:&note.tags,ordinal,deck:"(Deck)",flag,card_id:id,css};
            let mut prepared=Prepared::new(input,&mut self.work)?;
            if prepared.needs_deck() {
                let deck_id=arg_id(card,"home_deck_id").map_err(|_|())?;
                // One optional name lookup; never materialize an oversized
                // name or decode an unrelated deck configuration.
                let name:Option<Option<String>>=c.query_row("SELECT CASE WHEN octet_length(name)<=?2 THEN name END FROM decks WHERE rowid=?1 AND id=?1",
                    params![deck_id,MAX_SIDE as i64],|r|r.get(0)).optional().map_err(|_|())?;
                if let Some(name)=name {
                    let name=name.ok_or(())?;self.work.charge(name.len()*2)?;
                    let deck=meguri_model::deck::human_name(&name);
                    if prepared.input_bytes-prepared.deck.len()+deck.len()>MAX_INPUT {return Err(());}
                    prepared.input_bytes=prepared.input_bytes-prepared.deck.len()+deck.len();
                    prepared.deck=deck;
                }
            }
            Ok(prepared)
        })();
        self.queue(preview);
    }
    pub(super) fn draft(&mut self,nt:&Notetype,fields:&str,tags:&str,index:usize,ordinal:u16) {
        if !self.slot() {return;}
        let preview=(|| {
            // Use the normalized proposal and canonical tags already validated
            // by the caller. No IDs, positions or database objects are created.
            let input=Input {nt,fields,tags,ordinal,deck:"(Deck)",flag:0,card_id:0,css:None};
            let mut prepared=Prepared::new(input,&mut self.work)?;
            prepared.note_index=Some(index);Ok(prepared)
        })();
        self.queue(preview);
    }
    fn queue(&mut self,preview:Attempt<Prepared>) {
        match preview {Ok(prepared)=>self.pending.push(prepared),Err(())=>self.incomplete=true}
    }
    pub(super) fn finish(mut self,mut result:Value)->Value {
        for prepared in std::mem::take(&mut self.pending) {
            let preview=render(&prepared,&mut self.work);
            self.keep(preview);
        }
        // Calculate fit after the ordinary result is complete. JSON escaping,
        // envelope keys and omission markers count toward the existing limit.
        loop {
            result["card_previews"]=json!(self.items);
            if self.incomplete {result["card_previews_incomplete"]=json!(true);}
            if size(&result).is_ok_and(|n|n<=MAX_RESULT_BYTES) {return result;}
            self.incomplete=true;
            if self.items.pop().is_none() {break;}
        }
        result.as_object_mut().expect("read result object").remove("card_previews");
        result["card_previews_incomplete"]=json!(true);
        if !size(&result).is_ok_and(|n|n<=MAX_RESULT_BYTES) {
            result.as_object_mut().expect("read result object").remove("card_previews_incomplete");
        }
        result
    }
}

struct Input<'a> {
    nt:&'a Notetype,fields:&'a str,tags:&'a str,ordinal:u16,deck:&'a str,
    flag:i64,card_id:i64,css:Option<&'a str>,
}
struct Prepared {
    names:Vec<String>,fields:String,tags:String,type_name:String,template_name:String,
    question:String,answer:String,css:String,ordinal:u16,deck:String,flag:i64,card_id:i64,
    note_index:Option<usize>,input_bytes:usize,
}
impl Prepared {
fn new(input:Input<'_>,work:&mut Budget)->Attempt<Self> {
    let Input {nt,fields,tags,ordinal,deck,flag,card_id,css}=input;
    let template=if nt.config.kind==1 {nt.templates.first()} else {nt.templates.iter().find(|t|t.ord==u32::from(ordinal))}.ok_or(())?;
    if !matches!(nt.config.kind,0|1) {return Err(());}
    let css=css.unwrap_or(&nt.config.css);
    if css.len()>MAX_CSS {return Err(());}
    let input_bytes=fields.len()+tags.len()+nt.name.len()+template.name.len()+deck.len()
        +template.config.q_format.len()+template.config.a_format.len()+css.len()
        +nt.fields.iter().map(|f|f.name.len()).sum::<usize>();
    if input_bytes>MAX_INPUT {return Err(());}
    work.charge(input_bytes)?;
    Ok(Self {names:nt.fields.iter().map(|f|f.name.clone()).collect(),fields:fields.into(),tags:tags.into(),
        type_name:nt.name.clone(),template_name:template.name.clone(),question:template.config.q_format.clone(),
        answer:template.config.a_format.clone(),css:css.into(),ordinal,deck:deck.into(),flag,card_id,
        note_index:None,input_bytes})
}
fn needs_deck(&self)->bool {
    // Prepared text is already bounded. Conservatively check names here;
    // template tokenization waits until all required SQL reads finish.
    ["Deck","Subdeck"].into_iter().any(|key|!self.names.iter().any(|name|name==key)
        && (self.question.contains(key) || self.answer.contains(key)))
}
}
fn render(input:&Prepared,work:&mut Budget)->Attempt<Value> {
    render_outputs(input,work,false,None).map(|(value,_)|value)
}
fn render_outputs(input:&Prepared,work:&mut Budget,answer_only:bool,inferred:Option<&mut Vec<String>>)->Attempt<(Value,Option<String>)> {
    work.charge(input.input_bytes)?;
    let Prepared {names,fields,tags,type_name,template_name,question,answer,css,ordinal,deck,flag,card_id,note_index,..}=input;
    let ordinal=*ordinal;
    let values=fields.split('\u{1f}').collect::<Vec<_>>();
    if values.len()!=names.len() {return Err(());}
    let mut map=names.iter().zip(values).map(|(name,v)|(name.clone(),v.to_owned())).collect::<BTreeMap<_,_>>();
    let tags=tags.split([' ','\u{3000}']).filter(|t|!t.is_empty()).collect::<Vec<_>>().join(" ");
    for (key,value) in [("Tags",tags),("Type",type_name.clone()),("Deck",deck.clone()),
        ("Subdeck",deck.rsplit("::").next().unwrap_or(deck).into()),("Card",template_name.clone()),
        ("CardFlag",format!("flag{flag}")),("CardID",card_id.to_string())] {
        // Names and tags are metadata, not authored field HTML.
        if !map.contains_key(key) {map.insert(key.into(),work.escape(&value)?);}
    }
    map.entry(format!("c{}",u32::from(ordinal)+1)).or_insert_with(||"1".into());
    let mut warnings=Warnings {fields:inferred.as_ref().map(|_|BTreeSet::new()),..Warnings::default()};
    let front=side(question,&map,ordinal,false,"",work,&mut warnings)?;
    let question_fields=warnings.fields.as_mut().map(std::mem::take).unwrap_or_default();
    let back=side(answer,&map,ordinal,true,&front,work,&mut warnings)?;
    if let Some(inferred)=inferred {
        // Keep only authored fields actually substituted on the answer side.
        // Disable collection before the existing FrontSide-free projection.
        let answer_fields=warnings.fields.take().unwrap_or_default();
        *inferred=names.iter().filter(|name|answer_fields.contains(*name) && !question_fields.contains(*name)).cloned().collect();
    }
    let without_echo=if answer_only {Some(side(answer,&map,ordinal,true,"",work,&mut warnings)?)} else {None};
    // Presence belongs to the whole rendered preview, not each cloze filter.
    if warnings.cloze_found {warnings.codes.retain(|code|*code!="missing_cloze_for_ordinal");}
    // Resources, script and CSS are data only. This is intentionally not an
    // HTML sanitizer: the MCP App owns its inert DOM allowlist and style sandbox.
    warnings.add("untrusted_html_css_requires_sandbox");
    if front.contains("[sound:") || back.contains("[sound:") {warnings.add("audio_not_played");}
    if front.contains("\\(") || front.contains("\\[") || back.contains("\\(") || back.contains("\\[") {
        warnings.add("math_not_typeset");
    }
    let mut value=json!({"front":front,"back":back,"css":css,"template_name":template_name,"template_ordinal":ordinal});
    if let Some(index)=note_index {value["note_index"]=json!(index);}
    else {value["card_id"]=json!(card_id.to_string());}
    if !warnings.codes.is_empty() {value["warnings"]=json!(warnings.codes);}
    Ok((value,without_echo))
}

/// Bulk auditing shares the exact inert expansion, with an independent per-card
/// budget and aggregate work charged by its caller. FrontSide is suppressed only
/// for the answer-only projection, never by deleting substrings after rendering.
#[cfg(meguri_native_server)]
pub(super) fn audit(
    nt: &Notetype,
    fields: &str,
    tags: &str,
    ordinal: u16,
    deck: &str,
    flag: i64,
    card_id: i64,
) -> Attempt<(Value, String, usize, Vec<String>)> {
    let mut budget = Budget::default();
    let prepared = Prepared::new(Input {
        nt, fields, tags, ordinal, deck, flag, card_id, css: Some(""),
    }, &mut budget)?;
    let mut answer_fields = Vec::new();
    let (value, without_echo) = render_outputs(&prepared, &mut budget, true, Some(&mut answer_fields))?;
    Ok((value, without_echo.ok_or(())?, budget.used, answer_fields))
}

#[derive(Clone,Copy)]
enum Token<'a> {Literal(&'a str),Tag(&'a str)}
fn tokens<'a>(text:&'a str,work:&mut Budget)->Attempt<Vec<Token<'a>>> {
    work.charge(text.len())?;
    let trimmed=text.trim_start();
    let (text,open,close)=if trimmed.starts_with("{{=<% %>=}}") {
        (trimmed.trim_start_matches("{{=<% %>=}}"),"<%","%>")
    } else {(text,"{{","}}")};
    let last_tag=text.rfind(close);let last_comment=text.rfind("-->");
    let bytes=text.as_bytes();let mut at=0;let mut literal=0;let mut out=Vec::new();
    // Scan bytes once. Qualifying with the last close avoids rescanning an
    // unterminated suffix for every possible opener. Only ASCII offsets slice.
    while at<bytes.len() {
        let comment=bytes[at..].starts_with(b"<!--") && last_comment.is_some_and(|end|at+4<=end);
        let tag=bytes[at..].starts_with(open.as_bytes()) && last_tag.is_some_and(|end|at+open.len()<=end);
        if !comment && !tag {at+=1;continue;}
        if out.len()>=MAX_TOKENS {return Err(());}
        if literal<at {out.push(Token::Literal(&text[literal..at]));}
        let len=if comment {4} else {open.len()};let closer=if comment {"-->"} else {close};
        let end=at+len+text[at+len..].find(closer).ok_or(())?;
        let next=end+closer.len();
        if comment {out.push(Token::Literal(&text[at..next]));}
        else {out.push(Token::Tag(text[at+len..end].trim_start_matches('{').trim()));}
        at=next;literal=at;
    }
    if literal<text.len() {out.push(Token::Literal(&text[literal..]));}
    if out.len()>MAX_TOKENS {return Err(());}
    Ok(out)
}
fn section(tag:&str)->Option<(u8,&str)> {
    (tag.len()>=2 && matches!(tag.as_bytes()[0],b'#'|b'^'|b'/'))
        .then(||(tag.as_bytes()[0],tag[1..].trim_start()))
}
fn empty(text:&str)->bool {
    static EMPTY:LazyLock<regex::Regex>=LazyLock::new(||regex::Regex::new(r"\A(?:[\t\n\x0b\x0c\r ]|</?(?i:br|div) ?/?>)*\z").expect("field emptiness"));
    EMPTY.is_match(text)
}
fn side(text:&str,map:&BTreeMap<String,String>,ordinal:u16,answer:bool,front:&str,work:&mut Budget,warnings:&mut Warnings)->Attempt<String> {
    let tokens=tokens(text,work)?;
    let mut structure=Vec::new();
    for &token in &tokens {
        if let Token::Tag(tag)=token {
            if let Some((marker,key))=section(tag) {
                if marker==b'/' {
                    if structure.pop()!=Some(key) {warnings.add("malformed_template");return Ok(String::new());}
                } else {
                    if structure.len()==MAX_DEPTH {return Err(());}
                    structure.push(key);
                }
            }
        }
    }
    if !structure.is_empty() {warnings.add("malformed_template");return Ok(String::new());}
    let mut parents=Vec::new();let mut active=true;let mut out=String::new();
    for token in tokens {
        match token {
            Token::Literal(text) if active=>work.append(&mut out,text)?,
            Token::Tag(tag)=>if let Some((marker,key))=section(tag) {
                if marker==b'/' {active=parents.pop().unwrap_or(false);}
                else {
                    parents.push(active);
                    let present=if active {
                        if let Some(value)=map.get(key) {work.charge(value.len())?;!empty(value)}
                        else {
                            let number=key.strip_prefix('c').and_then(|n|n.strip_prefix('+').or(Some(n)))
                                .is_some_and(|n|!n.is_empty() && n.bytes().all(|b|b.is_ascii_digit()) && n.parse::<u32>().is_ok());
                            if !number {warnings.add("unknown_conditional");}
                            false
                        }
                    } else {false};
                    active=active && (present==(marker==b'#'));
                }
            } else if active {
                let value=replacement(tag,map,ordinal,answer,front,work,warnings)?;
                work.append(&mut out,&value)?;
            },
            _=>(),
        }
    }
    Ok(out)
}
fn replacement(tag:&str,map:&BTreeMap<String,String>,ordinal:u16,answer:bool,front:&str,work:&mut Budget,warnings:&mut Warnings)->Attempt<String> {
    let mut pieces=tag.rsplit(':');let key=pieces.next().unwrap_or("");
    if key=="FrontSide" {return work.copy(front);}
    if key.is_empty() && tag.contains(':') {return Ok(String::new());}
    let Some(value)=map.get(key) else {warnings.add("unknown_field");return Ok(String::new());};
    if let Some(fields)=warnings.fields.as_mut() {
        // Token/input caps bound retained names; charge before any allocation.
        work.charge(key.len()+1)?;
        if !fields.contains(key) {fields.insert(key.to_owned());}
    }
    let mut value=work.copy(value)?;
    // Type-in is a static preview: no answer input or comparison runtime.
    if tag.split(':').next()==Some("type") && tag.contains(':') {
        return static_type(&value,tag.strip_prefix("type:cloze:")==Some(key),ordinal,answer,work,warnings);
    }
    for filter in pieces {
        work.charge(value.len()+filter.len())?;
        value=match filter {
            ""=>value,
            "text"=>plain(&value,work)?,
            "cloze"=>cloze(&value,ordinal,answer,work,warnings)?,
            "furigana"|"kana"|"kanji"=>ruby(&value,filter,work)?,
            "hint"=>{
                if value.trim().is_empty() {continue;}
                warnings.add("hint_shown");
                let mut out=String::new();work.append(&mut out,"<span class=\"hint\">")?;
                work.append(&mut out,&value)?;work.append(&mut out,"</span>")?;out
            },
            "type-nc"|"type-cloze"=>{
                static_type(&value,filter=="type-cloze",ordinal,answer,work,warnings)?
            },
            name if name.starts_with("tts ")=>{warnings.add("tts_not_played");value},
            _=>{warnings.add("unsupported_filter");break;},
        };
    }
    Ok(value)
}
fn static_type(text:&str,cloze_type:bool,ordinal:u16,answer:bool,work:&mut Budget,warnings:&mut Warnings)->Attempt<String> {
    warnings.add("type_answer_static");
    if !answer {return work.copy("<span class=\"type-answer\">[...]</span>");}
    if cloze_type {
        let extracted=cloze_expansion(text,ordinal,true,true,work,warnings)?;
        plain(&extracted,work)
    } else {plain(text,work)}
}
fn plain(text:&str,work:&mut Budget)->Attempt<String> {
    static MARKUP:LazyLock<regex::Regex>=LazyLock::new(||regex::Regex::new(r"(?is)<!--.*?-->|<style\b[^>]*>.*?</style>|<script\b[^>]*>.*?</script>|<[^>]*>").expect("preview text filter"));
    static ENTITY:LazyLock<regex::Regex>=LazyLock::new(||regex::Regex::new(r"&[^&;]*;").expect("preview entities"));
    work.charge(text.len())?;
    let stripped=MARKUP.replace_all(text,"");
    let mut out=String::new();let mut at=0;
    // This result is HTML data. Preserve valid entities even when a bare '&'
    // elsewhere prevents whole-string decoding, and keep decoded '<' inert.
    for entity in ENTITY.find_iter(&stripped) {
        let prefix=work.escape(&stripped[at..entity.start()].replace('\u{a0}'," "))?;
        work.append(&mut out,&prefix)?;
        let decoded=htmlescape::decode_html(entity.as_str()).unwrap_or_else(|_|entity.as_str().into());
        let encoded=work.escape(&decoded.replace('\u{a0}'," "))?;
        work.append(&mut out,&encoded)?;at=entity.end();
    }
    let tail=work.escape(&stripped[at..].replace('\u{a0}'," "))?;
    work.append(&mut out,&tail)?;Ok(out)
}
fn ruby(text:&str,filter:&str,work:&mut Budget)->Attempt<String> {
    static RUBY:LazyLock<regex::Regex>=LazyLock::new(||regex::Regex::new(r" ?([^ >]+?)\[([^\n]+?)\]").expect("ruby groups"));
    work.charge(text.len())?;
    let text=text.replace("&nbsp;"," ");let mut out=String::new();let mut at=0;
    for group in RUBY.captures_iter(&text) {
        let whole=group.get(0).ok_or(())?;
        work.append(&mut out,&text[at..whole.start()])?;
        if group[2].starts_with("sound:") {work.append(&mut out,whole.as_str())?;}
        else {match filter {
            "kana"=>work.append(&mut out,&group[2])?,
            "kanji"=>work.append(&mut out,&group[1])?,
            _=>{
                work.append(&mut out,"<ruby><rb>")?;work.append(&mut out,&group[1])?;
                work.append(&mut out,"</rb><rt>")?;work.append(&mut out,&group[2])?;
                work.append(&mut out,"</rt></ruby>")?;
            },
        }}
        at=whole.end();
    }
    work.append(&mut out,&text[at..])?;Ok(out)
}

struct Cloze {active:bool,has_active:bool,content:String,hint:Option<String>,in_hint_for_current_run:bool,entries:Vec<String>}
fn cloze(text:&str,ordinal:u16,answer:bool,work:&mut Budget,warnings:&mut Warnings)->Attempt<String> {
    cloze_expansion(text,ordinal,answer,false,work,warnings)
}
fn has_image_occlusion(text:&str,work:&mut Budget)->Attempt<bool> {
    work.charge(text.len())?;
    let bytes=text.as_bytes();let mut at=0;
    while at<bytes.len() {
        if bytes[at..].starts_with(b"<!--") {
            at=text[at+4..].find("-->").map_or(text.len(),|n|at+4+n+3);
        } else if bytes[at..].starts_with(b"image-occlusion:") {return Ok(true);}
        else {at+=1;}
    }
    Ok(false)
}
fn cloze_expansion(text:&str,ordinal:u16,answer:bool,typing:bool,work:&mut Budget,warnings:&mut Warnings)->Attempt<String> {
    work.charge(text.len())?;
    let image_occlusion=has_image_occlusion(text,work)?;
    let mut frames:Vec<Cloze>=Vec::new();let mut out=String::new();let mut found=false;
    let mut entries=Vec::new();
    let bytes=text.as_bytes();let mut at=0;let mut literal=0;
    while at<bytes.len() {
        // Authored comments are inert, including cloze syntax and IO markers.
        if bytes[at..].starts_with(b"<!--") {
            let end=text[at+4..].find("-->").map_or(text.len(),|n|at+4+n+3);
            if !image_occlusion {
                cloze_text(&text[literal..at],&mut frames,&mut out,work)?;
                if let Some(frame)=frames.last_mut() {
                    let target=if frame.in_hint_for_current_run {frame.hint.as_mut().expect("current run hint")} else {&mut frame.content};
                    work.append(target,&text[at..end])?;
                }
                else {work.append(&mut out,&text[at..end])?;}
            }
            at=end;literal=end;continue;
        }
        let mut opening=None;
        if bytes[at..].starts_with(b"{{c") {
            let mut end=at+3;
            while end<bytes.len() && (bytes[end].is_ascii_digit() || bytes[end]==b',') {end+=1;}
            if bytes[end..].starts_with(b"::") {
                let numbers=text[at+3..end].split(',').filter_map(|n|n.parse::<u16>().ok()).collect::<Vec<_>>();
                if !numbers.is_empty() {
                    let active=numbers.iter().any(|&n|u32::from(n)==u32::from(ordinal)+1);
                    opening=Some((end+2,active));
                }
            }
        }
        let closing=bytes[at..].starts_with(b"}}");
        if opening.is_none() && !closing {at+=1;continue;}
        if !image_occlusion {cloze_text(&text[literal..at],&mut frames,&mut out,work)?;}
        if let Some((end,active))=opening {
            if frames.len()==10 {return Err(());}
            // A child ends the parent's text run; comments do not.
            if let Some(parent)=frames.last_mut() {parent.in_hint_for_current_run=false;}
            frames.push(Cloze {active,has_active:active,content:String::new(),hint:None,in_hint_for_current_run:false,entries:Vec::new()});at=end;
        } else {
            if let Some(mut frame)=frames.pop() {
                let mut value=String::new();
                // IO needs only matched, closed ordinal presence. Its fallback
                // never uses expanded spans or extracted type-answer entries.
                if typing && !image_occlusion {
                    if frame.active {frame.entries.insert(0,work.copy(&frame.content)?);}
                    value=frame.content;
                } else if !image_occlusion {
                work.append(&mut value,if frame.active {"<span class=\"cloze\">"} else {"<span class=\"cloze-inactive\">"})?;
                if frame.active && !answer {
                    work.append(&mut value,"[")?;work.append(&mut value,frame.hint.as_deref().unwrap_or("..."))?;work.append(&mut value,"]")?;
                } else {work.append(&mut value,&frame.content)?;}
                work.append(&mut value,"</span>")?;
                }
                if let Some(parent)=frames.last_mut() {
                    parent.has_active|=frame.has_active;
                    if !image_occlusion {work.append(&mut parent.content,&value)?;parent.entries.extend(frame.entries);}
                } else {
                    found|=frame.has_active;
                    if !image_occlusion {
                        if typing {entries.extend(frame.entries);} else {work.append(&mut out,&value)?;}
                    }
                }
            } else if !image_occlusion {work.append(&mut out,"}}")?;}
            at+=2;
        }
        literal=at;
    }
    if !image_occlusion {cloze_text(&text[literal..],&mut frames,&mut out,work)?;}
    if !frames.is_empty() {warnings.add("unclosed_cloze");}
    warnings.cloze_found|=found;
    if !found {warnings.add("missing_cloze_for_ordinal");out.clear();}
    if image_occlusion {
        warnings.add("image_occlusion_not_rendered");
        return if typing {Ok(String::new())} else {plain(text,work)};
    }
    if typing {
        out.clear();
        if entries.iter().all(|entry|Some(entry)==entries.first()) {entries.truncate(1);}
        for (index,entry) in entries.into_iter().enumerate() {
            if index>0 {work.append(&mut out,", ")?;}
            work.append(&mut out,&entry)?;
        }
    }
    Ok(out)
}
fn cloze_text(text:&str,frames:&mut [Cloze],out:&mut String,work:&mut Budget)->Attempt<()> {
    if let Some(frame)=frames.last_mut() {
        if frame.in_hint_for_current_run {work.append(frame.hint.as_mut().expect("current run hint"),text)?;}
        else if let Some((body,hint))=text.split_once("::") {
            work.append(&mut frame.content,body)?;frame.hint=Some(work.copy(hint)?);
            frame.in_hint_for_current_run=true;
        } else {work.append(&mut frame.content,text)?;}
    } else {work.append(out,text)?;}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_budget_is_cumulative_and_charged_before_repeated_expansion() {
        let mut budget=Budget::default();budget.charge(1).unwrap();
        assert!(budget.charge(MAX_WORK).is_err());assert!(budget.charge(usize::MAX).is_err());
        budget.charge(MAX_WORK-1).unwrap();assert_eq!(budget.used,MAX_WORK);
        let mut budget=Budget::default();let mut out=String::new();
        budget.append(&mut out,&"x".repeat(MAX_SIDE)).unwrap();
        let before=out.clone();assert!(budget.append(&mut out,"x").is_err());assert_eq!(out,before);
        let mut budget=Budget::default();budget.charge(MAX_WORK).unwrap();
        assert!(budget.append(&mut String::new(),"small").is_err());
        assert!(budget.copy("small").is_err());
        let map=BTreeMap::from([("F".into(),"x".repeat(1024))]);
        assert!(side(&"{{F}}".repeat(17),&map,0,false,"",&mut Budget::default(),&mut Warnings::default()).is_err());
        assert!(side(&"{{FrontSide}}".repeat(17),&map,0,true,&"x".repeat(1024),&mut Budget::default(),&mut Warnings::default()).is_err());
        // Even a small result cannot cause unbounded repeated emptiness work.
        let conditionals="{{#F}}{{/F}}".repeat(600);
        assert!(side(&conditionals,&map,0,false,"",&mut Budget::default(),&mut Warnings::default()).is_ok());
        let map=BTreeMap::from([("F".into(),"x".repeat(2048))]);
        assert!(side(&conditionals,&map,0,false,"",&mut Budget::default(),&mut Warnings::default()).is_err());
    }

    #[test]
    fn missing_cards_emit_an_empty_preview_array_within_the_result_cap() {
        let ordinary=json!({"cards":[],"missing_card_ids":["1","2"]});
        let mut expected=ordinary.clone();expected["card_previews"]=json!([]);
        assert_eq!(Batch::default().finish(ordinary),expected);
        // Empty previews still obey the same fitting protections as rendered ones.
        let mut full=json!({"cards":[],"opaque":""});
        let overhead=size(&full).unwrap();full["opaque"]=json!("x".repeat(MAX_RESULT_BYTES-overhead));
        assert_eq!(Batch::default().finish(full.clone()),full);
    }

    #[test]
    fn serialized_preview_and_envelope_caps_preserve_ordinary_results() {
        let mut batch=Batch::default();
        for _ in 0..5 {
            // JSON escaping counts independently of the raw string lengths.
            batch.keep(Ok(json!({"front":"\0".repeat(MAX_SIDE),"back":"","css":""})));
        }
        assert!(batch.output<=MAX_OUTPUT);assert!(batch.incomplete);
        let ordinary=json!({"cards":[{"card_id":"1","opaque":"x".repeat(MAX_RESULT_BYTES-100)}]});
        let cards=ordinary["cards"].clone();
        let result=batch.finish(ordinary);
        assert_eq!(result["cards"],cards);assert_eq!(result["card_previews_incomplete"],true);
        assert_eq!(result["card_previews"],json!([]));assert!(size(&result).unwrap()<=MAX_RESULT_BYTES);
        // No room even for an omission flag: preserve the valid result exactly.
        let mut ordinary=json!({"opaque":""});
        let overhead=size(&ordinary).unwrap();ordinary["opaque"]=json!("x".repeat(MAX_RESULT_BYTES-overhead));
        let mut batch=Batch::default();batch.incomplete=true;
        assert_eq!(batch.finish(ordinary.clone()),ordinary);
    }

    #[test]
    fn token_scanning_limits_depth_and_unterminated_suffixes_without_recursion() {
        let map=BTreeMap::from([("F".into(),"value".into())]);
        for suffix in ["{{".repeat(8000),"<!--".repeat(4000)] {
            let source=format!("{{{{F}}}}{suffix}");
            let result=side(&source,&map,0,false,"",&mut Budget::default(),&mut Warnings::default()).unwrap();
            assert_eq!(result,format!("value{suffix}"));
        }
        let mut warnings=Warnings::default();
        let malformed="{{#F}}".repeat(MAX_DEPTH)+&"{{/wrong}}".repeat(MAX_DEPTH);
        assert_eq!(side(&malformed,&map,0,false,"",&mut Budget::default(),&mut warnings).unwrap(),"");
        assert!(warnings.codes.contains(&"malformed_template"));
        let nested="{{#F}}".repeat(MAX_DEPTH+1)+&"{{/F}}".repeat(MAX_DEPTH+1);
        assert!(side(&nested,&map,0,false,"",&mut Budget::default(),&mut Warnings::default()).is_err());
    }

    #[test]
    fn preview_warnings_cover_unsupported_and_incomplete_cloze_content() {
        for (text,ordinal,warning) in [
            ("{{c1::image-occlusion:opaque}}",0,"image_occlusion_not_rendered"),
            ("{{c1::open",0,"unclosed_cloze"),
            ("{{c2::other}}",0,"missing_cloze_for_ordinal"),
        ] {
            let mut warnings=Warnings::default();
            cloze(text,ordinal,false,&mut Budget::default(),&mut warnings).unwrap();
            assert!(warnings.codes.contains(&warning));
        }
        let map=BTreeMap::from([("F".into(),"<b>visible</b>".into())]);
        let mut warnings=Warnings::default();
        let rendered=side("{{text:unsupported:F}}|{{unsupported:text:F}}",&map,0,false,"",&mut Budget::default(),&mut warnings).unwrap();
        assert_eq!(rendered,"<b>visible</b>|visible");
        assert_eq!(warnings.codes,vec!["unsupported_filter"]);
        assert_eq!(plain("&lt;script&gt;visible&lt;/script&gt;",&mut Budget::default()).unwrap(),"&lt;script&gt;visible&lt;/script&gt;");
    }

    #[test]
    fn image_occlusion_presence_is_checked_across_rendered_filters_and_sides() {
        let mut input=Prepared {
            names:vec!["Occlusion".into(),"Image".into(),"Header".into(),"Extra".into()],
            fields:String::new(),tags:String::new(),type_name:"Generated IO".into(),template_name:"Mask".into(),
            question:"{{cloze:Header}}<div>{{Image}}</div>{{cloze:Occlusion}}{{cloze:Extra}}<!--{{cloze:Missing}}-->".into(),
            answer:"{{FrontSide}}<hr>{{cloze:Header}}{{cloze:Occlusion}}{{cloze:Extra}}".into(),
            css:String::new(),ordinal:0,deck:"Generated".into(),flag:0,card_id:1,note_index:None,input_bytes:1024,
        };
        for (occlusion,header,missing,image_warning) in [
            ("{{c1::image-occlusion:rect:left=.1:top=.2:width=.3:height=.4}}","",false,true),
            ("{{c2::image-occlusion:rect:left=.1:top=.2:width=.3:height=.4}}","",true,true),
            ("<!--{{c1::image-occlusion:rect:left=.1}}-->","",true,false),
            ("","{{c1::ordinary header}}",false,false),
        ] {
            input.fields=format!("{occlusion}\u{1f}<img src=\"generated.png\">\u{1f}{header}\u{1f}{{{{c2::other}}}}");
            let preview=render(&input,&mut Budget::default()).unwrap();
            let warnings=preview["warnings"].as_array().unwrap();
            assert_eq!(warnings.contains(&json!("missing_cloze_for_ordinal")),missing);
            assert_eq!(warnings.contains(&json!("image_occlusion_not_rendered")),image_warning);
            assert!(!warnings.contains(&json!("unknown_field")));
            assert!(preview["front"].as_str().unwrap().contains("<!--{{cloze:Missing}}-->"));
        }
        // A match on the back qualifies the whole preview too.
        input.fields="\u{1f}<img src=\"generated.png\">\u{1f}{{c1::back only}}\u{1f}".into();
        input.question="{{cloze:Occlusion}}".into();input.answer="{{cloze:Header}}".into();
        let preview=render(&input,&mut Budget::default()).unwrap();
        assert!(!preview["warnings"].as_array().unwrap().contains(&json!("missing_cloze_for_ordinal")));
        // Commented template filters must never qualify a missing ordinal.
        input.answer="<!--{{cloze:Header}}-->".into();
        let preview=render(&input,&mut Budget::default()).unwrap();
        assert!(preview["warnings"].as_array().unwrap().contains(&json!("missing_cloze_for_ordinal")));
        // IO discovery cannot escape the cumulative work cap.
        let mut work=Budget {used:MAX_WORK-1024};
        assert!(render(&input,&mut work).is_err());
    }

    #[test]
    fn image_occlusion_presence_does_not_expand_discarded_spans() {
        let text="{{c1::image-occlusion:x}}".repeat(600);
        assert!(text.len()<MAX_SIDE);
        for answer in [false,true] {
            for typing in [false,true] {
                let mut warnings=Warnings::default();
                let result=cloze_expansion(&text,0,answer,typing,&mut Budget::default(),&mut warnings).unwrap();
                assert_eq!(result,if typing {""}else{&text});
                assert!(warnings.cloze_found);
                assert_eq!(warnings.codes,vec!["image_occlusion_not_rendered"]);
            }
        }
        // The presence-only path still obeys cumulative work and nesting caps,
        // and the plain fallback retains the side-size limit.
        let mut work=Budget {used:MAX_WORK-text.len()};
        assert!(cloze(&text,0,false,&mut work,&mut Warnings::default()).is_err());
        let nested="{{c1::".repeat(11)+"image-occlusion:x"+&"}}".repeat(11);
        assert!(cloze(&nested,0,false,&mut Budget::default(),&mut Warnings::default()).is_err());
        let oversized="{{c1::image-occlusion:x}}".repeat(800);
        assert!(cloze(&oversized,0,false,&mut Budget::default(),&mut Warnings::default()).is_err());
    }

    #[test]
    fn image_occlusion_presence_requires_closed_active_frames_outside_comments() {
        for (text,ordinal,found,unclosed) in [
            ("{{c1::image-occlusion:x<!--}} {{c2::fake}}-->}}",0,true,false),
            ("{{c1::image-occlusion:x<!--}}-->",0,false,true),
            ("{{c2::image-occlusion:x}}<!--{{c1::hidden}}-->",0,false,false),
            ("{{c2::image-occlusion:x}}",1,true,false),
            ("{{c2::image-occlusion:x {{c1::inner}}",0,false,true),
            ("{{c2::image-occlusion:x {{c1::inner}}}}",0,true,false),
        ] {
            let mut warnings=Warnings::default();
            cloze(text,ordinal,false,&mut Budget::default(),&mut warnings).unwrap();
            assert_eq!(warnings.cloze_found,found,"{text}");
            assert_eq!(warnings.codes.contains(&"missing_cloze_for_ordinal"),!found,"{text}");
            assert_eq!(warnings.codes.contains(&"unclosed_cloze"),unclosed,"{text}");
            assert!(warnings.codes.contains(&"image_occlusion_not_rendered"),"{text}");
        }
    }

    #[test]
    fn comments_inside_cloze_hints_preserve_hint_and_answer_separation() {
        for (text,hint) in [
            ("{{c1::answer::hint<!--note-->more}}","hint<!--note-->more"),
            ("{{c1::answer::<!--note-->more}}","<!--note-->more"),
            ("{{c1::answer::hint<!--{{c2::image-occlusion:x}}-->more::tail}}","hint<!--{{c2::image-occlusion:x}}-->more::tail"),
        ] {
            let mut warnings=Warnings::default();
            assert_eq!(cloze(text,0,false,&mut Budget::default(),&mut warnings).unwrap(),format!("<span class=\"cloze\">[{hint}]</span>"));
            assert_eq!(cloze(text,0,true,&mut Budget::default(),&mut warnings).unwrap(),"<span class=\"cloze\">answer</span>");
            assert_eq!(cloze_expansion(text,0,true,true,&mut Budget::default(),&mut warnings).unwrap(),"answer");
            assert!(warnings.codes.is_empty());
        }
    }

    #[test]
    fn nested_clozes_end_hint_runs_and_later_runs_can_replace_hints() {
        for (text,hint,suffix,typed) in [
            ("{{c1::x::h{{c2::y}}z}}","h","z","xyz"),
            ("{{c1::x::h1 {{c2::y}} z::h2}}","h2"," z","xy z"),
            ("{{c1::x::h{{c2::y}}<!--::{{c3::image-occlusion:x}}-->z}}","h","<!--::{{c3::image-occlusion:x}}-->z","xyz"),
            ("{{c1::x::h1 {{c2::y}} z::h2<!--::{{c3::image-occlusion:x}}-->tail::end}}","h2<!--::{{c3::image-occlusion:x}}-->tail::end"," z","xy z"),
        ] {
            let mut warnings=Warnings::default();
            assert_eq!(cloze(text,0,false,&mut Budget::default(),&mut warnings).unwrap(),format!("<span class=\"cloze\">[{hint}]</span>"));
            assert_eq!(cloze(text,0,true,&mut Budget::default(),&mut warnings).unwrap(),format!("<span class=\"cloze\">x<span class=\"cloze-inactive\">y</span>{suffix}</span>"));
            assert!(warnings.codes.is_empty());
            let map=BTreeMap::from([("F".into(),text.into())]);
            for template in ["{{type:cloze:F}}","{{type-cloze:F}}"] {
                let mut warnings=Warnings::default();
                assert_eq!(side(template,&map,0,true,"",&mut Budget::default(),&mut warnings).unwrap(),typed);
                assert_eq!(warnings.codes,vec!["type_answer_static"]);
            }
        }
    }

    #[test]
    fn static_cloze_type_answers_keep_document_order_and_discard_hints_and_unclosed_frames() {
        for (text,ordinal,expected) in [
            ("{{c1::a}} {{c1::a}}",0,"a"),
            ("{{c1::a}} {{c1::a}} {{c1::b}}",0,"a, a, b"),
            ("{{c1::x {{c1::x}}::hint}}",0,"x x, x"),
            ("{{c2::outer {{c1::inner}}}}",0,"inner"),
            ("{{c1::outer {{c2::inner}}}}",0,"outer inner"),
            ("{{c1::}} {{c1::b}}",0,", b"),
            ("{{c1,2::<b>A&amp;B</b>::hint}}",1,"A&amp;B"),
        ] {
            let map=BTreeMap::from([("F".into(),text.into())]);let mut warnings=Warnings::default();
            assert_eq!(side("{{type:cloze:F}}",&map,ordinal,true,"",&mut Budget::default(),&mut warnings).unwrap(),expected);
            assert_eq!(warnings.codes,vec!["type_answer_static"]);
        }
        for (text,expected_warnings) in [
            ("{{c2::other}}",vec!["type_answer_static","missing_cloze_for_ordinal"]),
            ("{{c1::open",vec!["type_answer_static","unclosed_cloze","missing_cloze_for_ordinal"]),
            ("{{c1::image-occlusion:opaque}}",vec!["type_answer_static","image_occlusion_not_rendered"]),
        ] {
            let map=BTreeMap::from([("F".into(),text.into())]);let mut warnings=Warnings::default();
            assert_eq!(side("{{type-cloze:F}}",&map,0,true,"",&mut Budget::default(),&mut warnings).unwrap(),"");
            assert_eq!(warnings.codes,expected_warnings);
        }
    }

    #[test]
    fn spec_defined_braces_card_keys_empty_cloze_hints_and_ruby_whitespace_stay_intact() {
        let map=BTreeMap::from([("F".into(),"value".into()),("c2".into(),"1".into()),("FrontSide".into(),"field".into())]);
        let mut warnings=Warnings::default();
        assert_eq!(side("{{{F}}}|{{type:FrontSide}}|{{#c2}}yes{{/c2}}{{#c02}}no{{/c02}}{{#c+2}}no{{/c+2}}",
            &map,1,true,"front",&mut Budget::default(),&mut warnings).unwrap(),"value}|front|yes");
        assert!(warnings.codes.is_empty());
        assert_eq!(cloze("{{c1::body::}}",0,false,&mut Budget::default(),&mut Warnings::default()).unwrap(),"<span class=\"cloze\">[]</span>");
        assert_eq!(cloze("{{c700::body}}",699,true,&mut Budget::default(),&mut Warnings::default()).unwrap(),"<span class=\"cloze\">body</span>");
        let mut warnings=Warnings::default();
        assert_eq!(cloze("{{c700::body}}",499,true,&mut Budget::default(),&mut warnings).unwrap(),"");
        assert_eq!(warnings.codes,vec!["missing_cloze_for_ordinal"]);
        assert_eq!(ruby("a  b[c]", "kana",&mut Budget::default()).unwrap(),"a c");
        assert_eq!(ruby("a\nb[c]", "kanji",&mut Budget::default()).unwrap(),"a\nb");
    }
}
