// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp,readFile,writeFile,rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { server,claim,Client,fixture,compress,inspect,password,setup } from './client.mjs';

async function isolated(t) {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-compatibility-'));
  let s=await server(join(dir,'state'),undefined,{harness:true});
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  return {dir,get s(){return s;},async restart(){
    const secret=s.secret;await s.stop();s=await server(join(dir,'state'),secret,{harness:true});
  }};
}

async function committedCollection(s, directory, account) {
  const control=await s.control(),path=join(directory,'committed-metadata.sqlite');
  await writeFile(path,new Uint8Array(await control.metadata()));
  const db=new DatabaseSync(path);let name;
  try {
    const row=db.prepare('SELECT current FROM accounts WHERE id=?').get(account);
    assert.ok(row,'committed account must exist');name=row.current;
  } finally {db.close();}
  return {name,bytes:Buffer.from(await control.committedCollection(name))};
}

test('disabled MCP exposes only the authenticated browser grants summary at the pinned origin',async t=>{
  const env=await isolated(t),s=env.s;
  const claimed=await claim(s);assert.equal(claimed.status,201);
  const id=(await claimed.json()).data.id,a=new Client(s);
  assert.equal((await a.login()).status,200);
  const grants=()=>s.fetch('/api/me/mcp-grants',{headers:{cookie:a.cookie}});
  const summary=await grants();assert.equal(summary.status,200);
  assert.deepEqual(await summary.json(),{data:{account_id:id,grants:[]}});
  assert.equal(summary.headers.get('cache-control'),'no-store');

  assert.equal((await s.fetch('/api/me/mcp-grants')).status,401);
  assert.equal((await s.fetch('/api/me/mcp-grants',{headers:{authorization:`Bearer ${a.key}`}})).status,401);
  assert.equal((await s.fetch('/api/me/mcp-grants',{headers:{cookie:`${a.cookie}; ${a.cookie}`}})).status,401);
  assert.equal((await s.fetch('/api/me/mcp-grants',{headers:{cookie:a.cookie,origin:'https://other.test'}})).status,403);
  assert.equal((await s.mf.dispatchFetch('https://alias.test/api/me/mcp-grants',{
    headers:{cookie:a.cookie,'x-forwarded-host':new URL(s.origin).host},
  })).status,403);
  assert.equal((await s.fetch('/api/me/mcp-grants?extra=1',{headers:{cookie:a.cookie}})).status,400);
  assert.equal((await s.fetch('/api/me/mcp-grants',{method:'HEAD',headers:{cookie:a.cookie}})).status,405);
  assert.equal((await a.browser('/api/me/mcp-grants',{})).status,405);
  for(const path of ['/.well-known/oauth-authorization-server','/.well-known/oauth-protected-resource/mcp',
    '/oauth/authorize','/api/mcp/collection-download']) {
    assert.equal((await s.fetch(path)).status,404,path);
  }
  for(const path of ['/oauth/token','/mcp','/api/mcp/media-upload','/api/mcp/authorization/preview',
    '/api/mcp/authorization/read','/api/mcp/authorization/decide',`/api/me/mcp-grants/${setup()}/revoke`]) {
    assert.equal((await a.browser(path,{})).status,404,path);
  }

  const invitation=await a.browser('/api/admin/invitations',{});assert.equal(invitation.status,201);
  const token=new URL((await invitation.json()).data.url).hash.slice('#token='.length);
  const member=await a.browser('/api/invitations/claim',{token,username:'member',password});
  assert.equal(member.status,201);const memberId=(await member.json()).data.id;
  const login=await a.browser('/api/login',{username:'member',password});assert.equal(login.status,200);
  const cookie=login.headers.get('set-cookie').split(';')[0];
  const memberSummary=await s.fetch('/api/me/mcp-grants',{headers:{cookie}});
  assert.equal(memberSummary.status,200);
  assert.deepEqual(await memberSummary.json(),{data:{account_id:memberId,grants:[]}});
  assert.equal((await a.browser(`/api/admin/accounts/${memberId}/disable`,{})).status,200);
  assert.equal((await s.fetch('/api/me/mcp-grants',{headers:{cookie}})).status,401);

  // A disabled summary must not enter grant/capability handling, including the
  // session mirror's grant pruning. Make those tables unavailable as proof.
  const control=await s.control(),path=join(env.dir,'metadata.sqlite');
  await writeFile(path,new Uint8Array(await control.metadata()));
  const db=new DatabaseSync(path);
  try {
    for(const table of ['cf_oauth_grants','cf_oauth_tokens','cf_oauth_pending','cf_oauth_codes',
      'cf_oauth_transfers','web_capabilities']) db.exec(`ALTER TABLE ${table} RENAME TO saved_${table}`);
  } finally {db.close();}
  await control.replaceMetadata(new Uint8Array(await readFile(path)));
  const withoutGrants=await grants();assert.equal(withoutGrants.status,200);
  assert.deepEqual(await withoutGrants.json(),{data:{account_id:id,grants:[]}});
});

test('direct DO setup rejects missing and stale binding versions before consuming setup',async t=>{
  const env=await isolated(t),s=env.s,control=await s.control();
  for(const version of [undefined,'1']) {
    const response=await control.directFetch(`${s.origin}/api/setup`,{
      method:'POST',headers:{origin:s.origin,'content-type':'application/json',
        ...(version===undefined?{}:{'meguri-binding-version':version})},
      body:JSON.stringify({token:s.secret,username:'synthetic',password}),
    });
    assert.equal(response.status,503);
    assert.equal(response.body,JSON.stringify({error:{code:'binding_version'}}));
  }
  const status=await s.fetch('/api/status');assert.equal(status.status,200);
  assert.equal((await status.json()).data.setup_required,true);
  // The current public Worker supplies its own version to the same DO.
  assert.equal((await claim(s)).status,201);
  assert.equal((await new Client(s).login()).status,200);
});

test('an admitted pending full upload cannot publish after revocation, including after restart',async t=>{
  const env=await isolated(t),claimed=await claim(env.s);assert.equal(claimed.status,201);
  const account=(await claimed.json()).data.id;
  const a=new Client(env.s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  const before=await a.call('/sync/download');assert.equal(before.status,200);
  const committedBefore=await committedCollection(env.s,env.dir,account);
  assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
  const payload=compress(await fixture('large')),block=65536;
  assert.ok(payload.length>2*block,'replacement must have complete storage blocks and an unread tail');
  const control=await env.s.control();await control.watchBodies(1);
  assert.equal((await control.counters()).round,true);
  let feed;const body=new ReadableStream({start(c){feed=c;}});
  const pending=env.s.fetch('/sync/upload',{
    method:'POST',headers:{'anki-sync':a.header()},body,duplex:'half',
  });
  try {
    feed.enqueue(payload.subarray(0,block));
    // The DO reads the body only after authentication and private-spool admission.
    await control.bodiesObserved();
    const next='revoked upload replacement password';
    assert.equal((await a.rotate(next)).status,200);
    assert.equal((await control.counters()).round,false);
    feed.enqueue(payload.subarray(block));feed.close();
    assert.equal((await pending).status,403);
    assert.equal((await a.call('/sync/finish')).status,403);
    await env.restart();
    const restored=new Client(env.s);assert.equal((await restored.login(next)).status,200);
    // A legitimate download updates collection counters. Compare the committed
    // bytes and pointer before allowing that second download to mutate them.
    const committedAfter=await committedCollection(env.s,env.dir,account);
    assert.equal(committedAfter.name,committedBefore.name);
    assert.equal(committedAfter.bytes.equals(committedBefore.bytes),true,'committed collection bytes must survive revocation and restart exactly');
    const kept=await restored.call('/sync/download');assert.equal(kept.status,200);
    assert.equal((await inspect(kept.bytes,join(env.dir,'kept.sqlite'),
      'SELECT count(*) AS n FROM foreign_opaque'))[0].n,1n);
  } finally {
    try {feed.error(Error('synthetic pending upload cleanup'));}catch{}
    await Promise.allSettled([pending]);
  }
});
