// SPDX-License-Identifier: MIT
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, asError, errorMessage } from "./api";
import type { Me, Verification } from "./api";
import { autofillAvailable, challengeExpiry, challengeLifetime, PasskeyError, readPasskey, refused } from "./passkeys";
import type { Assertion, PasskeyRequest, PasskeySupport } from "./passkeys";
import { Button, Outcome, TextField } from "./ui";
import type { OutcomeValue } from "./ui";

// Original drawing: a person and the key that stands for them.
export function PasskeyIcon() {
  return <svg className="button-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <circle cx="9" cy="7.5" r="3.5" /><path d="M2.5 20v-1.5a6.5 6.5 0 0 1 9.5-5.8" /><circle cx="17.5" cy="12.5" r="2.75" /><path d="M17.5 15.25V21m0-2.5h2.25" />
  </svg>;
}

// Tells password managers which account a form with only password fields belongs to.
export function AccountName({ me }: { me: Me }) {
  return <input className="sr-only" type="text" name="username" autoComplete="username" value={me.username} readOnly tabIndex={-1} aria-hidden="true" />;
}

// Closing the browser's own dialog is a choice, not a failure. A refusal leaves the button in place for a fresh click.
export function failure(caught: unknown): OutcomeValue | null {
  if (caught instanceof PasskeyError) return ["cancelled", "blocked"].includes(caught.reason) ? null : { error: true, text: caught.message };
  const error = asError(caught), { field } = error;
  return { error: true, text: errorMessage(error), ...(field ? { fields: { [field]: field === "name" ? "Enter a name of 1 to 64 characters."
    : field.includes("password") ? "Check this password and submit again." : "Check this field and submit again." } } : {}) };
}

// A request fetched ahead of the click that uses it, so the click itself opens the browser's dialog.
type Prepared = { request: PasskeyRequest; at: number };
const ready = (prepared: Prepared | null) => prepared && Date.now() - prepared.at < challengeLifetime ? prepared : null;
async function prepare(path: string, signal: AbortSignal, account?: string): Promise<Prepared> {
  const at = Date.now();
  return { request: await api<PasskeyRequest>(path, {}, signal, account), at };
}
const isBlocked = (caught: unknown) => caught instanceof PasskeyError && caught.reason === "blocked";
const tooLate: OutcomeValue = { error: true, text: "That took too long. Try your passkey again." };
const expired = (at: number) => Date.now() - at >= challengeExpiry;

function signInFailure(caught: unknown, at: number): OutcomeValue | null {
  if (caught instanceof PasskeyError || asError(caught).code !== "authentication_failed") return failure(caught);
  if (expired(at)) return tooLate;
  return { error: true, text: "That passkey was not accepted. It may have been removed from your account, or your account may be disabled." };
}

export function PasskeySignIn({ busy, signIn, report }: { busy: boolean; signIn: (assertion: Assertion) => Promise<void>; report: (outcome: OutcomeValue | null) => void }) {
  const [waiting, setWaiting] = useState(false), [round, setRound] = useState(0);
  const prepared = useRef<Prepared | null>(null), latest = useRef({ signIn, report }), button = useRef<AbortController | null>(null);
  latest.current = { signIn, report };
  useEffect(() => () => button.current?.abort(), []);
  // Offer passkeys in the username field while the button's own dialog is closed.
  useEffect(() => {
    if (waiting) return;
    const controller = new AbortController(), { signal } = controller;
    const at = Date.now(), again = () => setRound(value => value + 1), refresh = setTimeout(again, challengeLifetime);
    // Timers pause while the computer sleeps, so check the age again when the person comes back.
    const back = () => { if (document.visibilityState === "visible" && Date.now() - at >= challengeLifetime) again(); };
    const settle = () => { clearTimeout(refresh); removeEventListener("focus", back); document.removeEventListener("visibilitychange", back); };
    addEventListener("focus", back); document.addEventListener("visibilitychange", back);
    void (async () => {
      let assertion: Assertion;
      try {
        prepared.current = await prepare("/api/passkeys/login/options", signal);
        if (!await autofillAvailable() || signal.aborted) return;
        assertion = await readPasskey(prepared.current.request, signal, { autofill: true });
      } catch { return; /* Autofill is an extra. The button reports its own problems. */ }
      settle(); prepared.current = null; latest.current.report(null);
      try { await latest.current.signIn(assertion); }
      catch (caught) { if (!signal.aborted) { latest.current.report(signInFailure(caught, at)); again(); } }
    })();
    return () => { settle(); controller.abort(); };
  }, [waiting, round]);
  async function choose() {
    if (busy || waiting) return;
    const { signal } = button.current = new AbortController();
    const early = ready(prepared.current);
    let at = Date.now();
    setWaiting(true); report(null);
    try {
      const { request, at: since } = early ?? await prepare("/api/passkeys/login/options", signal);
      at = since; prepared.current = null;
      await latest.current.signIn(await readPasskey(request, signal));
    } catch (caught) { if (!signal.aborted) report(signInFailure(early && isBlocked(caught) ? refused() : caught, at)); }
    finally { if (!signal.aborted) setWaiting(false); }
  }
  return <>
    <p className="divider">or</p>
    <Button variant="outline" aria-disabled={busy || waiting} onClick={() => void choose()}><PasskeyIcon />{waiting ? "Waiting for your passkey…" : "Sign in with a passkey"}</Button>
  </>;
}

// W13.4: one action at a time. An action that needs recent proof waits for it, then goes on by itself.
export type AccountAction = { name: string; run: () => Promise<void>; proof?: boolean };
export function useAccountAction(verifiedUntil: string | null, sessionLoss: () => void) {
  const [pending, setPending] = useState<string | null>(null), [asking, setAsking] = useState<AccountAction | null>(null);
  const [outcome, setOutcome] = useState<OutcomeValue | null>(null);
  // `acting` is the button of the running action. It takes the focus over from the prompt that made way for it.
  const running = useRef(false), alive = useRef(true), acting = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { if (!asking && running.current) acting.current?.focus(); }, [asking]);
  useLayoutEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  async function attempt(action: AccountAction, proved = false) {
    if (running.current) return;
    setOutcome(null);
    if (action.proof && !proved && !(Date.parse(verifiedUntil ?? "") > Date.now())) { setAsking(action); return; }
    running.current = true; setPending(action.name); setAsking(null);
    try { await action.run(); }
    catch (caught) {
      if (!alive.current) return;
      const error = caught instanceof PasskeyError ? null : asError(caught);
      if (error?.status === 401 || error?.code === "stale_authority") sessionLoss();
      else if (error?.code === "verification_required") setAsking(action);
      else setOutcome(failure(caught));
    } finally { running.current = false; if (alive.current) setPending(null); }
  }
  return { attempt, pending, asking, stopAsking: () => setAsking(null), outcome, setOutcome, alive, acting };
}

export function ConfirmIdentity({ reason, me, password, passkeys, support, onProved, onCancel, sessionLoss }: {
  reason: string; me: Me; password: boolean; passkeys: boolean; support: PasskeySupport;
  onProved: (until: string) => void; onCancel: () => void; sessionLoss: () => void;
}) {
  const id = useId(), [value, setValue] = useState(""), [busy, setBusy] = useState<"password" | "passkey" | null>(null);
  const [outcome, setOutcome] = useState<OutcomeValue | null>(null);
  const section = useRef<HTMLElement>(null), prepared = useRef<Prepared | null>(null), life = useRef(new AbortController());
  const passkey = passkeys && support.use;
  useEffect(() => {
    life.current = new AbortController();
    const { signal } = life.current;
    if (passkey) void prepare("/api/me/verify/passkey/options", signal, me.id).then(value => { prepared.current = value; }).catch(() => {});
    return () => life.current.abort();
  }, []);
  useLayoutEffect(() => { (section.current?.querySelector<HTMLElement>("input[type=password], button") ?? section.current)?.focus(); }, []);
  async function prove(method: "password" | "passkey") {
    if (busy) return;
    if (method === "password" && !value) { setOutcome({ error: true, text: "Please check the form.", fields: { password: "Enter your password." } }); return; }
    const { signal } = life.current, early = ready(prepared.current);
    let at = Date.now();
    setBusy(method); setOutcome(null);
    try {
      let result: Verification;
      if (method === "password") result = await api<Verification>("/api/me/verify", { password: value }, signal, me.id);
      else {
        const current = prepared.current = early ?? await prepare("/api/me/verify/passkey/options", signal, me.id);
        at = current.at;
        const assertion = await readPasskey(current.request, signal, { account: me.id });
        prepared.current = null;
        result = await api<Verification>("/api/me/verify/passkey", assertion, signal, me.id);
      }
      if (!signal.aborted) onProved(result.verified_until);
    } catch (caught) {
      if (signal.aborted) return;
      setBusy(null);
      const error = caught instanceof PasskeyError ? null : asError(caught);
      if (error?.status === 401 || error?.code === "stale_authority") { sessionLoss(); return; }
      if (error?.code !== "proof_rejected") { setOutcome(failure(early && isBlocked(caught) ? refused(password) : caught)); return; }
      setValue("");
      setOutcome(method === "password" ? { error: true, text: "Please check the form.", fields: { password: "That password is not correct." } }
        : expired(at) ? tooLate : { error: true, text: `That passkey was not accepted. Try ${password ? "again, or use your password" : "another passkey of this account"}.` });
    }
  }
  const error = outcome?.fields?.password;
  const passkeyButton = <Button variant={password ? "outline" : "default"} aria-disabled={busy !== null} onClick={() => void prove("passkey")}><PasskeyIcon />{busy === "passkey" ? "Waiting for your passkey…" : "Use a passkey"}</Button>;
  const cancel = <Button variant="outline" aria-disabled={busy === "password"} onClick={() => { if (busy !== "password") onCancel(); }}>Cancel</Button>;
  return <section ref={section} tabIndex={-1} className="confirmation" aria-label="Confirm it’s you" onKeyDown={event => { if (event.key === "Escape" && !busy) { event.stopPropagation(); onCancel(); } }}>
    <h3>Confirm it’s you</h3><p>{reason}</p>
    <Outcome value={outcome} prefix={id} />
    {password ? <form className="confirmation-form" noValidate aria-busy={busy !== null} onSubmit={(event: FormEvent) => { event.preventDefault(); void prove("password"); }}>
      <AccountName me={me} />
      <TextField id={`${id}-password`} label="Your password" type="password" autoComplete="current-password" readOnly={busy !== null} value={value} error={error} onChange={event => setValue(event.target.value)} />
      <div className="actions"><Button type="submit" aria-disabled={busy !== null}>{busy === "password" ? "Checking…" : "Continue"}</Button>{passkey && passkeyButton}{cancel}</div>
    </form> : <>
      {!passkey && <p>This browser cannot use passkeys. Open this page in the browser where you use yours.</p>}
      <div className="actions">{passkey && passkeyButton}{cancel}</div>
    </>}
  </section>;
}
