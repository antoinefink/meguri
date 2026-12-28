// SPDX-License-Identifier: MIT
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { accessLabel, api, ApiError, mcpDescriptions, parseApiKeys, parseNewApiKey, parseSecurity } from "./api";
import type { ApiKey, ApiKeyAccess, Me, Security } from "./api";
import { ConfirmIdentity, useAccountAction } from "./passkey-ui";
import { passkeyNameError } from "./passkeys";
import type { PasskeySupport } from "./passkeys";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, CopyValue, Field, FieldLabel, Outcome, TextField } from "./ui";
import type { OutcomeValue } from "./ui";

const maximumKeys = 20;

function KeyDate({ value }: { value: string }) {
  return <time dateTime={value}>{new Date(value).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })}</time>;
}

function KeyRow({ item, busy, revoking, revoke }: { item: ApiKey; busy: boolean; revoking: boolean; revoke: () => void }) {
  const [confirm, setConfirm] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null), cancel = useRef<HTMLButtonElement>(null), restoreFocus = useRef(false);
  useLayoutEffect(() => {
    if (confirm) cancel.current?.focus();
    else if (restoreFocus.current) { trigger.current?.focus(); restoreFocus.current = false; }
  }, [confirm]);
  function close() { if (!busy) { restoreFocus.current = true; setConfirm(false); } }
  return <li className="grant-row" aria-label={`API key ${item.name}`}>
    <div className="grant-info"><h3>{item.name}</h3><p><strong>{accessLabel[item.access]}</strong></p>
      <ul className="passkey-facts"><li>Created <KeyDate value={item.created_at} /></li>
        <li>{item.last_used_at ? <>Last used <KeyDate value={item.last_used_at} /></> : "Not used yet"}</li></ul></div>
    {!confirm && <Button ref={trigger} data-key-action="" variant="outline" aria-disabled={busy} onClick={() => { if (!busy) setConfirm(true); }}>Revoke<span className="sr-only"> {item.name}</span></Button>}
    {confirm && <section className="confirmation" aria-label={`Confirm revoking ${item.name}`} onKeyDown={event => { if (event.key === "Escape") close(); }}>
      <h3>Revoke {item.name}?</h3><p>Applications that use this key lose access at once. You cannot undo this.</p>
      <div className="actions"><Button ref={cancel} variant="outline" aria-disabled={busy} onClick={close}>Cancel</Button>
        <Button variant="destructive" aria-disabled={busy} onClick={() => { if (!busy) revoke(); }}>{revoking ? "Revoking…" : `Confirm revoke ${item.name}`}</Button></div>
    </section>}
  </li>;
}

export function ApiKeys({ me, support, sessionLoss }: { me: Me; support: PasskeySupport; sessionLoss: () => void }) {
  const prefix = useId(), [keys, setKeys] = useState<ApiKey[] | null>(null), [methods, setMethods] = useState<Security | null>(null);
  const [open, setOpen] = useState(false), [name, setName] = useState(""), [access, setAccess] = useState<ApiKeyAccess>("read");
  const [created, setCreated] = useState<{ id: string; name: string; key: string } | null>(null);
  const { attempt, pending, asking, stopAsking, outcome, setOutcome, alive, acting } = useAccountAction(methods?.verified_until ?? null, sessionLoss);
  const card = useRef<HTMLElement>(null), focusNext = useRef<string | number | null>(null), busy = pending !== null;
  const load = (signal?: AbortSignal) => attempt({ name: "load", run: async () => {
    const [list, security] = await Promise.all([api<unknown>("/api/me/api-keys", undefined, signal, me.id), api<unknown>("/api/me/security", undefined, signal, me.id)]);
    const checked = parseSecurity(security);
    if (checked.account_id !== me.id) throw new ApiError("stale_authority");
    if (alive.current && !signal?.aborted) { setKeys(parseApiKeys(list, me.id)); setMethods(checked); }
  } });
  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, []);
  // A number is the row of a revoked key; the text is a control's name.
  useLayoutEffect(() => {
    const next = focusNext.current, root = card.current;
    if (next === null || asking || !root) return;
    focusNext.current = null;
    const rows = root.querySelectorAll<HTMLElement>("[data-key-action]");
    const target = typeof next === "number" ? rows[Math.min(next, rows.length - 1)] : root.querySelector<HTMLElement>(next);
    (target ?? root).focus();
  });
  function close() { focusNext.current = "[data-new-key]"; stopAsking(); setOutcome(null); setOpen(false); setName(""); setAccess("read"); }
  function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || asking) return;
    const error = passkeyNameError(name), wanted = name.trim();
    if (error) { setOutcome({ error: true, text: "Please check the form.", fields: { name: error } }); return; }
    void attempt({ name: "create", proof: true, run: async () => {
      let result;
      try { result = parseNewApiKey(await api<unknown>("/api/me/api-keys", { name: wanted, access }, undefined, me.id), me.id); }
      catch (caught) {
        if (!(caught instanceof ApiError) || !["connection_lost", "invalid_response"].includes(caught.code)) throw caught;
        // The key may exist, but nobody can ever see it again.
        const list = await api<unknown>("/api/me/api-keys", undefined, undefined, me.id).then(value => parseApiKeys(value, me.id)).catch(() => null);
        if (!alive.current) return;
        if (list) setKeys(list);
        setOutcome({ error: true, text: "The new key was lost on its way here. If the list shows it, revoke it and create another one." });
        return;
      }
      if (!alive.current) return;
      setKeys(current => [...current ?? [], result.details]);
      close(); setCreated({ id: result.details.id, name: result.details.name, key: result.key }); focusNext.current = "[data-created] input";
    } });
  }
  const revoke = (item: ApiKey) => attempt({ name: item.id, run: async () => {
    const result = await api<{ account_id: string }>(`/api/me/api-keys/${encodeURIComponent(item.id)}/revoke`, {}, undefined, me.id);
    if (result?.account_id !== me.id) throw new ApiError("stale_authority");
    if (!alive.current) return;
    focusNext.current = Math.max(0, keys?.findIndex(key => key.id === item.id) ?? 0);
    setKeys(current => current?.filter(key => key.id !== item.id) ?? null);
    if (created?.id === item.id) setCreated(null);
    setOutcome({ text: `Revoked ${item.name}.` });
  } });
  const full = (keys?.length ?? 0) >= maximumKeys, errors: NonNullable<OutcomeValue["fields"]> = outcome?.fields ?? {};
  return <Card ref={card} tabIndex={-1} aria-labelledby="api-keys"><CardHeader><CardTitle level={2} id="api-keys">API keys</CardTitle>
      <CardDescription>Connect your own scripts and other applications to your synced collection. A key works until you revoke it, even if you change your password.</CardDescription></CardHeader>
    <CardContent className="stack"><CopyValue label="API URL" value={new URL("/api/v1", me.server_url).href}>
        <p className="muted">See <a href="/api/v1/openapi.json">the list of operations</a> in OpenAPI format.</p></CopyValue>
      {created && <div data-created=""><CopyValue label={`New key: ${created.name}`} value={created.key}>
        <p className="muted">Copy it now and keep it safe. Meguri cannot show it again.</p></CopyValue></div>}
      {!open && <Outcome value={outcome} />}
      {!keys && (outcome?.error ? <div><Button variant="outline" onClick={() => void load()}>Try again</Button></div> : <p role="status">Loading API keys…</p>)}
      {keys && keys.length > 0 && <ul className="grant-list">{keys.map(item => <KeyRow key={item.id} item={item} busy={busy || asking !== null} revoking={pending === item.id} revoke={() => void revoke(item)} />)}</ul>}
      {keys && methods && (!open ? <div className="card-action">
        <Button data-new-key="" variant="outline" disabled={full} aria-disabled={full || busy} aria-describedby={full ? `${prefix}-full` : undefined}
          onClick={() => { if (!busy) { setOutcome(null); setCreated(null); setOpen(true); focusNext.current = "form input"; } }}>Create an API key</Button>
        {full && <p id={`${prefix}-full`} className="muted">You have {maximumKeys} API keys, the most an account can have. Revoke one to create another.</p>}
      </div> : asking ? <ConfirmIdentity reason="Meguri asks for this before creating an API key." me={me} password={methods.password} passkeys={methods.passkeys.some(item => item.usable)} support={support} sessionLoss={sessionLoss}
          onProved={until => { setMethods(value => value && { ...value, verified_until: until }); void attempt(asking, true); }} onCancel={() => { focusNext.current = "form [type=submit]"; stopAsking(); }} />
        : <form className="confirmation confirmation-form" noValidate aria-label="Create an API key" aria-busy={busy} onSubmit={submit} onKeyDown={event => { if (event.key === "Escape" && !busy) close(); }}>
          <h3>Create an API key</h3><Outcome value={outcome} prefix={prefix} />
          <TextField id={`${prefix}-name`} label="Key name" autoComplete="off" readOnly={busy} value={name} error={errors.name} hint="For example, the application that will use it." onChange={event => setName(event.target.value)} />
          <fieldset className="consent-choices" disabled={busy}><legend>Collection access</legend>
            {(["read", "read_write"] as const).map(option => <Field key={option}>
              <FieldLabel className="consent-option" htmlFor={`${prefix}-${option}`}><input id={`${prefix}-${option}`} type="radio" name={`${prefix}-access`} value={option} checked={access === option} onChange={() => setAccess(option)} aria-labelledby={`${prefix}-${option}-label`} aria-describedby={`${prefix}-${option}-description`} />
                <span><span id={`${prefix}-${option}-label`}>{accessLabel[option]}</span><span className="muted" id={`${prefix}-${option}-description`}>{mcpDescriptions[option]}</span></span>
              </FieldLabel>
            </Field>)}
          </fieldset>
          <div className="actions"><Button ref={acting} type="submit" aria-disabled={busy}>{pending === "create" ? "Creating…" : "Create key"}</Button><Button variant="outline" aria-disabled={busy} onClick={() => { if (!busy) close(); }}>Cancel</Button></div>
        </form>)}
    </CardContent>
  </Card>;
}
