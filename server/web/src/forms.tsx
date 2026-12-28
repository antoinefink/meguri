// SPDX-License-Identifier: MIT
// login-01's card/header/content/FieldGroup composition, adapted for account APIs.
import { useEffect, useId, useRef, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import { api, asError, errorMessage } from "./api";
import type { ErrorField, Me } from "./api";
import { createPasskey, challengeLifetime, forgetPasskey, PasskeyError, refused } from "./passkeys";
import type { Assertion, PasskeyCreation, PasskeySupport, Registration } from "./passkeys";
import { failure, PasskeySignIn } from "./passkey-ui";
import { canonicalUsername, passwordError, usernameError } from "./policy";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Field, FieldDescription, FieldGroup, FieldLabel, Outcome, TextField } from "./ui";
import type { OutcomeValue } from "./ui";
export type FormMode = "login" | "setup" | "invite" | "reset";
const titles: Record<FormMode, string> = { login: "Sign in", setup: "Set up Meguri", invite: "Create your account", reset: "Reset your password" };
const descriptions: Record<FormMode, string> = {
  login: "Use your Meguri username and password.",
  setup: "Create the first administrator. The one-time setup code stops someone else from claiming your server first.",
  invite: "Choose a username and password to accept your invitation.",
  reset: "Choose a new password for the account associated with this link. This signs out every browser, app and MCP connection. It does not enable a disabled account."
};
const passkeyTitles: Record<FormMode, string> = { ...titles, reset: "Reset your sign-in" };
const passkeyDescriptions: Record<FormMode, string> = {
  login: "Use a passkey, or your username and password.",
  setup: descriptions.setup,
  invite: "Choose a username and how you will sign in to accept your invitation.",
  reset: "Choose how you will sign in from now on. This replaces your password and every passkey, and signs out every browser, app and MCP connection. It does not enable a disabled account."
};
export function CredentialsForm({ mode, token, clearToken, onLogin, onSuccess, link, support, compactLoginCopy, setupDeployment, apiKeys = false }: {
  mode: FormMode; token: string; clearToken: () => void; onLogin: (me: Me) => void;
  onSuccess: (message: string) => void; support: PasskeySupport; link: (path: string, label: string) => ReactNode;
  compactLoginCopy?: { description: ReactNode };
  setupDeployment?: "cloudflare" | undefined;
  apiKeys?: boolean;
}) {
  const prefix = useId();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const [manualToken, setManualToken] = useState("");
  const [busy, setBusy] = useState(false), submitting = useRef(false), alive = useRef(true);
  const [outcome, setOutcome] = useState<OutcomeValue | null>(null);
  const claim = mode !== "login", choice = claim && support.create;
  const [method, setMethod] = useState<"passkey" | "password">(choice && support.device ? "passkey" : "password");
  const withPasskey = choice && method === "passkey", life = useRef(new AbortController());
  // `offer` waits for a fresh click. `made` holds each passkey whose claim is unconfirmed: a retry of that claim sends the same one.
  const [offer, setOffer] = useState<{ key: string; creation: PasskeyCreation; at: number } | null>(null);
  const made = useRef(new Map<string, { id: string; rpId: string; body: Registration & { account_id?: string }; uncertain: boolean }>());
  const compactLogin = mode === "login" && compactLoginCopy !== undefined;
  const hasUsername = mode !== "reset";
  const secret = token || manualToken, claimKey = `${mode}:${secret}:${canonicalUsername(username)}`;
  const errors = outcome?.fields ?? {};
  const passwordField = mode === "reset" ? "new_password" : "password";
  useEffect(() => { life.current = new AbortController(); return () => { alive.current = false; life.current.abort(); }; }, []);
  function clearPasswords() { setPassword(""); setConfirmation(""); }
  function fail(fields: Record<string, string>) { setOutcome({ error: true, text: "Please check the form.", fields }); }
  async function openAccount() {
    const identity = await api<Me>("/api/me");
    if (alive.current) onLogin(identity);
  }
  async function signInWithPasskey(assertion: Assertion) {
    if (submitting.current) return;
    submitting.current = true; setBusy(true);
    try { await api("/api/passkeys/login", assertion); if (alive.current) await openAccount(); }
    finally { submitting.current = false; if (alive.current) setBusy(false); }
  }
  async function claimedPasskey(): Promise<Registration> {
    const earlier = made.current.get(claimKey);
    if (earlier) return earlier.body;
    const ready = offer?.key === claimKey && Date.now() - offer.at < challengeLifetime ? offer : null;
    const creation = ready?.creation ?? await api<PasskeyCreation>("/api/passkeys/claim/options", { kind: mode, token: secret, ...(hasUsername ? { username: canonicalUsername(username) } : {}) }, life.current.signal);
    try {
      const { id, registration } = await createPasskey(creation, life.current.signal);
      const body = hasUsername ? { ...registration, account_id: creation.user_id } : registration;
      made.current.set(claimKey, { id, rpId: creation.rp_id, body, uncertain: false });
      setOffer(null);
      return body;
    } catch (caught) {
      // Some browsers want a fresh click once the server has answered.
      const blocked = caught instanceof PasskeyError && caught.reason === "blocked";
      setOffer(blocked && !ready ? { key: claimKey, creation, at: Date.now() } : null);
      throw blocked && ready ? refused() : caught;
    }
  }
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current) return;
    const fields: Record<string, string> = {};
    const nameError = hasUsername ? usernameError(username) : undefined;
    if (nameError) fields.username = nameError;
    if (!withPasskey) {
      const pwError = claim ? passwordError(password) : (password ? undefined : "Enter your password.");
      if (pwError) fields[passwordField] = pwError;
      if (claim && password !== confirmation) fields.confirmation = "The passwords must match exactly.";
    }
    if (claim && !/^[A-Za-z0-9_-]{43}$/.test(secret)) fields.token = mode === "setup" ? "Enter a valid one-time setup code." : "Reopen the original link, or ask your administrator for a new one.";
    if (Object.keys(fields).length) { fail(fields); return; }
    submitting.current = true; setBusy(true); setOutcome(null);
    try {
      if (mode === "login") {
        await api("/api/login", { username: canonicalUsername(username), password });
        if (!alive.current) return;
        clearPasswords(); await openAccount();
        return;
      }
      const proof = withPasskey ? { passkey: await claimedPasskey() } : { [passwordField]: password };
      if (!alive.current) return;
      if (mode === "reset") await api("/api/resets/claim", { token: secret, ...proof });
      else await api(mode === "setup" ? "/api/setup" : "/api/invitations/claim", { token: secret, username: canonicalUsername(username), ...proof });
      if (!alive.current) return;
      made.current.clear(); clearPasswords(); setManualToken(""); clearToken();
      const kept = apiKeys ? " API keys keep working: revoke them on the Connection page if someone else may have them." : "";
      if (withPasskey) onSuccess(mode === "reset" ? `Passkey created. Sign in with it. Your earlier sign-in methods no longer work, and every browser, app and MCP connection was signed out.${kept}` : "Account ready. Sign in with the passkey you just created.");
      else onSuccess(mode === "reset" ? `Password replaced. Sign in with your new password. Every browser, app and MCP connection was signed out.${kept}` : "Account ready. Sign in with the username and password you chose.");
    } catch (caught) {
      if (!alive.current) return;
      if (caught instanceof PasskeyError) { setOutcome(caught.reason === "blocked" ? { text: caught.message } : failure(caught)); return; }
      const error = asError(caught), kept = made.current.get(claimKey);
      if (kept && withPasskey) {
        if (["connection_lost", "invalid_response"].includes(error.code) || [429, 500, 503].includes(error.status)) {
          kept.uncertain = true;
          setOutcome({ error: true, text: `${errorMessage(error)} Your passkey was created, but the server has not confirmed it. Try again with the same passkey, or go to sign in and try it there.` });
          return;
        }
        // Refused outright: this passkey can never sign anyone in, so the password manager may drop it.
        const dead = ["passkey_invalid", "username_unavailable", "validation_failed"].includes(error.code);
        if (dead && !kept.uncertain) void forgetPasskey(kept.rpId, kept.id);
        if (dead || !kept.uncertain) made.current.delete(claimKey);
      }
      if (["authentication_failed", "capability_invalid", "stale_authority"].includes(error.code)) clearPasswords();
      if (error.code === "capability_invalid") { setManualToken(""); clearToken(); }
      const field: ErrorField | undefined = error.code === "username_unavailable" ? "username" : error.field === "password" ? passwordField : error.field;
      const text = errorMessage(error, claim);
      setOutcome({ error: true, text, ...(field ? { fields: { [field]: field === "new_password" || field === "password" ? (passwordError(password) ?? "Check this password and submit again.") : field === "username" ? (usernameError(username) ?? "Choose another username.") : field === "token" ? (mode === "setup" ? "Check the one-time setup code, or ask the person who set up the server." : "Reopen the original link or ask for a new one.") : "Check this field and submit again." } } : {}) });
    } finally { submitting.current = false; if (alive.current) setBusy(false); }
  }
  const inputProps = (name: string) => ({ id: `${prefix}-${name}`, name, readOnly: busy, ...(errors[name] ? { error: errors[name] } : {}) });
  const heading = (choice ? passkeyTitles : titles)[mode], description = (choice || (!claim && support.use) ? passkeyDescriptions : descriptions)[mode];
  const waiting = withPasskey && busy;
  return <Card className="auth-card">
    <CardHeader><CardTitle>{heading}</CardTitle><CardDescription className={compactLogin ? "mcp-sign-in-description" : undefined}>{compactLogin ? compactLoginCopy.description : description}</CardDescription></CardHeader>
    <CardContent><form onSubmit={submit} noValidate aria-busy={busy}>
      <FieldGroup>
        <Outcome value={outcome} prefix={prefix} />
        {mode === "setup" && <TextField {...inputProps("token")} label="One-time setup code" type="password" autoComplete="off" spellCheck={false} value={secret} onChange={e => { clearToken(); setManualToken(e.target.value); }} hint={setupDeployment === "cloudflare" ? "Enter the SETUP_SECRET you saved when deploying this Worker to Cloudflare." : "Find the code in the server’s first-start console or Docker logs, or in the protected state/setup-token file."} />}
        {claim && mode !== "setup" && <p id={`${prefix}-token`} tabIndex={-1} className={errors.token ? "error" : "muted"}>{errors.token ?? (secret ? "Secure link received. It has been removed from the address bar." : "Open the original invitation or reset link to continue.")}</p>}
        {hasUsername && <TextField {...inputProps("username")} label="Username" autoComplete={!claim && support.use ? "username webauthn" : "username"} autoCapitalize="none" spellCheck={false} value={username} onChange={e => setUsername(e.target.value)} {...(!compactLogin ? { hint: "3–64 letters, numbers, dots, underscores or hyphens." } : {})} />}
        {choice && <fieldset className="consent-choices" disabled={busy}><legend>How you will sign in</legend>
          {([["passkey", "Passkey", "Recommended. Use your fingerprint, your face or your device’s screen lock."], ["password", "Password", "Type a password each time you sign in."]] as const).map(([value, label, about]) => <Field key={value}>
            <FieldLabel className="consent-option" htmlFor={`${prefix}-${value}-choice`}><input id={`${prefix}-${value}-choice`} type="radio" name="method" value={value} checked={method === value} onChange={() => { setMethod(value); setOffer(null); setOutcome(null); clearPasswords(); }} aria-labelledby={`${prefix}-${value}-label`} aria-describedby={`${prefix}-${value}-about`} />
              <span><span id={`${prefix}-${value}-label`}>{label}</span><span className="muted" id={`${prefix}-${value}-about`}>{about}</span></span>
            </FieldLabel>
          </Field>)}
        </fieldset>}
        {!withPasskey && <TextField {...inputProps(passwordField)} label={claim ? "New password" : "Password"} type="password" autoComplete={claim ? "new-password" : "current-password"} value={password} onChange={e => setPassword(e.target.value)} {...(claim ? { hint: "Use a long password or passphrase. Spaces and letter case are preserved." } : {})} />}
        {claim && !withPasskey && <TextField {...inputProps("confirmation")} label="Confirm new password" type="password" autoComplete="new-password" value={confirmation} onChange={e => setConfirmation(e.target.value)} />}
        <Button type="submit" aria-disabled={busy}>{waiting ? "Creating your passkey…" : busy ? "Submitting…" : withPasskey ? (offer ? "Continue" : "Create passkey") : titles[mode]}</Button>
        {mode === "login" && support.use && <PasskeySignIn busy={busy} signIn={signInWithPasskey} report={setOutcome} />}
        {mode === "login" && !compactLogin && <FieldDescription>{support.use ? "Need access, or lost your password or passkey?" : "Need access or a password reset?"} Ask your server administrator for a link.</FieldDescription>}
        {claim && link("/login", "Go to sign in")}
      </FieldGroup>
    </form></CardContent>
  </Card>;
}
