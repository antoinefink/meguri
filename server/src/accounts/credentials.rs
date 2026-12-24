// SPDX-License-Identifier: MIT
use super::*;

const BROWSER_SESSION_SECONDS: i64 = 365 * 86400;
const BROWSER_RENEW_INTERVAL_SECONDS: i64 = 86400;

/// Issues a browser session in the transaction that rechecked its account.
/// Signing in is itself a recent verification.
pub(super) fn start_session(
    tx: &Connection,
    account: &Account,
    session: &[u8; 32],
    passkey: Option<&str>,
) -> Result<i64> {
    let expires = now() + BROWSER_SESSION_SECONDS;
    tx.execute(
        "INSERT INTO credentials(hash,kind,account_id,generation,expires_at) VALUES(?1,'session',?2,?3,?4)",
        params![session.as_slice(), account.identity.id, account.generation, expires],
    )?;
    passkeys::prove(tx, session, passkey)?;
    Ok(expires)
}

impl Service {
    pub async fn browser_authority(&self, token: &str) -> Result<BrowserAuthority> {
        let hash = crypto::bearer(token).map_err(|_| Error::new("authentication_failed"))?;
        self.metadata
            .run(move |c| {
                admission(c)?;
                let id: Option<String> = c
                    .query_row(
                        "SELECT account_id FROM credentials WHERE hash=?1 AND kind='session'",
                        [hash.as_slice()],
                        |r| r.get(0),
                    )
                    .optional()?;
                let account = read_account(c, &id.ok_or(Error::new("authentication_failed"))?)?
                    .ok_or(Error::new("authentication_failed"))?;
                let a = BrowserAuthority { account, hash };
                check_browser(c, &a, "authentication_failed")?;
                Ok(a)
            })
            .await
    }
    pub async fn validate_hostkey(&self, hostkey: &str) -> Result<NativeAuthority> {
        let hash = crypto::bearer(hostkey).map_err(|_| Error::new("authentication_failed"))?;
        self.metadata.run(move |c| {
            admission(c)?;
            let row:Option<(String,i64,Vec<u8>)>=c.query_row("SELECT account_id,generation,hash FROM credentials WHERE hash=?1 AND kind='hostkey' AND revoked=0",[hash.as_slice()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let (id,generation,stored)=row.ok_or(Error::new("authentication_failed"))?;
            if !crypto::same_digest(&stored,&hash) { return Err(Error::new("authentication_failed")); }
            let data_epoch=crate::storage::reset::admitted_epoch(c,&id)?;
            let a=NativeAuthority{id,generation,data_epoch}; barrier::check_native_generation(c,&a)?; Ok(a)
        }).await
    }
    pub async fn browser_login(
        &self,
        ip: IpAddr,
        name: &str,
        password: String,
    ) -> Result<(Identity, String)> {
        let (identity, token, _) = self.browser_login_session(ip, name, password).await?;
        Ok((identity, token))
    }
    pub(crate) async fn browser_login_session(
        &self,
        ip: IpAddr,
        name: &str,
        password: String,
    ) -> Result<(Identity, String, i64)> {
        let (identity, token, expiry) = self.login(Some(ip), name, password, "session").await?;
        Ok((identity, token, expiry.expect("browser session expiry")))
    }
    /// Separate from browser cookies; U5 maps generic auth failure to native 403.
    pub async fn native_login(
        &self,
        ip: IpAddr,
        name: &str,
        password: String,
    ) -> Result<(Identity, String)> {
        let (identity, token, _) = self.login(Some(ip), name, password, "hostkey").await?;
        Ok((identity, token))
    }
    /// HTTP hostKey has already charged the client before collecting its body.
    pub(crate) async fn native_login_after_client(
        &self, name: &str, password: String,
    ) -> Result<(Identity, String)> {
        let (identity, token, _) = self.login(None, name, password, "hostkey").await?;
        Ok((identity, token))
    }
    async fn login(
        &self,
        ip: Option<IpAddr>,
        name: &str,
        password: String,
        kind: &'static str,
    ) -> Result<(Identity, String, Option<i64>)> {
        let name = match ip {
            Some(ip) => self.name_attempt(ip, name),
            None => self.login_name_attempt(None, name),
        }.map_err(|e| {
            if e.code == "validation_failed" {
                Error::new("authentication_failed")
            } else {
                e
            }
        })?;
        // Native clients can type a one-time code in place of the password.
        let code = (kind == "hostkey").then(|| crate::passkey::app_code_digest(&password)).flatten();
        let (original, has_password, live_code) = self
            .metadata
            .run(move |c| {
                admission(c)?;
                let id: Option<String> = c
                    .query_row("SELECT id FROM accounts WHERE username=?1", [name], |r| {
                        r.get(0)
                    })
                    .optional()?;
                let account = match id {
                    Some(id) => read_account(c, &id)?.filter(Account::usable),
                    None => None,
                };
                let Some(account) = account else { return Ok((None, false, false)) };
                let has_password = !passkeys::passwordless(c, &account.identity.id)?;
                let live = match &code {
                    Some(code) => passkeys::live_app_code(c, &account, code)?,
                    None => false,
                };
                Ok((Some(account), has_password, live))
            })
            .await?;
        // Public synthetic PHC with the production cost. Unknown/disabled names
        // enter exactly the same bounded pool; even a matching dummy proof never
        // supplies an identity. No per-request dummy hash generation is needed.
        const DUMMY_PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAECAwQFBgcICQoLDA0ODw$krbozlfmG/YbBoj1y9KHSlgK7HHNhVNfzFmZ8bEcWH4";
        let phc = original
            .as_ref()
            .map_or(DUMMY_PHC, |a| a.phc.as_str())
            .to_owned();
        let matches = self
            .hashes
            .run(move || Ok(crypto::verify(&password, &phc)))
            .await?;
        // A code is spent only when the password itself did not sign in.
        let code = match (matches && has_password, code) {
            (true, _) => None,
            (false, Some(code)) if live_code => Some(code),
            _ => return Err(Error::new("authentication_failed")),
        };
        let original = original.ok_or(Error::new("authentication_failed"))?;
        self.pause("login_after_proof").await;
        let gate = self.barriers.get(&original.identity.id)?;
        let guard = gate.enter().await;
        #[cfg(feature = "test-hooks")]
        self.pause("login_with_barrier").await;
        let token = crypto::random_token()?;
        let hash = crypto::bearer(&token)?;
        let (identity,expiry)=self.metadata.run(move |c| {
            let _publication=(gate,guard);
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?; admission(&tx)?;
            let current=read_account(&tx,&original.identity.id)?.filter(|a|a.usable() && a.revision==original.revision && a.generation==original.generation && a.phc==original.phc).ok_or(Error::new("authentication_failed"))?;
            if let Some(code)=code {
                if !passkeys::live_app_code(&tx,&current,&code)? {return Err(Error::new("authentication_failed"));}
                passkeys::end_app_code(&tx,&current.identity.id)?;
            }
            let expiry=if kind=="session" {Some(start_session(&tx,&current,&hash,None)?)} else {
                tx.execute("INSERT INTO credentials(hash,kind,account_id,generation) VALUES(?1,'hostkey',?2,?3)",params![hash.as_slice(),current.identity.id,current.generation])?;
                None
            };
            tx.commit()?; Ok((current.identity,expiry))
        }).await?;
        Ok((identity, token, expiry))
    }
    /// Only the browser identity endpoint rolls sessions. Ordinary identity and
    /// authority reads stay read-only, including before the daily boundary.
    pub(crate) async fn browser_me(&self, authority: BrowserAuthority) -> Result<(Identity, i64)> {
        #[cfg(feature = "test-hooks")]
        let hooks = self.hooks.clone();
        self.metadata.run(move |c| {
            admission(c)?;
            let checked_at = now();
            let (account, expires_at) =
                check_browser_expiry(c, &authority, "authentication_failed", checked_at)?;
            let renewal_threshold = BROWSER_SESSION_SECONDS - BROWSER_RENEW_INTERVAL_SECONDS;
            if expires_at - checked_at > renewal_threshold {
                return Ok((account.identity, expires_at));
            }

            // A competing renewal or revocation may have won while acquiring
            // the writer. Recheck original authority and expiry at a fresh time.
            #[cfg(feature = "test-hooks")]
            tokio::runtime::Handle::current()
                .block_on(hooks.hit("browser_session_before_renewal"));
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let checked_at = now();
            let (account, mut expires_at) =
                check_browser_expiry(&tx, &authority, "authentication_failed", checked_at)?;
            if expires_at - checked_at <= renewal_threshold {
                expires_at = checked_at + BROWSER_SESSION_SECONDS;
                tx.execute(
                    "UPDATE credentials SET expires_at=?2 WHERE hash=?1 AND kind='session'",
                    params![authority.hash.as_slice(), expires_at],
                )?;
            }
            tx.commit()?;
            Ok((account.identity, expires_at))
        }).await
    }
    pub async fn logout(&self, token: &str) -> Result<()> {
        let hash = crypto::bearer(token).map_err(|_| Error::new("authentication_failed"))?;
        let id = self.metadata.run(move |c| {
            admission(c)?;
            c.query_row("SELECT account_id FROM credentials WHERE hash=?1 AND kind='session'", [hash.as_slice()], |r|r.get::<_,String>(0))
                .optional()?.ok_or(Error::new("authentication_failed"))
        }).await?;
        // Serialize only with browser collection commits. Sign-out remains
        // independent of MCP/native publication and can invalidate a paused
        // consent/grant action before its committing recheck.
        let gate = self.barriers.get(&id)?;
        let guard = gate.enter_browser_commit().await;
        #[cfg(feature = "test-hooks")]
        let hooks = self.hooks.clone();
        self.metadata.run(move |c| {
            let _browser_commit = (gate, guard);
            admission(c)?;
            // Retain revoked rows for idempotent sign-out of a formerly valid
            // cookie. An absent/foreign cookie never revokes another session.
            let stored = c.query_row("SELECT hash FROM credentials WHERE hash=?1 AND account_id=?2 AND kind='session'",
                params![hash.as_slice(),id], |r|r.get::<_,Vec<u8>>(0)).optional()?;
            if !stored.is_some_and(|v|crypto::same_digest(&v,&hash)) {return Err(Error::new("authentication_failed"));}
            #[cfg(feature = "test-hooks")]
            tokio::runtime::Handle::current().block_on(hooks.hit("browser_logout_before_revocation"));
            c.execute("UPDATE credentials SET revoked=1 WHERE hash=?1 AND kind='session'",[hash.as_slice()])?;
            Ok(())
        }).await
    }
    pub async fn change_password(
        &self,
        _ip: IpAddr,
        authority: BrowserAuthority,
        current: String,
        new: String,
    ) -> Result<()> {
        let original = self
            .metadata
            .run({
                let a = authority.clone();
                move |c| {
                    admission(c)?;
                    check_browser(c, &a, "authentication_failed")
                }
            })
            .await?;
        self.attempts.account(&original.identity.id)?;
        crypto::new_password(&new).map_err(|_| Error::field("new_password"))?;
        let phc = original.phc.clone();
        let replacement = self
            .hashes
            .run(move || {
                if !crypto::verify(&current, &phc) {
                    return Err(Error::new("authentication_failed"));
                }
                crypto::hash(&new)
            })
            .await?;
        self.pause("password_after_proof").await;
        let gate = self.barriers.get(&original.identity.id)?;
        let guard = gate.enter().await;
        self.pause("password_with_barrier").await;
        self.metadata
            .run(move |c| {
                let _guard = guard;
                let _gate = gate.clone();
                let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                admission(&tx)?;
                let current = check_browser(&tx, &authority, "authentication_failed")?;
                if current.revision != original.revision
                    || current.generation != original.generation
                    || current.phc != original.phc
                    || passkeys::passwordless(&tx, &current.identity.id)?
                {
                    return Err(Error::new("authentication_failed"));
                }
                gate.retire()?;
                replace_password(&tx, &current.identity.id, &replacement)?;
                tx.commit()?;
                Ok(())
            })
            .await
    }
    /// Stopped-service recovery uses the same owner lock as serve. A Service is
    /// not needed or instantiated, so no HTTP listener can coexist with this.
    pub async fn recover_admin(
        root: DataRoot,
        id: String,
        password: String,
        reenable: bool,
    ) -> Result<()> {
        crypto::new_password(&password)?;
        let metadata = Metadata::new(Arc::new(root));
        metadata.files(|r| {
            r.upgrade_media()?;
            r.upgrade_deletions()?;
            r.upgrade_oauth()?;
            r.upgrade_resets()
        }).await?;
        let phc = HashPool::default()
            .run(move || crypto::hash(&password))
            .await?;
        metadata
            .run(move |c| {
                let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let a = read_account(&tx, &id)?
                    .filter(|a| a.identity.role == "admin" && a.state == "ready")
                    .ok_or(Error::new("permission_denied"))?;
                replace_password(&tx, &a.identity.id, &phc)?;
                passkeys::clear(&tx, &a.identity.id)?;
                if reenable {
                    tx.execute("UPDATE accounts SET enabled=1 WHERE id=?1", [id])?;
                }
                // Deliberately leave service_state.admission_open untouched.
                tx.commit()?;
                Ok(())
            })
            .await
    }
}
