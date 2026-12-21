// SPDX-License-Identifier: MIT
//! Bounded native expression compiler and compact projections. Unsupported
//! grammar is refused; it is never silently treated as a literal predicate.
use super::*;
mod output;
mod deck_warnings;
pub(crate) use deck_warnings::attach as attach_deck_warnings;
use serde_json::json;
use std::collections::BTreeMap;
use rusqlite::{OptionalExtension,params};
use unicode_normalization::UnicodeNormalization;

pub(crate) const MAX_SELECTION:usize=10_000;
const MAX_EXPRESSION:usize=4096;
const MAX_TOKENS:usize=128;
#[derive(Clone,Debug,PartialEq)]
enum Token {Word(String),Literal(String),And,Or,Not,Open,Close}
fn lex(s:&str)->Result<Vec<Token>> {
    fn escape(chars:&mut std::iter::Peekable<std::str::Chars<'_>>,word:&mut String)->Result<()> {
        let escaped=chars.next().ok_or_else(invalid)?;
        if matches!(escaped,'*'|'_'|'\\'|':') {word.push('\\');}
        word.push(escaped);Ok(())
    }
    fn quoted(chars:&mut std::iter::Peekable<std::str::Chars<'_>>,word:&mut String)->Result<()> {
        chars.next();let start=word.len();
        while let Some(c)=chars.next() {
            match c {
                '"'=>return if word.len()>start {Ok(())}else{Err(invalid())},
                '\\'=>escape(chars,word)?,
                _=>word.push(if c.is_whitespace() {' '}else{c}),
            }
        }Err(invalid())
    }
    if s.len()>MAX_EXPRESSION {return Err(invalid());}
    let mut chars=s.chars().peekable();let mut out=vec![];
    while let Some(&c)=chars.peek() {
        if c.is_whitespace() {chars.next();continue;}
        match c {
            '('|')'|'-'=> {chars.next();out.push(match c {'('=>Token::Open,')'=>Token::Close,_=>Token::Not});}
            _=> {
                let mut word=String::new();let mut has_quote=false;
                if c=='"' {
                    quoted(&mut chars,&mut word)?;has_quote=true;
                    // Retain quoted keys as well as fully quoted key:value terms.
                    if chars.peek()!=Some(&':') {out.push(Token::Literal(word));if out.len()>MAX_TOKENS {return Err(invalid());}continue;}
                }
                while let Some(&c)=chars.peek() {
                    if c.is_whitespace() || matches!(c,'('|')') {break;}
                    if c=='"' {
                        // Only key:"value" extends an unquoted term. Every
                        // other quote starts the next implicit-AND item (G3).
                        if split_key(&word).is_some_and(|(key,value)|!key.is_empty() && value.is_empty()) {
                            quoted(&mut chars,&mut word)?;has_quote=true;
                        }
                        break;
                    }
                    chars.next();
                    if c=='\\' {escape(&mut chars,&mut word)?;}else{word.push(c);}
                }
                if word.is_empty() {return Err(invalid());}
                out.push(if !has_quote && word.eq_ignore_ascii_case("or") {Token::Or}
                    else if !has_quote && word.eq_ignore_ascii_case("and") {Token::And}else{Token::Word(word)});
            }
        }
        if out.len()>MAX_TOKENS {return Err(invalid());}
    }Ok(out)
}
fn split_key(s:&str)->Option<(&str,&str)> {
    let mut escaped=false;
    for (i,c) in s.char_indices() {
        if escaped {escaped=false;continue;}
        if c=='\\' {escaped=true;continue;}
        if c==':' {return Some((&s[..i],&s[i+1..]));}
    }None
}
fn template_term_name(value:&str)->Result<String> {
    let mut name=String::new();let mut chars=value.chars();
    while let Some(c)=chars.next() {name.push(if c=='\\' {chars.next().ok_or_else(invalid)?}else{c});}
    Ok(name.nfc().collect())
}

fn pattern(s:&str,anchored:bool)->Result<String> {
    let mut p=String::from(if anchored {"^"} else {""});let mut chars=s.chars();
    while let Some(c)=chars.next() {
        match c {'*'=>p.push_str(".*"),'_'=>p.push('.'),'\\'=>p.push_str(&regex::escape(&chars.next().ok_or_else(invalid)?.to_string())),_=>p.push_str(&regex::escape(&c.to_string()))}
    }
    if anchored {p.push('$');}Ok(p)
}
// Keep diagnostic lookup names tied to the exact compiled deck pattern. The
// pattern contains only escaped literals plus the two supported wildcards.
fn deck_pattern(value:&str)->Result<(String,Option<String>)> {
    let converted=pattern(value,false)?;
    let parts=converted.split("::").map(|p| {
        let clean=p.chars().filter(|c|!c.is_ascii_control()).collect::<String>();
        let trimmed=clean.trim_matches(|c:char|c.is_whitespace() || c==':');
        if trimmed.is_empty() {"blank".into()}else{trimmed.to_owned()}
    }).collect::<Vec<String>>();
    let body=parts.join("\u{1f}");
    let mut literal=String::new();let mut chars=body.chars();let mut exact=true;
    while let Some(c)=chars.next() {
        match c {
            '\\'=>if let Some(c)=chars.next() {literal.push(c);}else{exact=false;},
            '.'|'*'=>exact=false,
            _=>literal.push(c),
        }
    }
    Ok((format!("^{body}(?:$|\u{1f})"),exact.then_some(literal)))
}
struct Compiler<'a> {p:Predicate,t:Vec<Token>,at:usize,timing:&'a super::super::history::Timing,learn_ahead:u32,connection:&'a Connection,templates:bool}
impl Compiler<'_> {
    fn expr(&mut self,depth:usize)->Result<String> {
        if depth>16 {return Err(invalid());}
        let mut left=self.conjunction(depth+1)?;
        while self.t.get(self.at)==Some(&Token::Or) {self.at+=1;let right=self.conjunction(depth+1)?;left=format!("({left}) OR ({right})");}Ok(left)
    }
    fn conjunction(&mut self,depth:usize)->Result<String> {
        let mut left=self.unary(depth)?;
        loop {
            match self.t.get(self.at) {None|Some(Token::Close|Token::Or)=>break,Some(Token::And)=>self.at+=1,_=>()}
            let right=self.unary(depth)?;left=format!("({left}) AND ({right})");
        }Ok(left)
    }
    fn unary(&mut self,depth:usize)->Result<String> {
        if depth>16 {return Err(invalid());}
        let token=self.t.get(self.at).cloned().ok_or_else(invalid)?;self.at+=1;
        match token {
            Token::Not=>Ok(format!("NOT ({})",self.unary(depth+1)?)),
            Token::Open=> {let s=self.expr(depth+1)?;if self.t.get(self.at)!=Some(&Token::Close) {return Err(invalid());}self.at+=1;Ok(format!("({s})"))},
            Token::Literal(w)=>self.term(&w),
            Token::Word(w)=>self.term(&w),_=>Err(invalid()),
        }
    }
    fn term(&mut self,w:&str)->Result<String> {
        let Some((key,value))=split_key(w) else {
            let b=self.p.bind(pattern(w,false)?);return Ok(format!("mg_fields_pattern(n.flds,{b})"));
        };
        match key.to_ascii_lowercase().as_str() {
            "deck"=> {
                let value=value.nfc().collect::<String>();
                if value=="*" {return Ok("1".into());}
                if value=="filtered" {return Ok("c.odid!=0".into());}
                let expression=if value=="current" {
                    let id=super::super::write::config_bounded(self.connection,"curDeck",1024)?.and_then(|v|v.as_i64()).unwrap_or(1);
                    let name:Option<Option<String>>=self.connection.query_row("SELECT CASE WHEN octet_length(name)<=4096 THEN name END FROM decks WHERE id=?1",[id],|r|r.get(0)).optional().map_err(sql_error)?;
                    let name=match name {Some(Some(name))=>name,Some(None)=>return Err(too_large()),None=>"Default".into()};
                    format!("^{}(?:$|\u{1f})",regex::escape(&name))
                }else {
                    deck_pattern(&value)?.0
                };
                let b=self.p.bind(expression);
                let name=bounded_column("name");
                Ok(format!("(c.did IN (SELECT id FROM decks WHERE mg_pattern({name},{b})) OR (c.odid!=0 AND c.odid IN (SELECT id FROM decks WHERE mg_pattern({name},{b}))))"))
            }
            "tag"=> {
                let value=value.nfc().collect::<String>();
                if value.is_empty() {return Err(invalid());}
                if value=="none" {return Ok("mg_empty_tags(n.tags)".into());}
                if value=="*" {return Ok("1".into());}
                if value.starts_with("re:") || value.starts_with("nc:") {return Err(invalid());}
                if value.contains(' ') {return Ok("0".into());}
                let mut pattern=String::new();let mut chars=value.chars();
                while let Some(c)=chars.next() {
                    match c {'*'=>pattern.push_str("\\S*"),'_'=>pattern.push_str("\\S"),'\\'=>pattern.push_str(&regex::escape(&chars.next().ok_or_else(invalid)?.to_string())),_=>pattern.push_str(&regex::escape(&c.to_string()))}
                }
                let b=self.p.bind(format!("^{pattern}(::|$)"));
                Ok(format!("mg_tags_pattern(n.tags,{b})"))
            }
            "note"=> {
                let value=value.nfc().collect::<String>();let mut chars=value.chars();let mut wildcard=false;let mut literal=String::new();
                while let Some(c)=chars.next() {if c=='\\' {literal.push(chars.next().ok_or_else(invalid)?);}else{wildcard|=matches!(c,'*'|'_');literal.push(c);}}
                if wildcard {let b=self.p.bind(pattern(&value,true)?);let name=bounded_column("name");Ok(format!("n.mid IN (SELECT id FROM notetypes WHERE mg_pattern({name},{b}))"))}
                else {let b=self.p.bind(literal);Ok(format!("n.mid IN (SELECT id FROM notetypes WHERE name={b} COLLATE unicase)"))}
            }
            "card"=> {
                if !self.templates || value.is_empty() {return Err(invalid());}
                if value.bytes().all(|b|b.is_ascii_digit()) {
                    let ordinal=value.parse::<i64>().ok().and_then(|n|n.checked_sub(1)).filter(|n|*n>=0).ok_or_else(invalid)?;
                    let b=self.p.bind(ordinal);Ok(format!("c.ord={b}"))
                }else {
                    Ok(template_name(&mut self.p,&template_term_name(value)?))
                }
            }
            "mid"=> {let b=self.p.bind(input::id(value)?);Ok(format!("n.mid={b}"))}
            "nid"|"cid"|"did"=> {
                let ids=value.split(',').map(input::id).collect::<Result<Vec<_>>>()?;
                if ids.len()>100 {return Err(invalid());}
                let b=ids.into_iter().map(|n|self.p.bind(n)).collect::<Vec<_>>().join(",");
                if key.eq_ignore_ascii_case("did") {Ok(format!("(c.did IN ({b}) OR (c.odid!=0 AND c.odid IN ({b})))"))}else{Ok(format!("{} IN ({b})",if key.eq_ignore_ascii_case("nid") {"n.id"}else{"c.id"}))}
            }
            "is"=>match value {
                "due"=> {
                    let day=self.p.bind(i64::from(self.timing.today));let now=self.p.bind(self.timing.now.saturating_add(i64::from(self.learn_ahead)));
                    let queue=self.timing.effective_queue_sql();
                    Ok(format!("(({queue} IN (2,3) AND c.due<={day}) OR ({queue} IN (1,4) AND c.due<={now}))"))
                },
                "learn"=>Ok("c.type IN (1,3)".into()),"new"=>Ok("c.type=0".into()),"review"=>Ok("c.type IN (2,3)".into()),
                "suspended"=>Ok("c.queue=-1".into()),"buried"=>Ok("c.queue IN (-2,-3)".into()),"buried-sibling"=>Ok("c.queue=-2".into()),"buried-manually"=>Ok("c.queue=-3".into()),_=>Err(invalid()),
            },
            "flag"=> {let n=value.parse::<u8>().map_err(|_|invalid())?;if n>7 {return Err(invalid());}let b=self.p.bind(i64::from(n));Ok(format!("(c.flags&7)={b}"))},
            "prop"=> {
                let pos=value.find(['<','>','=','!']).ok_or_else(invalid)?;
                let property=&value[..pos];let (op,number)=comparison(&value[pos..])?;
                let sql=match property {
                    "ivl"|"reps"|"lapses"=> {let n=number.parse::<u32>().map_err(|_|invalid())?;let b=self.p.bind(i64::from(n));let col=if property=="ivl" {INTERVAL.to_owned()}else{format!("c.{property}")};format!("{col}{op}{b}")},
                    "due"=> {
                        let n=number.parse::<i32>().map_err(|_|invalid())?;
                        let day=self.p.bind(i64::from((self.timing.today as i32).wrapping_add(n)));
                        let next=self.p.bind(self.timing.next);let operand=self.p.bind(i64::from(n));
                        let due=home_due_sql();
                        let queue=self.timing.effective_queue_sql();
                        format!("(({queue} IN (2,3) AND {due}{op}{day}) OR ({queue} IN (1,4) AND (({due}-{next})/86400){op}{operand}))")
                    }
                    "s"|"d"|"r"=> {
                        let mut n=number.parse::<f32>().map_err(|_|invalid())?;if property=="d" {n=n*9.0+1.0;}
                        if !n.is_finite() {return Err(invalid());}
                        // P6: SQLite reads the finite f32's decimal SQL literal.
                        let b=n.to_string();
                        if property=="r" {let today=self.p.bind(i64::from(self.timing.today));let now=self.p.bind(self.timing.now);let due=home_due_sql();format!("c.type!=0 AND mg_retrievability(c.data,{due},{INTERVAL},{today},{now}){op}{b}")}
                        else {format!("mg_memory(c.data,'{property}'){op}{b}")}
                    }
                    _=>return Err(invalid()),
                };Ok(sql)
            }
            key if key=="added"=> {
                let cutoff=self.p.bind(history_cutoff(value,self.timing)?);
                Ok(format!("c.id>{cutoff}"))
            }
            key if key=="rated"=> {
                let history=RatedHistory::parse(value,self.timing)?;
                let cutoff=self.p.bind(history.cutoff);
                let ease=history.button.map_or_else(||"r.ease>0".into(),|button|format!("r.ease={}",self.p.bind(i64::from(button))));
                Ok(format!("EXISTS(SELECT 1 FROM revlog r INDEXED BY ix_revlog_cid WHERE r.cid=c.id AND r.id>={cutoff} AND {ease})"))
            }
            // Deliberately refuse reserved unsupported operators. They cannot
            // turn into field searches and accidentally select wrong targets.
            "re"|"rated"|"resched"|"added"|"edited"|"introduced"|"has-cd"|"dupe"|"preset"|"nc"|"w"=>Err(invalid()),
            _=> {
                if value.starts_with("re:") || value.starts_with("nc:") || key.contains('\\') {return Err(invalid());}
                let field=self.p.bind(key.nfc().collect::<String>());let value=self.p.bind(pattern(value,true)?);
                Ok(format!("EXISTS(SELECT 1 FROM fields f WHERE f.ntid=n.mid AND f.name={field} COLLATE unicase AND mg_pattern(mg_field(n.flds,f.ord),{value}))"))
            }
        }
    }
}
// H2/H3/H5 share the collection rollover cutoff, including zero -> one.
fn history_cutoff(value:&str,timing:&super::super::history::Timing)->Result<i64> {
    let days=value.parse::<u32>().map_err(|_|invalid())?.max(1);
    Ok((timing.next-i64::from(days)*86400).saturating_mul(1000))
}
#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub(crate) struct RatedHistory {cutoff:i64,button:Option<u8>}
impl RatedHistory {
    fn parse(value:&str,timing:&super::super::history::Timing)->Result<Self> {
        let (days,button)=value.split_once(':').map_or((value,None),|(days,button)|(days,Some(button)));
        let cutoff=history_cutoff(days,timing)?;
        let button=button.map(|b|b.parse::<u8>().ok().filter(|b|(1..=4).contains(b)).ok_or_else(invalid)).transpose()?;
        Ok(Self {cutoff,button})
    }
    pub(crate) fn witness(&self,c:&Connection,card:i64)->Result<Option<i64>> {
        // One indexed existence witness suffices even under NOT/OR. Never
        // materialize the candidate's full history, or another card's rows.
        let ease=if self.button.is_some() {"ease=?3"}else{"ease>0 AND ?3 IS NULL"};
        c.query_row(&format!("SELECT id FROM revlog INDEXED BY ix_revlog_cid WHERE cid=?1 AND id>=?2 AND {ease} ORDER BY id DESC LIMIT 1"),
            params![card,self.cutoff,self.button.map(i64::from)],|r|r.get(0)).optional().map_err(sql_error)
    }
}
pub(crate) fn rated_predicates(search:&str,timing:&super::super::history::Timing)->Result<std::collections::BTreeSet<RatedHistory>> {
    let mut predicates=std::collections::BTreeSet::new();
    for token in lex(search)? {
        if let Token::Word(word)|Token::Literal(word)=token {
            if let Some((key,value))=split_key(&word) {
                if key.eq_ignore_ascii_case("rated") {predicates.insert(RatedHistory::parse(value,timing)?);}
            }
        }
    }
    Ok(predicates)
}
fn comparison(s:&str)->Result<(&str,&str)> {
    for op in ["<=",">=","!=","=","<",">"] {if let Some(n)=s.strip_prefix(op) {if !n.is_empty() {return Ok((op,n));}}}Err(invalid())
}
pub(crate) fn compile(c:&Connection,args:&Value,timing:&super::super::history::Timing)->Result<Predicate> {
    // Saved filtered-deck expressions retain their existing contract. Native
    // read and one-shot write selectors explicitly opt into template search.
    compile_inner(c,args,timing,false)
}
pub(crate) fn compile_search(c:&Connection,args:&Value,timing:&super::super::history::Timing)->Result<Predicate> {
    compile_inner(c,args,timing,true)
}
fn compile_inner(c:&Connection,args:&Value,timing:&super::super::history::Timing,templates:bool)->Result<Predicate> {
    let search=args["search"].as_str().unwrap_or("");let t=lex(search)?;
    let learn_ahead=super::super::write::config_bounded(c,"collapseTime",1024)?.and_then(|v|v.as_u64()).and_then(|n|u32::try_from(n).ok()).unwrap_or(1200);
    let mut parser=Compiler {p:structured_inner(c,args)?,t,at:0,timing,learn_ahead,connection:c,templates};
    if !parser.t.is_empty() {let expression=parser.expr(0)?;parser.p.and(expression);if parser.at!=parser.t.len() {return Err(invalid());}}
    if let Some(filters)=args["numeric_fields"].as_array() {
        for f in filters {
            let field=parser.p.bind(f["field"].as_str().ok_or_else(invalid)?.nfc().collect::<String>());
            let op=f["operator"].as_str().ok_or_else(invalid)?;if !["<","<=","=","!=",">=",">"].contains(&op) {return Err(invalid());}
            let n=f["value"].as_f64().filter(|n|n.is_finite()).ok_or_else(invalid)?;let b=parser.p.bind(n);
            parser.p.and(format!("EXISTS(SELECT 1 FROM fields f WHERE f.ntid=n.mid AND f.name={field} COLLATE unicase AND mg_number(n.flds,f.ord){op}{b})"));
        }
    }parser.p.sql=guard_columns(&parser.p.sql);Ok(parser.p)
}
pub(crate) fn selection(c:&Connection,args:&Value,now:i64)->Result<Vec<i64>> {
    let timing=super::super::history::Timing::read(c,now)?;
    let p=compile_search(c,args,&timing)?;
    let ids=p.ids(c,0,MAX_SELECTION+1,"c.id")?;
    if ids.len()>MAX_SELECTION {return Err(crate::Error::too_large(p.count(c)?,MAX_SELECTION as u64,"rows"));}Ok(ids)
}
pub(crate) fn selector_schema()->Value {
    json!({"type":"object","additionalProperties":false,"required":["search"],"properties":{
        "search":{"type":"string","maxLength":4096,"description":"Native expression with AND/OR, parentheses and negation. card:Flag or card:\"Front Name\" matches the candidate card's exact case-insensitive template name (including cloze); card:1 matches stored zero-based ordinal 0, card:2 ordinal 1, including cloze ordinals. Numeric zero is invalid. Native reads may return optional template_not_found warnings with template_name and bounded full-name suggestions; selection stays exact. Incomplete catalog scans suppress these diagnostics. Supported for reads and one-shot search-based writes; not saved filtered-deck definitions."},
        "numeric_fields":{"type":"array","maxItems":16,"items":{"type":"object","additionalProperties":false,"required":["field","operator","value"],"properties":{
            "field":{"type":"string","minLength":1,"maxLength":1024},"operator":{"type":"string","enum":["<","<=","=","!=",">=",">"]},"value":{"type":"number"}}}}}})
}
pub(crate) fn compact_cards(args: &Value) -> bool {
    ["output", "search", "numeric_fields", "fields", "numeric_sort_field", "descending", "deck_id"].iter().any(|key| args.get(key).is_some())
        || args["limit"].as_u64().is_some_and(|limit| limit > 50)
}
pub(crate) fn descriptors()->Vec<(&'static str,&'static str,Value)> {
    let mut page=selector_schema();
    page["required"]=json!([]);
    page["properties"]["limit"]=json!({"type":"integer","minimum":1,"maximum":1000,"default":20,"description":"Simple pages default to 20; compact expression/projection pages default to 200."});
    page["properties"]["cursor"]=json!({"type":"string","maxLength":2048});
    page["properties"]["fields"]=json!({"type":"array","maxItems":16,"uniqueItems":true,"items":{"type":"string","minLength":1,"maxLength":1024}});
    page["properties"]["numeric_sort_field"]=json!({"type":"string","minLength":1,"maxLength":1024});
    page["properties"]["descending"]=json!({"type":"boolean"});
    page["properties"]["output"]=json!({"type":"string","enum":["table"],"description":"Omit for existing card objects. table returns columns once and positional rows, with existing metadata positions preserved, then zero-based template_ordinal, then fields in requested order. Field column names use the literal prefix fields. to avoid metadata collisions; missing values are null. Preserves exact totals, sort and revision-bound cursors; continue with identical arguments."});
    let mut count=selector_schema();count["properties"]["group_by"]=json!({"type":"string","enum":["deck","state","tag"],"default":"deck"});
    let mut workload=selector_schema();
    for (key,schema) in [("days",json!({"type":"integer","minimum":1,"maximum":366,"default":30})),("desired_retention",json!({"type":"number","minimum":0.7,"maximum":0.99})),("new_per_day",json!({"type":"integer","minimum":0,"maximum":10000})),("backlog_spread_days",json!({"type":"integer","minimum":1,"maximum":366,"default":1}))] {workload["properties"][key]=schema;}
    workload["required"]=json!(["search","desired_retention","new_per_day"]);
    vec![
        ("search_cards","Search cards with ANDed structured filters (note_id, home_deck_id, current_deck_id, note_type_id, template_ordinal, query literal substring, tag exact, state, flag, due/interval/lapses bounds) and native search expressions: AND/OR, parentheses, negation, deck: (descendants, quoted names), tag:, note:, card:Flag or card:\"Front Name\" (exact case-insensitive template name), card:1 (one-based stored ordinal including cloze; zero invalid), nid:, cid:, is:new/learn/review/due/suspended/buried, flag:, prop:due/ivl/reps/lapses/s/d/r comparisons and field wildcard matches. Unsupported reserved predicates reject invalid_input. deck_id selects a deck and descendants by default; include_descendants:false selects only that deck. Any search/numeric_fields/fields/numeric_sort_field/descending/deck_id option or limit above 50 returns compact results; simple pages preserve full card records, 20 default/50 maximum and scan_incomplete with next_cursor for work-limited pages. Numeric fields require a complete finite numeric field value; missing/non-numeric values never match. Compact cards include IDs, zero-based stored template_ordinal (same as simple reads, including cloze), deck, state, due units, interval, lapses, FSRS memory/retrievability and requested named fields (stored HTML with case preserved); fields only controls projection. ID order, or numeric field sort with ID tie-break, missing last. Compact pages 200 default, 1000 maximum; exact matching_count and next_cursor; continue with identical filters and limit; exact evaluation bounded to 50000 candidates, 128 MiB working set (streamed input may exceed it; numeric sorts retain a cumulative input bound), 512 KiB result and 60 seconds/300M SQLite instructions. Cursors bind filters, collection revision, effective timing keys and a frozen observation instant. Clock uses fixed synced localOffset (minutes west), UTC fallback, no DST/travel prediction. is:due and prop:due use read-only D7 effective queues with current-day manual mtime protection; buried predicates, state, queue and state groups inspect stored queues, so a card can match is:buried and is:due. Compact effective_queue and burial_policy disclose the difference.",page),
        ("count_cards","Native exact matching-card counts grouped by home deck, state or tag using search_cards syntax and numeric_fields. Due predicates use effective queues; state groups use stored queues (a due match can be grouped as buried). A multi-tag card contributes to each stored direct tag. No incomplete totals: oversized work refuses. At most 50000 matches and 4096 groups.",count),
        ("simulate_workload","Native deterministic per-day workload estimate for the same search. Inputs desired_retention (0.70–0.99), new_per_day, days (1–366), backlog_spread_days. Labels assumptions: current stability/decay, successful recall without memory growth, no lapses, no study limits/burying, new cards introduced as one event without predicted learning repetitions. FSRS intervals use retention and current stability; missing memory uses stored interval. Fixed synced localOffset rollover (UTC fallback; no DST/travel prediction) and queue-specific due units; suspended and remaining effective burials excluded, D7-expired burials restored in memory with current-day manual mtime protection. This is a scenario estimate, not fitted FSRS training or a promise of future workload. Bounded to 50000 cards and 2 million simulated events.",workload),
    ]
}
fn now()->i64 {time::OffsetDateTime::now_utc().unix_timestamp()}
fn observe(c:&Connection,ctx:&Context,args:&Value,backend:&Backend,name:&str)->Result<(super::super::history::Timing,String,usize)> {
    let revision=super::super::management::expected_revision(backend,c,ctx)?;
    let mut shape=args.clone();shape.as_object_mut().ok_or_else(invalid)?.remove("cursor");
    // Timing keys can change without col.mod/usn/scm. Bind their effective
    // inputs too, then recompute at the cursor's original observation instant.
    let current=super::super::history::Timing::read(c,now())?;
    let shape=tokens::shape(&(shape,revision,current.inputs()))?;
    let cursor=backend.page(args["cursor"].as_str(),ctx,name,&shape)?;
    let (observed,offset)=cursor.map_or((now(),0),|p|(p.after/65536,(p.after%65536) as usize));
    if observed>now()+1 || observed<now()-600 {return Err(Error::new("conflict"));}
    Ok((super::super::history::Timing::read(c,observed)?,shape,offset))
}
// Evaluate only bounded compact columns, never templates or old review rows.
// A numeric sort is allowed to visit all matches, within the same hard budget.
pub(crate) fn query(backend:&Backend,c:&Connection,ctx:&Context,name:&str,args:&Value)->Result<Value> {
    let _clock=super::super::bulk::ScanClock::new();
    let _scope=if name=="search_cards" && args["numeric_sort_field"].as_str().is_none() {
        SearchScope::streaming()
    }else if name=="search_cards" {SearchScope::materialized()}else{SearchScope::new(true)};
    let (timing,shape,offset)=observe(c,ctx,args,backend,name)?;
    let mut p=if name=="search_cards" {super::super::bulk::predicate(c,args,&timing)?}else{compile_search(c,args,&timing)?};
    if name=="count_cards" {
        let mut result=counts(backend,c,ctx,args,&p,&timing)?;
        check_work_deadline()?;
        attach_deck_warnings(c,args,&mut result)?;return Ok(result);
    }
    let order=if let Some(field)=args["numeric_sort_field"].as_str() {
        let b=p.bind(field.nfc().collect::<String>());let flds=bounded_column("n.flds");let value=format!("(SELECT mg_number({flds},f.ord) FROM fields f WHERE f.ntid=n.mid AND f.name={b} COLLATE unicase LIMIT 1)");
        format!("{value} IS NULL,{value} {},c.id",if args["descending"]==true {"DESC"} else {"ASC"})
    } else {if args["descending"]==true {return Err(invalid());}"c.id".into()};
    let ids=matching_ids(c,&p,&order)?;
    if name=="search_cards" {
        let limit=args["limit"].as_u64().unwrap_or(200) as usize;
        if offset>ids.len() {return Err(invalid());}
        let columns=if args["output"]=="table" {Some(output::columns(args)?)}else{None};
        let mut cards=vec![];let mut bytes=columns.as_ref().map(super::super::size).transpose()?.unwrap_or(0);let mut work=0usize;
        for id in ids.iter().skip(offset).take(limit) {
            let value=compact(c,*id,args,&timing,&mut work)?;
            let value=if columns.is_some() {output::row(value,args)?}else{value};
            let n=super::super::size(&value)?;
            let required=bytes+n+1+TOKEN_RESERVE+4096;
            if required>MAX_RESULT_BYTES {if cards.is_empty() {return Err(Error::too_large(required as u64,MAX_RESULT_BYTES as u64,"result_bytes"));}break;}
            bytes+=n+1;cards.push(value);
        }
        let next=offset+cards.len();
        let mut result=json!({"cards":cards,"matching_count":ids.len(),"collection_revision":super::super::management::expected_revision(backend,c,ctx)?,"day_boundary":timing.value(),"burial_policy":timing.burial_value(),"state_basis":"stored",
            "next_cursor":if next<ids.len() {Some(backend.page_token(ctx,name,&shape,0,timing.now*65536+next as i64)?)} else {None}});
        if let Some(columns)=columns {
            let rows=result.as_object_mut().ok_or_else(unsupported)?.remove("cards").ok_or_else(unsupported)?;
            result["columns"]=json!(columns);result["rows"]=rows;
            result["format"]=json!("table");result["row_count"]=json!(next-offset);
        }
        Backend::result_json(&result)?;
        super::super::bulk::check_deadline()?;
        attach_deck_warnings(c,args,&mut result)?;
        Backend::result_json(&result)?;
        Ok(result)
    } else {
        let mut result=simulate(c,&ids,args,&timing)?;
        result["collection_revision"]=json!(super::super::management::expected_revision(backend,c,ctx)?);
        check_work_deadline()?;
        attach_deck_warnings(c,args,&mut result)?;Ok(result)
    }
}
fn check_work_deadline()->Result<()> {
    super::super::bulk::check_deadline()?;
    let elapsed=super::super::bulk::scan_started().elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    let limit=super::super::history::WORK_MILLIS;
    if elapsed>=limit {return Err(Error::too_large(elapsed,limit,"milliseconds"));}
    Ok(())
}
// Select once, retaining bounded IDs while measuring the entire population.
// Predicate callbacks and sort callbacks share the caller's input budget.
fn matching_ids(c:&Connection,p:&Predicate,order:&str)->Result<Vec<i64>> {
    let mut q=c.prepare(&format!("SELECT c.id {FROM} WHERE ({}) AND c.id>0 ORDER BY {order}",p.sql)).map_err(sql_error)?;
    let mut rows=q.query(rusqlite::params_from_iter(&p.values)).map_err(sql_error)?;
    let mut ids=Vec::new();let mut total=0u64;
    while let Some(row)=rows.next().map_err(sql_error)? {
        charge_input(8)?;
        total=total.checked_add(1).ok_or_else(too_large)?;
        if ids.len()<MAX_MATCHES {ids.push(row.get(0).map_err(sql_error)?);}
    }
    if total>MAX_MATCHES as u64 {return Err(Error::too_large(total,MAX_MATCHES as u64,"candidates"));}
    Ok(ids)
}
// One streaming statement supplies every grouping input. Counts never load
// compact cards, memory state, fields or per-card dependencies.
fn counts(backend:&Backend,c:&Connection,ctx:&Context,args:&Value,p:&Predicate,timing:&super::super::history::Timing)->Result<Value> {
    let group=args["group_by"].as_str().unwrap_or("deck");
    if !["deck","state","tag"].contains(&group) {return Err(invalid());}
    let mut groups=BTreeMap::<String,u64>::new();let mut total=0u64;
    let tags=if group=="tag" {format!("octet_length(n.tags),CASE WHEN octet_length(n.tags)<={MAX_RECORD_BYTES} THEN n.tags ELSE '' END")}else{"0,''".into()};
    let mut q=c.prepare(&format!("SELECT {HOME},c.type,c.queue,{tags} {FROM} WHERE {}",p.sql)).map_err(sql_error)?;
    let mut rows=q.query(rusqlite::params_from_iter(&p.values)).map_err(sql_error)?;
    while let Some(row)=rows.next().map_err(sql_error)? {
        charge_input(24)?;
        if group=="tag" {
            let bytes=usize::try_from(row.get::<_,i64>(3).map_err(sql_error)?).map_err(|_|unsupported())?;
            if bytes>MAX_RECORD_BYTES {return Err(Error::too_large(bytes as u64,MAX_RECORD_BYTES as u64,"bytes"));}
            charge_input(bytes)?;
        }
        total=total.checked_add(1).ok_or_else(too_large)?;
        // Finish counting to report the actual matching population on overflow.
        if total>MAX_MATCHES as u64 {continue;}
        let keys=match group {
            "deck"=>vec![row.get::<_,i64>(0).map_err(sql_error)?.to_string()],
            "state"=> {
                let kind:i64=row.get(1).map_err(sql_error)?;let queue:i64=row.get(2).map_err(sql_error)?;
                vec![(if queue==-1 {"suspended"}else if queue<0 {"buried"}else{match kind {0=>"new",1=>"learning",2=>"review",3=>"relearning",_=>return Err(unsupported())}}).to_owned()]
            }
            "tag"=> {
                let tags:String=row.get(4).map_err(sql_error)?;let tags=read::tag_list(&tags);
                if tags.is_empty() {vec![String::new()]}else{tags}
            }
            _=>unreachable!(),
        };
        for key in keys {*groups.entry(key).or_default()+=1;}
        if groups.len()>4096 {return Err(Error::too_large(groups.len() as u64,4096,"groups"));}
    }
    if total>MAX_MATCHES as u64 {return Err(Error::too_large(total,MAX_MATCHES as u64,"candidates"));}
    Ok(json!({"matching_count":total,"group_by":group,"groups":groups,
        "collection_revision":super::super::management::expected_revision(backend,c,ctx)?,"day_boundary":timing.value(),"burial_policy":timing.burial_value(),"state_basis":"stored"}))
}
// A single bounded projection serves compact output and simulation. Neither
// path reads tags, and field text is selected only when explicitly requested.
struct CardRow {
    nid:i64,did:i64,odid:i64,ordinal:u16,kind:i64,queue:i64,due:i64,odue:i64,
    ivl:u32,lapses:u32,mid:i64,memory:Fields,fields:Option<String>,modified:Option<i64>,
}
impl CardRow {
    fn home_due(&self)->i64 {if self.odid!=0 || self.odue!=0 {self.odue}else{self.due}}
    fn home_unit(&self)->&'static str {
        if self.odid!=0 || self.odue!=0 {
            match self.kind {0=>"position",1|3 if self.odue>1_000_000_000=>"unix_seconds",_=>"collection_day"}
        }else{self.due_unit()}
    }
    fn due_unit(&self)->&'static str {
        if self.odid!=0 && self.due<=0 {return "filtered_position";}
        match self.queue {
            0=>if self.odid!=0 {"filtered_position"}else{"position"},
            1|4=>"unix_seconds",2|3=>"collection_day",
            _=>match self.kind {0=>if self.odid!=0 {"filtered_position"}else{"position"},1|3 if self.due>1_000_000_000=>"unix_seconds",_=>"collection_day"},
        }
    }
    fn due_seconds(&self)->bool {
        if self.odid!=0 || self.odue!=0 {matches!(self.kind,1|3) && self.home_due()>1_000_000_000}
        else {matches!(self.queue,1|4)}
    }
    fn state(&self)->&'static str {
        if self.queue==-1 {"suspended"}else if self.queue<0 {"buried"}else{match self.kind {0=>"new",1=>"learning",2=>"review",3=>"relearning",_=>unreachable!()}}
    }
}
fn read_card(c:&Connection,id:i64,want_fields:bool,work:&mut usize)->Result<CardRow> {
    let fields=if want_fields {"coalesce(octet_length(n.flds),0)"}else{"0"};
    let bytes=format!("coalesce(octet_length(c.data),0)+{fields}");
    let field_text=if want_fields {format!("CASE WHEN ({bytes})<={MAX_OBJECT_BYTES} THEN n.flds END")}else{"NULL".into()};
    let sql=format!("SELECT c.nid,c.did,c.odid,c.type,c.queue,{CURRENT_DUE},{ORIGINAL_DUE},{INTERVAL},c.lapses,
        CASE WHEN ({bytes})<={MAX_OBJECT_BYTES} THEN c.data END,nt.id,{field_text},({bytes}),CASE WHEN typeof(c.mod)='integer' THEN c.mod END,c.ord
        {FROM} LEFT JOIN notetypes nt ON nt.id=n.mid WHERE c.id=?1");
    let mut q=c.prepare(&sql).map_err(sql_error)?;
    let mut rows=q.query([id]).map_err(sql_error)?;let r=rows.next().map_err(sql_error)?.ok_or_else(unsupported)?;
    let bytes=usize::try_from(r.get::<_,i64>(12).map_err(sql_error)?).map_err(|_|unsupported())?;
    if bytes>MAX_OBJECT_BYTES {return Err(Error::too_large(bytes as u64,MAX_OBJECT_BYTES as u64,"working_set_bytes"));}
    charge_input(bytes)?;
    if STREAMING.with(|v|v.get()) {*work=0;}
    *work=work.checked_add(bytes).ok_or_else(too_large)?;
    if *work>128*1024*1024 {return Err(Error::too_large(*work as u64,128*1024*1024,"scan_bytes"));}
    let num=|n|r.get::<_,i64>(n).map_err(sql_error);
    let nid=num(0)?;let did=num(1)?;let odid=num(2)?;let mid=num(10)?;
    let kind=meguri_model::card::CardType::from_stored(num(3)?).ok_or_else(unsupported)?.stored();
    let queue=meguri_model::card::CardQueue::from_stored(num(4)?).ok_or_else(unsupported)?.stored();
    if nid<=0 || did<=0 || odid<0 || mid<=0 {return Err(unsupported());}
    let ivl=u32::try_from(num(7)?).map_err(|_|unsupported())?;let lapses=u32::try_from(num(8)?).map_err(|_|unsupported())?;
    let data:String=r.get(9).map_err(sql_error)?;let memory=Fields::parse(&data);
    if memory.stability.is_some_and(|s|!s.is_finite()) || memory.difficulty.is_some_and(|d|!d.is_finite()) {return Err(unsupported());}
    let ordinal=u16::try_from(num(14)?).map_err(|_|unsupported())?;
    Ok(CardRow {nid,did,odid,ordinal,kind,queue,due:num(5)?,odue:num(6)?,ivl,lapses,mid,memory,modified:r.get(13).map_err(sql_error)?,
        fields:if want_fields {Some(r.get(11).map_err(sql_error)?)}else{None}})
}
fn compact(c:&Connection,id:i64,args:&Value,t:&super::super::history::Timing,work:&mut usize)->Result<Value> {
    let names=args["fields"].as_array().filter(|names|!names.is_empty());
    let row=read_card(c,id,names.is_some(),work)?;let f=row.memory;
    let mut fields=BTreeMap::<String,String>::new();
    if let Some(names)=names {
        let text=row.fields.as_deref().ok_or_else(unsupported)?;
        for name in names {
            let name=name.as_str().ok_or_else(invalid)?;let normalized=name.nfc().collect::<String>();
            let ord:Option<i64>=c.query_row("SELECT ord FROM fields WHERE ntid=?1 AND name=?2 COLLATE unicase",params![row.mid,normalized],|r|r.get(0)).optional().map_err(sql_error)?;
            if let Some(ord)=ord {let ord=usize::try_from(ord).map_err(|_|unsupported())?;if ord>=MAX_FIELDS {return Err(unsupported());}
                let value=text.split('\u{1f}').nth(ord).ok_or_else(unsupported)?;fields.insert(name.into(),value.into());}
        }
    }
    Ok(json!({"card_id":id.to_string(),"note_id":row.nid.to_string(),"deck_id":(if row.odid!=0 {row.odid}else{row.did}).to_string(),"current_deck_id":row.did.to_string(),"note_type_id":row.mid.to_string(),"state":row.state(),"type":row.kind,"queue":row.queue,"state_basis":"stored","effective_queue":t.effective_queue(row.kind,row.queue,row.due,row.modified),
        "due":row.due,"due_unit":row.due_unit(),"home_due":row.home_due(),"home_due_unit":row.home_unit(),"interval":row.ivl,"interval_unit":"days","lapses":row.lapses,"stability":f.stability,"difficulty":f.difficulty,
        "retrievability":if row.kind!=0 {retrievability(f,row.home_due(),i64::from(row.ivl),i64::from(t.today),t.now).filter(|n|n.is_finite())}else{None},"template_ordinal":row.ordinal,"fields":fields}))
}
fn simulate(c:&Connection,ids:&[i64],args:&Value,t:&super::super::history::Timing)->Result<Value> {
    let days=args["days"].as_u64().unwrap_or(30) as usize;
    let retention=args["desired_retention"].as_f64().ok_or_else(invalid)? as f32;
    let new_per_day=args["new_per_day"].as_u64().ok_or_else(invalid)? as usize;
    let spread=args["backlog_spread_days"].as_u64().unwrap_or(1) as usize;
    let mut buckets=vec![(0usize,0usize);days];let mut new=0;let mut excluded=0;let mut missing=0;let mut overdue=0;let mut events=0;let mut work=0;
    for id in ids {
        let card=read_card(c,*id,false,&mut work)?;
        let queue=t.effective_queue(card.kind,card.queue,card.due,card.modified);
        if queue<0 {excluded+=1;continue;}
        if card.kind==0 {new+=1;continue;}
        let due=card.home_due();let seconds=if card.queue==queue {card.due_seconds()}else{matches!(card.kind,1|3) && due>1_000_000_000};
        let first=if seconds {collection_day_offset(due,t.next).max(0)}else{(due-i64::from(t.today)).max(0)} as usize;
        let mut first=first;
        let is_overdue=if seconds {due<t.now}else{due<i64::from(t.today)};
        if is_overdue {first=overdue%spread;overdue+=1;}
        let mut interval=card.ivl.max(1) as usize;
        if let Some(s)=card.memory.stability.filter(|n|n.is_finite() && *n>0.0) {
            let decay=card.memory.decay.unwrap_or(0.5);
            let d=s*(retention.powf(-1.0/decay)-1.0)/(0.9f32.powf(-1.0/decay)-1.0);
            if d.is_finite() && d>0.0 {interval=(d.round() as usize).max(1);}else{missing+=1;}
        }else{missing+=1;}
        while first<days {buckets[first].0+=1;events+=1;if events>2_000_000 {return Err(Error::too_large(events,2_000_000,"events"));}first=first.saturating_add(interval);}
    }
    for bucket in &mut buckets {
        let introduced=new.min(new_per_day);events+=introduced as u64;
        if events>2_000_000 {return Err(Error::too_large(events,2_000_000,"events"));}
        new-=introduced;bucket.1=introduced;
    }
    let per_day=buckets.into_iter().enumerate().map(|(day,(reviews,new))|json!({"collection_day":i64::from(t.today)+day as i64,"reviews":reviews,"new":new,"total":reviews+new})).collect::<Vec<_>>();
    Ok(json!({"estimate":true,"matching_count":ids.len(),"desired_retention":retention,"excluded_suspended_or_buried":excluded,"missing_memory_fallback":missing,"overdue_cards_spread":overdue,"new_remaining":new,
        "assumptions":["fixed synced localOffset collection day and rollover, UTC fallback; no DST/travel prediction","successful recall at unchanged stability/difficulty/decay; no FSRS memory growth or lapses","no normal deck limits or sibling burying","new cards contribute one introduction; learning steps and future new-card reviews are not predicted","missing or unusable memory uses current interval, minimum one day","overdue cards spread in ascending card ID order"],"day_boundary":t.value(),"burial_policy":t.burial_value(),"days":per_day}))
}

#[cfg(test)] mod tests;
