// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp,readFile,writeFile,rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join,resolve } from 'node:path';
import { randomBytes,createHash } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { transform } from 'esbuild';
import { server,claim,Client,fixture,inspect,uploadZip,password } from './client.mjs';
import { testOperator } from './operator.mjs';
import { testWeb } from './web.mjs';
import { testPasskeys } from './passkeys.mjs';
import { testSurface as testData } from './data.mjs';
import { testSurface as testOAuth, testResources } from './oauth.mjs';

async function isolated(t,options={}) {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-service-'));
  const s=await server(join(dir,'state'),undefined,{origin:'https://worker.test',...options});
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  return {s,dir};
}
for (const [name,run,mcp] of [['web',testWeb,false],['data',testData,false],['oauth',testOAuth,true]]) {
  test(`U2 ${name} runs against an isolated real workerd installation`,async t=>{
    const {s}=await isolated(t,{mcp,harness:name==='data'});await run(s.fetch,s.secret);
    if(name==='data')assert.equal((await (await s.control()).counters()).browseCleanupCalls,0);
  });
}
test('MCP resources run against an isolated real workerd installation',async t=>{
  const {s}=await isolated(t,{mcp:true});await testResources(s.fetch,s.secret);
});
test('Browse suspension rejects during its account native round and preserves the card',async t=>{
  const {s}=await isolated(t,{harness:true}),claimed=await claim(s);assert.equal(claimed.status,201);
  const account=(await claimed.json()).data.id,a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture('oauth'))).status,200);
  const headers={'x-meguri-expected-account':account};
  async function browse(op,input) {
    const r=await a.browser(`/api/me/browse/${op}`,input,headers);assert.equal(r.status,200);
    return (await r.json()).data;
  }
  const catalog=await browse('catalog',{});
  const created=await browse('create',{generation:catalog.generation,deck_id:'1',note_type_id:'10',fields:{Front:'Synthetic suspension guard'}});
  const page=await browse('page',{query:'Synthetic suspension guard'});assert.equal(page.cards.length,1);
  assert.equal(page.cards[0].note_id,created.note_id);
  const card_id=page.cards[0].card_id,control=await s.control();
  const nativeOnly=await s.fetch('/api/me/browse/suspend',{method:'POST',headers:{origin:s.origin,'content-type':'application/json','anki-sync':a.header(),...headers},body:'{}'});
  assert.equal(nativeOnly.status,401);assert.equal((await nativeOnly.json()).error.code,'authentication_failed');
  for(const suspended of [true,false]) {
    const before=await browse('detail',{card_id});
    const input={card_id,revision:before.card_revision,suspended};
    assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
    const refused=await a.browser('/api/me/browse/suspend',input,headers);
    assert.equal(refused.status,409);assert.equal((await refused.json()).error.code,'busy');
    const after=await browse('detail',{card_id});
    assert.deepEqual(after.card,before.card);assert.equal(after.card_revision,before.card_revision);
    const counters=await control.counters();assert.equal(counters.round,true);assert.equal(counters.owner,account);
    assert.equal((await a.call('/sync/abort')).status,200);
    const changed=await browse('suspend',input);
    assert.equal(changed.account_id,account);assert.equal(changed.card_id,card_id);
    assert.equal(changed.state,suspended?'suspended':'new');
    assert.equal((await browse('detail',{card_id})).card.state,changed.state);
  }
});
test('passkeys and app sign-in codes run against an isolated real workerd installation',async t=>{
  const {s}=await isolated(t);await testPasskeys(s);
});
test('MCP opt-in, internal controls, duplicate security fields and URL origin',async t=>{
  const {s}=await isolated(t);
  assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await s.fetch('/.well-known/oauth-authorization-server')).status,404);
  for(const path of ['/api/v1/setup/claim','/api/v1/account/password','/api/recovery','/api/operator/recover']) {
    assert.equal((await a.browser(path,{})).status,404,path);
  }
  assert.equal((await s.fetch('/api/me?',{headers:{cookie:a.cookie}})).status,400);
  assert.equal((await s.fetch('/api/me',{headers:{cookie:a.cookie,'meguri-binding-version':'2'}})).status,400);
  assert.equal((await s.fetch('/api/me',{headers:[['cookie',a.cookie],['origin',s.origin],['origin',s.origin]]})).status,403);
  assert.equal((await a.browser('/api/password',{current_password:password,new_password:'Replacement fixture password'}, {'sec-fetch-site':'cross-site'})).status,403);
  const alias=await s.mf.dispatchFetch('https://alias.test/api/me',{headers:{cookie:a.cookie,'x-forwarded-host':'worker.test'}});
  assert.equal(alias.status,403);
  assert.equal((await s.fetch('/api/me',{headers:{cookie:a.cookie}})).status,200);
});
test('the unmodified SPA API client and built assets use the Worker contract',async t=>{
  const assets=resolve(process.env.MEGURI_CLOUDFLARE_WEB_ASSETS);
  const {s}=await isolated(t,{assets});
  const html=await readFile(join(assets,'index.html'),'utf8');
  for(const path of ['/','/setup','/login','/collection','/browse','/browse?deck_id=1&state=suspended','/browse?deck_id=1&state=buried','/accounts','/oauth/consent','/study','/study/deck?id=synthetic','/study/session','/study/settings']) {
    const response=await s.fetch(path);assert.equal(response.status,200);assert.equal(await response.text(),html);
    assert.match(response.headers.get('content-security-policy'),/frame-ancestors 'none'/);
  }
  const frame=await s.fetch('/study/card-frame');
  assert.equal(frame.status,200);
  assert.equal(frame.headers.get('x-frame-options'),null);
  assert.equal(frame.headers.get('cache-control'),'no-store');
  assert.equal(frame.headers.get('referrer-policy'),'no-referrer');
  assert.equal(frame.headers.get('x-content-type-options'),'nosniff');
  assert.equal(frame.headers.get('content-security-policy'),"sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'");
  const frameBytes=Buffer.from(await frame.arrayBuffer());
  assert.deepEqual(frameBytes,await readFile(join(assets,'card-frame.html')));
  assert.ok(frameBytes.length < 256 * 1024);
  const mathManifest=JSON.parse(frameBytes.toString('utf8').match(/const componentManifest = ([^\n]+);/)[1]);
  const math=await s.fetch(mathManifest.path);
  assert.equal(math.status,200);
  assert.equal(math.headers.get('content-type'),'application/json; charset=utf-8');
  assert.equal(math.headers.get('cache-control'),'no-store');
  assert.equal(math.headers.get('x-content-type-options'),'nosniff');
  assert.equal(math.headers.get('x-frame-options'),'DENY');
  assert.deepEqual(Buffer.from(await math.arrayBuffer()),await readFile(join(assets,`.${mathManifest.path}`)));
  assert.match(frameBytes.toString('utf8'),/Card libraries: jQuery 3\.7\.1, MathJax 4\.1\.3/);
  assert.doesNotMatch(frameBytes.toString('utf8'),/MEGURI_OFFLINE_/);
  assert.equal((await s.fetch('/study/card-frame',{method:'HEAD'})).headers.get('x-frame-options'),null);
  for(const path of ['/study/card-frame/','/study/card-frame?x=1','/card-frame.html','/index.html','/accounts/','/unknown','/assets/main.js','/assets/card-math-Ab123456.json','/assets/other-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.json','/assets/missing-Ab123456.js','/login?x=1']) {
    assert.notEqual((await s.fetch(path)).status,200,path);
  }
  const paths=[...html.matchAll(/(?:src|href)="(\/assets\/[^"?#]+)"/g)].map(m=>m[1]);
  assert.ok(paths.some(p=>p.endsWith('.js')));
  for(const path of paths) {
    const r=await s.fetch(path);assert.equal(r.status,200,path);
    assert.deepEqual(Buffer.from(await r.arrayBuffer()),await readFile(join(assets,`.${path}`)));
  }
  // Transform syntax only; import the real SPA source without changing its API
  // implementation. The fetch adapter supplies browser-generated Origin/cookie.
  const source=await readFile(join(process.env.MEGURI_CLOUDFLARE_FIXTURES,'api.ts'),'utf8');
  const {code}=await transform(source,{loader:'ts',format:'esm'});
  const api=await import(`data:text/javascript;base64,${Buffer.from(code).toString('base64')}`);
  const original=globalThis.fetch;let cookie;
  globalThis.fetch=async(path,init={})=>{
    const headers=new Headers(init.headers);headers.set('sec-fetch-site','same-origin');
    if(init.method==='POST')headers.set('origin',s.origin);
    if(cookie)headers.set('cookie',cookie);
    const response=await s.fetch(path,{...init,headers});
    if(response.headers.has('set-cookie'))cookie=response.headers.get('set-cookie').split(';')[0];
    return response;
  };
  try {
    assert.equal((await api.api('/api/status')).setup_required,true);
    const identity=await api.api('/api/setup',{token:s.secret,username:'spa-owner',password});
    assert.equal(identity.role,'admin');
    assert.deepEqual(await api.api('/api/login',{username:'spa-owner',password}),identity);
    assert.equal((await api.api('/api/me')).id,identity.id);
    const history=await api.api('/api/me/backups',undefined,undefined,identity.id);
    assert.ok(Array.isArray(api.parseBackupHistory(history,identity.id)));
    await assert.rejects(api.api('/api/me/browse/page',{limit:1},undefined,randomBytes(32).toString('base64url')),e=>e.code==='stale_authority'&&e.status===409);
    assert.equal(await api.api('/api/logout',{}),null);
  } finally {globalThis.fetch=original;}
});
async function metadata(s,dir,operation,preserveRound=false) {
  const control=await s.control(),path=join(dir,`metadata-${randomBytes(8).toString('hex')}.sqlite`);
  await writeFile(path,new Uint8Array(await control.metadata()));
  const db=new DatabaseSync(path);let result;
  try {result=operation(db);} finally {db.close();}
  await control.replaceMetadata(new Uint8Array(await readFile(path)),preserveRound);
  return result;
}
test('a missing account block rolls back daily capture without blocking healthy startup or pruning history',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-maintenance-'));
  const options={origin:'https://worker.test',harness:true};let s;
  t.after(async()=>{try {await s?.stop();} finally {await rm(dir,{recursive:true,force:true});}});
  s=await server(join(dir,'state'),undefined,options);
  const claimed=await claim(s);assert.equal(claimed.status,201);
  const owner=(await claimed.json()).data.id,a=new Client(s);
  assert.equal((await a.browserLogin()).status,200);
  const invitation=await a.browser('/api/admin/invitations',{});assert.equal(invitation.status,201);
  const token=new URL((await invitation.json()).data.url).hash.slice('#token='.length);
  const joined=await a.browser('/api/invitations/claim',{token,username:'member',password});assert.equal(joined.status,201);
  const member=(await joined.json()).data.id;
  const login=await a.browser('/api/login',{username:'member',password});assert.equal(login.status,200);
  const cookies=new Map([[owner,a.cookie],[member,login.headers.get('set-cookie').split(';')[0]]]);
  await (await s.control()).maintenance();
  const day=Math.floor(Date.now()/86400000)*86400000;
  const before=await metadata(s,dir,db=>{
    const [bad,healthy]=db.prepare('SELECT id,current FROM accounts ORDER BY id').all();
    db.prepare('UPDATE data_points SET created=?').run(day-90*86400000);
    const point=db.prepare('SELECT file,size FROM data_points WHERE account=? LIMIT 1').get(bad.id);
    for(let n=0;n<2;n++) db.prepare("INSERT INTO data_points VALUES(?,?,?,'daily',?,?)")
      .run(randomBytes(32).toString('base64url'),bad.id,day-90*86400000+n,point.file,point.size);
    return {bad,healthy,history:db.prepare('SELECT * FROM data_points WHERE account=? ORDER BY id').all(bad.id),
      payloads:db.prepare('SELECT * FROM data_payloads WHERE account=? ORDER BY file').all(bad.id)};
  });
  assert.equal(await (await s.control()).removeBlock(before.bad.current,0),1);
  const secret=s.secret;await s.stop();s=null;
  s=await server(join(dir,'state'),secret,options);
  assert.equal((await s.fetch('/api/me',{headers:{cookie:cookies.get(before.healthy.id)}})).status,200);
  await metadata(s,dir,db=>{
    assert.deepEqual(db.prepare('SELECT * FROM data_points WHERE account=? ORDER BY id').all(before.bad.id),before.history);
    assert.deepEqual(db.prepare('SELECT * FROM data_payloads WHERE account=? ORDER BY file').all(before.bad.id),before.payloads);
    assert.equal(db.prepare("SELECT count(*) AS n FROM data_points WHERE account=? AND kind='daily' AND created>=?")
      .get(before.healthy.id,day).n,1);
  });
  // The next sweep must revisit the bad account and still reach its successor.
  await (await s.control()).maintenance();
  assert.equal((await s.fetch('/api/me',{headers:{cookie:cookies.get(before.healthy.id)}})).status,200);
  await metadata(s,dir,db=>assert.deepEqual(db.prepare('SELECT * FROM data_points WHERE account=? ORDER BY id').all(before.bad.id),before.history));
});
test('host publication failure cannot leak a dirty generation into the next route',async t=>{
  const {s,dir}=await isolated(t,{harness:true});
  assert.equal((await claim(s)).status,201);const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  const control=await s.control();await control.failPublicationOnce();
  // Admission fails before the body is read. A large body would still be in
  // flight then, and its connection can drop before the 503 is seen.
  assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,503);
  await control.failPublicationAfterBody();
  assert.equal((await a.call('/sync/upload',await fixture('large'))).status,503);
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['after.txt','after failure']]))).status,200);
  const received=await a.call('/sync/download');assert.equal(received.status,200);
  assert.equal((await inspect(received.bytes,join(dir,'after.sqlite'),'SELECT count(*) AS n FROM foreign_opaque'))[0].n,1n);
});
test('last backup reference pruned while live, replaced, and physically swept', {timeout:150000},async t=>{
  const {s,dir}=await isolated(t,{harness:true});
  assert.equal((await claim(s)).status,201);const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['live.txt','original live media']]))).status,200);
  const blob=await metadata(s,dir,db=>{
    const owner=db.prepare('SELECT id FROM accounts').get().id;
    const b=db.prepare('SELECT blob,size,sha1,sha256 FROM media_blobs WHERE account=?').get(owner);
    const p=db.prepare('SELECT file,size FROM data_points WHERE account=? LIMIT 1').get(owner);
    const day=Math.floor(Date.now()/86400000)*86400000-90*86400000;
    const ids=[randomBytes(32).toString('base64url'),randomBytes(32).toString('base64url')];
    for(let n=0;n<2;n++)db.prepare("INSERT INTO data_points VALUES(?,?,?,'daily',?,?)").run(ids[n],owner,day+n,p.file,p.size+(n===0?b.size:0));
    db.prepare('INSERT INTO data_point_media VALUES(?,?,?,?,?,?)').run(ids[0],'live.txt',b.blob,b.size,b.sha1,b.sha256);
    db.prepare('INSERT INTO data_media_files VALUES(?,?,?,?,?)').run(owner,b.blob,b.size,b.sha1,b.sha256);
    return b.blob;
  });
  const control=await s.control();await control.maintenance();
  await metadata(s,dir,db=>{
    assert.equal(db.prepare('SELECT count(*) AS n FROM data_point_media WHERE blob=?').get(blob).n,0);
    assert.equal(db.prepare('SELECT count(*) AS n FROM data_media_files WHERE blob=?').get(blob).n,0);
    assert.equal(db.prepare('SELECT count(*) AS n FROM media_blobs WHERE blob=?').get(blob).n,1);
  });
  assert.equal((await a.call('/msync/downloadFiles','{"files":["live.txt"]}')).status,200);
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['live.txt','replacement live media']]))).status,200);
  await control.maintenance();
  // Real expiry; no production clock/failure endpoint or timestamp override.
  await new Promise(resolve=>setTimeout(resolve,121000));await control.sweep();
  assert.equal((await control.files()).some(f=>f.name===blob),false);
  await control.maintenance();
  assert.equal((await a.call('/msync/mediaSanity','{"local":1}')).json().data,'OK');
});

test('stale credential generations cannot consume browser session capacity',async t=>{
  const {s,dir}=await isolated(t,{harness:true});assert.equal((await claim(s)).status,201);
  await metadata(s,dir,db=>{
    const id=db.prepare('SELECT id FROM accounts').get().id;
    const insert=db.prepare('INSERT INTO web_sessions VALUES(?,?,0,?,?,0)');
    for(let n=0;n<64;n++)insert.run(randomBytes(32),id,Date.now()+365*86400000,Date.now());
  });
  const a=new Client(s);assert.equal((await a.browserLogin()).status,200);
  assert.equal((await s.fetch('/api/me',{headers:{cookie:a.cookie}})).status,200);
});

test('private operator recovery runs through real initialization',testOperator);

test('typed headers ignore irrelevant size and accept auxiliary comma cookies',async t=>{
  const {s}=await isolated(t);assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.browserLogin()).status,200);
  const headers={cookie:`parent=a,b; ${a.cookie}; analytics=x,y`};
  for(let n=0;n<40;n++)headers[`x-unused-${n}`]='x'.repeat(512);
  const r=await s.fetch('/api/me',{headers});assert.equal(r.status,200);
  assert.equal(r.headers.get('x-frame-options'),'DENY');
  assert.equal((await s.fetch('/api/me',{headers:{cookie:`${a.cookie}; ${a.cookie}`}})).status,401);
});
test('large machine bodies require credentials before creating any spool',async t=>{
  const {s}=await isolated(t,{harness:true,mcp:true});assert.equal((await claim(s)).status,201);
  const control=await s.control();const before=(await control.files()).map(f=>f.name);
  for(const [path,type] of [['/mcp','application/json'],['/api/mcp/media-upload','application/octet-stream']]) {
    for(const authorization of [undefined,`Bearer ${randomBytes(32).toString('base64url')}`]) {
      const r=await s.fetch(path,{method:'POST',headers:{'content-type':type,...(authorization?{authorization}:{})},body:Buffer.alloc(1024*1024)});
      assert.equal(r.status,401);assert.ok(r.headers.has('www-authenticate'));
      assert.deepEqual((await control.files()).map(f=>f.name),before);
    }
  }
});
test('stalled login bodies do not occupy password preparation slots',async t=>{
  const {s}=await isolated(t,{harness:true});assert.equal((await claim(s)).status,201);
  const control=await s.control();await control.watchBodies(2);
  const feeds=[],requests=[];
  try {
    for(let n=0;n<2;n++) {
      const body=new ReadableStream({start(c){feeds.push(c);c.enqueue(new TextEncoder().encode('{'));}});
      requests.push(s.fetch('/api/login',{method:'POST',headers:{origin:s.origin,'content-type':'application/json'},body,duplex:'half'}));
    }
    await control.bodiesObserved();
    assert.equal((await control.counters()).passwords,0);
    assert.equal((await new Client(s).browserLogin()).status,200);
  } finally {
    for(const feed of feeds) {try {feed.error(Error('synthetic abandonment'));}catch{}}
    await Promise.allSettled(requests);
  }
});
test('failed finish mirroring rolls back the newly created browser session',async t=>{
  const {s,dir}=await isolated(t,{harness:true});assert.equal((await claim(s)).status,201);
  await metadata(s,dir,db=>db.exec('ALTER TABLE cf_oauth_sessions RENAME TO saved_oauth_sessions'));
  assert.equal((await new Client(s).browserLogin()).status,503);
  await metadata(s,dir,db=>{
    assert.equal(db.prepare('SELECT count(*) AS n FROM web_sessions').get().n,0);
    db.exec('ALTER TABLE saved_oauth_sessions RENAME TO cf_oauth_sessions');
  });
  assert.equal((await new Client(s).browserLogin()).status,200);
});
test('abort and invalid finish clear owner locks and clean staging on a fresh runtime',async t=>{
  const {s,dir}=await isolated(t,{harness:true});const claimed=await claim(s);assert.equal(claimed.status,201);
  const id=(await claimed.json()).data.id,a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  const control=await s.control();
  for(const ending of ['abort','finish']) {
    assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
    assert.equal((await a.call(`/sync/${ending}`)).status,ending==='abort'?200:409);
    assert.deepEqual({round:(await control.counters()).round,owner:(await control.counters()).owner},{round:false,owner:''});
    await metadata(s,dir,db=>assert.equal(db.prepare('SELECT count(*) AS n FROM stages').get().n,0));
    assert.equal((await a.browser(`/api/admin/accounts/${id}/reset-data`,{})).status,200);
    await control.maintenance();
  }
});
async function machine(s,dir) {
  const claimed=await claim(s);assert.equal(claimed.status,201);
  const id=(await claimed.json()).data.id,a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  const access=randomBytes(32).toString('base64url'),grant=randomBytes(32).toString('base64url');
  await metadata(s,dir,db=>{
    const state=db.prepare('SELECT generation,epoch FROM accounts WHERE id=?').get(id);
    db.prepare('INSERT INTO cf_oauth_grants VALUES(?,?,?,?,?,?,1,?,?,0)').run(grant,id,state.generation,state.epoch,'https://chatgpt.com/oauth/client.json',`${s.origin}/mcp`,Date.now(),Date.now()+3600000);
    db.prepare("INSERT INTO cf_oauth_tokens VALUES(?,?,'access',?,0)").run(createHash('sha256').update(access).digest(),grant,Date.now()+3600000);
  });
  return async name=>{
    const r=await s.fetch('/mcp',{method:'POST',headers:{'content-type':'application/json',authorization:`Bearer ${access}`},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:{}}})});
    assert.equal(r.status,200);const v=await r.json();assert.equal(v.result.isError,false);return v.result.structuredContent;
  };
}
test('export capacity rejects before redemption and short exports fail the stream',async t=>{
  const {s,dir}=await isolated(t,{harness:true,mcp:true});const tool=await machine(s,dir),control=await s.control();
  const ticket=await tool('download_collection');
  const path=new URL(ticket.download_url).pathname,headers={authorization:`Bearer ${ticket.download_token}`};
  assert.equal((await s.fetch(path,{method:'POST',headers})).status,405);
  await control.exportCapacity(2);
  assert.equal((await s.fetch(path,{headers})).status,429);
  await control.exportCapacity(0);
  const download=await s.fetch(path,{headers});assert.equal(download.status,200);await download.arrayBuffer();
  assert.equal((await control.counters()).exports,0);
  const short=await tool('download_collection');
  // Observe the actual response inside workerd: undici can reject fetch itself
  // when the body fails before its first chunk reaches the HTTP transport.
  const r=await control.shortExport(path,short.download_token);
  assert.equal(r.status,200);assert.equal(r.bodyRejected,true);
  assert.equal((await control.counters()).exports,0);
});

test('service admission sweeps expired stage leases before reserving another',async t=>{
  const {s,dir}=await isolated(t,{harness:true});assert.equal((await claim(s)).status,201);
  const control=await s.control(),stage=await control.reserveStage();
  await metadata(s,dir,db=>db.prepare('UPDATE stages SET expires=0 WHERE id=?').run(stage));
  assert.equal((await s.fetch('/api/status')).status,200);
  await metadata(s,dir,db=>assert.equal(db.prepare('SELECT count(*) AS n FROM stages').get().n,0));
});
test('failed native finish rolls back its pre-finish recovery snapshot',async t=>{
  const {s,dir}=await isolated(t,{harness:true});assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
  const before=await metadata(s,dir,db=>{
    db.prepare('UPDATE data_points SET created=?').run(Math.floor(Date.now()/86400000)*86400000-86400000);
    return db.prepare('SELECT id,created FROM data_points ORDER BY id').all();
  },true);
  // No sanity proof: Rust must fail after the host has staged its new daily point.
  assert.equal((await a.call('/sync/finish')).status,409);
  await metadata(s,dir,db=>{
    assert.deepEqual(db.prepare('SELECT id,created FROM data_points ORDER BY id').all(),before);
    assert.equal(db.prepare('SELECT count(*) AS n FROM stages').get().n,0);
  });
  assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
});


test('exhausted anonymous budgets preserve signed-in grant listing, revocation and password change',async t=>{
  const {s,dir}=await isolated(t,{mcp:true,harness:true});assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.login()).status,200);
  const me=await s.fetch('/api/me',{headers:{cookie:a.cookie}}),id=(await me.json()).data.id;
  const now=Date.now();
  await metadata(s,dir,db=>{
    db.prepare('DELETE FROM web_attempts').run();
    for(let n=0;n<200;n++) db.prepare("INSERT INTO web_attempts(bucket,at) VALUES('installation',?)").run(now);
    // The installation ceiling also covers a platform-provided loopback client.
    const unknown=createHash('sha256').update('unknown').digest('base64url');
    for(let n=0;n<20;n++) db.prepare('INSERT INTO web_attempts(bucket,at) VALUES(?,?)').run(`client:${unknown}`,now);
    for(const family of ['cf-oauth-preview','cf-oauth-token','cf-oauth-begin']) {
      db.prepare('INSERT INTO buckets VALUES(?,?,600) ON CONFLICT(name) DO UPDATE SET window=excluded.window,count=excluded.count').run(`${family}:installation`,Math.floor(now/60000));
    }
    // Anonymous request allowances and the username pool are full as well. The
    // later window keeps these counts through a minute boundary.
    for(const family of ['service','native']) {
      db.prepare('INSERT INTO buckets VALUES(?,?,3000) ON CONFLICT(name) DO UPDATE SET window=excluded.window,count=excluded.count').run(family,Math.floor(now/60000)+5);
    }
    db.prepare("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<10000) INSERT INTO web_attempts(bucket,at) SELECT 'identity:'||i,? FROM n").run(now);
    db.prepare('INSERT INTO cf_oauth_grants VALUES(?,?,1,1,?,?,0,?,?,0)').run('synthetic-grant',id,'https://chatgpt.com/oauth/client.json',`${s.origin}/mcp`,now,now+600000);
  });
  const list=await s.fetch('/api/me/mcp-grants',{headers:{cookie:a.cookie}});assert.equal(list.status,200);
  assert.ok((await list.json()).data.grants.some(g=>g.id==='synthetic-grant'));
  const revoked=await a.browser('/api/me/mcp-grants/synthetic-grant/revoke',{});assert.equal(revoked.status,200);
  await metadata(s,dir,db=>assert.equal(db.prepare("SELECT revoked FROM cf_oauth_grants WHERE id='synthetic-grant'").get().revoked,1));
  assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
  const stranger=new Client(s,randomBytes(32).toString('base64url'));
  assert.equal((await stranger.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,429);
  // Refusals for a full request allowance leave the attempt budgets untouched.
  await metadata(s,dir,db=>db.prepare("DELETE FROM web_attempts WHERE bucket NOT LIKE 'identity:%'").run());
  assert.equal((await stranger.call('/sync/hostKey','{"u":"synthetic","p":"wrong"}')).status,429);
  const refused=await s.fetch('/api/password',{method:'POST',headers:{origin:s.origin,'content-type':'application/json'},body:'{}'});
  assert.equal(refused.status,429);
  await metadata(s,dir,db=>{
    assert.equal(db.prepare("SELECT count(*) AS n FROM web_attempts WHERE bucket NOT LIKE 'identity:%'").get().n,0);
    for(let n=0;n<200;n++) db.prepare("INSERT INTO web_attempts(bucket,at) VALUES('installation',?)").run(Date.now());
  });
  assert.equal((await a.rotate('Replacement synthetic password')).status,200);
  const anonymous=await s.fetch('/api/password',{method:'POST',headers:{origin:s.origin,'content-type':'application/json'},body:'{}'});
  assert.equal(anonymous.status,429);
  await metadata(s,dir,db=>assert.equal(db.prepare("SELECT count(*) AS n FROM web_attempts WHERE bucket='installation'").get().n,200));
});

test('native small routes reject oversized wire and decoded bodies before protocol execution',async t=>{
  const {s}=await isolated(t);assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  for(const name of ['hostKey','meta','download','start','chunk','sanityCheck2','finish','abort']) {
    const path='/sync/'+name;
    assert.equal((await a.raw(path,new Uint8Array(16385),{},false)).status,413,path);
    if(['chunk','sanityCheck2','finish','abort'].includes(name)) {
      assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
    }
    assert.equal((await a.raw(path,' '.repeat(16385))).status,413,path);
  }
});
