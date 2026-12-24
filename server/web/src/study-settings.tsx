// SPDX-License-Identifier: MIT
import { useEffect, useRef, useState } from "react";
import { ApiError, asError, errorMessage } from "./api";
import { minutesWest, studyApi } from "./study-api";
import { readBrowserSettings, writeBrowserSettings } from "./study-preferences";
import type { BrowserSettings } from "./study-preferences";
import type { SyncedSettings } from "./study-types";
import { Shortcuts, StudyButton, StudyIcon, StudyLoading } from "./study-ui";
export function StudySettings({ account, go, fail }: { account: string; go: (path: string) => void; fail: (error: unknown) => void }) {
  const [local, setLocal] = useState(() => readBrowserSettings(account)), [synced, setSynced] = useState<SyncedSettings | null>(null);
  const [error, setError] = useState(""), [busy, setBusy] = useState(false), [keys, showKeys] = useState(false), live = useRef(true), writing = useRef(false);
  const [learn, setLearn] = useState(""), [hour, setHour] = useState("");
  const generation = useRef<string | null>(null), [readAttempt, retryRead] = useState(0);
  useEffect(() => {
    live.current = true;
    const controller = new AbortController();
    setError("");
    void studyApi("overview", { minutes_west: minutesWest() }, account, controller.signal).then(overview => {
      if (controller.signal.aborted) return;
      if (generation.current !== null && generation.current !== overview.generation) throw new ApiError("generation_changed", 409);
      generation.current = overview.generation;
      return studyApi("settings", { changes: {} }, account, controller.signal);
    }).then(value => {
      if (!value) return;
      if (!controller.signal.aborted) { setSynced(value); setLearn(String(value.learn_ahead_minutes)); setHour(String(value.rollover_hour)); }
    }).catch(caught => { if (!controller.signal.aborted) { setError(errorMessage(asError(caught))); fail(caught); } });
    return () => { live.current = false; controller.abort(); };
  }, [account, readAttempt]);
  function localChange(change: Partial<BrowserSettings>) {
    const next = { ...local, ...change }; setLocal(next);
    if (!writeBrowserSettings(account, next)) setError("Browser settings could not be saved in this browser."); else setError("");
  }
  async function save(changes: Partial<SyncedSettings>) {
    if (writing.current || !generation.current) return;
    const request = { changes, generation: generation.current, minutes_west: minutesWest() };
    writing.current = true; setBusy(true); setError("");
    try { const value = await studyApi("settings", request, account); if (live.current) { setSynced(value); setLearn(String(value.learn_ahead_minutes)); setHour(String(value.rollover_hour)); } }
    catch (caught) { if (live.current) { setError(errorMessage(asError(caught))); fail(caught); } }
    finally { writing.current = false; if (live.current) setBusy(false); }
  }
  useEffect(() => {
    if (!synced || busy || error || !/^\d{1,3}$/.test(learn) || Number(learn) === synced.learn_ahead_minutes) return;
    const timer = setTimeout(() => void save({ learn_ahead_minutes: Number(learn) }), 400);
    return () => clearTimeout(timer);
  }, [learn, synced, busy, error]);
  function toggle(label: string, help: string, checked: boolean, change: (value: boolean) => void, disabled = false) {
    return <label className="st-toggle"><span>{label}</span><input className="st-switch" type="checkbox" role="switch" checked={checked} disabled={disabled} onChange={event => change(event.target.checked)} /><span className="muted st-small">{help}</span></label>;
  }
  return <div className="st-page st-stack"><StudyButton plain className="st-crumb" onClick={() => go("/study")}><StudyIcon name="back" />Study</StudyButton><h1>Study settings</h1>
    {error && <p className="outcome error" role="alert">{error}</p>}
    <section className="st-card"><h2>In this browser</h2>
      {toggle("Play audio automatically", "Your browser may still wait for a first click after you reload the page.", local.autoplay, value => localChange({ autoplay: value }))}
      {toggle("Single-key shortcuts", "Answer with 1–4 and Space. Turn this off if you use speech input or press keys by accident.", local.keys, value => localChange({ keys: value }))}
      {toggle("Tap the card to answer", "On touch screens: tap to show the answer, then tap the left half for Again or the right half for Good.", local.tap, value => localChange({ tap: value }))}
      {toggle("Show progress bar", "A thin line under the answer buttons.", local.progress, value => localChange({ progress: value }))}
      <label className="st-toggle"><span>Card text size</span><select value={local.zoom} onChange={event => localChange({ zoom: Number(event.target.value) })}>{[80, 100, 125, 150, 200].map(size => <option key={size} value={size}>{size}%</option>)}</select></label>
    </section>
    <section className="st-card"><h2>Synced with your devices</h2>{!synced ? <><StudyLoading />{error && <StudyButton secondary onClick={() => retryRead(attempt => attempt + 1)}>Try again</StudyButton>}</> : <>
      {toggle("Show play buttons on cards with audio", "Changes how audio looks on every device.", synced.show_play_buttons, value => void save({ show_play_buttons: value }), busy)}
      {toggle("Stop audio when answering", "Audio from the last card stops when the next one appears.", synced.interrupt_audio, value => void save({ interrupt_audio: value }), busy)}
      <label className="st-toggle"><span>Learn ahead limit, in minutes</span><input type="number" min={0} max={999} step={1} value={learn} disabled={busy} onChange={event => { setLearn(event.target.value); setError(""); }} onBlur={() => {
        if (/^\d{1,3}$/.test(learn) && Number(learn) !== synced.learn_ahead_minutes) void save({ learn_ahead_minutes: Number(learn) });
      }} aria-invalid={!/^\d{1,3}$/.test(learn)} /><span className="muted st-small">Shows a learning card early when nothing else is left.</span></label>
      <label className="st-toggle"><span>Next day starts at</span><select value={hour} disabled={busy} onChange={event => { setHour(event.target.value); void save({ rollover_hour: Number(event.target.value) }); }}>{Array.from({ length: 24 }, (_, n) => <option key={n} value={n}>{String(n).padStart(2, "0")}:00</option>)}</select></label>
    </>}</section><p className="muted st-small">Press ? while you study to see them at any time. <StudyButton plain onClick={() => showKeys(true)}>Show shortcuts</StudyButton></p>
    {keys && <Shortcuts singleKeys={local.keys} close={() => showKeys(false)} />}
  </div>;
}
