// SPDX-License-Identifier: MIT
//! Shared parameterized card predicates. No uploaded SQL is accepted. Scalar
//! callbacks are DIRECTONLY and bounded before decoding collection text.
use super::*;
#[cfg(meguri_native_server)]
mod scan_memory;
use rusqlite::{functions::{Context as FunctionContext, FunctionFlags}, types::{Value as Sql, ValueRef}};
use serde_json::Value;
use meguri_model::card_data::extractors::Fields;

#[cfg(meguri_native_server)]
std::thread_local! {
    static SCALAR_LIMIT:std::cell::Cell<Option<(u64,u64,&'static str)>>=const {std::cell::Cell::new(None)};
    static MATERIALIZED:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
    static STREAMING:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
    static INPUT_BYTES:std::cell::Cell<Option<u64>>=const {std::cell::Cell::new(None)};
}
#[cfg(meguri_native_server)]
const MAX_INPUT_BYTES:u64=128*1024*1024;
// Detached calls own their budget and diagnostics, including every early return.
// Other selectors/actions keep their existing limits.
#[cfg(meguri_native_server)]
pub(super) struct SearchScope;
#[cfg(meguri_native_server)]
impl SearchScope {
    pub(super) fn new(bounded:bool)->Self {
        SCALAR_LIMIT.with(|v|v.set(None));
        MATERIALIZED.with(|v|v.set(false));
        STREAMING.with(|v|v.set(false));
        scan_memory::reset();
        INPUT_BYTES.with(|v|v.set(if bounded {Some(0)}else{None}));Self
    }
    // Streaming predicates retain no collection text across callbacks. Sorts,
    // management and other reads continue using new(true)'s cumulative budget.
    pub(super) fn materialized()->Self {
        let scope=Self::new(true);MATERIALIZED.with(|v|v.set(true));scope
    }
    pub(super) fn streaming()->Self {
        let scope=Self::new(false);STREAMING.with(|v|v.set(true));scan_memory::start();scope
    }
}
#[cfg(meguri_native_server)]
impl Drop for SearchScope {
    fn drop(&mut self) {
        MATERIALIZED.with(|v|v.set(false));scan_memory::reset();STREAMING.with(|v|v.set(false));INPUT_BYTES.with(|v|v.set(None));SCALAR_LIMIT.with(|v|v.set(None));
    }
}
#[cfg(meguri_native_server)]
fn input_overflow(bytes:usize)->Option<(u64,u64)> {
    INPUT_BYTES.with(|v| {
        let actual=v.get()?.saturating_add(bytes as u64);v.set(Some(actual));
        (actual>MAX_INPUT_BYTES).then_some((actual,MAX_INPUT_BYTES))
    })
}
#[cfg(meguri_native_server)]
pub(super) fn charge_input(bytes:usize)->Result<()> {
    super::bulk::check_deadline().map_err(|error| {
        SCALAR_LIMIT.with(|slot|slot.set(error.mcp_size));error
    })?;
    let error=if STREAMING.with(|v|v.get()) {
        let actual=(bytes as u64).saturating_mul(64).saturating_add(34*1024*1024).saturating_add(scan_memory::retained() as u64);
        (actual>MAX_INPUT_BYTES).then(||Error::too_large(actual,MAX_INPUT_BYTES,"working_set_bytes"))
    } else {
        input_overflow(bytes).map(|(actual,limit)|Error::too_large(actual,limit,"scan_bytes"))
    };
    if let Some(error)=error {
        SCALAR_LIMIT.with(|slot|slot.set(error.mcp_size));
        return Err(error);
    }
    Ok(())
}
fn scalar_too_large(actual:u64,limit:u64)->rusqlite::Error {
    #[cfg(meguri_native_server)]
    SCALAR_LIMIT.with(|size|size.set(Some((actual,limit,"working_set_bytes"))));
    #[cfg(not(meguri_native_server))]
    let _=(actual,limit);
    rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_TOOBIG),None)
}
#[cfg(meguri_native_server)]
pub(super) fn take_limit_error()->Option<Error> {
    SCALAR_LIMIT.with(|v|v.take()).map(|(actual,limit,unit)|Error::too_large(actual,limit,unit))
}
#[cfg(meguri_native_server)]
fn scalar_input(bytes:usize)->rusqlite::Result<()> {
    charge_input(bytes).map_err(|error| {
        SCALAR_LIMIT.with(|slot|slot.set(error.mcp_size));
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_TOOBIG),None)
    })
}

pub(super) const HOME:&str="CASE WHEN c.odid!=0 THEN c.odid ELSE c.did END";
// Match inspect's tolerant signed-32-bit due values and SQLite interval cast.
pub(super) const CURRENT_DUE:&str="(CASE WHEN typeof(c.due)='integer' AND c.due BETWEEN -2147483648 AND 2147483647 THEN c.due ELSE 0 END)";
pub(super) const ORIGINAL_DUE:&str="(CASE WHEN typeof(c.odue)='integer' AND c.odue BETWEEN -2147483648 AND 2147483647 THEN c.odue ELSE 0 END)";
// Search P4 uses the stored due without compact projection's i32 coercion.
fn home_due_sql()->String {"(CASE WHEN c.odue!=0 THEN c.odue ELSE c.due END)".into()}
pub(super) const INTERVAL:&str="CAST(c.ivl AS INTEGER)";
pub(super) const FROM:&str="FROM cards c LEFT JOIN notes n ON n.id=c.nid";
pub(super) const MAX_MATCHES:usize=50_000;

fn scalar_error(message:&str)->rusqlite::Error {
    rusqlite::Error::UserFunctionError(Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData,message)))
}
fn text<'a>(ctx:&'a FunctionContext<'_>,index:usize)->rusqlite::Result<Option<&'a str>> {
    match ctx.get_raw(index) {
        ValueRef::Null=>Ok(None),
        ValueRef::Text(bytes)=>std::str::from_utf8(bytes).map(Some).map_err(|_|scalar_error("invalid collection text")),
        _=>Err(scalar_error("expected collection text")),
    }
}
fn int(ctx:&FunctionContext<'_>,index:usize)->rusqlite::Result<Option<i64>> {
    match ctx.get_raw(index) {
        ValueRef::Null=>Ok(None),ValueRef::Integer(n)=>Ok(Some(n)),
        _=>Err(scalar_error("expected collection integer")),
    }
}
// Aux data owns its reservation, so SQLite invalidation releases memory too.
struct ScalarRegex {
    regex: regex::Regex,
    #[cfg(meguri_native_server)]
    _reservation: scan_memory::Reservation,
}

fn scalar(ctx:&FunctionContext<'_>,op:u8)->rusqlite::Result<Sql> {
    // Reject malformed/oversized values as errors, including under NOT. A
    // false result here would silently broaden a negative selection.
    #[cfg(meguri_native_server)]
    if STREAMING.with(|v|v.get()) {
        // Bound all simultaneously live callback operands, including nested
        // field extraction. No cumulative allowance is granted to SQL sorts.
        let bytes=(0..ctx.len()).map(|index|match ctx.get_raw(index) {
            ValueRef::Text(bytes)|ValueRef::Blob(bytes)=>bytes.len(), _=>0
        }).fold(0usize,usize::saturating_add);
        scalar_input(bytes)?;
    }
    for index in 0..ctx.len() {
        if let ValueRef::Text(bytes)|ValueRef::Blob(bytes)=ctx.get_raw(index) {
            if bytes.len()>MAX_OBJECT_BYTES {
                return Err(scalar_too_large(bytes.len() as u64,MAX_OBJECT_BYTES as u64));
            }
            #[cfg(meguri_native_server)]
            if !STREAMING.with(|v|v.get()) {scalar_input(bytes.len())?;}
        }
        if let ValueRef::Text(bytes)=ctx.get_raw(index) {
            std::str::from_utf8(bytes).map_err(|_|scalar_error("invalid collection text"))?;
        }
    }
    let t=|index|text(ctx,index);
    let i=|index|int(ctx,index);
    Ok(match op {
        15=>return Err(scalar_too_large(i(0)?.unwrap_or(i64::MAX).max(0) as u64,MAX_OBJECT_BYTES as u64)),
        1|2|10|12=> {
            let (Some(stored),Some(needle))=(t(0)?,t(1)?) else {return Ok(Sql::Null);};
            let re=ctx.get_or_create_aux(1,|_|->rusqlite::Result<ScalarRegex> {
                #[cfg(meguri_native_server)]
                let reservation=scan_memory::Reservation::new()?;
                let pattern=if op==1 {regex::escape(needle)}else{needle.to_owned()};
                let mut builder=regex::RegexBuilder::new(&pattern);
                builder.case_insensitive(true).dot_matches_new_line(true).size_limit(256*1024);
                #[cfg(meguri_native_server)]
                if STREAMING.with(|v|v.get()) {builder.dfa_size_limit(256*1024);}
                let regex=builder.build().map_err(|e|rusqlite::Error::UserFunctionError(Box::new(e)))?;
                Ok(ScalarRegex { regex, #[cfg(meguri_native_server)] _reservation:reservation })
            })?;
            // Deck names use U+001F as hierarchy separators. Only note-field
            // predicates split on it; whole-text patterns must retain it.
            Sql::Integer(i64::from(if op==2 {re.regex.is_match(stored)}else if op==12 {read::tag_list(stored).iter().any(|tag|re.regex.is_match(tag))}else{stored.split('\u{1f}').any(|field|re.regex.is_match(field))}))
        }
        3=> {
            let (Some(stored),Some(tag))=(t(0)?,t(1)?) else {return Ok(Sql::Null);};
            Sql::Integer(i64::from(read::tag_list(stored).iter().any(|s|unicase::UniCase::new(s.as_str())==unicase::UniCase::new(tag))))
        }
        4|5=> {
            let (Some(stored),Some(ord))=(t(0)?,i(1)?) else {return Ok(Sql::Null);};
            if !(0..MAX_FIELDS as i64).contains(&ord) {return Ok(Sql::Null);}
            let Some(field)=stored.split('\u{1f}').nth(ord as usize) else {return Ok(Sql::Null);};
            if op==4 {Sql::Text(field.into())}else {
                field.trim().parse::<f64>().ok().filter(|n|n.is_finite()).map(Sql::Real).unwrap_or(Sql::Null)
            }
        }
        6=> {
            let f=Fields::parse(t(0)?.unwrap_or(""));
            match t(1)? {Some("s")=>f.stability,Some("d")=>f.difficulty,Some("decay")=>f.decay,_=>None}
                .filter(|f|!f.is_nan()).map(|f|Sql::Real(f64::from(f))).unwrap_or(Sql::Null)
        }
        7|8=> {
            let (Some(due),Some(ivl),Some(today),Some(now))=(i(1)?,i(2)?,i(3)?,i(4)?) else {return Ok(Sql::Null);};
            let f=Fields::parse(t(0)?.unwrap_or(""));
            let r=if op==7 {retrievability(f,due,ivl,today,now)}else{relative(f,due,ivl,today,now)};
            r.filter(|n|!n.is_nan()).map(|n|Sql::Real(f64::from(n))).unwrap_or(Sql::Null)
        }
        9=> {
            let (Some(id),Some(salt))=(i(0)?,i(1)?) else {return Ok(Sql::Null);};
            // sched/orders O1, signed FNV tie break.
            let hash=id.to_le_bytes().into_iter().chain(salt.to_le_bytes()).fold(0xcbf29ce484222325u64,|h,b|(h^u64::from(b)).wrapping_mul(0x100000001b3));
            Sql::Integer(hash as i64)
        }
        13|14=> {
            let Some(stored)=t(0)? else {return Ok(Sql::Null);};
            Sql::Integer(i64::from(if op==14 {stored.is_empty()}else{!stored.trim().is_empty()}))
        }
        #[cfg(meguri_native_server)]
        16=> {
            let ValueRef::Blob(bytes)=ctx.get_raw(0) else {return Err(scalar_error("expected notetype config"));};
            let config=meguri_model::proto::ProtoBlob::<meguri_model::proto::notetype::NotetypeConfig>::decode(bytes)
                .map_err(|_|scalar_error("invalid notetype config"))?;
            Sql::Integer(i64::from(config.kind==1))
        }
        _=>Sql::Null,
    })
}
pub(super) fn register(c:&Connection)->Result<()> {
    // The final callback marks a fully installed set on this connection. Never
    // replace callbacks while an outer statement is using them (nested reads
    // and selector revision checks can re-enter compilation). Connections are
    // exclusively owned; no process/thread-local connection cache is needed.
    let installed:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_function_list WHERE name='mg_empty_tags' AND narg=1 AND builtin=0)",[],|r|r.get(0)).map_err(sql_error)?;
    if installed {return Ok(());}
    #[cfg(meguri_native_server)]
    c.create_scalar_function("mg_bulk_cloze",1,FunctionFlags::SQLITE_UTF8|FunctionFlags::SQLITE_DETERMINISTIC|FunctionFlags::SQLITE_DIRECTONLY,
        |ctx|scalar(ctx,16)).map_err(sql_error)?;
    #[cfg(meguri_native_server)]
    c.create_scalar_function("mg_oversized",1,FunctionFlags::SQLITE_UTF8|FunctionFlags::SQLITE_DETERMINISTIC|FunctionFlags::SQLITE_DIRECTONLY,
        |ctx|scalar(ctx,15)).map_err(sql_error)?;
    for (name,n,op) in [("mg_literal",2,1u8),("mg_pattern",2,2),("mg_tag",2,3),("mg_field",2,4),("mg_number",2,5),("mg_memory",2,6),("mg_retrievability",5,7),("mg_relative",5,8),("mg_order_hash",2,9),("mg_fields_pattern",2,10),("mg_tags_pattern",2,12),("mg_has_tags",1,13),("mg_empty_tags",1,14)] {
        c.create_scalar_function(name,n,FunctionFlags::SQLITE_UTF8|FunctionFlags::SQLITE_DETERMINISTIC|FunctionFlags::SQLITE_DIRECTONLY,
            move |ctx|scalar(ctx,op)).map_err(sql_error)?;
    }Ok(())
}
fn collection_day_offset(due:i64,next:i64)->i64 {due.saturating_sub(next).div_euclid(86400)+1}
// X5/X6: all operations intentionally round in binary32, including the
// wrapped/saturating seconds and the historical default decay of 0.5.
fn curve(s:f32,t:f32,decay:f32)->f32 {(t/s*(0.9f32.powf(-1.0/decay)-1.0)+1.0).powf(-decay)}
pub(super) fn retrievability(f:Fields,due:i64,ivl:i64,today:i64,now:i64)->Option<f32> {
    let (Some(s),Some(_))=(f.stability,f.difficulty) else {return None;};
    let seconds=if let Some(last)=f.last_review_secs {(now as u32).saturating_sub(last as u32)}
        else if due>365000 {(now as u32).saturating_sub((due as u32).saturating_sub(ivl as u32))}
        else {(today as u32).saturating_sub((due as u32).saturating_sub(ivl as u32)).wrapping_mul(86400)};
    Some(curve(s,seconds as f32/86400.0,f.decay.unwrap_or(0.5)))
}
fn relative(f:Fields,due:i64,ivl:i64,today:i64,now:i64)->Option<f32> {
    let e0=if due>365000 {(now as u32).saturating_sub(due as u32)} else {(today as u32).saturating_sub(due.saturating_sub(ivl) as u32).wrapping_mul(86400)};
    Some(if let (Some(_),Some(_),Some(dr))=(f.stability,f.difficulty,f.desired_retention) {
        let r=retrievability(f,due,ivl,today,now)?.max(0.0001);
        let p= -1.0/f.decay.unwrap_or(0.5);
        -(r.powf(p)-1.0)/(dr.max(0.0001).powf(p)-1.0)
    } else {-((e0/86400) as f32+0.001)/(ivl as f32).max(1.0)})
}

pub(super) struct Predicate {pub sql:String,pub values:Vec<Sql>}
impl Predicate {
    fn new()->Self {Self {sql:"1".into(),values:vec![]}}
    pub fn bind(&mut self,v:impl Into<Sql>)->String {self.values.push(v.into());format!("?{}",self.values.len())}
    pub(super) fn and(&mut self,s:String) {self.sql=format!("({}) AND ({s})",self.sql);}
    pub fn count(&self,c:&Connection)->Result<u64> {
        let count:i64=c.query_row(&format!("SELECT count(*) {FROM} WHERE {}",self.sql),
            rusqlite::params_from_iter(&self.values),|r|r.get(0)).map_err(sql_error)?;
        u64::try_from(count).map_err(|_|unsupported())
    }
    pub fn ids(&self,c:&Connection,after:i64,limit:usize,order:&str)->Result<Vec<i64>> {
        let mut values=self.values.clone();values.push(Sql::Integer(after));values.push(Sql::Integer(limit as i64));
        let sql=format!("SELECT c.id {FROM} WHERE ({}) AND c.id>?{} ORDER BY {order} LIMIT ?{}",self.sql,values.len()-1,values.len());
        let mut q=c.prepare(&sql).map_err(sql_error)?;
        let rows=q.query_map(rusqlite::params_from_iter(values),|r|r.get(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        Ok(rows)
    }
}
pub(super) fn bounded_column(column:&str)->String {
    #[cfg(meguri_native_server)]
    if STREAMING.with(|v|v.get()) || MATERIALIZED.with(|v|v.get()) {
        return format!("CASE WHEN {column} IS NULL OR octet_length({column})<={MAX_OBJECT_BYTES} THEN {column} ELSE mg_oversized(octet_length({column})) END");
    }
    column.to_owned()
}
// Match the candidate card's template, including the sole cloze template for
// every stored cloze ordinal. Both bulk template_name and native card: names
// use this bounded correlated lookup; names remain bound exact values.
#[cfg(meguri_native_server)]
pub(super) fn template_name(p:&mut Predicate,name:&str)->String {
    let b=p.bind(name.to_owned());let config=bounded_column("nt.config");
    format!("CASE WHEN c.id IS NOT NULL THEN EXISTS(SELECT 1 FROM templates t JOIN notetypes nt ON nt.id=t.ntid WHERE t.ntid=n.mid AND t.name={b} COLLATE unicase AND (t.ord=c.ord OR (t.ord=0 AND mg_bulk_cloze({config})))) END")
}
fn guard_columns(sql:&str)->String {
    ["n.flds","n.tags","c.data"].iter().fold(sql.to_owned(),|sql,col|sql.replace(col,&bounded_column(col)))
}
pub(super) fn structured(c:&Connection,args:&Value)->Result<Predicate> {
    let mut p=structured_inner(c,args)?;p.sql=guard_columns(&p.sql);Ok(p)
}
fn structured_inner(c:&Connection,args:&Value)->Result<Predicate> {
    register(c)?;
    let mut p=Predicate::new();
    for (key,col) in [("note_id","c.nid"),("home_deck_id",HOME),("current_deck_id","c.did"),("note_type_id","n.mid"),("template_ordinal","c.ord"),("flag","(c.flags & 7)")] {
        if let Some(v)=args.get(key) {
            let n=if let Some(s)=v.as_str() {input::id(s)?} else {v.as_i64().ok_or_else(invalid)?};
            let b=p.bind(n);
            p.and(if key=="home_deck_id" {format!("((c.odid=0 AND c.did={b}) OR (c.odid!=0 AND c.odid={b}))")}else{format!("{col}={b}")});
        }
    }
    if let Some(s)=args["state"].as_str() {p.and(state(s)?.into());}
    for (key,col,op) in [("due_min",CURRENT_DUE,">="),("due_max",CURRENT_DUE,"<="),("interval_min",INTERVAL,">="),("interval_max",INTERVAL,"<="),("lapses_min","c.lapses",">="),("lapses_max","c.lapses","<=")] {
        if let Some(n)=args[key].as_i64() {let b=p.bind(n);p.and(format!("{col}{op}{b}"));}
    }
    if let Some(q)=args["query"].as_str() {let b=p.bind(q.to_owned());p.and(format!("mg_literal(n.flds,{b})"));}
    if let Some(tag)=args["tag"].as_str() {let b=p.bind(super::write::normalize_tag(tag));p.and(format!("mg_tag(n.tags,{b})"));}
    Ok(p)
}
fn state(s:&str)->Result<&'static str> {Ok(match s {
    "new"=>"c.type=0","learning"=>"c.type=1","review"=>"c.type=2","relearning"=>"c.type=3",
    "suspended"=>"c.queue=-1","buried"=>"c.queue IN (-2,-3)",_=>return Err(invalid()),
})}

#[cfg(meguri_native_server)]
mod advanced;
#[cfg(meguri_native_server)]
pub(super) use advanced::*;
