// SPDX-License-Identifier: MIT
import wasm from './engine.wasm';
import { DurableObject } from 'cloudflare:workers';
import { Storage, BLOCK } from './storage.mjs';
import { edgeFetch, integrate, nativeExecute } from './service.mjs';
import { initializeOperator } from './operator.mjs';
const BINDING_VERSION = '2';
const WIRE_MAX = 32 * 1024 * 1024;
const STALL_MS = 60000;
// Total time for a small body, from the first read: queueing never counts.
const SMALL_BODY_MS = 10000;
const SMALL = new Set(['hostKey','meta','download','start','chunk','sanityCheck2','finish','abort'].map(p => '/sync/'+p));
const EXPORT_RESPONSE_MS = 300000;
const LEASE_MS = 120000;
const INFLIGHT_MAX = 4;
const RESPONSE_MAX = 4 * 64 * 1024 * 1024;
const NORMAL = new Set(['start','applyGraves','applyChanges','chunk','applyChunk','sanityCheck2','finish','abort']);
// These engine operations drop their local round. With one bounded runtime,
// another authority waits rather than evicting the occupied writer.
const REPLACES_ROUND = new Set(['/sync/upload','/sync/download']);
const standard = { 'cache-control': 'no-store', 'x-content-type-options': 'nosniff', 'referrer-policy': 'no-referrer' };
function error(status, code) {
  const headers = { ...standard, 'content-type': 'text/plain; charset=utf-8' };
  if (status === 429) headers['retry-after'] = '60';
  if (status === 405) headers.allow = 'POST';
  return new Response(code, { status, headers });
}
function timed(promise, delay = STALL_MS) {
  let timer;
  return Promise.race([promise, new Promise((_, reject) => { timer = setTimeout(() => reject(Error('stalled')), Math.max(0, delay)); })])
    .finally(() => clearTimeout(timer));
}
// All authority resides in the one installation object.
export default { fetch: edgeFetch };
class NativeInstallation extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.ctx = ctx; this.env = env; this.worker = null; this.round = null; this.roundOwner = '';
    this.roundEpoch = 0; this.roundExpires = 0; this.starting = null;
    this.inflight = 0; this.anonymousInflight = 0; this.responseBytes = 0; this.lock = Promise.resolve(); this.alarmAt = null;
    ctx.blockConcurrencyWhile(() => this.exclusive(async () => {
      this.store = new Storage(ctx);
      await this.boundary();
      if (!await initializeOperator(this, this.runtime())) throw Error('operator initialization failed');
      await this.initializeService();
      if (this.run(0).status !== 200) throw Error('storage unavailable');
      this.store.sweep(Date.now()); await this.schedule();
    }));
  }
  // Body reads and response consumers never hold this lock. Every runtime call,
  // round change and alarm does, including the complete password proof sequence.
  async exclusive(task) {
    const prior = this.lock; let release;
    this.lock = new Promise(resolve => { release = resolve; });
    await prior;
    try { return await task(); } finally { release(); }
  }
  run(command, fields = []) {
    return this.observe(this.runtime().run(command, fields, Date.now()));
  }
  observe(result) {
    if (!result.active) {
      if (this.round) this.roundEpoch++;
      this.round = null; this.roundOwner = ''; this.roundExpires = 0;
    }
    return result;
  }
  // Call under exclusive(), including future U2 revocation/cutover callers.
  retireRound() {
    try { if (this.round) this.run(9); }
    catch (e) { this.discardRuntime(); throw e; }
    finally { this.round = null; this.roundOwner = ''; this.roundExpires = 0; this.roundEpoch++; }
  }
  discardRuntime() {
    this.worker = null; this.round = null; this.roundOwner = ''; this.roundExpires = 0; this.roundEpoch++;
  }
  clearProofs() {
    try { if (this.run(20).status !== 200) throw Error('proof cleanup'); }
    catch (e) { this.discardRuntime(); throw e; }
  }
  // noCache forces actual I/O after hashing, even when the key is absent/cached.
  async boundary() { await this.ctx.storage.get('clock-boundary', { noCache: true }); }
  async refresh() {
    await this.boundary();
    if (this.round && this.roundExpires <= Date.now()) this.run(0);
  }
  async schedule() {
    const expiry = this.store.nextExpiry();
    const next = Math.min(expiry ?? Infinity, this.round ? this.roundExpires : Infinity, this.maintenanceAt ?? Infinity);
    const at = Number.isFinite(next) ? Math.max(Date.now() + 1000, next) : null;
    if (at === this.alarmAt) return;
    if (at === null) await this.ctx.storage.deleteAlarm();
    else await this.ctx.storage.setAlarm(at);
    this.alarmAt = at;
  }
  async alarm() {
    return this.exclusive(async () => {
      this.alarmAt = null;
      try {
        await this.boundary();
        if (this.run(0).status !== 200) throw Error('storage unavailable');
        this.store.sweep(Date.now()); await this.maintenanceDue(); await this.schedule();
      } catch (e) { this.discardRuntime(); throw e; }
    });
  }
  busy(path, owner, stage = null) {
    return path === '/sync/start' && this.starting && this.starting.stage !== stage
      || this.round && owner !== this.roundOwner && (path === '/sync/start' || REPLACES_ROUND.has(path));
  }
  async fetch(request) {
    if (request.headers.get('meguri-binding-version') !== BINDING_VERSION) return error(503, 'binding_version');
    const url = new URL(request.url), path = url.pathname;
    const anonymous = path === '/sync/hostKey';
    const bodyMs = SMALL.has(path) ? SMALL_BODY_MS : Infinity;
    if (anonymous && (this.anonymousInflight??0) >= 2) return error(429, 'rate_limited');
    if (this.inflight >= INFLIGHT_MAX) return error(429, 'rate_limited');
    this.inflight++;
    if (anonymous) this.anonymousInflight=(this.anonymousInflight??0)+1;
    const slot = { held: false, released: false, release: () => { if (!slot.released) { slot.released = true; this.inflight--; } } };
    let stage = null;
    const bodyState = {};
    try {
      const rawHeader = request.headers.get('anki-sync') ?? '';
      if (rawHeader.length > 4096 || url.search || request.headers.has('content-encoding')) return error(400, 'invalid_request');
      const max = SMALL.has(path) ? 16*1024 : WIRE_MAX;
      const declared = request.headers.get('content-length');
      if (declared !== null && (!/^(0|[1-9][0-9]*)$/.test(declared) || declared.length > 10 || BigInt(declared) > BigInt(max))) return error(413, 'request_too_large');
      const admitted = await this.exclusive(async () => {
        await this.refresh(); this.store.sweep(Date.now());
        if (path === '/health' && request.method === 'GET') {
          const healthy = this.run(0); await this.schedule();
          return new Response(healthy.bytes, { status: healthy.status, headers: { ...standard, 'content-type': 'application/json' } });
        }
        const known = this.run(5, [path]);
        if (known.status !== 200) return error(known.status, 'route_not_found');
        if (request.method !== 'POST') return error(405, 'method_not_allowed');
        // Authentication and a durable private spool precede any body read.
        const admission = this.run(1, [path, rawHeader, request.headers.get('meguri-client')??'unknown']);
        if (admission.status !== 200) return this.response(admission, false, false, slot);
        stage = admission.file;
        if (this.busy(path, admission.owner)) return error(429, 'rate_limited');
        if (path === '/sync/start') this.starting = { stage, owner: admission.owner };
        await this.schedule(); return { ...admission, roundEpoch: this.roundEpoch };
      });
      if (admitted instanceof Response) return admitted;
      if (!request.body) return error(400, 'invalid_request');
      const read = await this.readBody(request, stage, max, () => this.run(7, [stage, rawHeader]), bodyState, false, Date.now() + bodyMs);
      if (read) return error(read, read === 413 ? 'request_too_large' : 'invalid_request');
      return await this.exclusive(async () => {
        await this.refresh();
        if (request.signal.aborted) return error(400, 'invalid_request');
        const method = path.startsWith('/sync/') ? path.slice(6) : '';
        if (NORMAL.has(method) && method !== 'start' && admitted.roundEpoch !== this.roundEpoch) {
          // Reauthorize the stage in Rust so revocation keeps its authority
          // error, without executing against a replacement round.
          const authority = this.run(7, [stage, rawHeader]);
          return authority.status === 200 ? error(409, 'invalid_session') : this.response(authority, false, false, slot);
        }
        if (this.busy(path, admitted.owner, stage)) return error(429, 'rate_limited');
        const epoch = this.roundEpoch;
        let result, pendingProof=false;
        try {
          // A finish without an owned round must still reach Rust's authority
          // checks, but cannot snapshot or disturb another owner's writer.
          const executed = path === '/sync/finish' && (!this.round || admitted.owner !== this.roundOwner)
            ? this.runtime().run(2, [stage, rawHeader, ''], Date.now())
            : nativeExecute(this.runtime(), path, stage, rawHeader, Date.now());
          if (this.worker?.poisoned) {this.discardRuntime();executed.active=false;}
          result = this.observe(executed);
          if (result.kind === 3 && result.status === 200) {
            pendingProof=true;
            await this.boundary();
            if (request.signal.aborted) return error(400, 'invalid_request');
            if (epoch !== this.roundEpoch) throw Error('retired proof');
            result = this.run(3);
            pendingProof=false;
          }
        } catch (e) { if (this.worker?.poisoned) this.discardRuntime(); throw e; }
        finally { if (pendingProof) this.clearProofs(); }
        if (result.active && NORMAL.has(method) && result.status === 200) {
          if (method === 'start') { this.roundEpoch++; this.roundOwner = result.owner; }
          this.round = this.worker; this.roundExpires = Date.now() + LEASE_MS;
        }
        await this.schedule(); return this.response(result, true, path.endsWith('/begin'), slot);
      });
    } catch (e) {
      await this.exclusive(async () => { if (this.worker?.poisoned) this.discardRuntime(); });
      return e.response ?? error(503, 'storage_unavailable');
    } finally {
      this.cancelBody(bodyState);
      try { await this.exclusive(async () => {
        try {
          await this.boundary();
          // Rust removes the durable stage authority first. Its input spool can
          // then be deleted immediately instead of consuming two minutes of
          // storage after every completed/interrupted request.
          if (stage && this.run(8, [stage]).status === 200) this.store.retireStage(stage);
          this.store.sweep(Date.now());
        } catch { if (this.worker?.poisoned) this.discardRuntime(); }
        finally { if (this.starting?.stage === stage) this.starting = null; }
        try { await this.schedule(); } catch {}
      }); } finally {
        if (anonymous) this.anonymousInflight--;
        if (!slot.held) slot.release();
      }
    }
  }
  cancelBody(state) {
    if (!state.reader) return;
    if (state.abort) state.signal.removeEventListener('abort', state.abort);
    state.cancel ??= timed(state.reader.cancel()).catch(() => {}).finally(() => {
      try { state.reader.releaseLock(); } catch {}
    });
    this.ctx.waitUntil(state.cancel);
  }
  async readBody(request, stage, max, renew, state, fragments = false, deadline = Infinity, clock = Date.now) {
    const declared = request.headers.get('content-length');
    if (declared !== null && (!/^(0|[1-9][0-9]*)$/.test(declared) || declared.length > 10 || BigInt(declared) > BigInt(max))) return 413;
    state.reader = request.body?.getReader();
    if (!state.reader) return declared !== null && BigInt(declared) !== 0n ? 400 : 0;
    state.signal = request.signal;
    state.abort = () => this.cancelBody(state);
    request.signal.addEventListener('abort', state.abort, { once: true });
    if (request.signal.aborted || clock() >= deadline) {this.cancelBody(state); return 400;}
    let offset = 0, renewed = clock(), lastProgress = clock(), buffered = 0;
    const buffer = new Uint8Array(BLOCK);
    const progress = async (flush = false) => this.exclusive(async () => {
      await this.boundary();
      const now = clock();
      if (now - renewed >= 10000) {
        const result = renew();
        if (result.status !== 200 || result.failed) throw Error('stage authority');
        // Metadata and the actual spool have independent durable leases. Even
        // sub-block progress renews both. Large transfers have no total deadline.
        this.store.sql.exec('UPDATE files SET expires=? WHERE name=? AND expires IS NOT NULL AND expires>?', now + LEASE_MS, stage, now);
        renewed = now;
      }
      if (flush && buffered) this.store.writePrivate(stage, offset - buffered, buffer.subarray(0, buffered), now);
      await this.schedule();
    });
    const flush = async () => {if (buffered) {await progress(true);buffered = 0;}};
    for (;;) {
      if (clock() >= deadline) return 400;
      let chunk;
      try { chunk = await timed(state.reader.read(), Math.min(STALL_MS - (clock() - lastProgress), deadline - clock())); }
      catch (e) { if (e.message === 'stalled' && Number.isFinite(deadline)) return 400; throw e; }
      const { value, done } = chunk;
      if (clock() >= deadline) return 400;
      if (request.signal.aborted) return 400;
      if (done) break;
      if (!(value instanceof Uint8Array)) throw Error('body shape');
      if (value.length > max - offset) return 413;
      if (value.length) lastProgress = clock();
      for (let at = 0; at < value.length;) {
        const n = Math.min(BLOCK - buffered, value.length - at);
        buffer.set(value.subarray(at, at + n), buffered); at += n; buffered += n; offset += n;
        if (buffered === BLOCK) await flush();
      }
      if (fragments) await flush();
      else if (value.length && clock() - renewed >= 10000) await progress();
    }
    if (declared !== null && BigInt(declared) !== BigInt(offset)) return 400;
    await flush(); return clock() >= deadline ? 400 : 0;
  }
  retireOutput(file, raw) {
    if (raw) this.store.retirePrivate(file); else this.store.retireResponse(file);
  }
  response(result, compressed, mediaBegin = false, slot, extraHeaders = {}, exactLength = false) {
    if (result.status >= 400) return new Response(result.bytes, { status: result.status, headers: { ...standard, 'content-type': 'text/plain; charset=utf-8', ...(result.status === 429 ? { 'retry-after': '60' } : {}) } });
    const headers = { ...standard, 'content-type': compressed ? 'application/octet-stream' : 'application/json', ...extraHeaders };
    if (compressed) headers['anki-original-size'] = result.original;
    if (mediaBegin) headers['meguri-media-download-concurrency'] = String(INFLIGHT_MAX);
    if (result.kind !== 1) return new Response(result.bytes, { status: result.status, headers });
    const row = this.store.row(result.file);
    if (!row || row.expires === null || row.expires <= Date.now()) throw Error('response lease');
    if (this.responseBytes + row.len > RESPONSE_MAX) { this.retireOutput(result.file, exactLength); return error(429, 'rate_limited'); }
    let expires = Date.now() + LEASE_MS, renewed = Date.now();
    const responseDeadline = exactLength ? Date.now() + EXPORT_RESPONSE_MS : Infinity;
    this.store.sql.exec('UPDATE files SET expires=? WHERE name=?', expires, result.file);
    this.responseBytes += row.len; slot.held = true;
    let offset = 0, closed = false, timer, controller, retiring;
    const retire = () => {
      if (closed) return retiring; closed = true; clearTimeout(timer);
      retiring = this.exclusive(async () => {
        try { this.retireOutput(result.file, exactLength); }
        finally { this.responseBytes -= row.len; slot.release(); }
        await this.schedule();
      });
      // Timer/consumer failures are already visible through the stream. Expiry
      // remains the durable fallback if immediate cleanup cannot reach storage.
      this.ctx.waitUntil(retiring.catch(() => {})); return retiring;
    };
    const deadline = () => {
      clearTimeout(timer);
      timer = setTimeout(() => { retire(); try { controller.error(Error('stream expired')); } catch {} }, Math.max(0, Math.min(STALL_MS, responseDeadline - Date.now())));
    };
    const stream = new ReadableStream({
      start(c) { controller = c; deadline(); },
      pull: async c => {
        if (closed) return;
        try {
          const data = await this.exclusive(async () => {
            await this.boundary();
            if (closed) return null;
            if (Date.now() >= expires || Date.now() >= responseDeadline) throw Error('response expired');
            const now = Date.now();
            const bytes = this.store.readResponse(result.file, offset, now);
            if (bytes?.length) {
              expires = now + LEASE_MS;
              if (now - renewed >= 10000) {
                this.store.sql.exec('UPDATE files SET expires=? WHERE name=? AND expires IS NOT NULL', expires, result.file);
                renewed = now; await this.schedule();
              }
            }
            return bytes;
          });
          if (closed) return;
          if (data === null) {
            if (offset !== row.len || exactLength && BigInt(offset) !== BigInt(result.original)) throw Error('short export');
            c.close(); await retire(); return;
          }
          offset += data.length; c.enqueue(data);
          if (offset >= row.len) {
            if (exactLength && BigInt(offset) !== BigInt(result.original)) throw Error('short export');
            c.close(); await retire();
          } else deadline();
        } catch { await retire(); try { c.error(Error('stream unavailable')); } catch {} }
      },
      cancel() { return retire(); },
    }, { highWaterMark: 1 });
    return new Response(stream, { status: result.status, headers });
  }
}

export class MeguriInstallation extends integrate(NativeInstallation, wasm) {}
