// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp,rm } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { server,claim,Client,password,setup,fixture } from './client.mjs';
test('durable bootstrap consumes setup; hostkeys and password rotation survive a real restart', async t => {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-authority-'));let s=await server(join(dir,'state'));
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  const wrong=await s.fetch('/api/setup',{method:'POST',headers:{origin:s.origin,'content-type':'application/json'},body:JSON.stringify({token:setup(),username:'synthetic',password})});assert.equal(wrong.status,403);
  assert.equal((await claim(s)).status,201);assert.equal((await claim(s)).status,403);
  const a=new Client(s);assert.equal((await a.login('incorrect synthetic password')).status,401);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  const secret=s.secret,key=a.key;await s.stop();s=await server(join(dir,'state'),secret);
  const restored=new Client(s,key);assert.equal((await restored.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
  // The permanent consumed marker also survives rotation of the deployment secret.
  assert.equal((await claim(s)).status,403);
  const rotation=await restored.rotate('new synthetic password');
  assert.equal(rotation.status,200);assert.equal((await restored.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,403);
  await s.stop();s=await server(join(dir,'state'),setup());
  assert.equal((await claim(s)).status,403);assert.equal((await new Client(s,key).call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,403);
});
test('hostKey directly rejects the previous password and accepts the rotated password after restart', async t => {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-hostkey-rotation-'));let s=await server(join(dir,'state'));
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  assert.equal((await claim(s)).status,201);
  const a=new Client(s);assert.equal((await a.login()).status,200);
  const next='new synthetic password';assert.equal((await a.rotate(next)).status,200);
  const secret=s.secret;await s.stop();s=await server(join(dir,'state'),secret);
  const native=new Client(s);
  assert.equal((await native.call('/sync/hostKey',JSON.stringify({u:'synthetic',p:password}))).status,403);
  assert.equal((await native.call('/sync/hostKey',JSON.stringify({u:'synthetic',p:next}))).status,200);
});
test('parallel first-owner claims publish exactly one account', async t => {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-claims-'));const s=await server(join(dir,'state'));
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  const replies=await Promise.all([claim(s),claim(s)]);assert.deepEqual(replies.map(r=>r.status).sort(),[201,403]);
  const a=new Client(s);assert.equal((await a.login()).status,200);
});
test('global password admission is durable, bounded and independent of forwarded headers', async t => {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-admission-'));let s=await server(join(dir,'state'));
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  for(let i=0;i<20;i++) {
    const r=await s.fetch('/api/setup',{method:'POST',headers:{origin:s.origin,'content-type':'application/json','x-forwarded-for':`192.0.2.${i+1}`},body:JSON.stringify({token:setup(),username:'synthetic',password})});assert.equal(r.status,403);
  }
  const secret=s.secret;await s.stop();s=await server(join(dir,'state'),secret);
  const blocked=await claim(s);assert.equal(blocked.status,429);assert.equal(blocked.headers.get('retry-after'),'300');
});
