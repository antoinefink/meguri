// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { server, claim, Client, fixture, inspect, inspectUncommittedTag, uploadZip, decode } from './client.mjs';
const emptyChanges = '{"changes":{"models":[],"decks":[[],[]],"tags":["synthetic-tag"]}}';
const counts = '{"client":[[0,0,0],0,0,1,0,0,0,0]}';
async function open(t) {
  const dir = await mkdtemp(join(tmpdir(), 'meguri-worker-routes-')); const s = await server(join(dir, 'state'));
  t.after(async () => { await s.stop(); await rm(dir, { recursive: true, force: true }); });
  assert.equal((await claim(s)).status,201); const a = new Client(s), b = new Client(s);
  assert.equal((await a.login()).status,200); assert.equal((await b.login()).status,200);return { dir,s,a,b };
}
test('all native routes: two synthetic clients, exact i64, opaque SQLite and media', async t => {
  const { dir,s,a,b } = await open(t);
  const upload = await a.call('/sync/upload', await fixture());assert.equal(upload.status,200);assert.equal(upload.bytes.toString(),'OK');
  const meta = await b.call('/sync/meta','{"v":11,"cv":"synthetic"}');assert.equal(meta.status,200);assert.equal(meta.json().scm,1800000000000);
  assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
  assert.equal((await a.call('/sync/applyGraves','{"chunk":{"cards":[],"notes":[],"decks":[]}}')).bytes.toString(),'null');
  assert.equal((await a.call('/sync/applyChanges',emptyChanges)).status,200);
  assert.equal((await a.call('/sync/chunk')).json().done,true);
  const addition = '{"chunk":{"done":true,"revlog":[[9223372036854775807,9223372036854775806,0,3,1,0,2500,100,1]],"cards":[],"notes":[]}}';
  assert.equal((await a.call('/sync/applyChunk',addition)).status,200);
  assert.equal((await a.call('/sync/sanityCheck2',counts)).json().status,'ok');
  assert.equal((await a.call('/sync/finish')).status,200);
  assert.equal((await a.call('/sync/finish')).status,409);
  assert.equal((await b.call('/sync/start','{"minUsn":0,"lnewer":false,"graves":null}')).status,200);
  const changes = await b.call('/sync/applyChanges',emptyChanges);assert.match(changes.bytes.toString(),/9223372036854775807/);
  const outgoing = await b.call('/sync/chunk');assert.match(outgoing.bytes.toString(),/\[9223372036854775807,9223372036854775806,/);
  assert.equal((await b.call('/sync/applyChunk','{"chunk":{"done":true}}')).status,200);
  assert.equal((await b.call('/sync/sanityCheck2',counts)).json().status,'ok');assert.equal((await b.call('/sync/finish')).status,200);
  assert.equal((await a.call('/sync/start','{"minUsn":0,"lnewer":true,"graves":null}')).status,200);
  assert.equal((await a.call('/sync/abort')).bytes.toString(),'null');
  assert.equal((await b.call('/msync/begin','{"v":"synthetic"}')).json().data.usn,0);
  const media = uploadZip([['synthetic.png',Buffer.from([0,1,2,254,255])],['sound.mp3','synthetic sound']]);
  const mediaUpload = await a.call('/msync/uploadChanges',media);assert.deepEqual(mediaUpload.json().data,[2,2]);
  const mediaChanges = await b.call('/msync/mediaChanges','{"lastUsn":0}');assert.equal(mediaChanges.json().data.length,2);
  const files = await b.call('/msync/downloadFiles','{"files":["synthetic.png","sound.mp3"]}');assert.equal(files.status,200);assert.equal(files.bytes.readUInt32LE(0),0x04034b50);assert.ok(files.bytes.includes(Buffer.from([0,1,2,254,255])));
  assert.equal((await b.call('/msync/mediaSanity','{"local":2}')).json().data,'OK');
  const full = await b.call('/sync/download');assert.equal(full.status,200);
  const rows = await inspect(full.bytes,join(dir,'received.sqlite'),'SELECT id,hex(payload) AS bytes,exact FROM foreign_opaque');
  assert.equal(rows[0].id,9223372036854775807n);assert.equal(rows[0].bytes,'0001FEFF');assert.match(rows[0].exact,/-9223372036854775808/);
  // Reopen on another device and replace collection without deleting attachments.
  assert.equal((await a.call('/sync/upload',full.bytes)).status,200);
  assert.equal((await a.call('/msync/mediaSanity','{"local":2}')).json().data,'OK');
  assert.equal((await a.call('/msync/uploadChanges',uploadZip([['synthetic.png',null]]))).status,200);
  const deleted = (await b.call('/msync/mediaChanges','{"lastUsn":2}')).json().data;assert.equal(deleted[0][0],'synthetic.png');assert.equal(deleted[0][2],'');
  assert.equal((await b.call('/msync/downloadFiles','{"files":["synthetic.png"]}')).status,409);
  assert.equal((await b.call('/msync/mediaSanity','{"local":1}')).json().data,'OK');
  const health = await s.fetch('/health');assert.equal(health.status,200);assert.equal(health.headers.get('cache-control'),'no-store');
});
test('Meguri review-send after upload/download/reopen accepts analyzed native and renamed indexes', async t => {
  const { dir,a,b } = await open(t);
  for (const variant of ['review-analyzed','review-renamed','review-hostile-stats']) {
    assert.equal((await a.call('/sync/upload',await fixture(variant))).status,200,variant);
    const before=await b.call('/sync/download');assert.equal(before.status,200);
    assert.equal((await inspect(before.bytes,join(dir,`${variant}-before.sqlite`),'SELECT count(*) AS n FROM sqlite_stat1'))[0].n>0n,true);
    // Reopen the downloaded collection as the real provider's full-transfer
    // setup does before a review is sent through a normal round.
    assert.equal((await a.call('/sync/upload',before.bytes)).status,200);
    const meta=await a.call('/sync/meta','{"v":11,"cv":"synthetic"}');assert.equal(meta.status,200);
    const usn=meta.json().usn;
    assert.equal((await a.call('/sync/start',JSON.stringify({minUsn:usn,lnewer:true,graves:null}))).status,200);
    assert.equal((await a.call('/sync/applyGraves','{"chunk":{"cards":[],"notes":[],"decks":[]}}')).status,200);
    // Meguri sends conf/crt together when newer, and omits both otherwise.
    const changes=await a.call('/sync/applyChanges','{"changes":{"models":[],"decks":[[],[]],"tags":[],"conf":{"reviewExact":9223372036854775807},"crt":1800000000}}');
    assert.equal(changes.status,200,`${variant}: ${changes.error}`);
    assert.equal(Object.hasOwn(changes.json(),'conf'),false);
    const outgoing=await a.call('/sync/chunk');assert.equal(outgoing.status,200);
    assert.deepEqual(outgoing.json(),{done:true,revlog:[],notes:[],cards:[]});
    const review=JSON.stringify({chunk:{done:true,revlog:[[1800000001000,200,usn,3,2,1,2500,100,1]],
      cards:[[200,100,1,0,1800000001,usn,2,2,2,2,2500,2,0,0,0,0,0,'{}']],notes:[]}});
    assert.equal((await a.call('/sync/applyChunk',review)).status,200);
    const cardCount=variant==='review-hostile-stats'?4097:1;
    assert.equal((await a.call('/sync/sanityCheck2',JSON.stringify({client:[[0,0,0],cardCount,1,2,0,1,0,0]}))).json().status,'ok');
    assert.equal((await a.call('/sync/finish')).status,200);
    const after=await b.call('/sync/download');assert.equal(after.status,200);
    const cards=await inspect(after.bytes,join(dir,`${variant}-after.sqlite`),'SELECT id,usn,reps,ivl FROM cards WHERE id=200');
    assert.deepEqual(cards.map(r=>[r.id,r.usn,r.reps,r.ivl]),[[200n,BigInt(usn),2n,2n]]);
    const logs=await inspect(after.bytes,join(dir,`${variant}-logs.sqlite`),'SELECT id FROM revlog ORDER BY id');
    assert.deepEqual(logs.map(r=>r.id),[1800000000000n,1800000001000n]);
    const config=await inspect(after.bytes,join(dir,`${variant}-config.sqlite`),"SELECT hex(val) AS bytes FROM config WHERE key='reviewExact'");
    assert.equal(config[0].bytes,Buffer.from('9223372036854775807').toString('hex').toUpperCase());
    // The second peer receives exactly the committed review/card delta.
    assert.equal((await b.call('/sync/start',JSON.stringify({minUsn:usn,lnewer:false,graves:null}))).status,200);
    const received=await b.call('/sync/applyChanges','{"changes":{"models":[],"decks":[[],[]],"tags":[]}}');
    assert.equal(received.status,200);assert.match(received.bytes.toString(),/"reviewExact":9223372036854775807/);
    const delta=await b.call('/sync/chunk');assert.equal(delta.status,200);
    assert.deepEqual(delta.json().revlog.map(r=>r[0]),[1800000001000]);
    assert.deepEqual(delta.json().cards.map(r=>[r[0],r[11]]),[[200,2]]);
    assert.deepEqual(delta.json().notes,[]);assert.equal(delta.json().done,true);
    assert.equal((await b.call('/sync/abort')).status,200);
  }
});
test('normal snapshots still reject missing and structurally unsuitable USN indexes', async t => {
  const { dir,a } = await open(t);
  for (const variant of ['review-missing-notes','review-missing-cards','review-missing-revlog','review-unsuitable']) {
    assert.equal((await a.call('/sync/upload',await fixture(variant))).status,200,variant);
    assert.equal((await a.call('/sync/start','{"minUsn":1,"lnewer":true,"graves":null}')).status,200);
    const changes=await a.call('/sync/applyChanges','{"changes":{"models":[],"decks":[[],[]],"tags":["uncommitted"]}}');
    assert.equal(changes.status,400,variant);assert.equal(changes.error,'unsupported_normal_case');
    assert.equal((await a.call('/sync/abort')).status,409);
    const download=await a.call('/sync/download');assert.equal(download.status,200);
    assert.equal(await inspectUncommittedTag(download.bytes,join(dir,`${variant}.sqlite`)),0n);
  }
});
test('native route framing, duplicate headers, exact types and plain errors', async t => {
  const { s,a } = await open(t);
  for (const path of ['/sync/noSuchMethod','/msync/noSuchMethod','/sync/meta/']) assert.equal((await a.call(path)).status,404);
  const get = await s.fetch('/sync/meta');assert.equal(get.status,405);assert.equal(get.headers.get('allow'),'POST');
  for (const header of ['{}','{"v":11,"v":11,"k":"","c":"","s":""}',a.header({v:10}),'{"v":11,"k":"x","c":"é","s":"s"}']) {
    const r = await a.raw('/sync/meta','{}',{'anki-sync':header});assert.equal(r.status,400);assert.equal(r.headers.get('anki-original-size'),null);assert.equal(r.headers.get('content-encoding'),null);await r.arrayBuffer();
  }
  assert.equal((await s.fetch('/sync/meta',{method:'POST',headers:{cookie:'hostkey=synthetic'},body:'x'})).status,400);
  assert.equal((await a.raw('/sync/meta','{}',{'content-encoding':'gzip'})).status,400);
  assert.equal((await a.call('/sync/meta?x=1')).status,400);
  assert.equal((await a.raw('/sync/meta',Buffer.from('not zstd'),{},false)).status,400);
  assert.equal((await a.call('/sync/meta','{"v":11,"v":11,"cv":"synthetic"}')).status,400);
  const wrong = new Client(s,'x'.repeat(43));assert.equal((await wrong.call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,403);
});
test('meta rejects version, gzip and query framing with an otherwise valid request', async t => {
  const { a } = await open(t);
  const body = '{"v":11,"cv":"synthetic"}';
  assert.equal((await a.call('/sync/meta',body)).status,200);
  const version = await a.raw('/sync/meta',body,{'anki-sync':a.header({v:10})});
  assert.equal(version.status,400);await version.arrayBuffer();
  const gzip = await a.raw('/sync/meta',body,{'content-encoding':'gzip'});
  assert.equal(gzip.status,400);await gzip.arrayBuffer();
  assert.equal((await a.call('/sync/meta?x=1',body)).status,400);
});
test('hardened upload validation preserves last committed generation and uploaded programs stay inert', async t => {
  const { dir,a,b } = await open(t);
  assert.equal((await a.call('/sync/upload',await fixture('programs'))).status,200);
  for (const input of [await fixture('expression'),await fixture('generated'),Buffer.from('not SQLite')]) assert.equal((await a.call('/sync/upload',input)).status,400);
  const download = await b.call('/sync/download');assert.equal(download.status,200);
  assert.deepEqual(await inspect(download.bytes,join(dir,'programs.sqlite'),'SELECT * FROM trigger_receipts'),[]);
  assert.equal((await inspect(download.bytes,join(dir,'programs2.sqlite'),"SELECT count(*) AS n FROM sqlite_schema WHERE name='untrusted_stamp'"))[0].n,1n);
});
test('media CRC, alias, path, unsupported archive and decompression failures preserve cursor', async t => {
  const { a } = await open(t);
  const valid = uploadZip([['safe.png','synthetic media']]);
  assert.equal((await a.call('/msync/uploadChanges',valid)).status,200);
  const badCrc = Buffer.from(valid);badCrc[31]^=1;
  const truncated = valid.subarray(0,valid.length-1);
  for (const zip of [badCrc,truncated,uploadZip([['../escape','bytes']]),uploadZip([['safe.png','one'],['safe.png','two']]),uploadZip([['safe.png','one'],['safe.png',null]]),Buffer.alloc(64)]) assert.equal((await a.call('/msync/uploadChanges',zip)).status,400);
  const compressed = Buffer.from(await (await a.raw('/msync/begin','{"v":"synthetic"}')).arrayBuffer());assert.equal(decode(compressed).includes('"usn":1'),true);
  assert.equal((await a.call('/msync/uploadChanges',valid)).json().data[1],1,'identical media must not advance USN');
  assert.equal((await a.call('/msync/mediaSanity','{"local":1}')).json().data,'OK');
});
