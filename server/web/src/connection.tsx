// SPDX-License-Identifier: MIT
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { accessLabel, api, ApiError, asError, errorMessage, legacyMCPDescriptions, mcpDescriptions, parseSecurity } from "./api";
import type { AppCode, MCPGrant, MCPGrants, MCPRevocation, Me, Security } from "./api";
import { ConfirmIdentity, useAccountAction } from "./passkey-ui";
import type { PasskeySupport } from "./passkeys";
import { ApiKeys } from "./api-keys";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, CopyValue, Outcome } from "./ui";
import type { OutcomeValue } from "./ui";

// An unreviewed client is known by its hostname, never by the name it chose.
const grantTitle = (grant: MCPGrant) => grant.client_host ?? grant.client_name;
function GrantRow({ grant, pending, revoke }: { grant: MCPGrant; pending: boolean; revoke: () => Promise<void> }) {
  const [confirm, setConfirm] = useState(false), title = grantTitle(grant);
  const previewMedia = grant.permission_version === 2 || (grant.permission_version === undefined && grant.access === "manage" && grant.allow_media === true);
  const description = grant.permission_version === 2 && grant.access !== "manage"
    ? grant.access === "read_write"
      ? "Read and download the full collection database. Upload files, edit or delete notes and decks in bulk, and change note types, templates and scheduling."
      : mcpDescriptions.read
    : legacyMCPDescriptions[grant.access];
  const trigger = useRef<HTMLButtonElement>(null), cancel = useRef<HTMLButtonElement>(null), restoreFocus = useRef(false);
  useLayoutEffect(() => {
    if (confirm) cancel.current?.focus();
    else if (restoreFocus.current) { trigger.current?.focus(); restoreFocus.current = false; }
  }, [confirm]);
  function close() { if (!pending) { restoreFocus.current = true; setConfirm(false); } }
  return <li className="grant-row" aria-label={`Connection ${title}`}>
    <div className="grant-info"><h3>{title}</h3>{grant.client_host && grant.client_name !== grant.client_host && <p>Name it gives itself: <bdi>{grant.client_name}</bdi></p>}<p><strong>{accessLabel[grant.access]}</strong></p>
      <p>{description}</p>
      {(grant.permission_version === undefined || grant.access === "read_write") && <p>{previewMedia ? "Includes synced images and audio for saved and draft previews, including files named directly in drafts." : "Previews are text-only."}</p>}
      <p>Created <time dateTime={grant.created_at}>{new Date(grant.created_at).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })}</time></p>
    </div>
    <Button ref={trigger} data-grant-action variant="outline" aria-disabled={pending || confirm} onClick={() => { if (!pending && !confirm) setConfirm(true); }}>Revoke<span className="sr-only"> {title}</span></Button>
    {confirm && <section className="confirmation" aria-label={`Confirm revoking ${title}`} onKeyDown={event => { if (event.key === "Escape") close(); }}>
      <h3>Revoke {title}?</h3><p>This removes this connection’s {accessLabel[grant.access]} permission. {previewMedia && "This also removes access to synced images and audio for saved and draft previews. "}The client will need your permission to connect again.</p>
      <div className="actions"><Button ref={cancel} variant="outline" aria-disabled={pending} onClick={close}>Cancel</Button>
        <Button variant="destructive" aria-disabled={pending} onClick={() => { if (!pending) void revoke(); }}>{pending ? "Revoking…" : `Confirm revoke ${title}`}</Button></div>
    </section>}
  </li>;
}

const codeLifetime = 10 * 60_000;
const codeExpired: OutcomeValue = { text: "The code has expired. Create a new one if you still need it." };
// W13.6: a one-time code stands in for the password in clients that only know passwords.
function ConnectionDetails({ me, support, sessionLoss }: { me: Me; support: PasskeySupport; sessionLoss: () => void }) {
  const [methods, setMethods] = useState<Security | null>(null), [code, setCode] = useState<(AppCode & { at: number }) | null>(null);
  const { attempt, pending, asking, stopAsking, outcome, setOutcome, alive, acting } = useAccountAction(methods?.verified_until ?? null, sessionLoss);
  const area = useRef<HTMLDivElement>(null), focusTrigger = useRef(false);
  const load = (signal?: AbortSignal) => attempt({ name: "load", run: async () => {
    const result = parseSecurity(await api<unknown>("/api/me/security", undefined, signal, me.id));
    if (result.account_id !== me.id) throw new ApiError("stale_authority");
    if (alive.current) setMethods(result);
  } });
  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, []);
  useEffect(() => {
    if (!code) return;
    // Counted here from the request, because this device's clock may be wrong.
    const { at } = code, expire = () => { setCode(null); setOutcome(codeExpired); }, timer = setTimeout(expire, at + codeLifetime - Date.now());
    // Timers pause while the computer sleeps, so check the age again when the person comes back.
    const back = () => { if (document.visibilityState === "visible" && Date.now() - at >= codeLifetime) expire(); };
    addEventListener("focus", back); document.addEventListener("visibilitychange", back);
    return () => { clearTimeout(timer); removeEventListener("focus", back); document.removeEventListener("visibilitychange", back); };
  }, [code]);
  useLayoutEffect(() => { if (code) area.current?.querySelector<HTMLInputElement>("input")?.focus(); }, [code]);
  useLayoutEffect(() => { if (focusTrigger.current && !asking) { focusTrigger.current = false; acting.current?.focus(); } });
  const create = () => attempt({ name: "code", proof: true, run: async () => {
    setCode(null);
    const at = Date.now(), result = await api<AppCode>("/api/me/app-code", {}, undefined, me.id);
    if (!alive.current) return;
    if (typeof result?.code !== "string" || !result.code || !Number.isFinite(Date.parse(result.expires_at))) throw new ApiError("invalid_response");
    if (Date.now() - at >= codeLifetime) { setOutcome(codeExpired); return; }
    setCode({ ...result, at });
  } });
  return <Card><CardHeader><CardTitle level={2}>Connection details</CardTitle><CardDescription>{methods?.password === false ? "Sign in to a compatible client with your username and a one-time sign-in code." : "Sign in to a compatible client with your username and account password."}</CardDescription></CardHeader>
    <CardContent className="stack"><CopyValue label="Server URL" value={me.server_url} /><CopyValue label="Username" value={me.username} />
      <Outcome value={outcome} />
      {!methods && outcome && <div><Button variant="outline" onClick={() => void load()}>Try again</Button></div>}
      {methods && <div ref={area} className="card-section">
        {code && <CopyValue label="Sign-in code" value={code.code}><p className="muted">Works once, until <time dateTime={code.expires_at}>{new Date(code.expires_at).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}</time>. Type it into the password field of the app.</p></CopyValue>}
        {!code && <div className="grant-info"><h3>Sign-in code</h3><p id="sign-in-code">{methods.password ? "To avoid typing your password in an app, use a one-time code instead." : "Your account has no password. Create a code and type it into the password field of the app."}</p></div>}
        {asking ? <ConfirmIdentity reason="Meguri asks for this before creating a sign-in code." me={me} password={methods.password} passkeys={methods.passkeys.some(item => item.usable)} support={support} sessionLoss={sessionLoss}
          onProved={until => { setMethods(value => value && { ...value, verified_until: until }); void attempt(asking, true); }} onCancel={() => { focusTrigger.current = true; stopAsking(); }} />
          : <Button ref={acting} variant="outline" aria-disabled={pending !== null} onClick={() => void create()}>{pending ? "Creating code…" : code ? "Create a new code" : "Create sign-in code"}</Button>}
      </div>}
    </CardContent>
  </Card>;
}

// App keys this screen by account ID and visit, so identity changes discard its state.
export function Connection({ me, support, apiKeys, sessionLoss, refreshIdentity }: { me: Me; support: PasskeySupport; apiKeys: boolean; sessionLoss: () => void; refreshIdentity: () => void }) {
  const [grants, setGrants] = useState<MCPGrant[] | null>(null), [loading, setLoading] = useState(true), [pending, setPending] = useState(false);
  const [outcome, setOutcome] = useState<OutcomeValue | null>(null);
  const section = useRef<HTMLElement>(null), busy = useRef(false), alive = useRef(true), focusIndex = useRef<number | null>(null);
  useLayoutEffect(() => () => { alive.current = false; }, []);
  useLayoutEffect(() => {
    if (focusIndex.current === null) return;
    const actions = section.current?.querySelectorAll<HTMLButtonElement>("[data-grant-action]");
    const target = actions?.[Math.min(focusIndex.current, actions.length - 1)];
    (target ?? section.current)?.focus(); focusIndex.current = null;
  }, [grants]);
  function accountMismatch() {
    setGrants(null); setPending(false); setLoading(false); focusIndex.current = null;
    setOutcome({ error: true, text: "Your account changed. Refreshing your account identity." });
    refreshIdentity();
  }
  async function load(signal?: AbortSignal) {
    if (busy.current) return;
    busy.current = true; setLoading(true); setOutcome(null);
    try {
      const result = await api<MCPGrants>("/api/me/mcp-grants", undefined, signal);
      if (!alive.current || signal?.aborted) return;
      if (result?.account_id !== me.id) { accountMismatch(); return; }
      if (!Array.isArray(result.grants) || result.grants.some(grant => !grant
        || !["read", "read_write", "manage"].includes(grant.access)
        || (grant.client_host !== undefined && (typeof grant.client_host !== "string" || !grant.client_host))
        || (grant.permission_version !== undefined && grant.permission_version !== 2)
        || (grant.permission_version === 2 && grant.access === "manage"))) throw new ApiError("invalid_response");
      setGrants(result.grants);
    } catch (caught) {
      if (!alive.current || signal?.aborted) return;
      const error = asError(caught);
      if (error.status === 401 || error.code === "stale_authority") { sessionLoss(); return; }
      setOutcome({ error: true, text: errorMessage(error) });
    } finally { busy.current = false; if (alive.current && !signal?.aborted) setLoading(false); }
  }
  useEffect(() => {
    const controller = new AbortController(); void load(controller.signal);
    return () => controller.abort();
  }, []);
  async function revoke(grant: MCPGrant) {
    if (busy.current) return;
    const requestAccount = me.id;
    busy.current = true; setPending(true); setOutcome({ text: `Revoking ${grantTitle(grant)}…` });
    try {
      const result = await api<MCPRevocation>(`/api/me/mcp-grants/${encodeURIComponent(grant.id)}/revoke`, {});
      // A different rendered account has already unmounted this screen.
      if (!alive.current) return;
      if (result?.account_id !== requestAccount) { accountMismatch(); return; }
      focusIndex.current = Math.max(0, grants?.findIndex(item => item.id === grant.id) ?? 0);
      setGrants(current => current?.filter(item => item.id !== grant.id) ?? null);
      setOutcome({ text: `Revoked ${grantTitle(grant)}.` });
    } catch (caught) {
      if (!alive.current) return;
      const error = asError(caught);
      if (error.status === 401 || error.code === "stale_authority") { sessionLoss(); return; }
      setOutcome({ error: true, text: `${errorMessage(error)} Revocation is not confirmed.` });
    } finally { busy.current = false; if (alive.current) setPending(false); }
  }
  return <div className="stack"><header className="page-heading"><p className="eyebrow">Your account</p><h1>Connect your devices</h1><p>Use the same account in your browser and native clients.</p></header>
    <ConnectionDetails me={me} support={support} sessionLoss={sessionLoss} />
    <Card ref={section} tabIndex={-1} aria-labelledby="mcp-connections"><CardHeader><CardTitle level={2} id="mcp-connections">MCP connections</CardTitle><CardDescription>See what each client can access in your synced collection, or revoke its access.</CardDescription></CardHeader>
      <CardContent className="stack"><CopyValue label="MCP URL" value={new URL("/mcp", me.server_url).href} />
        <Outcome value={outcome} />
        {loading ? <p role="status">Loading MCP connections…</p>
          : grants && grants.length > 0 && <ul className="grant-list">{grants.map(grant => <GrantRow key={grant.id} grant={grant} pending={pending} revoke={() => revoke(grant)} />)}</ul>}
      </CardContent>
    </Card>
    {apiKeys && <ApiKeys me={me} support={support} sessionLoss={sessionLoss} />}
  </div>;
}
