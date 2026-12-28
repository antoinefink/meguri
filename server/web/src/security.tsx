// SPDX-License-Identifier: MIT
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, ApiError, asError, isPasskey, parseSecurity } from "./api";
import type { Me, Passkey, Security as SignInMethods } from "./api";
import { createPasskey, challengeLifetime, forgetPasskey, keepOnlyPasskeys, PasskeyError, nextPasskeyName, passkeyNameError, refused } from "./passkeys";
import type { PasskeyCreation, PasskeyRequest, PasskeySupport } from "./passkeys";
import { AccountName, ConfirmIdentity, failure, PasskeyIcon, useAccountAction } from "./passkey-ui";
import { passwordError } from "./policy";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, FieldGroup, Outcome, TextField } from "./ui";
import type { OutcomeValue } from "./ui";

const maximumPasskeys = 20;
// Always from the current state: an action can outlive the render that started it.
type Update = (change: (current: SignInMethods) => Partial<SignInMethods>) => void;
type Shared = { me: Me; methods: SignInMethods; support: PasskeySupport; apiKeys: boolean; reload: () => Promise<SignInMethods>; update: Update; sessionLoss: () => void };

function PasskeyDate({ value }: { value: string }) {
  return <time dateTime={value}>{new Date(value).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })}</time>;
}
function useConfirm({ me, methods, support, update, sessionLoss }: Shared, reason: string, onCancel?: () => void) {
  const action = useAccountAction(methods.verified_until, sessionLoss), { asking } = action;
  return { ...action, confirm: asking && <ConfirmIdentity reason={reason} me={me} password={methods.password} passkeys={methods.passkeys.some(item => item.usable)} support={support} sessionLoss={sessionLoss}
    onProved={until => { update(() => ({ verified_until: until })); void action.attempt(asking, true); }} onCancel={() => { action.stopAsking(); onCancel?.(); }} /> };
}

function PasskeyRow({ passkey, removed, ...shared }: Shared & { passkey: Passkey; removed: (passkey: Passkey) => void }) {
  const { me, methods, update, reload } = shared, id = useId();
  const [mode, setMode] = useState<"rename" | "remove" | null>(null), [name, setName] = useState(passkey.name);
  const { attempt, pending, asking, confirm, outcome, setOutcome, alive, acting } = useConfirm(shared, `Meguri asks for this before removing ${passkey.name}.`, () => close());
  const row = useRef<HTMLLIElement>(null), focusNext = useRef("");
  const only = !methods.password && !methods.passkeys.some(item => item.usable && item.id !== passkey.id);
  useLayoutEffect(() => {
    if (mode) row.current?.querySelector<HTMLElement>("[data-first]")?.focus();
    else if (focusNext.current) { row.current?.querySelector<HTMLElement>(focusNext.current)?.focus(); focusNext.current = ""; }
  }, [mode]);
  function open(next: "rename" | "remove") { setOutcome(null); setName(passkey.name); setMode(next); }
  function close() { focusNext.current = `[data-action="${mode}"]`; setOutcome(null); setMode(null); }
  // After a lost answer or a missing passkey, the server's list says what is true. A missing row counts as removed.
  async function recheck(caught: unknown): Promise<Passkey | null> {
    if (!["connection_lost", "invalid_response", "route_not_found"].includes(asError(caught).code)) throw caught;
    const current = await reload().catch(() => { throw caught; }), found = current.passkeys.find(item => item.id === passkey.id);
    if (!found) removed(passkey);
    return found ?? null;
  }
  function rename(event: FormEvent) {
    event.preventDefault();
    const error = passkeyNameError(name), wanted = name.trim();
    if (error) { setOutcome({ error: true, text: "Please check the form.", fields: { name: error } }); return; }
    void attempt({ name: "rename", run: async () => {
      let result: Passkey | null;
      try {
        const answer = await api<unknown>(`/api/me/passkeys/${encodeURIComponent(passkey.id)}/rename`, { name: wanted }, undefined, me.id);
        if (!isPasskey(answer) || answer.id !== passkey.id) throw new ApiError("invalid_response");
        result = answer;
      } catch (caught) {
        result = await recheck(caught);
        if (result && result.name !== wanted) throw caught;
      }
      if (!result || !alive.current) return;
      const saved = result;
      update(current => ({ passkeys: current.passkeys.map(item => item.id === saved.id ? saved : item) }));
      close(); setOutcome({ text: `Renamed to ${saved.name}.` });
    } });
  }
  const remove = () => attempt({ name: "remove", proof: true, run: async () => {
    try { await api(`/api/me/passkeys/${encodeURIComponent(passkey.id)}/remove`, {}, undefined, me.id); }
    catch (caught) { if (await recheck(caught)) throw caught; return; }
    if (alive.current) removed(passkey);
  } });
  return <li ref={row} className="grant-row passkey-row" aria-label={`Passkey ${passkey.name}`}>
    <div className="grant-info"><h3>{passkey.name}</h3>
      <ul className="passkey-facts"><li>{passkey.synced ? "Synced" : "On one device only"}</li><li>Added <PasskeyDate value={passkey.created_at} /></li>
        <li>{passkey.last_used_at ? <>Last used <PasskeyDate value={passkey.last_used_at} /></> : "Not used yet"}</li></ul>
    </div>
    {!mode && <div className="actions row-actions">
      <Button variant="outline" data-action="rename" onClick={() => open("rename")}>Rename<span className="sr-only"> {passkey.name}</span></Button>
      <Button variant="outline" data-action="remove" disabled={only} aria-describedby={only ? `${id}-only` : undefined} onClick={() => open("remove")}>Remove<span className="sr-only"> {passkey.name}</span></Button>
    </div>}
    {!passkey.usable && <p className="row-note muted">It was made for an earlier address of this server and no longer signs you in.</p>}
    {only && <p id={`${id}-only`} className="row-note muted">{passkey.usable && "This is your only way to sign in. "}Set a password or add another passkey before you remove it.</p>}
    {mode !== "remove" && <div className="row-note"><Outcome value={outcome} prefix={id} /></div>}
    {mode === "rename" && <form className="confirmation confirmation-form" noValidate aria-label={`Rename ${passkey.name}`} aria-busy={pending !== null} onSubmit={rename} onKeyDown={event => { if (event.key === "Escape" && !pending) close(); }}>
      <TextField id={`${id}-name`} data-first="" label="Passkey name" autoComplete="off" readOnly={pending !== null} value={name} error={outcome?.fields?.name} onChange={event => setName(event.target.value)} />
      <div className="actions"><Button type="submit" aria-disabled={pending !== null}>{pending ? "Saving…" : "Save name"}</Button><Button variant="outline" aria-disabled={pending !== null} onClick={() => { if (!pending) close(); }}>Cancel</Button></div>
    </form>}
    {mode === "remove" && (asking ? confirm : <section className="confirmation" aria-label={`Confirm removing ${passkey.name}`} onKeyDown={event => { if (event.key === "Escape" && !pending) close(); }}>
      <h3>Remove {passkey.name}?</h3>
      <p>It can no longer sign you in. Other browsers that signed in with it are signed out. This browser, your apps and your MCP connections stay signed in.</p>
      <p>Your password manager may keep its copy. You can delete it there.</p>
      <Outcome value={outcome} />
      <div className="actions"><Button variant="outline" data-first="" aria-disabled={pending !== null} onClick={() => { if (!pending) close(); }}>Cancel</Button>
        <Button ref={acting} variant="destructive" aria-disabled={pending !== null} onClick={() => void remove()}>{pending ? "Removing…" : `Confirm remove ${passkey.name}`}</Button></div>
    </section>)}
  </li>;
}

function PasskeysCard(shared: Shared) {
  const { me, methods, support, update, reload } = shared, { passkeys } = methods;
  const card = useRef<HTMLElement>(null), focusRow = useRef<number | null>(null), focusAdd = useRef(false);
  const { attempt, pending, asking, confirm, outcome, setOutcome, alive, acting: addButton } = useConfirm(shared, "Meguri asks for this before adding a way to sign in.", () => { focusAdd.current = true; });
  // `created` waits for a fresh click; `unsaved` was made but its answer from the server was lost.
  const [created, setCreated] = useState<{ creation: PasskeyCreation; at: number } | null>(null);
  const unsaved = useRef<(Awaited<ReturnType<typeof createPasskey>> & { rpId: string; uncertain: boolean }) | null>(null), life = useRef(new AbortController()), proceed = useRef<HTMLButtonElement>(null);
  useEffect(() => { life.current = new AbortController(); return () => life.current.abort(); }, []);
  useLayoutEffect(() => { if (created) proceed.current?.focus(); }, [created]);
  useLayoutEffect(() => {
    if (focusAdd.current && !asking && !created) { focusAdd.current = false; addButton.current?.focus(); }
    if (focusRow.current === null) return;
    const rows = card.current?.querySelectorAll<HTMLElement>('[data-action="rename"]');
    (rows?.[Math.min(focusRow.current, rows.length - 1)] ?? addButton.current ?? card.current)?.focus(); focusRow.current = null;
  });
  const full = passkeys.length >= maximumPasskeys;
  async function add(waiting?: { creation: PasskeyCreation; at: number }) {
    const again = unsaved.current !== null, ready = waiting && Date.now() - waiting.at < challengeLifetime ? waiting.creation : null;
    if (!unsaved.current) {
      const creation = ready ?? await api<PasskeyCreation>("/api/me/passkeys/options", {}, life.current.signal, me.id);
      if (!alive.current) return;
      if (creation.user_id !== me.id) throw new ApiError("stale_authority");
      try { unsaved.current = { ...await createPasskey(creation, life.current.signal, nextPasskeyName(passkeys.map(item => item.name))), rpId: creation.rp_id, uncertain: false }; }
      catch (caught) {
        focusAdd.current = true; setCreated(null);
        // After a verification step the browser may want one more click before its dialog.
        if (!(caught instanceof PasskeyError) || caught.reason !== "blocked") throw caught;
        if (ready) throw refused(methods.password);
        setCreated({ creation, at: Date.now() }); return;
      }
    }
    focusAdd.current = true; setCreated(null);
    const made = unsaved.current;
    try {
      const passkey = await api<unknown>("/api/me/passkeys", made.registration, undefined, me.id);
      if (!isPasskey(passkey)) throw new ApiError("invalid_response");
      update(current => ({ passkeys: [...current.passkeys.filter(item => item.id !== passkey.id), passkey] }));
    } catch (caught) {
      const error = asError(caught), lost = ["connection_lost", "invalid_response"].includes(error.code);
      let saved: boolean | null = false;
      if (lost || (again && ["passkey_exists", "passkey_invalid"].includes(error.code))) saved = await isSaved(made.id);
      if (!alive.current) return;
      // Even a "not saved" is not final then: the first request may still be running.
      if (lost || error.status >= 500) made.uncertain = true;
      if (!saved) {
        const open = lost || saved === null || [429, 500, 503].includes(error.status) || error.code === "verification_required";
        if (!open) {
          unsaved.current = null;
          // Refused for good: this passkey can never sign anyone in, so the password manager may drop it.
          // Not after an unconfirmed answer: the server may hold it.
          if (error.code !== "passkey_exists" && !made.uncertain) void forgetPasskey(made.rpId, made.id);
        }
        throw caught;
      }
    }
    if (!alive.current) return;
    unsaved.current = null; focusAdd.current = true; setOutcome({ text: "Passkey added. You can use it the next time you sign in." });
  }
  // After a lost answer: whether the server holds this very passkey, or null when that cannot be known either.
  async function isSaved(id: string): Promise<boolean | null> {
    try {
      const { allow } = await api<PasskeyRequest>("/api/me/verify/passkey/options", {}, life.current.signal, me.id);
      if (!allow?.some(hint => hint.id === id)) return false;
      await reload(); return true;
    } catch { return null; }
  }
  async function removed(passkey: Passkey) {
    focusRow.current = Math.max(0, passkeys.findIndex(item => item.id === passkey.id));
    update(current => ({ passkeys: current.passkeys.filter(item => item.id !== passkey.id) }));
    setOutcome({ text: `Removed ${passkey.name}.` });
    try {
      const { rp_id, allow } = await api<PasskeyRequest>("/api/me/verify/passkey/options", {}, life.current.signal, me.id);
      if (allow) await keepOnlyPasskeys(rp_id, me.id, allow.map(hint => hint.id));
    } catch { /* Password managers without this update keep a passkey that no longer works. */ }
  }
  return <Card ref={card} tabIndex={-1} aria-labelledby="passkeys"><CardHeader><CardTitle level={2} id="passkeys">Passkeys</CardTitle>
      <CardDescription>{passkeys.length ? "Sign in with your fingerprint, your face or your device’s screen lock." : "Sign in with your fingerprint, your face or your device’s screen lock. There is no password to remember, and nothing that a fake site could steal."}</CardDescription></CardHeader>
    <CardContent>
      {passkeys.length > 0 && <ul className="grant-list passkey-list">{passkeys.map(passkey => <PasskeyRow key={passkey.id} {...shared} passkey={passkey} removed={target => void removed(target)} />)}</ul>}
      <Outcome value={outcome} />
      {asking ? confirm : created ? <section className="confirmation" aria-label="Create your passkey" onKeyDown={event => { if (event.key === "Escape" && !pending) { focusAdd.current = true; setCreated(null); } }}>
        <h3>Ready to create your passkey</h3><p>Your browser will ask where to save it.</p>
        <div className="actions"><Button ref={proceed} aria-disabled={pending !== null} onClick={() => void attempt({ name: "add", proof: true, run: () => add(created) }, true)}>{pending ? "Creating…" : "Continue"}</Button>
          <Button variant="outline" aria-disabled={pending !== null} onClick={() => { if (!pending) { focusAdd.current = true; setCreated(null); } }}>Cancel</Button></div>
      </section> : support.create ? <div className="card-action">
        <Button ref={addButton} variant={passkeys.length ? "outline" : "default"} disabled={full} aria-disabled={full || pending !== null} aria-describedby={full ? "passkey-limit" : undefined} onClick={() => void attempt({ name: "add", proof: true, run: () => add() })}><PasskeyIcon />{pending ? "Creating your passkey…" : "Add a passkey"}</Button>
        {full && <p id="passkey-limit" className="muted">You have {maximumPasskeys} passkeys, the most an account can have. Remove one to add another.</p>}
      </div> : <p className="muted card-action">This browser cannot create passkeys. Open this page in another browser to add one.</p>}
    </CardContent>
  </Card>;
}

function PasswordCard({ onSignedOut, ...shared }: Shared & { onSignedOut: (message: string) => void }) {
  const { me, methods, support, apiKeys, update } = shared, prefix = useId();
  const [current, setCurrent] = useState(""), [password, setPassword] = useState(""), [confirmation, setConfirmation] = useState("");
  const [removing, setRemoving] = useState(false);
  const { attempt, pending, asking, stopAsking, confirm, outcome, setOutcome, alive, acting } = useConfirm(shared, removing ? "Meguri asks for this before removing your password." : "Meguri asks for this before adding a way to sign in.", () => { focusNext.current = removing ? "remove" : "submit"; setRemoving(false); });
  const card = useRef<HTMLElement>(null), focusNext = useRef("");
  const errors = outcome?.fields ?? {}, busy = pending !== null, fallback = methods.passkeys.some(item => item.usable);
  useLayoutEffect(() => {
    if (!focusNext.current || asking) return;
    (focusNext.current === "card" ? card.current : card.current?.querySelector<HTMLElement>(`[data-control="${focusNext.current}"]`))?.focus(); focusNext.current = "";
  });
  function clear() { setCurrent(""); setPassword(""); setConfirmation(""); }
  function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || (asking && !removing)) return;
    stopAsking(); setRemoving(false);
    const fields: Record<string, string> = {}, weak = passwordError(password);
    if (methods.password && !current) fields.current_password = "Enter your current password.";
    if (weak) fields.new_password = weak;
    if (password !== confirmation) fields.confirmation = "The passwords must match exactly.";
    if (Object.keys(fields).length) { setOutcome({ error: true, text: "Please check the form.", fields }); return; }
    void attempt(methods.password ? { name: "save", run: async () => {
      try { await api("/api/password", { current_password: current, new_password: password }, undefined, me.id); }
      catch (caught) {
        if (asError(caught).status !== 401) throw caught;
        // A wrong password and an ended session get the same answer here. Only the session check tells them apart.
        if ((await api<Me>("/api/me")).id !== me.id) throw new ApiError("stale_authority");
        if (!alive.current) return;
        setCurrent(""); setOutcome({ error: true, text: "Please check the form.", fields: { current_password: "That password is not correct." } });
        return;
      }
      if (!alive.current) return;
      clear(); onSignedOut(`Password replaced. Sign in with your new password. Every browser, app and MCP connection was signed out.${apiKeys ? " API keys keep working." : ""}`);
    } } : { name: "save", proof: true, run: async () => {
      await api("/api/me/password/set", { new_password: password }, undefined, me.id);
      if (!alive.current) return;
      clear(); update(() => ({ password: true })); focusNext.current = "card";
      setOutcome({ text: "Password set. You can now sign in with it or with a passkey." });
    } });
  }
  function closeRemoval() { focusNext.current = "remove"; stopAsking(); setOutcome(null); setRemoving(false); }
  const field = (name: string) => ({ id: `${prefix}-${name}`, name, type: "password", readOnly: busy || (asking !== null && !removing), error: errors[name] });
  return <Card ref={card} tabIndex={-1} aria-labelledby="password"><CardHeader><CardTitle level={2} id="password">Password</CardTitle>
      <CardDescription>{methods.password ? `Replacing your password signs out every browser, app and MCP connection.${fallback && apiKeys ? " Your passkeys and API keys keep working." : fallback ? " Your passkeys keep working." : apiKeys ? " Your API keys keep working." : ""}`
        : "This account has no password. You can set one as a second way to sign in, also in your apps. Nothing is signed out."}</CardDescription></CardHeader>
    <CardContent className="stack">
      <form onSubmit={submit} noValidate aria-busy={busy}><FieldGroup>
        {!removing && <Outcome value={outcome} prefix={prefix} />}
        <AccountName me={me} />
        {methods.password && <TextField {...field("current_password")} label="Current password" autoComplete="current-password" value={current} onChange={event => setCurrent(event.target.value)} />}
        <TextField {...field("new_password")} label="New password" autoComplete="new-password" value={password} onChange={event => setPassword(event.target.value)} hint="Use a long password or passphrase. Spaces and letter case are preserved." />
        <TextField {...field("confirmation")} label="Confirm new password" autoComplete="new-password" value={confirmation} onChange={event => setConfirmation(event.target.value)} />
        {!(asking && !removing) && <Button ref={removing ? null : acting} type="submit" data-control="submit" className="form-action" aria-disabled={busy}>{pending === "save" ? "Submitting…" : methods.password ? "Replace password and sign out" : "Set password"}</Button>}
      </FieldGroup></form>
      {asking && !removing && confirm}
      {methods.password && support.server && <div className="card-section">
        {!removing ? <>
          <div className="grant-info"><h3>Remove password</h3><p id={`${prefix}-remove`}>{fallback ? "Sign in only with a passkey. Apps then connect with a one-time code." : "Add a passkey first, so that you keep a way to sign in."}</p></div>
          <Button variant="outline" data-control="remove" disabled={!fallback} aria-describedby={`${prefix}-remove`} onClick={() => { if (!busy) { setOutcome(null); setRemoving(true); focusNext.current = "cancel"; } }}>Remove password</Button>
        </> : asking ? confirm : <section className="confirmation" aria-label="Confirm removing your password" onKeyDown={event => { if (event.key === "Escape" && !busy) closeRemoval(); }}>
          <h3>Remove your password?</h3>
          <p>This signs out every browser, app and MCP connection, including this browser. After that, sign in with a passkey.{apiKeys && " Your API keys keep working."}</p>
          <Outcome value={outcome} />
          <div className="actions"><Button variant="outline" data-control="cancel" aria-disabled={busy} onClick={() => { if (!busy) closeRemoval(); }}>Cancel</Button>
            <Button ref={acting} variant="destructive" aria-disabled={busy} onClick={() => void attempt({ name: "remove", proof: true, run: async () => {
              await api("/api/me/password/remove", {}, undefined, me.id);
              if (alive.current) onSignedOut(`Password removed. Sign in with your passkey.${apiKeys ? " API keys keep working." : ""}`);
            } })}>{pending === "remove" ? "Removing…" : "Confirm remove password"}</Button></div>
        </section>}
      </div>}
    </CardContent>
  </Card>;
}

function SignOutCard({ onSignedOut, ...shared }: Shared & { onSignedOut: (message: string) => void }) {
  const [open, setOpen] = useState(false), content = useRef<HTMLDivElement>(null), restoreFocus = useRef(false);
  const { attempt, pending, asking, confirm, outcome, setOutcome, alive, acting } = useConfirm(shared, "Meguri asks for this before signing out everywhere.", () => close());
  const busy = pending !== null;
  useLayoutEffect(() => {
    if (open || restoreFocus.current) content.current?.querySelector<HTMLElement>("button")?.focus();
    restoreFocus.current = false;
  }, [open]);
  function close() { restoreFocus.current = true; setOutcome(null); setOpen(false); }
  return <Card aria-labelledby="sign-out-everywhere"><CardHeader><CardTitle level={2} id="sign-out-everywhere">Sign out everywhere</CardTitle>
      <CardDescription>End every sign-in to your account, for example after you lose a device.</CardDescription></CardHeader>
    <CardContent><div ref={content}>
      {!open ? <Button variant="outline" onClick={() => setOpen(true)}>Sign out everywhere</Button>
        : asking ? confirm : <section className="confirmation" aria-label="Confirm signing out everywhere" onKeyDown={event => { if (event.key === "Escape" && !busy) close(); }}>
          <h3>Sign out everywhere?</h3>
          <p>This signs out every browser, including this one, and every app and MCP connection. Unused sign-in codes stop working.</p>
          <p>Your ways to sign in stay the same.{shared.apiKeys && " API keys keep working: revoke those on the Connection page."}</p>
          <Outcome value={outcome} />
          <div className="actions"><Button variant="outline" aria-disabled={busy} onClick={() => { if (!busy) close(); }}>Cancel</Button>
            <Button ref={acting} variant="destructive" aria-disabled={busy} onClick={() => void attempt({ name: "sign-out", proof: true, run: async () => {
              await api("/api/me/sign-out-everywhere", {}, undefined, shared.me.id);
              if (alive.current) onSignedOut("Signed out everywhere. Your ways to sign in have not changed.");
            } })}>{busy ? "Signing out…" : "Confirm sign out everywhere"}</Button></div>
        </section>}
    </div></CardContent>
  </Card>;
}

// App keys this screen by account ID and visit, so identity changes discard its state.
export function Security({ me, support, apiKeys, sessionLoss, onSignedOut }: { me: Me; support: PasskeySupport; apiKeys: boolean; sessionLoss: () => void; onSignedOut: (message: string) => void }) {
  const [methods, setMethods] = useState<SignInMethods | null>(null);
  const [outcome, setOutcome] = useState<OutcomeValue | null>(null), alive = useRef(true), changes = useRef(0);
  async function load(signal?: AbortSignal): Promise<SignInMethods> {
    const seen = changes.current;
    const result = parseSecurity(await api<unknown>("/api/me/security", undefined, signal, me.id));
    if (result.account_id !== me.id) throw new ApiError("stale_authority");
    // Something changed here meanwhile, so this answer may be older than the page.
    if (alive.current && seen !== changes.current) return load(signal);
    if (alive.current && !signal?.aborted) setMethods(result);
    return result;
  }
  function open(signal?: AbortSignal) {
    setOutcome(null);
    load(signal).catch(caught => {
      if (!alive.current || signal?.aborted) return;
      const error = asError(caught);
      if (error.status === 401 || error.code === "stale_authority") sessionLoss(); else setOutcome(failure(caught));
    });
  }
  useEffect(() => {
    alive.current = true;
    const controller = new AbortController();
    open(controller.signal);
    return () => { alive.current = false; controller.abort(); };
  }, []);
  const shared = { me, support, apiKeys, sessionLoss, reload: () => load(), update: (change => { changes.current += 1; setMethods(value => value && { ...value, ...change(value) }); }) satisfies Update };
  return <div className="stack settings-page"><header className="page-heading"><p className="eyebrow">Your account</p><h1>Security</h1><p>{support.server ? "Choose how you sign in to Meguri." : "Change your password, or sign out everywhere."}</p></header>
    {methods ? <>{support.server && <PasskeysCard {...shared} methods={methods} />}<PasswordCard {...shared} methods={methods} onSignedOut={onSignedOut} />
      <SignOutCard {...shared} methods={methods} onSignedOut={onSignedOut} /></>
      : outcome ? <div className="stack"><Outcome value={outcome} /><div><Button variant="outline" onClick={() => open()}>Try again</Button></div></div> : <p role="status">Loading your sign-in methods…</p>}
  </div>;
}
