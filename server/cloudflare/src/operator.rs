// SPDX-License-Identifier: MIT
//! Private initialization hooks, never an HTTP/RPC dispatcher. See OPERATOR.md.
//! Publication (including the failure journal) must finish before host logging.
use crate::{
    Error, Result, authority, credential,
    engine::{Engine, Output},
    files, oauth, web,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

const MAX_ENVELOPE: usize = 4096;
const MAX_LIFETIME: i64 = 300_000;

/// Creation only, in the same transaction as authority/web/oauth installation.
/// Ordinary opens must fail on missing/unknown schemas, never auto-repair them.
pub(crate) fn install(c: &Connection) -> Result<()> {
    c.execute_batch(
        "
        CREATE TABLE operator_state(id INTEGER PRIMARY KEY, version INTEGER NOT NULL,
          closure TEXT, recovery TEXT);
        INSERT INTO operator_state VALUES(1,1,NULL,NULL);
        CREATE TABLE operator_events(digest TEXT PRIMARY KEY, command TEXT NOT NULL,
          outcome TEXT NOT NULL, reason TEXT NOT NULL, at INTEGER NOT NULL) WITHOUT ROWID;
    ",
    )?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    nonce: String,
    issued_at: i64,
    expires_at: i64,
    command: Box<RawValue>,
}
#[derive(Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
enum Command {
    #[serde(rename = "close")]
    Close {},
    #[serde(rename = "recover")]
    Recover {
        closure: String,
        account_id: String,
        password: String,
        reenable: bool,
    },
    #[serde(rename = "reopen")]
    Reopen {
        closure: String,
        recovery: String,
        reviewed: bool,
    },
}
impl Command {
    fn name(&self) -> &'static str {
        match self {
            Self::Close { .. } => "close",
            Self::Recover { .. } => "recover",
            Self::Reopen { .. } => "reopen",
        }
    }
}
#[derive(Serialize)]
struct Event {
    digest: Option<String>,
    command: String,
    outcome: String,
    reason: String,
    replayed: bool,
}
fn event(digest: Option<&str>, command: &str, outcome: &str, reason: &str) -> Event {
    Event {
        digest: digest.map(str::to_owned),
        command: command.into(),
        outcome: outcome.into(),
        reason: reason.into(),
        replayed: false,
    }
}
fn output(events: Vec<Event>) -> Result<Output> {
    let failed = events.iter().any(|e| e.outcome == "failure");
    let bytes = serde_json::to_vec(&serde_json::json!({"events": events}))?;
    let size = bytes.len() as u64;
    // A terminal rejection keeps its event JSON and control status, but only
    // metadata may survive the outer host rollback of savepoint side effects.
    Ok(if failed {
        Output::RolledBackBytes(bytes, size)
    } else {
        Output::Bytes(bytes, size)
    })
}
fn begin() -> Result<Connection> {
    let c = authority::open()?;
    c.execute_batch("BEGIN IMMEDIATE")?;
    let version: i64 = c.query_row("SELECT version FROM operator_state WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if version != 1 {
        return Err(Error::new("storage_version"));
    }
    Ok(c)
}
fn publish(c: Connection) -> Result<()> {
    c.execute_batch("COMMIT")?;
    authority::persist(c)
}
fn saved(c: &Connection, digest: &str) -> Result<Option<Event>> {
    Ok(c.query_row(
        "SELECT command,outcome,reason FROM operator_events WHERE digest=?1",
        [digest],
        |r| {
            Ok(Event {
                digest: Some(digest.into()),
                command: r.get(0)?,
                outcome: r.get(1)?,
                reason: r.get(2)?,
                replayed: true,
            })
        },
    )
    .optional()?)
}
fn record(c: &Connection, e: &Event, now: i64) -> Result<()> {
    c.execute(
        "INSERT INTO operator_events VALUES(?1,?2,?3,?4,?5)",
        params![e.digest, e.command, e.outcome, e.reason, now],
    )?;
    Ok(())
}
fn closed(c: &Connection, closure: &str) -> Result<()> {
    let matches: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM installation i JOIN operator_state o ON o.id=i.id
         WHERE i.id=1 AND i.closed=1 AND o.closure=?1)",
        [closure],
        |r| r.get(0),
    )?;
    if !matches {
        return Err(Error::new("admission_closed"));
    }
    Ok(())
}

// A restored backup must never resurrect authority belonging to another account.
// This runs in the close savepoint, with file retirement in the host transaction.
fn revoke_all(c: &Connection) -> Result<()> {
    c.execute_batch(
        "DELETE FROM web_sessions; DELETE FROM hostkeys;
        DELETE FROM web_session_proofs; DELETE FROM web_app_codes;
        UPDATE web_capabilities SET state='revoked';
        UPDATE web_installation SET setup_digest=NULL WHERE id=1;
        DELETE FROM cf_oauth_sessions; DELETE FROM cf_oauth_pending;
        DELETE FROM cf_oauth_codes; DELETE FROM cf_oauth_tokens;
        UPDATE cf_oauth_grants SET revoked=1;",
    )?;
    web::rotate_challenges(c)?;
    oauth::discard_transfers(c)?;
    Ok(())
}

fn close_installation(c: &Connection, digest: &str) -> Result<()> {
    let ready:bool=c.query_row(
        "SELECT claimed=1 AND EXISTS(SELECT 1 FROM accounts WHERE administrator=1 AND current<>'') FROM installation WHERE id=1",
        [], |r|r.get(0))?;
    if !ready {
        return Err(Error::new("admission_closed"));
    }
    revoke_all(c)?;
    c.execute("UPDATE installation SET closed=1 WHERE id=1", [])?;
    c.execute(
        "UPDATE operator_state SET closure=?1,recovery=NULL WHERE id=1",
        [digest],
    )?;
    Ok(())
}
fn finish_event(c: &Connection, report: &Event) -> Result<()> {
    if c.execute(
        "UPDATE operator_events SET outcome=?1,reason=?2 WHERE digest=?3 AND outcome='pending'",
        params![report.outcome, report.reason, report.digest],
    )? != 1
    {
        return Err(Error::new("stale_authority"));
    }
    Ok(())
}

struct Pending {
    digest: String,
    closure: String,
    account: String,
    expires: i64,
    proof: web::Proof,
}
/// Store next to the EXISTING Engine in the ABI session, not in another Wasm
/// instance. Proofs stay in memory and never enter a host field or durable row.
#[derive(Default)]
pub(crate) struct Session {
    pending: Option<Pending>,
}
impl Session {
    /// Opcode 42, once per fresh DO initialization, even with no secret. A crash
    /// between prepare and finish is a terminal failure, never an automatic retry.
    pub(crate) fn initialize(&mut self, engine: &mut Engine) -> Result<Output> {
        if self.pending.is_some() {
            return Err(crate::invalid());
        }
        engine.round.take();
        engine.identity.clear();
        let c = begin()?;
        let mut events = Vec::new();
        {
            let mut query = c.prepare(
                "SELECT digest,command FROM operator_events WHERE outcome='pending' LIMIT 2",
            )?;
            let rows =
                query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (digest, command) = row?;
                events.push(event(Some(&digest), &command, "failure", "interrupted"));
            }
        }
        // Serialization permits at most one prepared command for an installation.
        if events.len() > 1 {
            return Err(Error::new("storage_unavailable"));
        }
        c.execute("UPDATE operator_events SET outcome='failure',reason='interrupted' WHERE outcome='pending'", [])?;
        let result = output(events)?;
        publish(c)?;
        Ok(result)
    }

    /// Opcode 40 [raw private env envelope]. Only the constructor may call this,
    /// under the installation's serialization gate, before request admission.
    pub(crate) fn prepare(&mut self, engine: &mut Engine, raw: &str) -> Result<Output> {
        if self.pending.is_some() {
            return Err(crate::invalid());
        }
        // Do not hash/log malformed raw input: it may be a low entropy password.
        let envelope = if raw.len() <= MAX_ENVELOPE {
            serde_json::from_str::<Envelope>(raw).ok()
        } else {
            None
        };
        let Some(e) = envelope else {
            return output(vec![event(None, "invalid", "failure", "invalid_envelope")]);
        };
        let Ok(digest) = credential::bearer(&e.nonce) else {
            return output(vec![event(None, "invalid", "failure", "invalid_envelope")]);
        };
        let digest = URL_SAFE_NO_PAD.encode(digest);
        let c = begin()?;
        if let Some(prior) = saved(&c, &digest)? {
            // Including successful reopen: an old secret cannot undo a later close.
            let result = output(vec![prior])?;
            publish(c)?;
            return Ok(result);
        }
        let command = serde_json::from_str::<Command>(e.command.get()).ok();
        let name = command.as_ref().map_or("invalid", Command::name);
        let mut report = event(Some(&digest), name, "failure", "invalid_envelope");
        let now = authority::clock(&c, files::now());
        let valid_time = now.as_ref().is_ok_and(|now| {
            e.issued_at >= 0
                && e.issued_at <= *now
                && *now < e.expires_at
                && e.expires_at
                    .checked_sub(e.issued_at)
                    .is_some_and(|age| age > 0 && age <= MAX_LIFETIME)
        });
        let mut pending = None;
        if e.version != 1 {
            report.reason = "invalid_envelope".into();
        } else if valid_time {
            if let Some(command) = command {
                let now = *now.as_ref().map_err(|e| *e)?;
                c.execute_batch("SAVEPOINT operator_mutation")?;
                let mutation = (|| -> Result<()> {
                    match command {
                        Command::Close {} => {
                            close_installation(&c, &digest)?;
                        }
                        Command::Recover {
                            closure,
                            account_id,
                            password,
                            reenable,
                        } => {
                            closed(&c, &closure)?;
                            // Opaque ID only. No username lookup, file selector or
                            // administrator creation is accepted by this module.
                            credential::bearer(&account_id)?;
                            let proof =
                                web::prepare_recovery(&c, &account_id, &password, reenable, now)?;
                            pending = Some(Pending {
                                digest: digest.clone(),
                                closure,
                                account: account_id,
                                expires: e.expires_at,
                                proof,
                            });
                        }
                        Command::Reopen {
                            closure,
                            recovery,
                            reviewed,
                        } => {
                            closed(&c, &closure)?;
                            let ready: bool = c.query_row(
                                "SELECT EXISTS(SELECT 1 FROM operator_state o JOIN operator_events e ON e.digest=o.recovery
                                 WHERE o.id=1 AND o.recovery=?1 AND e.command='recover' AND e.outcome='success')
                                 AND EXISTS(SELECT 1 FROM accounts WHERE administrator=1 AND enabled=1 AND current<>'')",
                                [&recovery], |r|r.get(0))?;
                            if !reviewed || !ready {
                                return Err(Error::new("admission_closed"));
                            }
                            c.execute("UPDATE installation SET closed=0 WHERE id=1", [])?;
                            c.execute(
                                "UPDATE operator_state SET closure=NULL,recovery=NULL WHERE id=1",
                                [],
                            )?;
                        }
                    }
                    Ok(())
                })();
                if mutation.is_ok() {
                    c.execute_batch("RELEASE operator_mutation")?;
                    report.outcome = if pending.is_some() {
                        "pending"
                    } else {
                        "success"
                    }
                    .into();
                    report.reason = if pending.is_some() {
                        "awaiting_io"
                    } else {
                        "completed"
                    }
                    .into();
                } else {
                    c.execute_batch("ROLLBACK TO operator_mutation; RELEASE operator_mutation")?;
                    pending = None;
                    report.reason = "operation_failed".into();
                }
            }
        } else {
            report.reason = "invalid_time".into();
        }
        // Failure is a 200 ABI control result with rollback disposition: the
        // host rolls back file effects, then publishes only the failure journal.
        // It is NEVER an HTTP result or admission approval.
        record(&c, &report, now.unwrap_or(0))?;
        let result = if pending.is_some() {
            Output::Pending
        } else {
            output(vec![report])?
        };
        publish(c)?;
        engine.round.take();
        engine.identity.clear();
        self.pending = pending;
        Ok(result)
    }

    /// Opcode 41 []. Host MUST await actual storage I/O and resample Date.now()
    /// before this call, using the very same runtime/session as opcode 40.
    pub(crate) fn finish(&mut self, engine: &mut Engine) -> Result<Output> {
        let p = self.pending.take().ok_or_else(crate::invalid)?;
        let c = begin()?;
        let now = authority::clock(&c, files::now());
        c.execute_batch("SAVEPOINT operator_mutation")?;
        let result = (|| -> Result<()> {
            let now = now?;
            if now >= p.expires {
                return Err(Error::new("stale_authority"));
            }
            closed(&c, &p.closure)?;
            let state: String = c.query_row(
                "SELECT outcome FROM operator_events WHERE digest=?1",
                [&p.digest],
                |r| r.get(0),
            )?;
            if state != "pending" {
                return Err(Error::new("stale_authority"));
            }
            web::finish(&c, p.proof, now)?;
            // Same savepoint as generation/password/browser/hostkey/capability
            // revocation: OAuth grants, codes, sessions and transfers also retire.
            oauth::revoke_account(&c, &p.account)?;
            c.execute(
                "UPDATE operator_state SET recovery=?1 WHERE id=1",
                [&p.digest],
            )?;
            Ok(())
        })();
        let report = if result.is_ok() {
            c.execute_batch("RELEASE operator_mutation")?;
            event(Some(&p.digest), "recover", "success", "completed")
        } else {
            c.execute_batch("ROLLBACK TO operator_mutation; RELEASE operator_mutation")?;
            event(Some(&p.digest), "recover", "failure", "operation_failed")
        };
        finish_event(&c, &report)?;
        let output = output(vec![report])?;
        publish(c)?;
        engine.round.take();
        engine.identity.clear();
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn metadata() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("authority.sql")).unwrap();
        web::install(&c).unwrap();
        c.execute_batch(include_str!("oauth/schema.sql")).unwrap();
        install(&c).unwrap();
        c.execute_batch("BEGIN").unwrap();
        c
    }
    #[test]
    fn rejected_control_output_keeps_event_bytes_and_signals_host_rollback() {
        let out = output(vec![event(
            Some("digest"),
            "reopen",
            "failure",
            "operation_failed",
        )])
        .unwrap();
        let Output::RolledBackBytes(bytes, size) = out else {
            panic!("missing host rollback disposition")
        };
        assert_eq!(size, bytes.len() as u64);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["events"][0]["outcome"], "failure");
        assert_eq!(value["events"][0]["reason"], "operation_failed");
        assert!(matches!(
            output(vec![event(
                Some("digest"),
                "reopen",
                "success",
                "completed"
            )])
            .unwrap(),
            Output::Bytes(..)
        ));
    }
    #[test]
    fn close_requires_bootstrap_and_a_ready_administrator() {
        let c = metadata();
        assert_eq!(
            close_installation(&c, "close").unwrap_err().code,
            "admission_closed"
        );
        c.execute("UPDATE installation SET claimed=1", []).unwrap();
        for (admin, current) in [(0, "collection"), (1, "")] {
            c.execute("DELETE FROM accounts", []).unwrap();
            c.execute(
                "INSERT INTO accounts VALUES('owner','owner','hash',1,1,1,?1,?2,0,0)",
                params![admin, current],
            )
            .unwrap();
            assert_eq!(
                close_installation(&c, "close").unwrap_err().code,
                "admission_closed"
            );
        }
        assert!(
            !c.query_row("SELECT closed FROM installation", [], |r| r
                .get::<_, bool>(0))
                .unwrap()
        );
        // A disabled, ready administrator can still be recovered explicitly.
        c.execute("UPDATE accounts SET current='collection',enabled=0", [])
            .unwrap();
        close_installation(&c, "close").unwrap();
        assert!(
            c.query_row("SELECT closed FROM installation", [], |r| r
                .get::<_, bool>(0))
                .unwrap()
        );
    }
    #[test]
    fn restore_closure_revokes_every_accounts_credentials_and_unbound_capabilities() {
        let c = metadata();
        c.execute("UPDATE installation SET claimed=1", []).unwrap();
        c.execute("UPDATE web_installation SET setup_digest=X'07'", [])
            .unwrap();
        for (id, admin) in [("owner", 1), ("member", 0)] {
            c.execute(
                "INSERT INTO accounts VALUES(?1,?1,'hash',1,1,1,?2,'collection',0,0)",
                params![id, admin],
            )
            .unwrap();
            c.execute("INSERT INTO web_sessions VALUES(?1,?1,1,9999,0,0)", [id])
                .unwrap();
            c.execute("INSERT INTO hostkeys VALUES(?1,?1,1,9999)", [id])
                .unwrap();
            c.execute(
                "INSERT INTO web_session_proofs VALUES(?1,1,NULL,NULL)",
                [id],
            )
            .unwrap();
            c.execute("INSERT INTO web_app_codes VALUES(?1,?1,1,9999)", [id])
                .unwrap();
            c.execute("INSERT INTO web_used_challenges VALUES(?1,9999,NULL)", [id])
                .unwrap();
            c.execute(
                "INSERT INTO web_capabilities VALUES(?1,'invite',?1,1,NULL,NULL,9999,'available')",
                [id],
            )
            .unwrap();
            c.execute("INSERT INTO web_capabilities VALUES(?1 || '-reset','reset',?1,1,?1,1,9999,'available')",[id]).unwrap();
            c.execute(
                "INSERT INTO cf_oauth_grants VALUES(?1,?1,1,1,'client','resource',1,0,9999,0)",
                [id],
            )
            .unwrap();
            c.execute("INSERT INTO cf_oauth_sessions VALUES(?1,?1,1,1,9999)", [id])
                .unwrap();
            c.execute(
                "INSERT INTO cf_oauth_pending VALUES(?1,'request',9999,NULL,?1,1,1)",
                [id],
            )
            .unwrap();
            c.execute(
                "INSERT INTO cf_oauth_codes VALUES(?1,?1,1,1,'request',9999,?1)",
                [id],
            )
            .unwrap();
            c.execute(
                "INSERT INTO cf_oauth_tokens VALUES(?1,?1,'refresh',9999,0)",
                [id],
            )
            .unwrap();
            c.execute("INSERT INTO cf_oauth_transfers VALUES(?1,'upload',?1,1,1,'publication',0,?1,9999,NULL,NULL,?1)",[id]).unwrap();
        }
        c.execute(
            "INSERT INTO cf_oauth_pending VALUES('unbound','request',9999,NULL,NULL,NULL,NULL)",
            [],
        )
        .unwrap();
        let challenge_key = || {
            c.query_row("SELECT key FROM web_challenge_key", [], |r| {
                r.get::<_, Vec<u8>>(0)
            })
            .unwrap()
        };
        let before = challenge_key();
        close_installation(&c, "close").unwrap();
        assert_ne!(challenge_key(), before);
        for table in [
            "web_sessions",
            "hostkeys",
            "web_session_proofs",
            "web_app_codes",
            "web_used_challenges",
            "cf_oauth_sessions",
            "cf_oauth_pending",
            "cf_oauth_codes",
            "cf_oauth_tokens",
            "cf_oauth_transfers",
        ] {
            assert_eq!(
                c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0,
                "{table}"
            );
        }
        assert!(
            c.query_row(
                "SELECT setup_digest IS NULL FROM web_installation",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM web_capabilities WHERE state='available'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM cf_oauth_grants WHERE revoked=0",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(c.query_row("SELECT count(*) FROM accounts WHERE password='hash' AND generation=1 AND epoch=1 AND current='collection'",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }
    #[test]
    fn terminal_journal_rows_and_missing_rows_cannot_be_finished() {
        let c = metadata();
        for outcome in ["success", "failure"] {
            c.execute("DELETE FROM operator_events", []).unwrap();
            record(
                &c,
                &event(Some("digest"), "recover", outcome, "completed"),
                0,
            )
            .unwrap();
            assert_eq!(
                finish_event(
                    &c,
                    &event(Some("digest"), "recover", "failure", "operation_failed")
                )
                .unwrap_err()
                .code,
                "stale_authority"
            );
            assert_eq!(saved(&c, "digest").unwrap().unwrap().outcome, outcome);
        }
        assert!(
            finish_event(
                &c,
                &event(Some("missing"), "recover", "success", "completed")
            )
            .is_err()
        );
        record(
            &c,
            &event(Some("pending"), "recover", "pending", "awaiting_io"),
            0,
        )
        .unwrap();
        finish_event(
            &c,
            &event(Some("pending"), "recover", "success", "completed"),
        )
        .unwrap();
        assert_eq!(saved(&c, "pending").unwrap().unwrap().outcome, "success");
    }
}
