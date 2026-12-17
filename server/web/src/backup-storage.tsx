// SPDX-License-Identifier: MIT
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, asError, errorMessage } from "./api";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, FieldGroup, Outcome, TextField } from "./ui";
import type { OutcomeValue } from "./ui";

type Destination = { endpoint: string; bucket: string; region: string };
type Status = { deployment?: "cloudflare"; previous_storage: "disk"; current_storage: "disk" | "s3"; destination: Destination | null; remaining_local_points: number; remote_points: number };
export function BackupStorage({ sessionLoss }: { sessionLoss: () => void }) {
  const [status, setStatus] = useState<Status | null>(null), [outcome, setOutcome] = useState<OutcomeValue | null>(null);
  const [loading, setLoading] = useState(true), [saving, setSaving] = useState(false);
  const [endpoint, setEndpoint] = useState(""), [bucket, setBucket] = useState(""), [region, setRegion] = useState("auto");
  const [accessKey, setAccessKey] = useState(""), [secretKey, setSecretKey] = useState("");
  const alive = useRef(true), busy = useRef(false);
  const refreshButton = useRef<HTMLButtonElement>(null), focusSaved = useRef(false);
  useLayoutEffect(() => {
    if (focusSaved.current && !saving) { refreshButton.current?.focus(); focusSaved.current = false; }
  }, [status, saving]);
  function failed(caught: unknown) {
    const error = asError(caught);
    if (error.status === 401) sessionLoss();
    else setOutcome({ error: true, text: errorMessage(error) });
  }
  async function refresh() {
    if (busy.current) return;
    busy.current = true; setLoading(true); setOutcome(null);
    try {
      const value = await api<Status>("/api/admin/backup-storage");
      if (alive.current) setStatus(value);
    } catch (caught) { if (alive.current) failed(caught); }
    finally { busy.current = false; if (alive.current) setLoading(false); }
  }
  useEffect(() => { void refresh(); return () => { alive.current = false; }; }, []);
  async function save(event: FormEvent) {
    event.preventDefault(); if (busy.current || status?.deployment === "cloudflare" || status?.current_storage !== "disk") return;
    busy.current = true; setSaving(true); setOutcome(null);
    const body = { endpoint, bucket, region, access_key_id: accessKey, secret_access_key: secretKey };
    // Credentials live only in this request and never in durable browser state.
    setAccessKey(""); setSecretKey("");
    try {
      const value = await api<Status>("/api/admin/backup-storage", body);
      if (alive.current) { focusSaved.current = true; setStatus(value); setOutcome({ text: "Destination saved. Retained recovery points will move in background sweeps." }); }
    } catch (caught) { if (alive.current) failed(caught); }
    finally { busy.current = false; if (alive.current) setSaving(false); }
  }
  const disabled = loading || saving;
  const cloudflare = status?.deployment === "cloudflare";
  return <Card><CardHeader><CardTitle>Backup storage</CardTitle><CardDescription>{cloudflare ? "Recovery points are stored locally in this Cloudflare Worker’s Durable Object." : "Choose where online collection and media recovery points are stored."}</CardDescription></CardHeader>
    <CardContent className="stack">
      <Outcome value={outcome} />
      {status && cloudflare && <div className="stack" aria-label="Storage status">
        <p>{status.remaining_local_points} local recovery points.</p>
        <p>An external backup destination is unavailable for this Cloudflare deployment.</p>
      </div>}
      {status && !cloudflare && <div className="stack" aria-label="Storage status">
        <p>Previous storage: Local volume</p>
        <p>Current storage: {status.current_storage === "s3" ? "S3-compatible storage" : "Local volume"}</p>
        <p>{status.remaining_local_points} local recovery points remaining; {status.remote_points} remote recovery points.</p>
        {status.destination && <><p>Endpoint: {status.destination.endpoint}</p><p>Bucket: {status.destination.bucket}</p><p>Region: {status.destination.region}</p>
          <p>This destination is permanent. Destination and credential changes are unavailable.</p>
          <p>Keep this server’s volume and catalog. Remote objects alone cannot recover the service.</p></>}
      </div>}
      {loading && <p role="status">Reading storage status…</p>}
      {saving && <p role="status">Testing write, read and delete access. Local volume storage remains active until the test succeeds.</p>}
      {!cloudflare && status?.current_storage === "disk" && <form onSubmit={event => void save(event)} className="stack" autoComplete="off">
        <p id="backup-permanent">Saving permanently moves online recovery points to this destination. You cannot change credentials, remove it or move back to disk. A failed test leaves local storage active. Failed later uploads keep existing recovery points and do not fall back to disk.</p>
        <FieldGroup>
          <TextField id="backup-endpoint" label="HTTPS endpoint" value={endpoint} onChange={e => setEndpoint(e.target.value)} type="url" maxLength={2048} required disabled={disabled} spellCheck={false} hint="R2: https://ACCOUNT_ID.r2.cloudflarestorage.com. A safe prefix path and port are supported." />
          <TextField id="backup-bucket" label="Bucket" value={bucket} onChange={e => setBucket(e.target.value)} maxLength={63} required disabled={disabled} spellCheck={false} hint="Use a private bucket without versioning, object locks or automatic expiry." />
          <TextField id="backup-region" label="Signing region" value={region} onChange={e => setRegion(e.target.value)} maxLength={64} required disabled={disabled} spellCheck={false} hint="Use auto for Cloudflare R2, or the AWS bucket’s region." />
          <TextField id="backup-key" label="Access key ID" value={accessKey} onChange={e => setAccessKey(e.target.value)} type="password" maxLength={128} required disabled={disabled} autoComplete="off" spellCheck={false} />
          <TextField id="backup-secret" label="Secret access key" value={secretKey} onChange={e => setSecretKey(e.target.value)} type="password" maxLength={128} required disabled={disabled} autoComplete="off" spellCheck={false} hint="Use a bucket-scoped Object Read & Write token. Credentials are never shown after saving." />
        </FieldGroup>
        <Button type="submit" disabled={disabled} aria-describedby="backup-permanent">{saving ? "Testing and saving…" : "Save permanent destination"}</Button>
      </form>}
      <Button ref={refreshButton} variant="outline" disabled={disabled} onClick={() => void refresh()}>Refresh status</Button>
    </CardContent>
  </Card>;
}
