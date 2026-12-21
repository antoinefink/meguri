// SPDX-License-Identifier: MIT
//! The sole structural management exception. General safe_changes stays closed.
use super::*;
use images::{Atom,Change};

pub(crate) const WARNING:&str="This is a one-way full-sync change with no undo. Sync all devices before applying. After apply, download the server collection on every device. Unsynced device edits risk loss.";
pub(crate) fn warn(value:&mut Value) {
    value["requires_full_sync"]=json!(true);
    value["warning"]=json!(WARNING);
}
pub(crate) fn requested(action:&str,args:&Value)->bool {
    action=="update_note_type" && args["full_sync_ok"]==true
        && args["append_fields"].as_array().is_some_and(|a|!a.is_empty() && a.len()<=MAX_FIELDS)
        && args.as_object().is_some_and(|m|m.keys().all(|k|matches!(k.as_str(),
            "note_type_id"|"append_fields"|"full_sync_ok"|"templates"|"css")))
}
pub(crate) fn valid_context(old:&Context,post:&Context)->bool {
    if old.account!=post.account {return false;}
    match (publication_parts(old),publication_parts(post)) {
        (Some((generation,epoch,directory)),Some((next,next_epoch,next_directory)))=>
            generation==next && epoch==next_epoch && directory!=next_directory
                && crypto::bearer(next_directory).is_ok(),
        _=>false,
    }
}
pub(crate) fn needs_reconciliation(op:&journal::Operation,current:&Context)->bool {
    op.status=="prepared" && op.post_context.as_ref().is_some_and(|post|
        op.plan.binding.context!=*post && same_collection(post,current))
}
fn cell<'a>(ch:&Change,row:&'a [Atom],name:&str)->Option<&'a Atom> {
    row.get(ch.layout.columns.iter().position(|n|n==name)?)
}
fn number(ch:&Change,row:&[Atom],name:&str)->Option<i64> {
    match cell(ch,row,name)? {Atom::Integer(n)=>Some(*n),_=>None}
}
fn updates(ch:&Change,allowed:&[&str])->bool {
    ch.before.as_ref().zip(ch.after.as_ref()).is_some_and(|(a,b)|
        a.len()==ch.layout.columns.len() && b.len()==a.len()
            && a.iter().zip(b).enumerate().all(|(i,(a,b))|a==b || allowed.contains(&ch.layout.columns[i].as_str())))
}
/// Bind every permitted changed column, identity, stamp and appended empty value.
/// Deterministic replay independently verifies the complete tracked change set.
pub(crate) fn allowed(plan:&journal::Plan)->bool {
    if !requested(&plan.action,&plan.arguments) || plan.undo.is_some()
        || plan.changes.iter().any(|ch|ch.layout.keys.is_empty() || ch.key.len()!=ch.layout.keys.len())
        || !images::structural(&plan.changes) || plan.result["requires_full_sync"]!=true {return false;}
    let Some(id)=plan.arguments["note_type_id"].as_str().and_then(|s|input::id(s).ok()) else {return false;};
    let count=plan.arguments["append_fields"].as_array().map_or(0,Vec::len);
    let cols=plan.changes.iter().filter(|ch|ch.layout.table=="col").collect::<Vec<_>>();
    let [col]=cols.as_slice() else {return false;};
    if !updates(col,&["mod","scm","usn"]) || col.key!=[Atom::Integer(1)] {return false;}
    let (Some(before),Some(after))=(&col.before,&col.after) else {return false;};
    let (Some(old_usn),Some(usn))=(number(col,before,"usn"),number(col,after,"usn")) else {return false;};
    if old_usn<0 || usn>i64::from(i32::MAX) || old_usn.checked_add(1)!=Some(usn) {return false;}
    for name in ["mod","scm"] {
        if !number(col,before,name).zip(number(col,after,name)).is_some_and(|(a,b)|b>a) {return false;}
    }
    let mut fields=vec![];let mut notes=0usize;let mut types=0usize;let mut seen=BTreeSet::new();
    for ch in &plan.changes {
        if ch.layout.keys.len()!=ch.key.len() || ch.layout.keys.iter().any(|i|*i>=ch.layout.columns.len())
            || ch.before.iter().chain(ch.after.iter()).any(|row|row.len()!=ch.layout.columns.len()
                || ch.layout.keys.iter().enumerate().any(|(i,k)|row[*k]!=ch.key[i])) {return false;}
        let Ok(identity)=tokens::shape(&(ch.layout.table.as_str(),&ch.key)) else {return false;};
        if !seen.insert(identity) {return false;}
        match ch.layout.table.as_str() {
            "col"=>{},
            "fields"=> {
                let Some(row)=&ch.after else {return false;};
                if ch.before.is_some() || number(ch,row,"ntid")!=Some(id) {return false;}
                let Some(ord)=number(ch,row,"ord") else {return false;};fields.push(ord);
            },
            "notes"=> {
                if !updates(ch,&["flds","mod","usn"]) {return false;}
                let (Some(a),Some(b))=(&ch.before,&ch.after) else {return false;};
                if number(ch,a,"mid")!=Some(id) || number(ch,b,"usn")!=Some(old_usn)
                    || number(ch,b,"mod")!=Some(plan.tape.now.div_euclid(1000)) {return false;}
                let (Some(Atom::Text(a)),Some(Atom::Text(b)))=(cell(ch,a,"flds"),cell(ch,b,"flds")) else {return false;};
                if !b.starts_with(a) || b.len()!=a.len()+count || b[a.len()..].iter().any(|b|*b!=0x1f) {return false;}
                notes+=1;
            },
            "notetypes"=> {
                if !updates(ch,&["config","mtime_secs","usn"]) || ch.key!=[Atom::Integer(id)] {return false;}
                let Some(b)=&ch.after else {return false;};
                if number(ch,b,"usn")!=Some(old_usn) || number(ch,b,"mtime_secs")!=Some(plan.tape.now.div_euclid(1000)) {return false;}
                types+=1;
            },
            "templates"=> {
                if !updates(ch,&["config"]) {return false;}
                let Some(b)=&ch.after else {return false;};
                let Some(ord)=number(ch,b,"ord") else {return false;};
                if number(ch,b,"ntid")!=Some(id) || !plan.arguments["templates"].as_array().is_some_and(|templates|
                    templates.iter().any(|t|t["ordinal"].as_i64()==Some(ord))) {return false;}
            },
            _=>return false,
        }
    }
    fields.sort_unstable();
    // Tracking elides a notetype whose config and same-second stamps are unchanged.
    fields.len()==count && types<=1 && fields.first().is_some_and(|first|*first>0
        && fields.iter().enumerate().all(|(i,ord)|*ord==*first+i as i64 && *ord<MAX_FIELDS as i64))
        && plan.result["counts"]["fields_appended"].as_u64()==Some(count as u64)
        && plan.result["counts"]["notes_changed"].as_u64()==Some(notes as u64)
}
pub(crate) fn check_before(c:&Connection,plan:&journal::Plan)->Result<()> {
    if !allowed(plan) {return Err(conflict());}
    let id=input::id(plan.arguments["note_type_id"].as_str().ok_or_else(conflict)?)?;
    let (count,min,max):(i64,Option<i64>,Option<i64>)=c.query_row(
        "SELECT count(*),min(ord),max(ord) FROM fields WHERE ntid=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_error)?;
    if count<=0 || min!=Some(0) || max!=Some(count-1) || plan.changes.iter().filter(|ch|ch.layout.table=="fields")
        .filter_map(|ch|ch.after.as_ref().and_then(|row|number(ch,row,"ord"))).min()!=Some(count) {return Err(conflict());}
    let notes:i64=c.query_row("SELECT count(*) FROM notes WHERE mid=?1",[id],|r|r.get(0)).map_err(sql_error)?;
    if u64::try_from(notes).ok()!=plan.result["counts"]["notes_changed"].as_u64() {return Err(conflict());}
    Ok(())
}
/// On a disposable complete snapshot, verify the frozen executor with TEMP
/// tracking (including no cards/history/deletions), then replay it with uploaded
/// programs disabled. prepare rolls isolation back, preserving original DDL.
pub(crate) fn replay(backend:&Backend,c:&mut Connection,plan:&mut journal::Plan,post:&Context)->Result<String> {
    check_before(c,plan)?;
    let frozen=Replay::new(&plan.tape);
    let proof=prepare(backend,c,plan.binding.clone(),plan.action.clone(),plan.arguments.clone(),None,&frozen)?;
    frozen.complete()?;
    if proof.result!=plan.result || proof.expected_revision!=plan.expected_revision || proof.post_revision!=plan.post_revision
        || proof.dependencies!=plan.dependencies || tokens::shape(&proof.changes)?!=tokens::shape(&plan.changes)?
        || !allowed(&proof) {return Err(conflict());}
    let work=WorkBudget::for_action(c,&plan.action,&plan.arguments)?;
    let tx=work.0.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql_error)?;
    let frozen=Replay::new(&plan.tape);
    let effects=execute_domain(backend,&tx,post,&plan.action,&plan.arguments,&frozen)?;
    frozen.complete()?;
    // The proof above verified the original revision exactly. Only the opaque
    // note-type revision changes when the same effects use the post context.
    let revision=effects["readback"]["revision"].as_str().ok_or_else(conflict)?;
    let original=plan.result["readback"]["revision"].as_str().ok_or_else(conflict)?;
    if crypto::bearer(revision).is_err() || crypto::bearer(original).is_err() {return Err(conflict());}
    let mut expected=plan.result.clone();expected["readback"]["revision"]=json!(revision);
    if effects!=expected || expected_revision(backend,&tx,&plan.binding.context)?!=plan.post_revision {return Err(conflict());}
    images::check(&tx,&plan.changes,true)?;
    images::outgoing(&tx,&plan.changes)?;
    images::recoverable_size(&tx)?;
    let revision=expected_revision(backend,&tx,post)?;
    tx.commit().map_err(sql_error)?;
    plan.result=effects;
    Ok(revision)
}

#[cfg(test)]
mod tests {
    use super::*;
    use journal::{Binding,Journal,Operation,Plan,SafetyPoint};

    fn pending(after:bool)->(tempfile::TempDir,Journal,Connection,Binding,Context,Operation) {
        pending_with_notetype_stamp(after,1)
    }
    fn pending_with_notetype_stamp(after:bool,mtime:i64)->(tempfile::TempDir,Journal,Connection,Binding,Context,Operation) {
        let dir=tempfile::tempdir().unwrap();let journal=Journal::open(&dir.path().join("journal.sqlite")).unwrap();
        let c=Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute_batch("INSERT INTO col VALUES(1,0,100,100,18,0,5,0,'','','','','');
            INSERT INTO notetypes VALUES(10,'Generated',1,5,X'');
            INSERT INTO fields VALUES(10,0,'Original',X'');
            INSERT INTO notes VALUES(20,'generated',10,1,5,'','original',0,0,0,'');").unwrap();
        c.execute("UPDATE notetypes SET mtime_secs=?1 WHERE id=10",[mtime]).unwrap();
        let backend=Backend::new([7;32]);
        let binding=Binding {context:Context {account:"generated-account".into(),publication:"1:0:initial".into()},grant:"generated-grant".into()};
        let post=Context {account:binding.context.account.clone(),publication:format!("1:0:{}",crypto::random_token().unwrap())};
        let before=images::capture(&c).unwrap();
        let expected_revision=expected_revision(&backend,&c,&binding.context).unwrap();
        c.execute_batch("SAVEPOINT generated;
            UPDATE col SET mod=200,scm=200,usn=6;
            UPDATE notetypes SET mtime_secs=2,usn=5 WHERE id=10;
            INSERT INTO fields VALUES(10,1,'Extra',X'');").unwrap();
        c.execute("UPDATE notes SET flds=?1,mod=2,usn=5 WHERE id=20",["original\u{1f}"]).unwrap();
        let changes=images::diff(&before,&images::capture(&c).unwrap()).unwrap();
        let post_revision=super::super::expected_revision(&backend,&c,&post).unwrap();
        let plan=Plan {binding:binding.clone(),action:"update_note_type".into(),
            arguments:json!({"note_type_id":"10","append_fields":[{"name":"Extra"}],"full_sync_ok":true}),
            expected_revision,post_revision,tape:Tape {now:2000,random:vec![],positions:vec![]},changes,
            result:json!({"changed":1,"unchanged":0,"affected":[],"counts":{"fields_appended":1,"notes_changed":1},"losses":[],"readback":{},"requires_full_sync":true}),
            expires:crate::accounts::now()+PLAN_SECONDS,dependencies:dependencies(&before).unwrap(),undo:None,
            safety:Some(SafetyPoint {point_id:"generated-point".into(),expires:crate::accounts::now()+RETRY_SECONDS})};
        assert!(allowed(&plan));
        if !after {c.execute_batch("ROLLBACK TO generated").unwrap();}
        c.execute_batch("RELEASE generated").unwrap();
        let id=journal.insert_plan(&plan).unwrap();
        let op=journal.prepare_publication(&binding,&id,"generated-request",plan,post.clone()).unwrap();
        (dir,journal,c,binding,post,op)
    }

    #[test]
    fn unchanged_notetype_is_elided_without_rejecting_append_publication() {
        let (_dir,journal,c,_binding,post,mut op)=pending_with_notetype_stamp(true,2);
        assert!(op.plan.changes.iter().all(|ch|ch.layout.table!="notetypes"));
        assert!(allowed(&op.plan));
        reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,&post).unwrap();
        assert_eq!(op.status,"committed");
    }

    #[test]
    fn recovery_requires_both_exact_generation_and_matching_images() {
        for after in [false,true] {for new in [false,true] {
            let (_dir,journal,c,binding,post,mut op)=pending(after);
            let ctx=if new {&post}else{&binding.context};
            reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,ctx).unwrap();
            assert_eq!(op.status,match (after,new) {(true,true)=>"committed",(false,false)=>"not_committed",_=>"indeterminate"});
            let owner=Binding {context:if new {post}else{binding.context},grant:binding.grant};
            assert_eq!(journal.operation(&owner,&op.operation_id).unwrap().status,op.status);
            let replay=journal.replay(&owner,&op.request_id).unwrap().unwrap();
            assert_eq!(replay.status,op.status);
            assert!(replay.plan.binding.context==owner.context);
        }}
        let (_dir,journal,c,_binding,mut post,mut op)=pending(true);
        post.publication=format!("1:0:{}",crypto::random_token().unwrap());
        reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,&post).unwrap();
        assert_eq!(op.status,"prepared");
    }

    #[test]
    fn unrelated_generation_skips_noops_and_invalid_publication_plans() {
        for noop in [false,true] {
            let (_dir,journal,_c,binding,mut post,mut op)=pending(false);
            post.publication=format!("1:0:{}",crypto::random_token().unwrap());
            if noop {op.plan.changes.clear();} else {op.plan.safety=None;}
            let before=serde_json::to_string(&op).unwrap();
            // No collection schema is available: even validation must be skipped.
            let unrelated=Connection::open_in_memory().unwrap();
            reconcile_at(&Backend::new([7;32]),&unrelated,&journal,&mut op,&post).unwrap();
            assert_eq!(serde_json::to_string(&op).unwrap(),before);
            assert_eq!(journal.operation(&binding,&op.operation_id).unwrap().status,"prepared");
        }
    }

    #[test]
    fn indeterminate_post_images_rekey_atomically_and_old_images_keep_original_owner() {
        for new in [false,true] {
            let (_dir,journal,c,binding,post,mut op)=pending(true);
            c.execute("UPDATE notes SET flds='generated-mismatch' WHERE id=20",[]).unwrap();
            let ctx=if new {&post}else{&binding.context};
            let owner=Binding {context:ctx.clone(),grant:binding.grant.clone()};
            journal.test_connection().execute_batch("CREATE TRIGGER generated_status BEFORE UPDATE ON mcp_operations BEGIN SELECT RAISE(FAIL,'generated'); END").unwrap();
            assert!(reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,ctx).is_err());
            assert_eq!(op.status,"prepared");
            assert!(op.plan.binding.context==binding.context);
            assert_eq!(journal.operation(&binding,&op.operation_id).unwrap().status,"prepared");
            journal.test_connection().execute_batch("DROP TRIGGER generated_status").unwrap();
            reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,ctx).unwrap();
            assert_eq!(op.status,"indeterminate");
            assert_eq!(journal.operation(&owner,&op.operation_id).unwrap().status,"indeterminate");
            assert_eq!(journal.replay(&owner,&op.request_id).unwrap().unwrap().receipt().unwrap()["status"],"indeterminate");
            let other=Binding {context:if new {binding.context}else{post},grant:binding.grant};
            assert!(journal.operation(&other,&op.operation_id).is_err());
            assert!(journal.replay(&other,&op.request_id).unwrap().is_none());
            assert!(journal.plan(&owner,&op.plan_id).is_err_and(|e|e.code=="conflict"));
        }
    }

    #[test]
    fn failed_status_publication_recovers_before_replay_and_rekeys_claim_and_receipts() {
        let (_dir,journal,c,binding,post,mut op)=pending(true);
        journal.test_connection().execute_batch("CREATE TRIGGER generated_status BEFORE UPDATE ON mcp_operations BEGIN SELECT RAISE(FAIL,'generated'); END").unwrap();
        assert!(reconcile_at(&Backend::new([7;32]),&c,&journal,&mut op,&post).is_err());
        assert_eq!(op.status,"prepared");
        let next=Binding {context:post.clone(),grant:binding.grant.clone()};
        assert!(journal.replay(&next,&op.request_id).unwrap().is_none());
        journal.test_connection().execute_batch("DROP TRIGGER generated_status").unwrap();
        reconcile_current(&Backend::new([7;32]),&c,&journal,&post).unwrap();
        let recovered=journal.replay(&next,&op.request_id).unwrap().unwrap();
        assert_eq!(recovered.status,"committed");
        assert_eq!(recovered.plan.binding.grant,binding.grant);
        assert!(journal.operation(&binding,&op.operation_id).is_err());
        assert!(journal.plan(&next,&op.plan_id).is_err_and(|e|e.code=="conflict"));
        assert_eq!(journal.list(&next,0,1).unwrap()[0].1,recovered.receipt().unwrap());
    }
}
