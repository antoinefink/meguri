// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp,rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import { crc32 } from 'node:zlib';
import { server,claim,Client,fixture,compress,decode,inspect,inspectUncommittedTag,uploadZip } from './client.mjs';

// Parse the central directory and local members, including CRC and exact sizes.
// The server's download ZIP profile uses stored members and no archive comment.
function downloadZip(bytes) {
  const end=bytes.length-22;assert.ok(end>=0);assert.equal(bytes.readUInt32LE(end),0x06054b50);
  assert.equal(bytes.readUInt16LE(end+4),0);assert.equal(bytes.readUInt16LE(end+6),0);
  assert.equal(bytes.readUInt16LE(end+20),0);
  const count=bytes.readUInt16LE(end+10);assert.equal(bytes.readUInt16LE(end+8),count);
  let at=bytes.readUInt32LE(end+16);assert.equal(at+bytes.readUInt32LE(end+12),end);
  const entries=new Map();
  for(let i=0;i<count;i++) {
    assert.ok(at+46<=end);assert.equal(bytes.readUInt32LE(at),0x02014b50);
    assert.equal(bytes.readUInt16LE(at+10),0);
    const size=bytes.readUInt32LE(at+24);assert.equal(bytes.readUInt32LE(at+20),size);
    const n=bytes.readUInt16LE(at+28),extra=bytes.readUInt16LE(at+30),comment=bytes.readUInt16LE(at+32);
    assert.ok(at+46+n+extra+comment<=end);
    const name=bytes.subarray(at+46,at+46+n).toString('utf8'),local=bytes.readUInt32LE(at+42);
    assert.ok(local+30<=bytes.readUInt32LE(end+16));assert.equal(bytes.readUInt32LE(local),0x04034b50);
    assert.equal(bytes.readUInt16LE(local+8),0);assert.equal(bytes.readUInt16LE(local+26),n);
    assert.equal(bytes.subarray(local+30,local+30+n).toString('utf8'),name);
    const begin=local+30+n+bytes.readUInt16LE(local+28);
    assert.ok(begin+size<=bytes.readUInt32LE(end+16));
    const data=bytes.subarray(begin,begin+size);assert.equal(crc32(data),bytes.readUInt32LE(at+16));
    assert.ok(!entries.has(name));entries.set(name,data);at+=46+n+extra+comment;
  }
  assert.equal(at,end);return entries;
}
async function finishPinned(response,reader,first) {
  assert.equal(first.done,false);assert.ok(first.value.length>0);
  const chunks=[Buffer.from(first.value)];let remainder=0;
  for(;;) {const {value,done}=await reader.read();if(done)break;chunks.push(Buffer.from(value));remainder+=value.length;}
  reader.releaseLock();assert.ok(remainder>0,'unread wire bytes must survive replacement');
  const bytes=decode(Buffer.concat(chunks));
  assert.equal(BigInt(bytes.length),BigInt(response.headers.get('anki-original-size')));return bytes;
}
async function session(t,options={}) {
  const dir=await mkdtemp(join(tmpdir(),'meguri-worker-durable-'));let s=await server(join(dir,'state'),undefined,options);
  t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
  assert.equal((await claim(s)).status,201);const a=new Client(s);assert.equal((await a.login()).status,200);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  return {dir,a,get s(){return s;},async restart(){const secret=s.secret;await s.stop();s=await server(join(dir,'state'),secret,options);a.s=s;}};
}
const start='{"minUsn":0,"lnewer":true,"graves":null}';
const tags='{"changes":{"models":[],"decks":[[],[]],"tags":["uncommitted"]}}';
async function delayed(env,path,value='{}') {
  const installation=await env.s.control();await installation.watchBodies(1);
  // An ignored JSON field keeps the body in two parts. The harness observes the
  // first part's read, which follows admission, before the round is replaced.
  // Small routes stay below their 16 KiB limits; others also fill one block.
  const small=['start','chunk','sanityCheck2','finish','abort'].some(m=>path===`/sync/${m}`);
  const padding=createHash('shake256',{outputLength:small?4096:131072}).update('Meguri synthetic delayed body').digest('hex');
  const json=JSON.stringify({...JSON.parse(value),padding}),payload=compress(json),block=small?1024:65536;
  assert.ok(payload.length>block);if(small)assert.ok(json.length<=16384&&payload.length<=16384);
  let feed;const body=new ReadableStream({start(c){feed=c;c.enqueue(payload.subarray(0,block));}});
  const pending=env.s.fetch(path,{method:'POST',headers:{'anki-sync':env.a.header()},body,duplex:'half'});
  await installation.bodiesObserved();
  return async()=>{feed.enqueue(payload.subarray(block));feed.close();return pending;};
}
for(const changed of [false,true]) {
  test(`${changed?'changed':'unchanged'} media upload preserves the retained collection round and durable media`,async t=>{
    const env=await session(t),a=env.a;
    assert.deepEqual((await a.call('/msync/uploadChanges',uploadZip([['held.png','original']]))).json().data,[1,1]);
    assert.equal((await a.call('/sync/start',start)).status,200);
    assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
    const content=changed?'replacement':'original',usn=changed?2:1;
    const media=await a.call('/msync/uploadChanges',uploadZip([['held.png',content]]));
    assert.equal(media.status,200);assert.deepEqual(media.json().data,[1,usn]);
    assert.equal((await a.call('/sync/chunk')).json().done,true);
    assert.equal((await a.call('/sync/applyChunk','{"chunk":{"done":true}}')).status,200);
    assert.equal((await a.call('/sync/sanityCheck2','{"client":[[0,0,0],0,0,0,0,0,0,0]}')).json().status,'ok');
    assert.equal((await a.call('/sync/finish')).status,200);
    await env.restart();
    const full=await a.call('/sync/download');assert.equal(full.status,200);
    assert.equal(await inspectUncommittedTag(full.bytes,join(env.dir,'media-round.sqlite')),1n);
    const files=await a.call('/msync/downloadFiles','{"files":["held.png"]}');assert.equal(files.status,200);
    const entries=downloadZip(files.bytes);
    assert.deepEqual(JSON.parse(entries.get('_meta').toString()),{'0':'held.png'});
    assert.equal(entries.get('0').toString(),content);
    assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).json().media_usn,usn);
  });
}
for(const [method,value] of [
  ['abort','{}'],['applyGraves','{"chunk":{"cards":[],"notes":[],"decks":[]}}'],
  ['applyChanges',tags],['chunk','{}'],['applyChunk','{"chunk":{"done":true}}'],
  ['sanityCheck2','{"client":[[0,0,0],0,0,0,0,0,0,0]}'],['finish','{}'],
]) {
  test(`delayed ${method} cannot enter a replacement round with the same owner and key`,async t=>{
    const env=await session(t,{harness:true}),a=env.a;
    assert.equal((await a.call('/sync/start',start)).status,200);
    const release=await delayed(env,`/sync/${method}`,value);
    assert.equal((await a.call('/sync/start',start)).status,200);
    const stale=await release();assert.equal(stale.status,409);assert.equal(await stale.text(),'invalid_session');
    assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
    assert.equal((await a.call('/sync/abort')).status,200);
  });
}
test('a delayed same-key start can establish a round after its predecessor is aborted',async t=>{
  const env=await session(t,{harness:true}),a=env.a;
  assert.equal((await a.call('/sync/start',start)).status,200);
  const release=await delayed(env,'/sync/start',start);
  assert.equal((await a.call('/sync/abort')).status,200);
  const replacement=await release();assert.equal(replacement.status,200);await replacement.arrayBuffer();
  assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
  assert.equal((await a.call('/sync/abort')).status,200);
});
test('a delayed abort after revocation retains the Rust authority error',async t=>{
  const env=await session(t,{harness:true}),a=env.a;
  assert.equal((await a.call('/sync/start',start)).status,200);
  const release=await delayed(env,'/sync/abort');
  assert.equal((await a.rotate()).status,200);
  const revoked=await release();assert.equal(revoked.status,403);assert.equal(await revoked.text(),'authentication_failed');
});
test('wrong owner cannot abort, phase faults retire only the owner, and restart loses uncommitted rounds',async t=>{
  const env=await session(t),a=env.a,b=new Client(env.s,a.key,'different-session');
  assert.equal((await a.call('/sync/start',start)).status,200);
  assert.equal((await b.call('/sync/abort')).status,409);
  assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
  await env.restart();assert.equal((await a.call('/sync/finish')).status,409);
  let download=await a.call('/sync/download');assert.equal(await inspectUncommittedTag(download.bytes,join(env.dir,'rollback.sqlite')),0n);
  assert.equal((await a.call('/sync/start',start)).status,200);
  assert.equal((await a.call('/sync/finish')).status,409);assert.equal((await a.call('/sync/abort')).status,409);
});
test('interrupted replacement, corrupt stream and cancelled upload keep committed bytes',async t=>{
  const env=await session(t),a=env.a;
  const data=compress(await fixture('large'));let sent=false;
  const broken=new ReadableStream({pull(c){if(!sent){sent=true;c.enqueue(data.subarray(0,Math.floor(data.length/2)));}else c.error(Error('synthetic transport interruption'));}});
  const response=await env.s.fetch('/sync/upload',{method:'POST',headers:{'anki-sync':a.header()},body:broken,duplex:'half'}).then(r=>r,e=>{assert.ok(e instanceof Error);return null;});
  if(response)assert.notEqual(response.status,200);
  assert.notEqual((await a.raw('/sync/upload',data.subarray(0,data.length-1),{},false)).status,200);
  await env.restart();const full=await a.call('/sync/download');assert.equal(full.status,200);
  assert.equal((await inspect(full.bytes,join(env.dir,'kept.sqlite'),'SELECT count(*) AS n FROM foreign_opaque'))[0].n,1n);
});
test('pinned full and media downloads remain stable while replacement publishes',async t=>{
  const env=await session(t),a=env.a;
  assert.equal((await a.call('/sync/upload',await fixture('large'))).status,200);
  const held=createHash('shake256',{outputLength:300000}).update('Meguri synthetic pinned media').digest();
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['held.png',held]]))).status,200);
  const full=await a.raw('/sync/download');assert.equal(full.status,200);
  const fullReader=full.body.getReader(),fullFirst=await fullReader.read();assert.equal(fullFirst.done,false);
  const media=await a.raw('/msync/downloadFiles','{"files":["held.png"]}');assert.equal(media.status,200);
  const mediaReader=media.body.getReader(),mediaFirst=await mediaReader.read();assert.equal(mediaFirst.done,false);
  assert.equal((await a.call('/sync/upload',await fixture())).status,200);
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['held.png','replacement']]))).status,200);
  const snapshot=await finishPinned(full,fullReader,fullFirst);
  assert.equal(snapshot.length,(await fixture('large')).length);
  assert.equal((await inspect(snapshot,join(env.dir,'pinned.sqlite'),'SELECT count(*) AS n FROM foreign_opaque'))[0].n,97n);
  const oldMedia=downloadZip(await finishPinned(media,mediaReader,mediaFirst));
  assert.deepEqual([...oldMedia.keys()].sort(),['0','_meta']);
  assert.deepEqual(JSON.parse(oldMedia.get('_meta').toString()),{'0':'held.png'});
  assert.equal(oldMedia.get('0').length,300000);assert.deepEqual(oldMedia.get('0'),held);
});
test('revocation while a body is pending prevents publication and invalidates the open round',async t=>{
  const env=await session(t),a=env.a;
  assert.equal((await a.call('/sync/start',start)).status,200);
  let feed;const body=new ReadableStream({start(c){feed=c;}});
  const pending=env.s.fetch('/sync/upload',{method:'POST',headers:{'anki-sync':a.header()},body,duplex:'half'});
  // Feed enough bytes to prove stream admission before the separate rotation.
  const payload=compress(await fixture('large'));feed.enqueue(payload.subarray(0,1));
  const rotated=await a.rotate();assert.equal(rotated.status,200);
  feed.enqueue(payload.subarray(1));feed.close();assert.equal((await pending).status,403);
  assert.equal((await a.call('/sync/finish')).status,403);
});
test('limits reject first excess bytes and a retry remains usable',async t=>{
  const env=await session(t),a=env.a;
  const json=JSON.stringify({v:11,cv:'x'.repeat(2*1024*1024)});
  assert.equal((await a.call('/sync/meta',json)).status,413);
  assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
  // Small management bodies have a separately checked streaming bound.
  assert.equal((await a.browser('/api/password','x'.repeat(16385))).status,413);
  const changes=await a.call('/msync/mediaChanges','{"lastUsn":-1}');assert.equal(changes.status,400);
});
test('lost finish response cannot undo a durable commit after eviction',async t=>{
  const env=await session(t),a=env.a;
  assert.equal((await a.call('/sync/start',start)).status,200);
  assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
  assert.equal((await a.call('/sync/chunk')).json().done,true);
  assert.equal((await a.call('/sync/applyChunk','{"chunk":{"done":true}}')).status,200);
  assert.equal((await a.call('/sync/sanityCheck2','{"client":[[0,0,0],0,0,0,0,0,0,0]}')).json().status,'ok');
  const reply=await a.raw('/sync/finish');assert.equal(reply.status,200);await reply.body.cancel();
  await env.restart();assert.equal((await a.call('/sync/finish')).status,409);
  const full=await a.call('/sync/download');
  assert.equal(await inspectUncommittedTag(full.bytes,join(env.dir,'committed.sqlite')),1n);
});
test('idle expiry uses the real workerd clock and never resurrects a session', {timeout:140000},async t=>{
  const env=await session(t),a=env.a;
  assert.equal((await a.call('/sync/start',start)).status,200);
  assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
  // Deliberate real wait: no production clock override or expiry test endpoint.
  await new Promise(resolve=>setTimeout(resolve,121000));
  assert.equal((await a.call('/sync/chunk')).status,409);
  assert.equal((await a.call('/sync/start',start)).status,200);assert.equal((await a.call('/sync/abort')).status,200);
});
test('repeated abandoned spools release admission and ZIP entry budgets fail closed',async t=>{
  const env=await session(t),a=env.a;
  const namespace=await env.s.mf.getDurableObjectNamespace('MEGURI'),installation=namespace.getByName('installation');
  for(let i=0;i<10;i++) {
    // Both paths await the actual workerd request, cancellation and finally.
    // A client dispatch rejection alone does not establish server completion.
    const failed=await installation.abandonUpload(a.header(),false);
    assert.equal(failed.status,503);assert.equal(failed.inflight,0);assert.equal(failed.stages,0);
    const aborted=await installation.abandonUpload(a.header(),true);
    assert.equal(aborted.status,400);assert.equal(aborted.cancelled,true);
    assert.equal(aborted.inflight,0);assert.equal(aborted.stages,0);
  }
  assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['too-large',Buffer.alloc(8*1024*1024+1,19)]]))).status,413);
  assert.equal((await a.call('/msync/mediaSanity','{"local":0}')).json().data,'OK');
});
test('concurrent finish commits once and a failed sanity check rolls back',async t=>{
  const env=await session(t),a=env.a;
  async function prepare() {
    assert.equal((await a.call('/sync/start',start)).status,200);assert.equal((await a.call('/sync/applyChanges',tags)).status,200);
    assert.equal((await a.call('/sync/chunk')).status,200);assert.equal((await a.call('/sync/applyChunk','{"chunk":{"done":true}}')).status,200);
  }
  await prepare();assert.equal((await a.call('/sync/sanityCheck2','{"client":[[0,0,0],0,0,1,0,0,0,0]}')).json().status,'bad');
  assert.equal((await a.call('/sync/finish')).status,409);
  await prepare();assert.equal((await a.call('/sync/sanityCheck2','{"client":[[0,0,0],0,0,0,0,0,0,0]}')).json().status,'ok');
  const finishes=await Promise.all([a.call('/sync/finish'),a.call('/sync/finish')]);assert.deepEqual(finishes.map(x=>x.status).sort(),[200,409]);
  const full=await a.call('/sync/download');assert.equal((await inspect(full.bytes,join(env.dir,'once.sqlite'),'SELECT usn FROM col'))[0].usn,2n);
});
test('wire staging stops at the compressed byte budget',async t=>{
  const env=await session(t),a=env.a;let sent=0;const limit=32*1024*1024;
  const body=new ReadableStream({pull(c){const n=Math.min(65536,limit+1-sent);if(n){c.enqueue(new Uint8Array(n));sent+=n;}else c.close();}});
  const r=await env.s.fetch('/sync/upload',{method:'POST',headers:{'anki-sync':a.header()},body,duplex:'half'});
  assert.equal(r.status,413);assert.equal((await a.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,200);
});
