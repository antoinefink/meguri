// SPDX-License-Identifier: MIT
// Platform service wiring; all authority, raw body interpretation and collection
// work remain in Rust inside the installation Durable Object.
import { BlockRuntime, FileCorruption } from './storage.mjs';
const VERSION = '2';
const decoder = new TextDecoder('utf-8', { fatal: true });
const NAVIGATION = new Set(['/', '/setup', '/login', '/invite', '/reset', '/connection', '/collection', '/browse', '/settings', '/accounts', '/backup-storage', '/oauth/consent', '/study', '/study/deck', '/study/session', '/study/settings']);
export const security = {
  'cache-control': 'no-store', 'x-content-type-options': 'nosniff', 'referrer-policy': 'no-referrer',
  'x-frame-options': 'DENY',
  'content-security-policy': "default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; frame-src 'self'; media-src 'self' blob:",
};
export const cardFrameSecurity = {
  'cache-control': 'no-store', 'x-content-type-options': 'nosniff', 'referrer-policy': 'no-referrer',
  'content-security-policy': "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'",
};
function failure(status, code, json = true) {
  return new Response(json ? JSON.stringify({ error: { code } }) : code, {
    status, headers: { ...security, 'content-type': json ? 'application/json; charset=utf-8' : 'text/plain; charset=utf-8',
      ...(status === 429 ? { 'retry-after': '300' } : {}) },
  });
}
function secured(response, head = false) {
  const headers = new Headers(response.headers);
  for (const [k,v] of Object.entries(security)) headers.set(k,v);
  return new Response(head ? null : response.body, { status: response.status, headers });
}
function asset(path) {
  if (!path.startsWith('/assets/')) return false;
  const name = path.slice(8);
  if (/^card-math-[a-f0-9]{64}\.json$/.test(name)) return true;
  if (!/^[A-Za-z0-9_.-]+\.(js|css|png|woff2)$/.test(name) || name.includes('..')) return false;
  const stem = name.slice(0,name.lastIndexOf('.'));
  return [...stem.matchAll(/-/g)].some(m => /^[A-Za-z0-9_-]{8,}$/.test(stem.slice(m.index+1)));
}
function service(path) {
  return path.startsWith('/api/') || path === '/mcp' || path.startsWith('/oauth/') || path.startsWith('/.well-known/');
}
function ingress(request) {
  const url = new URL(request.url);
  if (url.protocol !== 'https:' || url.username || url.password || url.hash || url.pathname.length > 256 ||
      request.url.endsWith('?') || url.search.length > 8192 || request.headers.has('content-encoding')) return false;
  // Workers combines duplicate singletons. Reject combined spellings before
  // conversion to a lowercase map. Cookie's session parser also rejects repeats.
  for (const key of ['content-type','authorization','x-meguri-expected-account','sec-fetch-site','sec-fetch-mode','sec-fetch-dest','cookie','content-length']) {
    const value = request.headers.get(key);
    if (value !== null && (value.length > 8192 || (key !== 'cookie' && value.includes(',')) || /[\r\n\0]/.test(value))) return false;
  }
  return true;
}
// CF-Connecting-IP is supplied by Cloudflare. Do not use URL parsing here:
// it accepts non-canonical IPv4 spellings, ports and other non-address input.
export function effectiveClient(value) {
  const ipv4 = text => {
    if (!/^(0|[1-9][0-9]{0,2})(\.(0|[1-9][0-9]{0,2})){3}$/.test(text)) return null;
    const parts = text.split('.').map(Number);
    return parts.every(n => n <= 255) ? parts : null;
  };
  if (typeof value !== 'string' || value.length > 45) return 'unknown';
  const v4 = ipv4(value);
  if (v4) return v4.join('.');
  if (!value.includes(':') || !/^[0-9a-fA-F:.]+$/.test(value)) return 'unknown';
  let text = value.toLowerCase();
  if (text.includes('.')) {
    const at = text.lastIndexOf(':'), tail = ipv4(text.slice(at + 1));
    if (!tail) return 'unknown';
    text = text.slice(0,at + 1) + ((tail[0] << 8) | tail[1]).toString(16) + ':' + ((tail[2] << 8) | tail[3]).toString(16);
  }
  const halves = text.split('::');
  if (halves.length > 2) return 'unknown';
  const side = part => part === '' ? [] : part.split(':');
  const left = side(halves[0]), right = halves.length === 2 ? side(halves[1]) : [];
  if (![...left,...right].every(p => /^[0-9a-f]{1,4}$/.test(p))) return 'unknown';
  const used = left.length + right.length;
  if (halves.length === 1 ? used !== 8 : used >= 8) return 'unknown';
  const words = [...left,...Array(8-used).fill('0'),...right].map(p => parseInt(p,16));
  if (words.slice(0,5).every(n => n === 0) && words[5] === 0xffff) {
    return [words[6] >> 8,words[6] & 255,words[7] >> 8,words[7] & 255].join('.');
  }
  return words.slice(0,4).map(n => n.toString(16).padStart(4,'0')).join(':') + '::/64';
}
export async function edgeFetch(request, env) {
  const url = new URL(request.url), json = service(url.pathname);
  // Binding-version and internal host fields are never accepted from HTTP.
  if ([...request.headers.keys()].some(k => k.startsWith('meguri-') || k.startsWith('x-meguri-internal-'))) return failure(400,'invalid_request',json);
  if (!ingress(request)) return failure(400,'invalid_request',json);
  const frame = url.pathname === '/study/card-frame';
  if (frame || NAVIGATION.has(url.pathname) || asset(url.pathname)) {
    const deckQuery = url.pathname === '/study/deck' && [...url.searchParams].length === 1 && Boolean(url.searchParams.get('id'));
    if (url.search && url.pathname !== '/browse' && !deckQuery) return failure(400,'invalid_request');
    if (!['GET','HEAD'].includes(request.method)) return failure(404,'route_not_found');
    if (!env.ASSETS) return failure(503,'storage_unavailable');
    const target = new URL(frame ? '/card-frame.html' : NAVIGATION.has(url.pathname) ? '/index.html' : url.pathname,url.origin);
    // ASSETS is a local binding, never an arbitrary network fetch. Exact paths
    // and html_handling=none prevent implicit SPA or extension fallbacks.
    try {
      const response = await env.ASSETS.fetch(new Request(target,{method:'GET',redirect:'manual'}));
      if (response.status !== 200) return failure(404,'route_not_found');
      if (frame) {
        const headers = new Headers(cardFrameSecurity);
        headers.set('content-type', 'text/html; charset=utf-8');
        return new Response(request.method === 'HEAD' ? null : response.body, { headers });
      }
      return secured(response,request.method==='HEAD');
    } catch {return failure(503,'storage_unavailable');}
  }
  if (!json && url.pathname !== '/health' && !url.pathname.startsWith('/sync/') && !url.pathname.startsWith('/msync/')) return failure(404,'route_not_found');
  if (!json && url.search) return failure(400,'invalid_request',false);
  const headers = new Headers(request.headers);
  // Forwarded host/proto/IP never select authority or the installation origin.
  for (const k of [...headers.keys()]) if (k === 'forwarded' || k.startsWith('x-forwarded-')) headers.delete(k);
  headers.set('meguri-binding-version', VERSION);
  headers.set('meguri-client', effectiveClient(request.headers.get('cf-connecting-ip')));
  try { return secured(await env.MEGURI.getByName('installation').fetch(new Request(request,{headers,redirect:'manual'}))); }
  catch { return failure(503,'storage_unavailable',json); }
}

// The publication callback runs before BlockRuntime clears inactive files or
// its checkpoint. Decide commit/rollback here, inside the outer SQL transaction.
class NativeRollback {
  constructor(result, accounting) { this.result = result; this.accounting = accounting; }
}
export class ServiceRuntime extends BlockRuntime {
  publish(status) {
    this.operationStatus = status;
    const x = this.instance.exports;
    this.disposition = {
      headers: x.headers_len() ? JSON.parse(decoder.decode(new Uint8Array(x.memory.buffer, x.headers(), x.headers_len()))) : null,
      failed: Boolean(x.failed()),
    };
    if (this.disposition.failed) {
      const metadata = this.files.get('metadata');
      if (metadata?.publish) this.accounting = { ...metadata, dirty: new Map([...metadata.dirty].map(([n,b]) => [n,b.slice()])) };
      this.previous = this.checkpoint;
      throw this.rollback;
    }
    // HTTP errors can intentionally commit (for example OAuth replay revocation).
    super.publish(200);
  }
  dirtyBytes() {
    return super.dirtyBytes(this.detached);
  }
  restoreRollback(result, previous, accounting) {
    // Rust reverted the mutation savepoint; only its accounting image may
    // survive host rollback. Earlier owner-round overlays remain private.
    this.files = new Map(result.active ? [...(previous ?? [])].filter(([key]) => key !== 'metadata') : []);
    this.privatePage = null;
    if (accounting) {
      const retained = this.files;
      this.files = new Map([['metadata',accounting]]);
      try { this.store.ctx.storage.transactionSync(() => super.publish(200)); }
      catch (fault) { this.files.clear(); this.poisoned = true; throw fault; }
      this.files = retained;
    }
    this.poisoned = false;
  }

  run(command, fields, now, enclosing = false) {
    if (this.poisoned) throw Error('discarded runtime');
    // Service connections and pre-finish snapshots see committed collections,
    // while the same engine retains its private normal-round writer. Restore
    // those overlays after the synchronous service command, never expose them
    // to Browse, MCP exports or maintenance in another connection.
    const retained=[10,11,12,13,14,15,16,17,18,19].includes(command) ? this.files : null;
    if (retained) {this.detached=retained;this.files=new Map();}
    this.rollback = {}; this.accounting = null; this.previous = null; this.disposition = null;
    let readFault, accountFault, result;
    const reads = ['row','page'].map(name => [name,this.store[name]]);
    for (const [name,read] of reads) this.store[name] = (...args) => {
      try { return read.apply(this.store,args); } catch (e) {
        // Maintenance already rolls back one account and returns its cursor.
        // Only confirmed collection/media damage may use that boundary; SQL
        // faults and metadata damage must still discard the entire runtime.
        if (command===13 && e instanceof FileCorruption && /^(collection|blob)-/.test(e.file)) accountFault ??= e;
        else readFault ??= e;
        throw e;
      }
    };
    try {
      this.store.ctx.storage.transactionSync(() => {
        result = super.run(command,fields,now);
        // A damaged read is recoverable only through Rust's failed-operation
        // rollback, never through an apparently successful publication.
        if (readFault || accountFault) throw readFault ?? accountFault;
      });
      return Object.assign(result,this.disposition);
    } catch (e) {
      if (e !== this.rollback || readFault) {
        this.files.clear(); this.privatePage = null; this.poisoned = true;
        throw readFault ?? e;
      }
      const x = this.instance.exports;
      result = { status: this.operationStatus, kind: x.kind(), active: Boolean(x.active()),
        original: x.original_size().toString(),
        bytes: new Uint8Array(x.memory.buffer,x.output(),x.output_len()).slice(),
        owner: decoder.decode(new Uint8Array(x.memory.buffer,x.identity(),x.identity_len())),
        file: decoder.decode(new Uint8Array(x.memory.buffer,x.file(),x.file_len())), ...this.disposition };
      if (enclosing) throw new NativeRollback(result,this.accounting);
      this.restoreRollback(result,this.previous,this.accounting);
      return result;
    } finally {
      for (const [name,read] of reads) this.store[name] = read;
      this.accounting = null; this.previous = null; this.rollback = null;
      if (retained && !this.poisoned && this.instance.exports.active()) this.files=retained;
      this.detached=null;
    }
  }
}
// Snapshot committed pages using the same Wasm instance, with its private round
// overlay hidden only for the synchronous snapshot. Finish and snapshot publish
// together or both roll back. No second 128 MB engine is retained.
export function nativeExecute(runtime,path,stage,header,now) {
  if (path !== '/sync/finish') return runtime.run(2,[stage,header,''],now);
  const previous = new Map([...runtime.files].map(([key,f]) => [key,{...f,dirty:new Map(f.dirty)}]));
  try {
    let result;
    runtime.store.ctx.storage.transactionSync(() => {
      runtime.run(15,[stage,header],now,true);
      result = runtime.run(2,[stage,header,''],now,true);
    });
    return result;
  } catch (e) {
    if (e instanceof NativeRollback) {
      // Accounting was derived from the snapshot's uncommitted metadata too.
      // Discard it entirely; fetch's opcode 8 cancels the stage on restored state.
      runtime.restoreRollback(e.result,previous,null);
      return e.result;
    }
    runtime.files.clear(); runtime.privatePage = null; runtime.poisoned = true;
    throw e;
  }
}
function limit(path) {
  if (path === '/api/mcp/media-upload') return 8*1024*1024;
  if (path === '/mcp') return 1024*1024;
  if (path.startsWith('/api/me/browse/')) return 256*1024;
  return 16*1024;
}
function allowed(path) {
  if (path==='/api/admin/backup-storage') return ['GET','POST'];
  if (['/api/status','/api/me','/api/me/security','/api/admin/accounts','/api/me/backups','/api/me/storage','/api/me/mcp-grants','/api/mcp/collection-download','/oauth/authorize','/.well-known/oauth-authorization-server','/.well-known/oauth-protected-resource/mcp'].includes(path)) return ['GET'];
  return ['POST'];
}
function descriptor(request) {
  const url = new URL(request.url), headers = {};
  for (const key of ['origin','cookie','content-type','authorization','x-meguri-expected-account',
    'sec-fetch-site','sec-fetch-mode','sec-fetch-dest','mcp-protocol-version','mcp-method','mcp-name','meguri-client']) {
    const value=request.headers.get(key);if(value!==null)headers[key]=value;
  }
  return JSON.stringify({method:request.method,path:url.pathname,query:url.search.slice(1),origin:url.origin,headers});
}
function admissionClosed(state) {
  if (state.status!==200 || state.failed || state.kind!==0 || state.bytes.length!==1 ||
      ![0,1].includes(state.bytes[0])) throw Error('admission unavailable');
  return state.bytes[0]===1;
}
export function integrate(Base, wasm) {
  return class extends Base {
    constructor(ctx, env) {
      super(ctx,env);
      this.serviceInflight=0; this.anonymousServiceInflight=0; this.exports=0; this.uploads=0; this.passwords=0;
      this.maintenanceAt=null; this.deletionPending=false;
    }
    runtime() {
      if (this.worker) return this.worker;
      const runtime=new ServiceRuntime(wasm,this.store);
      // Replacement skips startup configuration. Commit ephemeral-ticket
      // retirement separately so a rejected first command cannot roll it back.
      if (this.runtimeCreated) {
        // Closed installations stay untouched. Do not retain this engine: an
        // eventual reopen must still retire tickets before accepting commands.
        if (admissionClosed(runtime.run(19,[],Date.now()))) return runtime;
        if (runtime.run(22,[],Date.now()).status!==200) throw Error('transfer cleanup unavailable');
      }
      this.runtimeCreated=true;
      return this.worker=runtime;
    }
    closed() {
      return admissionClosed(this.run(19));
    }
    async initializeService() {
      if (this.closed()) return;
      if (this.run(12,[this.env.SETUP_SECRET??'',this.env.MEGURI_MCP_ENABLED==='true'?'true':'false']).status!==200) throw Error('configuration unavailable');
      if (this.drainDeletions().status!==200) throw Error('cleanup unavailable');
      await this.orphans(); await this.maintain();
    }
    // These helpers are called only under the shared gate (including test RPC).
    async orphans() {
      let cursor='';
      for (let n=0;n<32;n++) {
        await this.boundary();
        const r=this.run(18,[cursor]);
        if (r.status!==200 && !r.headers) break;
        cursor=decoder.decode(r.bytes); if (!cursor) break;
      }
    }
    async maintain() {
      let cursor='',accounts=false;
      for (let n=0;n<32;n++) {
        await this.boundary();
        const r=this.run(13,[cursor,this.round ? this.roundOwner : '']);
        if (r.status!==200 && !r.headers) break;
        cursor=decoder.decode(r.bytes); if (!cursor) break;
        accounts=true;
      }
      this.maintenanceAt=accounts || this.deletionPending ? Date.now()+300000 : null;
    }
    drainDeletions(id = '') {
      // One bounded transaction per call; queued work survives independently of
      // the HTTP result and cannot make initialization drain a lifetime catalog.
      const result=this.run(14,[id]);
      this.deletionPending=result.status!==200 || result.bytes[0]===1;
      if (this.deletionPending) this.maintenanceAt ??= Date.now()+300000;
      return result;
    }
    async maintenanceDue() {
      if (this.maintenanceAt!==null && this.maintenanceAt<=Date.now() && !this.closed()) {
        this.drainDeletions(); await this.orphans(); await this.maintain();
      }
    }
    async fetch(request) {
      const path=new URL(request.url).pathname;
      if (request.headers.get('meguri-binding-version')!==VERSION) return failure(503,'binding_version',service(path));
      if (!ingress(request)) return failure(400,'invalid_request',service(path));
      if (!service(path)) return super.fetch(request);
      if (!allowed(path).includes(request.method)) {
        const r=failure(405,'method_not_allowed'); r.headers.set('allow',allowed(path).join(', ')); return r;
      }
      if (this.serviceInflight>=12) return failure(429,'rate_limited');
      const upload=path==='/api/mcp/media-upload', download=path==='/api/mcp/collection-download';
      if (upload && this.uploads>=4 || download && this.exports>=2) return failure(429,'rate_limited');
      const password=['/api/setup','/api/login','/api/password','/api/invitations/claim','/api/resets/claim','/api/me/verify','/api/me/password/set','/api/me/password/remove'].includes(path) && request.method==='POST';
      this.serviceInflight++; if (upload) this.uploads++;
      let stage,reserved=false,anonymous=false;
      const bodyMs=path==='/api/mcp/media-upload'?Infinity:10000;
      const bodyState={};
      try {
        const raw=descriptor(request);
        if (new TextEncoder().encode(raw).length>12000) return failure(413,'request_too_large');
        const admitted=await this.exclusive(async()=>{
          await this.refresh();
          if (this.closed()) return failure(503,'admission_closed');
          this.store.sweep(Date.now());
          const result=this.run(16,[raw]);
          if (result.kind===2 && result.status===200) {
            stage=result.file;
            if (!result.owner) {
              if ((this.anonymousServiceInflight??0)>=6) return failure(429,'rate_limited');
              this.anonymousServiceInflight=(this.anonymousServiceInflight??0)+1; anonymous=true;
            }
          }
          await this.schedule(); return result;
        });
        if (admitted instanceof Response) return admitted;
        if (!stage) return this.serviceResponse(admitted);
        const read=await this.readBody(request,stage,limit(path),()=>this.run(17,[raw,stage]),bodyState,false,Date.now()+bodyMs);
        if (read) return failure(read,read===413?'request_too_large':'invalid_request');
        return await this.exclusive(async()=>{
          await this.refresh();
          if (request.signal.aborted) return failure(400,'invalid_request');
          if (this.closed()) return failure(503,'admission_closed');
          if (download) {
            if (this.exports>=2) return failure(429,'rate_limited');
            this.exports++; reserved=true;
          }
          if (password) this.passwords++;
          let result, pendingProof=false;
          try {
            result=this.run(10,[raw,stage,this.env.SETUP_SECRET??'',this.env.MEGURI_MCP_ENABLED==='true'?'true':'false',this.round ? this.roundOwner : '']);
            if (result.kind===3 && result.status===200) {
              pendingProof=true;
              await this.boundary();
              if (request.signal.aborted) return failure(400,'invalid_request');
              result=this.run(11);
              pendingProof=false;
            }
          } finally {
            try {if (pendingProof) this.clearProofs();}
            finally {if (password) this.passwords--;}
          }
          // Recheck the retained owner's durable fence, including generation,
          // epoch, revision and enabled state, before acknowledging revocation.
          if (!result.failed && this.run(21).status!==200) {
            this.discardRuntime(); throw Error('round authority');
          }
          if (!result.failed && /^\/api\/admin\/accounts\/[^/]+\/delete$/.test(path) && result.status===200) {
            if (this.drainDeletions(path.split('/')[4]).status!==200) { await this.schedule(); return failure(503,'storage_unavailable'); }
          }
          if (!result.failed && result.status<400 && ['/api/setup','/api/invitations/claim'].includes(path)) this.maintenanceAt ??= Date.now()+300000;
          await this.maintenanceDue(); await this.schedule();
          const response=this.serviceResponse(result,reserved);
          if (result.kind===1 && result.headers && reserved) reserved=false;
          return response;
        });
      } catch {
        await this.exclusive(async()=>{if(this.worker?.poisoned)this.discardRuntime();});
        return failure(503,'storage_unavailable');
      } finally {
        this.cancelBody(bodyState);
        await this.exclusive(async()=>{
          try {
            await this.boundary();
            if (stage && this.run(8,[stage]).status===200) this.store.retireStage(stage);
            this.store.sweep(Date.now()); await this.schedule();
          } catch {if(this.worker?.poisoned)this.discardRuntime();}
        });
        if (anonymous) this.anonymousServiceInflight--;
        if (reserved) this.exports--;
        if (upload) this.uploads--; this.serviceInflight--;
      }
    }
    serviceResponse(result, download=false) {
      if (!result.headers) return failure(result.status>=400?result.status:503,result.status>=400?decoder.decode(result.bytes):'storage_unavailable');
      const headers={...result.headers,...security};
      if (result.kind!==1) return new Response(result.bytes,{status:result.status,headers});
      if (!download) {this.store.retirePrivate(result.file);return failure(429,'rate_limited');}
      // Share the native rolling lease, byte budget, stall timer and cleanup.
      let released=false;
      const slot={held:false,release:()=>{if(!released){released=true;this.exports--;}}};
      const response=this.response(result,false,false,slot,headers,true);
      if (!slot.held) slot.release();
      return response;
    }
  };
}
