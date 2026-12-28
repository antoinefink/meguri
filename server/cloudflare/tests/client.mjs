// SPDX-License-Identifier: MIT
// Synthetic protocol client. Raw source JSON can be supplied for exact i64 tests.
import { zstdCompressSync, zstdDecompressSync } from 'node:zlib';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { randomBytes } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
const execFileAsync = promisify(execFile);
export const password = 'synthetic-only-password';
export const setup = () => randomBytes(32).toString('base64url');
export const compress = b => zstdCompressSync(Buffer.from(b));
export const decode = b => zstdDecompressSync(Buffer.from(b));
export async function server(directory, secret = setup(), options = {}) {
  const origin=options.origin??'https://synthetic.meguri.test';
  const legacy={
    compatibilityDate:'2026-12-10', modulesRoot:resolve('.'),
    modules:[
      {type:'ESModule',path:options.harness?'tests/harness-worker.mjs':'tests/installation.mjs'},
      ...(options.harness?[{type:'ESModule',path:'tests/installation.mjs'}]:[]),
      ...['index','storage','service','operator'].map(name=>({type:'ESModule',path:`worker/${name}.mjs`})),
      {type:'CompiledWasm',path:'worker/engine.wasm'},
    ],
    bindings:{SETUP_SECRET:secret,MEGURI_MCP_ENABLED:options.mcp===true?'true':'false',
      ...(options.maintenance===undefined?{}:{MEGURI_MAINTENANCE:JSON.stringify(options.maintenance)})},
    ...(options.log?{log:options.log}:{}),
    ...(options.assets?{serviceBindings:{ASSETS:async request=>{
      const path=new URL(request.url).pathname;
      try {
        if(path!=='/index.html'&&path!=='/card-frame.html'&&!/^\/assets\/[A-Za-z0-9_.-]+$/.test(path))return new Response(null,{status:404});
        const bytes=await readFile(resolve(options.assets,`.${path}`));
        const type=path.endsWith('.html')?'text/html; charset=utf-8':path.endsWith('.js')?'text/javascript; charset=utf-8':path.endsWith('.css')?'text/css; charset=utf-8':path.endsWith('.json')?'application/json; charset=utf-8':'application/octet-stream';
        return new Response(bytes,{headers:{'content-type':type}});
      } catch {return new Response(null,{status:404});}
    }}}:{}),
    durableObjects:{MEGURI:{className:'TestInstallation',useSQLite:true}},cf:false,
  };
  const mf=new Miniflare({...convertV4MiniflareOptions(legacy),resourcePersistencePath:directory,
    ...(options.log?{handleStructuredLogs:({message})=>options.log.log(message)}:{}),
  });
  await mf.ready;
  return {mf,secret,origin,
    fetch:(path,init={})=>mf.dispatchFetch(`${origin}${path}`,init),
    async control() {
      if(!options.harness)throw Error('test harness disabled');
      const namespace=await mf.getDurableObjectNamespace('MEGURI');
      return namespace.get(namespace.idFromName('installation'));
    },
    async stop(){await mf.dispose();},
  };
}
export async function claim(s, username = 'synthetic') {
  return s.fetch('/api/setup',{method:'POST',headers:{origin:s.origin,'content-type':'application/json'},body:JSON.stringify({token:s.secret,username,password})});
}
export class Client {
  constructor(s, key = '', session = randomBytes(12).toString('hex')) { this.s = s; this.key = key; this.session = session; }
  header(extra = {}) { return JSON.stringify({ v: 11, k: this.key, c: 'synthetic-client', s: this.session, ...extra }); }
  async raw(path, body = '{}', headers = {}, compressed = true) {
    return this.s.fetch(path, { method: 'POST', headers: { 'anki-sync': this.header(), ...headers }, body: compressed ? compress(body) : body });
  }
  async call(path, body = '{}') {
    const r = await this.raw(path, body); const wire = Buffer.from(await r.arrayBuffer());
    if (r.status !== 200) return { status: r.status, error: wire.toString(), headers: r.headers };
    const bytes = decode(wire);
    if (BigInt(r.headers.get('anki-original-size')) !== BigInt(bytes.length)) throw Error('size header mismatch');
    return { status: 200, bytes, headers: r.headers, json: () => JSON.parse(bytes.toString()) };
  }
  async browser(path,value,headers={}) {
    return this.s.fetch(path,{method:'POST',headers:{origin:this.s.origin,'content-type':'application/json',...(this.cookie?{cookie:this.cookie}:{}),...headers},body:typeof value==='string'?value:JSON.stringify(value)});
  }
  async browserLogin(p=password) {
    const response=await this.browser('/api/login',{username:'synthetic',password:p});
    if(response.status===200)this.cookie=response.headers.get('set-cookie').split(';')[0];
    return response;
  }
  async rotate(next='rotated synthetic password') {
    if(!this.cookie){const login=await this.browserLogin();if(login.status!==200)return login;}
    return this.browser('/api/password',{current_password:password,new_password:next});
  }
  async login(p = password) {
    const browser=await this.browserLogin(p);
    if(browser.status!==200)return {status:browser.status,error:await browser.text()};
    const r = await this.call('/sync/hostKey', JSON.stringify({ u: 'synthetic', p }));
    if (r.status === 200) this.key = r.json().key; return r;
  }
}
export async function fixture(variant = 'base') {
  return readFile(resolve(process.env.MEGURI_CLOUDFLARE_FIXTURES, `${variant}.sqlite`));
}
export function inspect(bytes, temporary, query) {
  // Called on synthetic downloaded bytes only, using a distinct scratch file.
  return import('node:fs/promises').then(async fs => {
    await fs.writeFile(temporary, bytes); const db = new DatabaseSync(temporary);
    try { const statement = db.prepare(query); statement.setReadBigInts(true); return statement.all(); }
    finally { db.close(); }
  });
}
export async function inspectUncommittedTag(bytes, temporary) {
  // Inspect the downloaded synthetic DB with Meguri's actual unicase collation.
  const { writeFile } = await import('node:fs/promises');
  await writeFile(temporary, bytes);
  const { stdout } = await execFileAsync(process.env.MEGURI_CLOUDFLARE_FIXTURE_HELPER, ['inspect-uncommitted', temporary]);
  return BigInt(stdout.trim());
}
export function storedZip(entries) {
  function crc(bytes) { let c = 0xffffffff; for (const byte of bytes) { c ^= byte; for (let i = 0; i < 8; i++) c = (c >>> 1) ^ ((c & 1) ? 0xedb88320 : 0); } return (c ^ 0xffffffff) >>> 0; }
  const local = [], central = []; let offset = 0;
  for (const [name, raw] of entries) {
    const n = Buffer.from(name), data = Buffer.from(raw), sum = crc(data);
    const h = Buffer.alloc(30);h.writeUInt32LE(0x04034b50);h.writeUInt16LE(20,4);h.writeUInt32LE(sum,14);h.writeUInt32LE(data.length,18);h.writeUInt32LE(data.length,22);h.writeUInt16LE(n.length,26);
    local.push(h,n,data);
    const c = Buffer.alloc(46);c.writeUInt32LE(0x02014b50);c.writeUInt16LE(20,4);c.writeUInt16LE(20,6);c.writeUInt32LE(sum,16);c.writeUInt32LE(data.length,20);c.writeUInt32LE(data.length,24);c.writeUInt16LE(n.length,28);c.writeUInt32LE(offset,42);central.push(c,n);
    offset += h.length+n.length+data.length;
  }
  const directory = Buffer.concat(central), end = Buffer.alloc(22);end.writeUInt32LE(0x06054b50);end.writeUInt16LE(entries.length,8);end.writeUInt16LE(entries.length,10);end.writeUInt32LE(directory.length,12);end.writeUInt32LE(offset,16);
  return Buffer.concat([...local,directory,end]);
}
export function uploadZip(items) {
  const entries = [], meta = items.map(([name, data], position) => {
    if (data === null) return [name, null];const key = String(position);entries.push([key, data]);return [name,key];
  });entries.push(['_meta',JSON.stringify(meta)]);return storedZip(entries);
}
