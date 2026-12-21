// SPDX-License-Identifier: MIT
//! Native M12 registry and deterministic domain dispatch. No OAuth or filesystem
//! selectors are accepted here. The adapter owns authority and snapshot staging.
use super::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

pub(crate) mod images;
pub(crate) mod journal;
pub(crate) mod append;
pub(crate) mod startup;
pub(crate) mod projection;
mod tracking;
pub(crate) mod targeted;
mod selection;
pub(crate) mod summary;
#[cfg(test)] mod tests;
#[cfg(test)] mod targeted_tests;

pub(crate) const DESTRUCTIVE_RECOVERY_QUALIFIED: bool = true;

pub(crate) const PLAN_SECONDS: i64 = 600;
pub(crate) const RETRY_SECONDS: i64 = 86_400;
pub(crate) const MAX_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_CHANGES: usize = 30_000;
pub(crate) const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

type Descriptor = (&'static str, &'static str, Value);
type Patterns = BTreeMap<String, Option<regex::Regex>>;
#[derive(Clone, Copy)]
enum Domain { Batch, Organization, Authoring, Manual, Plan }
struct Registry {
    domains: Vec<Descriptor>,
    routes: std::collections::BTreeMap<&'static str, Domain>,
    descriptors: Vec<Descriptor>,
    patterns: Patterns,
}
static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut domains = Vec::new();
    let mut routes = std::collections::BTreeMap::new();
    // Registry collisions are a source integration error; never choose one.
    let mut names = BTreeSet::from([
        "download_notes", "list_decks_and_note_types", "create_note", "edit_note",
        "download_collection", "prepare_media_upload", "store_media",
    ]);
    reserve_names(&mut names, &Backend::read_descriptors());
    reserve_names(&mut names, &build_descriptors(&[]));
    for (domain, entries) in [
        (Domain::Batch, super::batch::descriptors()),
        (Domain::Organization, super::organization::descriptors()),
        (Domain::Authoring, super::authoring::descriptors()),
        (Domain::Manual, super::manual::descriptors()),
    ] {
        reserve_names(&mut names, &entries);
        for (name, description, schema) in entries {
            if gated_name(name) {continue;}
            if let Some(schema) = safe_schema(&selection::schema(name,schema)) {
                domains.push((name, description, schema));
                routes.insert(name, domain);
            }
        }
    }
    domains.push(("atomic_plan","Preview up to 16 ordered manage_tags, set_card_state, move_cards and set_due_date actions as one atomic journaled plan. Each action supports explicit targets or an exclusive search selector. All succeed together or roll back together. No nested plans or arbitrary tools.",selection::plan_schema()));
    routes.insert("atomic_plan",Domain::Plan);
    let descriptors = build_descriptors(&domains);
    // Compile only server-owned schemas, once. This initializer never calls
    // admission or any helper that reads REGISTRY.
    let mut patterns = Patterns::new();
    for (_, _, schema) in &descriptors { collect_patterns(schema, &mut patterns); }
    assert!(patterns.values().all(Option::is_some));
    Registry {domains, routes, descriptors, patterns}
});
fn reserve_names(names: &mut BTreeSet<&'static str>, entries: &[Descriptor]) {
    for (name, _, schema) in entries {
        assert!(names.insert(*name) && schema["type"] == "object", "invalid MCP tool registry");
    }
}
fn collect_patterns(schema: &Value, patterns: &mut Patterns) {
    if let Some(pattern) = schema["pattern"].as_str() {
        patterns.entry(pattern.to_owned()).or_insert_with(|| regex::Regex::new(pattern).ok());
    }
    if let Some(properties) = schema["properties"].as_object() {
        for child in properties.values() { collect_patterns(child, patterns); }
    }
    for key in ["items", "additionalProperties", "propertyNames"] {
        if let Some(child) = schema.get(key) { collect_patterns(child, patterns); }
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(children) = schema[key].as_array() {
            for child in children { collect_patterns(child, patterns); }
        }
    }
}
pub(crate) fn domains() -> &'static [Descriptor] { &REGISTRY.domains }
fn domain(name: &str) -> Option<&'static Descriptor> {
    domains().iter().find(|d| d.0 == name)
}
fn tool(name: &str) -> Option<&'static Descriptor> {
    REGISTRY.descriptors.iter().find(|d| d.0 == name)
}
fn destructive_name(name:&str)->bool {
    matches!(name,"delete_notes"|"merge_notes"|"delete_decks"|"forget_cards"|"manage_empty_cards")
}
fn gated_name(name:&str)->bool {gated_name_for(name,DESTRUCTIVE_RECOVERY_QUALIFIED)}
fn gated_name_for(name:&str,qualified:bool)->bool {
    // Structural operations remain withheld even after recovery qualification.
    (name.split('_').any(|part|matches!(part,"delete"|"merge"|"forget"))
        && !destructive_name(name)) || (!qualified && destructive_name(name))
}
fn gated_mode(value:&Value)->bool {gated_mode_for(value,DESTRUCTIVE_RECOVERY_QUALIFIED)}
fn gated_mode_for(value:&Value,qualified:bool)->bool {value.as_str().is_some_and(|s|
    gated_name_for(s,qualified) || (s=="remove" && !qualified))}
fn safe_schema(schema:&Value)->Option<Value> {safe_schema_for(schema,DESTRUCTIVE_RECOVERY_QUALIFIED)}
fn safe_schema_for(schema:&Value,qualified:bool)->Option<Value> {
    fn walk(schema:&Value,control:bool,qualified:bool)->Option<Value> {
        let mut s=schema.clone();
        // Only typed discriminators describe operations. Enums and constants
        // in user data (field names, mappings, text) are not destructive modes.
        if control {
            if s.get("const").is_some_and(|v|gated_mode_for(v,qualified)) {return None;}
            if let Some(values)=s.get_mut("enum").and_then(Value::as_array_mut) {
                values.retain(|v|!gated_mode_for(v,qualified));if values.is_empty() {return None;}
            }
        }
        for key in ["oneOf","anyOf"] {
            if let Some(values)=s.get_mut(key).and_then(Value::as_array_mut) {
                *values=values.iter().filter_map(|v|walk(v,control,qualified)).collect();
                if values.is_empty() {return None;}
            }
        }
        if let Some(values)=s.get_mut("allOf").and_then(Value::as_array_mut) {
            for value in values {*value=walk(value,control,qualified)?;}
        }
        if let Some(properties)=s.get_mut("properties").and_then(Value::as_object_mut) {
            for (key,value) in properties {
                *value=walk(value,matches!(key.as_str(),"mode"|"action"|"operation"|"kind"|"op"),qualified)?;
            }
        }
        if let Some(items)=s.get_mut("items") {*items=walk(items,false,qualified)?;}
        Some(s)
    }
    walk(schema,false,qualified)
}

fn unsafe_mode(args:&Value)->bool {
    let Some(map)=args.as_object() else {return false;};
    // The root is a typed action; preview_changes adds exactly one typed
    // arguments node. Nested discriminators are constrained by safe_schema.
    // Never recursively interpret user-authored maps as operation controls.
    map.iter().any(|(key,value)|matches!(key.as_str(),"mode"|"action"|"operation"|"kind"|"op") && gated_mode(value))
        || (map.get("action").is_some_and(Value::is_string)
            && map.get("arguments").is_some_and(unsafe_mode))
}
fn revision_schema()->Value {
    let mut schema=handle();
    schema["description"]=json!("Optional collection revision token from a management preview's expected_revision. Object revisions such as note type readback.revision are not collection revisions. Omit to capture the current collection revision; apply still rejects stale plans. If mismatched, omit this value and preview again, or use a fresh collection revision.");
    schema
}
pub(crate) fn collection_revision_conflict()->Error {
    let mut error=Error::new("conflict");error.field=Some("expected_revision");error
}
/// Authorization always uses Manage; busy classification follows parsed mode.
pub(crate) fn writes(name:&str)->bool {name=="apply_changes"}
fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn handle() -> Value { json!({"type":"string","minLength":43,"maxLength":43,"pattern":"^[A-Za-z0-9_-]{43}$"}) }
pub(crate) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    REGISTRY.descriptors.clone()
}
fn build_descriptors(domains: &[Descriptor]) -> Vec<Descriptor> {
    let mut out = vec![
        ("preview_changes", "Preview one typed action on a committed snapshot. expected_revision is an optional collection revision token, never an object revision such as note type readback.revision. Omit it to capture the current collection revision; when supplied, a mismatched revision is rejected. The server always enforces the captured revision at apply. Never commits collection changes. The frozen plan expires within ten minutes; inspect exact losses and affected identities before apply_changes.", object(json!({"action":{"type":"string","enum":domains.iter().map(|d|d.0).collect::<Vec<_>>()},"arguments":{"type":"object","additionalProperties":true},"expected_revision":revision_schema()}), &["action","arguments"])),
        ("apply_changes", "Commit an unchanged, unexpired preview atomically. Use a unique caller request_id; identical retries recover the same durable receipt for 24 hours. Stale dependencies refuse the whole plan. Appending note-type fields publishes a new generation and requires a one-way full sync: sync all devices before apply, then download the server collection on every device. Unsynced device edits risk loss. Other structural operations are withheld.", object(json!({"plan_id":handle(),"request_id":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9._:-]+$"}}), &["plan_id","request_id"])),
        ("get_operation", "Read only this grant's durable operation receipt, including indeterminate crash recovery status. backup_required is the legacy compatibility name for safety_capture_required: mandatory server capture. backup_recovery_required means recovery needs a safety_point or independent_backup when undo is unsupported. recovery_source identifies undo, safety_point, independent_backup or none; backup_retained records retained server safety evidence. No-op and proven not_committed receipts need no recovery. undo_expires_at is null unless committed with undo support. Never retries an ambiguous write.", object(json!({"operation_id":handle()}), &["operation_id"])),
        ("list_operations", "Page only this grant's receipts in creation order, with an opaque publication-bound cursor. backup_required is the legacy compatibility name for safety_capture_required: mandatory server capture. backup_recovery_required means recovery needs a safety_point or independent_backup when undo is unsupported. recovery_source identifies undo, safety_point, independent_backup or none; backup_retained records retained server safety evidence. No-op and proven not_committed receipts need no recovery. undo_expires_at is null unless committed with undo support. Terminal receipts expire after 24 hours; unresolved intents retain their write fence.", object(json!({"limit":{"type":"integer","minimum":1,"maximum":50},"cursor":{"type":"string","maxLength":4096}}), &[])),
        ("undo_operation", "Prepare a compensating preview for an eligible operation within ten minutes. Supports existing note field/tag and card flag/home-deck changes only, with exact post-state and dependency checks. Preserves unrelated later rows. Apply the returned plan with apply_changes. Other changes require backup recovery.", object(json!({"operation_id":handle()}), &["operation_id"])),
    ];
    out.extend(domains.iter().cloned().map(|(name,description,mut schema)| {
        add_revision(&mut schema);
        (name,description,schema)
    }));
    out
}
fn add_revision(schema:&mut Value) {
    schema["properties"]["expected_revision"]=revision_schema();
    if let Some(max)=schema["maxProperties"].as_u64() {schema["maxProperties"]=json!(max+1);}
    for key in ["oneOf","anyOf","allOf"] {
        if let Some(branches)=schema.get_mut(key).and_then(Value::as_array_mut) {
            for branch in branches {add_revision(branch);}
        }
    }
}
pub(crate) fn known(name: &str) -> bool { tool(name).is_some() }

/// The wire's duplicate-preserving parser runs before this Value-based check.
/// Domain executors also deserialize typed arguments inside their transaction.
pub(crate) fn validate(name: &str, args: &Value) -> Result<()> {
    input::bounded_input(args)?;
    if unsafe_mode(args) {return Err(invalid());}
    let schema = &tool(name).ok_or_else(invalid)?.2;
    if !matches_schema_with_patterns(schema,args,0,&REGISTRY.patterns) { return Err(invalid()); }
    if name == "preview_changes" {
        let domain = domain(args["action"].as_str().ok_or_else(invalid)?).ok_or_else(invalid)?;
        if !matches_schema_with_patterns(&domain.2,&args["arguments"],0,&REGISTRY.patterns) { return Err(invalid()); }
    }
    if name=="atomic_plan" || (name=="preview_changes" && args["action"]=="atomic_plan") {
        selection::validate_plan(if name=="preview_changes" {&args["arguments"]}else{args})?;
    }
    Ok(())
}
// Generated tests may supply schemas absent from the fixed catalog. Compile
// those locally without extending the production registry or retaining input.
#[cfg(test)]
fn matches_schema(s: &Value, v: &Value, depth: usize) -> bool {
    let mut patterns = Patterns::new();
    collect_patterns(s, &mut patterns);
    matches_schema_with_patterns(s, v, depth, &patterns)
}
fn matches_schema_with_patterns(s: &Value, v: &Value, depth: usize, patterns: &Patterns) -> bool {
    if depth > 16 || v.is_null() || s == &Value::Bool(false) { return false; }
    if s == &Value::Bool(true) { return match v {Value::Object(m)=>m.values().all(|v|matches_schema_with_patterns(s,v,depth+1,patterns)),Value::Array(a)=>a.iter().all(|v|matches_schema_with_patterns(s,v,depth+1,patterns)),_=>true}; }
    if let Some(options)=s.get("anyOf").and_then(Value::as_array) {
        if !options.iter().any(|s|matches_schema_with_patterns(s,v,depth+1,patterns)) { return false; }
    }
    if let Some(options)=s.get("oneOf").and_then(Value::as_array) {
        if options.iter().filter(|s|matches_schema_with_patterns(s,v,depth+1,patterns)).count()!=1 { return false; }
    }
    if let Some(options)=s.get("allOf").and_then(Value::as_array) {
        if !options.iter().all(|s|matches_schema_with_patterns(s,v,depth+1,patterns)) { return false; }
    }
    if s.get("const").is_some_and(|x|x!=v) || s.get("enum").and_then(Value::as_array).is_some_and(|xs|!xs.contains(v)) { return false; }
    if let Some(t)=s["type"].as_str() {
        if !match t { "object"=>v.is_object(),"array"=>v.is_array(),"string"=>v.is_string(),"integer"=>v.as_i64().is_some() || v.as_u64().is_some(),"number"=>v.is_number(),"boolean"=>v.is_boolean(),_=>false } { return false; }
    }
    let bounds=|n:usize,min:&str,max:&str| s[min].as_u64().is_none_or(|m|n as u64>=m) && s[max].as_u64().is_none_or(|m|n as u64<=m);
    match v {
        Value::Object(map) => {
            if !bounds(map.len(),"minProperties","maxProperties") || s["required"].as_array().is_some_and(|r|r.iter().any(|k|k.as_str().is_none_or(|k|!map.contains_key(k)))) {return false;}
            for (key,value) in map {
                if let Some(names)=s.get("propertyNames") { if !matches_schema_with_patterns(names,&json!(key),depth+1,patterns) {return false;} }
                let allow=Value::Bool(true);
                let sub=s["properties"].get(key).or_else(||s.get("additionalProperties")).unwrap_or(&allow);
                if !matches_schema_with_patterns(sub,value,depth+1,patterns) {return false;}
            }
            if let Some(deps)=s["dependentRequired"].as_object() { for (key,req) in deps { if map.contains_key(key) && req.as_array().is_none_or(|r|r.iter().any(|k|k.as_str().is_none_or(|k|!map.contains_key(k)))) {return false;} } }
        }
        Value::Array(xs) => {
            if !bounds(xs.len(),"minItems","maxItems") || xs.iter().any(|x|!matches_schema_with_patterns(s.get("items").unwrap_or(&Value::Bool(true)),x,depth+1,patterns)) {return false;}
            if s["uniqueItems"] == true {
                if xs.iter().all(Value::is_string) {
                    let mut seen = HashSet::with_capacity(xs.len());
                    if !xs.iter().all(|x|seen.insert(x.as_str().unwrap())) {return false;}
                } else if xs.iter().enumerate().any(|(i,x)|xs[..i].contains(x)) {return false;}
            }
        }
        Value::String(x) => {
            if !bounds(x.chars().count(),"minLength","maxLength") {return false;}
            if let Some(pattern)=s["pattern"].as_str() {
                if !patterns.get(pattern).and_then(Option::as_ref).is_some_and(|p|p.is_match(x)) {return false;}
            }
        }
        Value::Number(x) => { let n=x.as_f64().unwrap_or(f64::NAN); if s["minimum"].as_f64().is_some_and(|m|n<m) || s["maximum"].as_f64().is_some_and(|m|n>m) {return false;} }
        _ => {}
    }
    true
}

pub(crate) fn execute_domain(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value, runtime: &impl WriteRuntime) -> Result<Value> {
    let schema=&domain(name).ok_or_else(invalid)?.2;
    if unsafe_mode(args) || !matches_schema_with_patterns(schema,args,0,&REGISTRY.patterns) {return Err(invalid());}
    if let Some(result)=selection::execute(backend,c,ctx,name,args,runtime)? {return Ok(result);}
    match REGISTRY.routes.get(name).copied().ok_or_else(invalid)? {
    Domain::Plan => Err(invalid()),
    Domain::Batch => {
        let mut result=super::batch::execute(backend,c,ctx,name,args,runtime)?;
        // Batch's changed count describes notes; registry writes are separate
        // effective changes even when every note already has the requested tag.
        let changed=result["changed"].as_u64().ok_or_else(unsupported)?;
        let registered=result["counts"]["tags_registered"].as_u64().ok_or_else(unsupported)?;
        result["changed"]=json!(changed.checked_add(registered).ok_or_else(too_large)?);
        if result.get("affected").is_none() {
            result["affected"]=json!({"note_ids":result["affected_note_ids"],"card_ids":result["affected_card_ids"],"tags_registered":registered});
        }
        Ok(result)
    }
    Domain::Organization => super::organization::execute(backend,c,ctx,name,args,runtime),
    Domain::Authoring => super::authoring::execute(backend,c,ctx,name,args,runtime),
    Domain::Manual => super::manual::execute(backend,c,ctx,name,args,runtime),
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Tape { pub now: i64, pub random: Vec<u64>, pub positions: Vec<(u32,u32)> }
pub(crate) struct Recording<'a,R> { source: &'a R, tape: RefCell<Tape> }
impl<'a,R:WriteRuntime> Recording<'a,R> {
    pub fn new(source:&'a R)->Result<Self> {Ok(Self {source,tape:RefCell::new(Tape {now:source.now_millis()?,random:vec![],positions:vec![]})})}
    pub fn finish(self)->Tape {self.tape.into_inner()}
}
impl<R:WriteRuntime> WriteRuntime for Recording<'_,R> {
    fn now_millis(&self)->Result<i64> {Ok(self.tape.borrow().now)}
    fn guid_random_u64(&self)->Result<u64> {let mut t=self.tape.borrow_mut();if t.random.len()>=MAX_CHANGES {return Err(too_large());}let n=self.source.guid_random_u64()?;t.random.push(n);Ok(n)}
    fn random_position(&self,counter:u32)->Result<u32> {let mut t=self.tape.borrow_mut();if t.positions.len()>=MAX_CHANGES {return Err(too_large());}let n=self.source.random_position(counter)?;t.positions.push((counter,n));Ok(n)}
}
pub(crate) struct Replay<'a> { tape:&'a Tape, random:Cell<usize>, positions:Cell<usize> }
impl<'a> Replay<'a> {
    pub fn new(tape:&'a Tape)->Self {Self {tape,random:Cell::new(0),positions:Cell::new(0)}}
    pub fn complete(&self)->Result<()> {if self.random.get()==self.tape.random.len() && self.positions.get()==self.tape.positions.len() {Ok(())} else {Err(conflict())}}
}
impl WriteRuntime for Replay<'_> {
    fn now_millis(&self)->Result<i64> {Ok(self.tape.now)}
    fn guid_random_u64(&self)->Result<u64> {let i=self.random.get();let n=*self.tape.random.get(i).ok_or_else(conflict)?;self.random.set(i+1);Ok(n)}
    fn random_position(&self,counter:u32)->Result<u32> {let i=self.positions.get();let (p,n)=*self.tape.positions.get(i).ok_or_else(conflict)?;if p!=counter {return Err(conflict());}self.positions.set(i+1);Ok(n)}
}

pub(crate) fn expected_revision(_backend:&Backend,c:&Connection,ctx:&Context)->Result<String> {
    let stamp:(i64,i64,i64)=c.query_row("SELECT mod,usn,scm FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_error)?;
    // Durable plans must survive the service's intentional note-token key rotation.
    tokens::shape(&(ctx,stamp))
}
pub(crate) fn expires_at(seconds:i64)->Result<String> {
    time::OffsetDateTime::from_unix_timestamp(seconds).map_err(|_|unsupported())?.format(&time::format_description::well_known::Rfc3339).map_err(|_|unsupported())
}

pub(crate) fn dependencies(image:&images::Image)->Result<String> {
    tokens::shape(&image.tables.iter().filter(|t|!matches!(t.layout.table.as_str(),"notes"|"cards"|"col"|"revlog"|"graves")).collect::<Vec<_>>())
}
/// Runs exclusively on the private staged snapshot. The exact executor and its
/// captured runtime are reused under the live SQLite writer by apply().
pub(crate) fn prepare(backend:&Backend,c:&mut Connection,binding:journal::Binding,action:String,arguments:Value,undo:Option<Vec<images::Change>>,runtime:&impl WriteRuntime)->Result<journal::Plan> {
    let work=WorkBudget::for_action(c,&action,&arguments)?;
    prepare_using(backend,work.0,binding,action,arguments,undo,runtime,|b,c,ctx,name,args,r|execute_domain(b,c,ctx,name,args,r))
}
fn prepare_using<R:WriteRuntime>(backend:&Backend,c:&Connection,binding:journal::Binding,action:String,arguments:Value,undo:Option<Vec<images::Change>>,runtime:&R,execute:impl FnOnce(&Backend,&Connection,&Context,&str,&Value,&Recording<'_,R>)->Result<Value>)->Result<journal::Plan> {
    let before=images::metadata(c)?;
    let dependencies=dependencies(&before)?;
    let tracking=tracking::Tracking::install(c)?;
    let before_revision=expected_revision(backend,c,&binding.context)?;
    let runtime=Recording::new(runtime)?;
    c.execute_batch("BEGIN IMMEDIATE").map_err(sql_error)?;
    let result=(|| {
        tracking.isolate(c)?;
        let result=if let Some(changes)=&undo {images::compensate(c,changes,runtime.now_millis()?)}
            else {execute(backend,c,&binding.context,&action,&arguments,&runtime)}?;
        validate_result(&result)?;
        let changes=tracking.changes(c)?;
        images::outgoing(c,&changes)?;
        if !changes.is_empty() && (append::requested(&action,&arguments) || targeted::mandatory_backup(&action,&arguments) || destructive_name(&action) || (action=="manage_tags" && arguments["mode"]=="remove")
            || changes.iter().any(|ch|ch.after.is_none())) {
            images::recoverable_size(c)?;
        }
        let post_revision=expected_revision(backend,c,&binding.context)?;
        if changes.is_empty() != (result["changed"].as_u64()==Some(0)) {return Err(unsupported());}
        if !changes.is_empty() && post_revision==before_revision {return Err(unsupported());}
        Ok((result,changes,post_revision))
    })();
    let result=result.map_err(|e|tracking.error(c,e));
    // Disable our triggers before rollback restores uploaded schema programs.
    tracking.deactivate(c)?;
    // Roll back even a failed executor; never use its snapshot again on error.
    c.execute_batch("ROLLBACK").map_err(sql_error)?;
    tracking.remove(c)?;
    let (result,changes,post_revision)=result?;
    let expires=crate::accounts::now()+PLAN_SECONDS;
    let plan=journal::Plan {binding,action,arguments,expected_revision:before_revision,post_revision,tape:runtime.finish(),changes,result,expires,dependencies,undo,safety:None};
    plan.preview(&"p".repeat(43))?;
    Ok(plan)
}
pub(crate) fn safe_changes(changes:&[images::Change])->bool {
    !images::structural(changes) && (DESTRUCTIVE_RECOVERY_QUALIFIED || changes.iter().all(|c|c.after.is_some()))
}

#[cfg(test)]
mod preview_recovery_size_tests {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;

    struct Runtime;
    impl WriteRuntime for Runtime {
        fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
        fn guid_random_u64(&self)->Result<u64> {panic!("fixture allocates no identity")}
        fn random_position(&self,_:u32)->Result<u32> {panic!("fixture allocates no position")}
    }

    #[test]
    fn preview_checks_staged_writer_pages_at_exact_recovery_boundary_and_rolls_back() {
        for spare in [1,0] {
            let dir=tempfile::tempdir().unwrap();let path=dir.path().join("generated.anki2");
            std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
            super::super::super::schema::create_blank(&path,123,456).unwrap();
            let c=super::super::super::schema::open(&path,true).unwrap();
            c.execute_batch("INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,''); CREATE TABLE generated_padding(payload BLOB);").unwrap();
            let page_size:i64=c.pragma_query_value(None,"page_size",|r|r.get(0)).unwrap();
            let pages:i64=c.pragma_query_value(None,"page_count",|r|r.get(0)).unwrap();
            let limit=super::super::safety::MAX_COLLECTION_BYTES as i64/page_size;
            let target=limit-spare;
            c.execute("INSERT INTO generated_padding VALUES(zeroblob(?1))",[(target-pages)*(page_size-4)]).unwrap();
            assert_eq!(c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target);
            let backend=Backend::new([7;32]);
            let binding=journal::Binding {context:Context {account:"generated".into(),publication:"generated".into()},grant:"generated".into()};
            // A generated executor models a destructive action growing pages
            // outside managed images. Resulting writer pages, including WAL,
            // must fit even though the pre-state is within the recovery cap.
            let plan=prepare_using(&backend,&c,binding,"forget_cards".into(),json!({}),None,&Runtime,|_,c,_,_,_,runtime| {
                c.execute_batch("CREATE TABLE generated_staged_growth(value INTEGER); UPDATE cards SET flags=3 WHERE id=1;").map_err(sql_error)?;
                super::super::write::Stamps::read(c,runtime.now_millis()?)?.save(c)?;
                assert_eq!(c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target+1);
                Ok(json!({"changed":1,"unchanged":0,"affected":["1"],"counts":{"cards":1},"losses":[],"readback":{"flags":3}}))
            });
            if spare==0 {assert_eq!(plan.err().unwrap().code,"result_too_large");}
            else {assert!(plan.unwrap().destructive());}
            assert_eq!(c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target);
            assert_eq!(c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert!(!c.prepare("SELECT 1 FROM sqlite_schema WHERE name='generated_staged_growth'").unwrap().exists([]).unwrap());
        }
    }
}
fn validate_result(result:&Value)->Result<()> {
    Backend::result_json(result)?;
    if !result.is_object() || result["changed"].as_u64().is_none() || result["unchanged"].as_u64().is_none()
        || !(result["affected"].is_array() || result["affected"].is_object()) || !result["counts"].is_object()
        || !(result["losses"].is_array() || result["losses"].is_object()) || !(result["readback"].is_object() || result["readback"].is_array()) {return Err(unsupported());}
    Ok(())
}

impl Backend {
    pub(crate) fn apply_management<A:Authority>(&self,path:&Path,a:&A,journal:&journal::Journal,b:&journal::Binding,id:&str,request:&str)->Result<Value> {
        self.apply_management_using(path,a,journal,b,id,request,|b,c,ctx,name,args,r|execute_domain(b,c,ctx,name,args,r))
    }
    fn apply_management_using<A:Authority>(&self,path:&Path,a:&A,journal:&journal::Journal,b:&journal::Binding,id:&str,request:&str,execute:impl FnOnce(&Backend,&Connection,&Context,&str,&Value,&Replay<'_>)->Result<Value>)->Result<Value> {
        self.apply_management_with_setup(path,a,journal,b,id,request,|_|Ok(()),execute)
    }
    // The production path supplies no setup. Unit fixtures may install a
    // deterministic COMMIT denial on the mutable owner before borrowing a tx.
    fn apply_management_with_setup<A:Authority>(&self,path:&Path,a:&A,journal:&journal::Journal,b:&journal::Binding,id:&str,request:&str,setup:impl FnOnce(&mut Connection)->Result<()>,execute:impl FnOnce(&Backend,&Connection,&Context,&str,&Value,&Replay<'_>)->Result<Value>)->Result<Value> {
        // Authorize and recover an exact request before checking consumption,
        // expiry, a native writer, or attempting BEGIN IMMEDIATE. Receipt reads
        // must never falsely certify write_committed=false for a past commit.
        let guard=a.admit(false).map_err(uncertain_error)?;
        if let Some(mut op)=journal.replay(b,request).map_err(uncertain_error)? {
            if op.plan_id!=id {return Err(conflict());}
            if op.status=="prepared" {
                self.transaction(path,a,false,|c|reconcile_at(self,c,journal,&mut op,&b.context))
                    .map_err(uncertain_error)?;
            }
            a.recheck(&guard).map_err(uncertain_error)?;
            return op.receipt();
        }
        drop(guard);
        // From here, busy is safe only before durable intent/receipt creation.
        // Journal writes below erase busy even when their outcome is unknown.
        let mut operation=None;
        let result=(|| {
            // Install the budget on the mutable owner before borrowing a
            // transaction. The publication/authority guard spans receipt writes.
            if b.context.account.len()>256 || b.context.publication.len()>256 {return Err(unsupported());}
            let guard=a.admit(true)?;
            let mut connection=super::super::schema::open_mcp(path,true)?;
            setup(&mut connection)?;
            let work={
                // This copy selects the allowance only. Read the authoritative
                // plan again under the writer after reconciling prior intents.
                let hint=journal.plan(b,id)?;
                WorkBudget::for_action(&mut connection,&hint.action,&hint.arguments)?
            };
            let mut tx=work.0.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql_error)?;
            let c=&*tx;
            let version:i64=c.query_row("SELECT ver FROM col WHERE id=1",[],|r|r.get(0)).map_err(sql_error)?;
            if version!=18 {return Err(unsupported());}
            reconcile_account(self,c,journal,&b.context)?;
            let mut plan=journal.plan(b,id)?;
            if plan.binding!=*b || plan.expires<=crate::accounts::now() || !safe_changes(&plan.changes) {return Err(conflict());}
            if expected_revision(self,c,&b.context)?!=plan.expected_revision {return Err(conflict());}
            projection::check_plan(c,&plan)?;
            targeted::check_plan(c,&plan)?;
            if plan.dependencies.len()==43 && dependencies(&images::metadata(c)?)?!=plan.dependencies {return Err(conflict());}
            images::check(c,&plan.changes,false)?;
            // Receipt replay above never requires a live or retained point.
            // Verify recovery before preparing an intent or executing effects.
            if plan.destructive() {
                if !DESTRUCTIVE_RECOVERY_QUALIFIED {return Err(conflict());}
                a.verify_safety(&plan.safety.as_ref().ok_or_else(conflict)?.point_id)?;
            }
            let noop=plan.changes.is_empty();
            let replay=Replay::new(&plan.tape);
            let effects=if let Some(changes)=&plan.undo {images::compensate(c,changes,replay.now_millis()?)}
                else {execute(self,c,&b.context,&plan.action,&plan.arguments,&replay)}?;
            replay.complete()?;
            if effects!=plan.result || expected_revision(self,c,&b.context)?!=plan.post_revision {return Err(conflict());}
            images::check(c,&plan.changes,true)?;
            images::outgoing(c,&plan.changes)?;
            if plan.destructive() {images::recoverable_size(c)?;}
            a.recheck(&guard)?;
            // Promotion and reclamation serialize in the safety DB. No journal
            // intent or collection commit may precede durable full retention.
            promote_safety(&mut plan,a,crate::accounts::now)?;
            // Validate execution and live authority before making an intent
            // durable. Only receipt serialization and COMMIT remain afterwards.
            // A no-op has no distinguishable commit image; keep it terminal-only.
            if !noop {operation=Some(journal.prepare(b,id,request,plan.clone()).map_err(uncertain_error)?);}
            let commit:Result<Option<Value>>=(|| {
                let receipt=if let Some(op)=operation.as_mut() {
                    op.status="committed".into();let receipt=op.receipt()?;
                    op.status="prepared".into();Some(receipt)
                } else {None};
                a.recheck(&guard)?;
                tx.execute_batch("COMMIT").map_err(sql_error)?;
                Ok(receipt)
            })();
            // A failed COMMIT may leave an active transaction. Only an explicit
            // successful ROLLBACK proves that this attempt did not commit. Keep
            // the publication guard while resolving its durable intent.
            let receipt=match commit {
                Ok(receipt)=>{tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);drop(tx);receipt},
                Err(e)=>{
                    if tx.rollback().is_ok() {
                        if let Some(op)=operation.as_mut() {let _=journal.status(op,"not_committed");}
                    }
                    return Err(e);
                },
            };
            if noop {
                // Only a terminal receipt is durable, after the final live
                // authority check. Denial leaves the plan unconsumed.
                a.recheck(&guard)?;
                journal.complete_noop(b,id,request,plan).map_err(uncertain_error)?.receipt()
            } else {receipt.ok_or_else(unsupported)}
        })().map_err(|e:Error|e.mcp_storage_detail(Detail::CollectionAccess));
        match result {
            Ok(value)=>{
                if let Some(mut op)=operation {
                    // COMMIT succeeded. Return the prevalidated receipt even if
                    // publishing journal status fails; the durable prepared
                    // intent continues to fence all other writers until recovery.
                    let _=journal.status(&mut op,"committed");
                }
                Ok(value)
            },
            Err(e)=>Err(if operation.is_some() {uncertain_error(e)} else {e}),
        }
    }
}
// Expiry is decided after replay and live authority, immediately before any
// durable promotion. Crossing the deadline during retention does not abandon a
// promoted recovery point or turn an admitted apply into an expired refusal.
pub(crate) fn promote_safety(plan:&mut journal::Plan,a:&impl Authority,now:impl FnOnce()->i64)->Result<()> {
    let stamp=now();
    if plan.expires<=stamp {return Err(conflict());}
    if plan.destructive() {
        let safety=plan.safety.as_mut().ok_or_else(conflict)?;
        let required=stamp.checked_add(super::safety::RETENTION_SECONDS).ok_or_else(conflict)?;
        safety.expires=a.retain_safety(&safety.point_id)?;
        if safety.expires<required {return Err(conflict());}
    }
    Ok(())
}

pub(crate) fn reconcile(backend:&Backend,c:&Connection,journal:&journal::Journal,op:&mut journal::Operation)->Result<()> {
    let ctx=op.plan.binding.context.clone();
    reconcile_at(backend,c,journal,op,&ctx)
}
pub(crate) fn reconcile_at(backend:&Backend,c:&Connection,journal:&journal::Journal,op:&mut journal::Operation,ctx:&Context)->Result<()> {
    let is_old=same_collection(&op.plan.binding.context,ctx);
    let is_new=op.post_context.as_ref().is_some_and(|post|same_collection(post,ctx));
    if !is_old && !is_new {return Ok(());}
    if op.status!="prepared" {return Ok(());}
    // Historical prepared no-ops cannot prove whether final authority passed.
    if op.plan.changes.is_empty() {return journal.status_at(op,"indeterminate",ctx);}
    let old=&op.plan.binding.context;
    let (revision,old_generation,new_generation)=if let Some(post)=&op.post_context {
        if !append::valid_context(old,post) || !append::allowed(&op.plan) || op.plan.safety.is_none() {return Err(conflict());}
        (expected_revision(backend,c,if is_new {post}else{old})?,is_old,is_new)
    } else {
        (expected_revision(backend,c,old)?,true,true)
    };
    let matches=|after| match images::check(c,&op.plan.changes,after) {Ok(())=>Ok(true),Err(e) if e.code=="conflict"=>Ok(false),Err(e)=>Err(e)};
    let status=if new_generation && revision==op.plan.post_revision && matches(true)? {"committed"}
        else if old_generation && revision==op.plan.expected_revision && matches(false)? {"not_committed"}
        else {"indeterminate"};
    journal.status_at(op,status,ctx)
}

/// Run only while retaining the account publication guard and a committed
/// collection snapshot. Never inspect another account or publication's bytes.
pub(crate) fn reconcile_account(backend:&Backend,c:&Connection,journal:&journal::Journal,ctx:&Context)->Result<()> {
    reconcile_current(backend,c,journal,ctx)?;
    if !journal.unresolved(&ctx.account)?.is_empty() {return Err(Error::new("storage_unavailable"));}
    Ok(())
}

/// Inspections may report this grant's indeterminate receipts while other grants
/// remain private. Only writes require every unresolved fence to be released.
pub(crate) fn reconcile_current(backend:&Backend,c:&Connection,journal:&journal::Journal,ctx:&Context)->Result<()> {
    for mut op in journal.unresolved(&ctx.account)? {
        // Credential rotation changes the revision context, not the physical
        // collection. Reconcile with the ORIGINAL context inside reconcile().
        reconcile_at(backend,c,journal,&mut op,ctx)?;
    }
    Ok(())
}

// Service-generated contexts are generation:epoch:directory. Fail closed on
// malformed contexts and on a same-epoch directory change.
fn publication_parts(ctx:&Context)->Option<(i64,i64,&str)> {
    let mut parts=ctx.publication.splitn(3,':');
    let generation=parts.next()?.parse::<i64>().ok()?;
    let epoch=parts.next()?.parse::<i64>().ok()?;
    let directory=parts.next()?;
    (generation>0 && epoch>=0 && !directory.is_empty()).then_some((generation,epoch,directory))
}
fn same_collection(old:&Context,current:&Context)->bool {
    if old.account!=current.account {return false;}
    if old==current {return true;}
    match (publication_parts(old),publication_parts(current)) {
        (Some((_,epoch,directory)),Some((_,now_epoch,now_directory)))=>epoch==now_epoch && directory==now_directory,
        _=>false,
    }
}

/// The caller owns current live authority and its publication barrier. An epoch
/// advance permanently invalidates every old plan/receipt handle. Retire only
/// those obsolete unresolved records, without assigning a guessed outcome or
/// inspecting replacement collection bytes. Same-epoch replacements stay fenced.
/// Journal::open must have validated this private path before calling here.
pub(crate) fn retire_superseded(journal:&journal::Journal,path:&Path,ctx:&Context)->Result<()> {
    let Some((_,epoch,_))=publication_parts(ctx) else {return Err(Error::new("storage_unavailable"));};
    let obsolete=journal.unresolved(&ctx.account)?.into_iter().filter(|op| {
        op.plan.binding.context.account==ctx.account && publication_parts(&op.plan.binding.context).is_some_and(|(_,old,_)|old<epoch)
    }).collect::<Vec<_>>();
    if obsolete.is_empty() {return Ok(());}
    crate::storage::private_collection_file(path)?;
    let mut c=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW|rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_|Error::new("storage_unavailable"))?;
    c.busy_timeout(std::time::Duration::ZERO).map_err(|_|Error::new("storage_unavailable"))?;
    c.pragma_update(None,"trusted_schema",false).map_err(|_|Error::new("storage_unavailable"))?;
    c.pragma_update(None,"synchronous","FULL").map_err(|_|Error::new("storage_unavailable"))?;
    c.pragma_update(None,"secure_delete",true).map_err(|_|Error::new("storage_unavailable"))?;
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_|Error::new("storage_unavailable"))?;
    for op in obsolete {
        let b=&op.plan.binding;
        tx.execute("DELETE FROM mcp_operations WHERE id=?1 AND account=?2 AND grant_id=?3 AND publication=?4 AND status IN ('prepared','indeterminate')",rusqlite::params![op.operation_id,b.context.account,b.grant,b.context.publication]).map_err(|_|Error::new("storage_unavailable"))?;
        tx.execute("DELETE FROM mcp_plans WHERE id=?1 AND account=?2 AND grant_id=?3 AND publication=?4",rusqlite::params![op.plan_id,b.context.account,b.grant,b.context.publication]).map_err(|_|Error::new("storage_unavailable"))?;
        tx.execute("DELETE FROM mcp_plan_claims WHERE operation_id=?1",[op.operation_id]).map_err(|_|Error::new("storage_unavailable"))?;
    }
    tx.commit().map_err(|_|Error::new("storage_unavailable"))
}

pub(crate) fn uncertain_error(mut e:Error)->Error {
    if e.code=="busy" {e.code="storage_unavailable";}
    e
}

// Hard instruction/time caps also cover executors that discover more rows than
// their explicit target list. Drop restores the ordinary point-operation path.
struct WorkBudget<'a>(&'a mut Connection);
impl<'a> WorkBudget<'a> {
    fn install(c:&'a mut Connection)->Result<Self> {Self::bounded(c,20_000,5)}
    fn for_action(c:&'a mut Connection,action:&str,args:&Value)->Result<Self> {
        if matches!(action,"create_notes"|"import_notes"|"reposition_cards") || targeted::eligible(action,args)
            || append::requested(action,args) {Self::bounded(c,300_000,12)}else{Self::install(c)}
    }
    fn bounded(c:&'a mut Connection,max_ticks:u32,seconds:u64)->Result<Self> {
        let start=std::time::Instant::now();let mut ticks=0u32;
        c.progress_handler(1000,Some(move || {
            ticks+=1;ticks>max_ticks || start.elapsed()>std::time::Duration::from_secs(seconds)
        })).map_err(sql_error)?;Ok(Self(c))
    }
}
impl Drop for WorkBudget<'_> {fn drop(&mut self) {let _=self.0.progress_handler(0,None::<fn()->bool>);}}
