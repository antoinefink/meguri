// SPDX-License-Identifier: MIT
// Synthetic schema-18 fixture authored from Meguri's shared schema.sql and
// specs/model/protobuf-records P6. It includes an opaque table and exact i64.
import assert from 'node:assert/strict';
import { inflateSync, zstdDecompressSync } from 'node:zlib';
const fixture = () => inflateSync(Buffer.from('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', 'base64'));

// A protocol zstd frame with raw blocks; no native encoder or extra dependency.
function frame(input) {
  const bytes = Buffer.isBuffer(input) ? input : Buffer.from(input);
  const header = Buffer.alloc(9);
  header.set([0x28, 0xb5, 0x2f, 0xfd, 0xa0]);
  header.writeUInt32LE(bytes.length, 5);
  const blocks = [];
  for (let at = 0; at < bytes.length || at === 0; at += 65536) {
    const chunk = bytes.subarray(at, at + 65536);
    const n = (chunk.length << 3) | (at + chunk.length >= bytes.length ? 1 : 0);
    blocks.push(Buffer.from([n & 255, (n >>> 8) & 255, (n >>> 16) & 255]), chunk);
  }
  return Buffer.concat([header, ...blocks]);
}
function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function zip(entries) {
  let offset = 0;
  const local = [], directory = [];
  for (const [label, raw] of entries) {
    const name = Buffer.from(label), bytes = Buffer.from(raw), crc = crc32(bytes);
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50); head.writeUInt16LE(20, 4);
    head.writeUInt32LE(crc, 14); head.writeUInt32LE(bytes.length, 18);
    head.writeUInt32LE(bytes.length, 22); head.writeUInt16LE(name.length, 26);
    local.push(head, name, bytes);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6);
    central.writeUInt32LE(crc, 16); central.writeUInt32LE(bytes.length, 20);
    central.writeUInt32LE(bytes.length, 24); central.writeUInt16LE(name.length, 28);
    central.writeUInt32LE(offset, 42); directory.push(central, name);
    offset += head.length + name.length + bytes.length;
  }
  const body = Buffer.concat(local), index = Buffer.concat(directory), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50); end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10); end.writeUInt32LE(index.length, 12); end.writeUInt32LE(body.length, 16);
  return Buffer.concat([body, index, end]);
}

// Node 24+: native zstd decoding is needed for U1's real protocol responses.
// Run once against a fresh installation; no test-only public endpoints.
export async function testSurface(fetchOrigin, secret) {
  const password = 'Generated-data-29!pass';
  const origin = 'https://worker.test';
  async function publicPost(path, value) {
    return fetchOrigin(path, { method: 'POST', headers: { origin, 'content-type': 'application/json' }, body: JSON.stringify(value) });
  }
  assert.equal((await fetchOrigin('/api/me/backups')).status, 401);
  let r = await publicPost('/api/setup', { token: secret, username: 'data-owner', password });
  assert.equal(r.status, 201);
  r = await publicPost('/api/login', { username: 'data-owner', password });
  assert.equal(r.status, 200);
  const cookie = r.headers.get('set-cookie')?.split(';')[0];
  assert.ok(cookie);
  const me = await fetchOrigin('/api/me', { headers: { cookie } });
  assert.equal(me.status, 200);
  const account = (await me.json()).data.id;
  const headers = { cookie, origin, 'content-type': 'application/json', 'x-meguri-expected-account': account };
  async function get(path, extra = {}) {
    return fetchOrigin(path, { headers: { cookie, 'x-meguri-expected-account': account, ...extra } });
  }
  async function post(path, value, extra = {}) {
    return fetchOrigin(path, { method: 'POST', headers: { ...headers, ...extra }, body: typeof value === 'string' ? value : JSON.stringify(value) });
  }
  async function data(response, status = 200) {
    assert.equal(response.status, status);
    assert.match(response.headers.get('cache-control') ?? '', /no-store/);
    return (await response.json()).data;
  }
  const foreign = Buffer.alloc(32, 7).toString('base64url');
  assert.equal((await get('/api/me/backups', { 'x-meguri-expected-account': foreign })).status, 409);
  assert.equal((await get('/api/me/backups', { 'x-meguri-expected-account': 'bad' })).status, 400);
  assert.equal((await get('/api/me/backups?q=x')).status, 400);
  assert.equal((await post('/api/me/backups/unknown/restore', {})).status, 404);
  assert.equal((await post('/api/me/backups/unknown/restore', { extra: 1 })).status, 400);
  assert.equal((await post('/api/me/backups/unknown/restore', {}, { origin: 'https://foreign.invalid' })).status, 403);
  assert.equal((await post('/api/me/browse/page', '{}', { 'x-meguri-expected-account': 'bad' })).status, 400);
  assert.equal((await post('/api/me/browse/page', '{"limit":1,"limit":2}')).status, 400);
  assert.equal((await post('/api/me/browse/page', { unexpected: true })).status, 400);

  // U1's before-publication hook must save the original committed blank file.
  async function native(path, value, key = '') {
    const bytes = Buffer.isBuffer(value) ? value : Buffer.from(JSON.stringify(value));
    const response = await fetchOrigin(path, { method: 'POST', headers: {
      'anki-sync': JSON.stringify({ v: 11, k: key, c: 'generated-data-surface', s: '' }),
      'content-type': 'application/octet-stream',
    }, body: frame(bytes) });
    assert.equal(response.status, 200);
    const decoded = zstdDecompressSync(Buffer.from(await response.arrayBuffer()));
    assert.equal(Number(response.headers.get('anki-original-size')), decoded.length);
    return decoded;
  }
  const key = JSON.parse((await native('/sync/hostKey', { u: 'data-owner', p: password })).toString()).key;
  assert.equal((await native('/sync/upload', fixture(), key)).toString(), 'OK');
  await native('/msync/uploadChanges', zip([
    ['0', 'generated attachment'], ['_meta', JSON.stringify([['generated.txt', '0']])],
  ]), key);
  const firstHistory = await data(await get('/api/me/backups'));
  assert.equal(firstHistory.account_id, account);
  assert.ok(firstHistory.backups.length >= 1, 'U1 snapshot policy hook is required');
  const daily = firstHistory.backups.find(p => p.kind === 'daily');
  assert.ok(daily);
  const catalog = await data(await post('/api/me/browse/catalog', {}));
  assert.equal(catalog.account_id, account);
  assert.equal(catalog.decks[0].deck_id, '1');
  const created = await data(await post('/api/me/browse/create', {
    generation: catalog.generation, deck_id: '1', note_type_id: '10',
    fields: { Front: 'Generated café', Back: '[sound:generated.txt]' }, tags: ['generated'],
  }));
  const page = await data(await post('/api/me/browse/page', { query: 'CAFÉ', limit: 1 }));
  assert.equal(page.cards.length, 1);
  assert.equal(page.cards[0].note_id, created.note_id);
  const detail = await data(await post('/api/me/browse/detail', { card_id: page.cards[0].card_id }));
  assert.equal(detail.note.fields.Front, 'Generated café');
  assert.equal(detail.card.state, 'new'); assert.equal(detail.lapses, 0); assert.ok(detail.card_revision);
  const suspendInput = { card_id: detail.card.card_id, revision: detail.card_revision, suspended: true };
  const wrongMethod = await get('/api/me/browse/suspend');
  assert.equal(wrongMethod.status, 405); assert.equal(wrongMethod.headers.get('allow'), 'POST');
  assert.equal((await fetchOrigin('/api/me/browse/suspend', { method: 'POST', headers: { cookie, origin, 'content-type': 'application/json' }, body: JSON.stringify(suspendInput) })).status, 400);
  assert.equal((await post('/api/me/browse/suspend', suspendInput, { 'x-meguri-expected-account': '' })).status, 400);
  assert.equal((await post('/api/me/browse/suspend', suspendInput, { cookie: '' })).status, 401);
  assert.equal((await post('/api/me/browse/suspend?extra=1', suspendInput)).status, 400);
  assert.equal((await post('/api/me/browse/suspend', suspendInput, { 'content-type': 'text/plain' })).status, 415);
  assert.equal((await post('/api/me/browse/suspend', { ...suspendInput, suspended: 'true' })).status, 400);
  assert.equal((await post('/api/me/browse/suspend', { ...suspendInput, extra: true })).status, 400);
  assert.equal((await post('/api/me/browse/suspend', { card_id: detail.card.card_id, revision: detail.card_revision, suspended: true }, { origin: 'https://foreign.invalid' })).status, 403);
  assert.equal((await post('/api/me/browse/suspend', { card_id: detail.card.card_id, revision: detail.card_revision, suspended: true }, { 'x-meguri-expected-account': foreign })).status, 409);
  assert.equal((await post('/api/me/browse/suspend', '{"card_id":"1","revision":"r","suspended":true,"suspended":false}')).status, 400);
  const boundedSuspend = JSON.stringify(suspendInput).padEnd(256 * 1024, ' ');
  const tooLarge = await post('/api/me/browse/suspend', boundedSuspend + ' ');
  assert.equal(tooLarge.status, 413); assert.equal((await tooLarge.json()).error.code, 'request_too_large');
  const suspended = await data(await post('/api/me/browse/suspend', boundedSuspend));
  assert.equal(suspended.account_id, account); assert.equal(suspended.card_id, detail.card.card_id); assert.equal(suspended.state, 'suspended');
  const statePage = await data(await post('/api/me/browse/page', { deck_id: '1', state: 'suspended', query: 'CAFÉ', field: 'Front' }));
  assert.equal(statePage.cards.length, 1); assert.equal(statePage.cards[0].card_id, detail.card.card_id); assert.equal(statePage.cards[0].state, 'suspended');
  const studyPage = await data(await post('/api/me/browse/page', { study_deck_id: '1', state: 'suspended', query: 'CAFÉ', field: 'Front' }));
  assert.deepEqual(studyPage.cards, statePage.cards); assert.equal(studyPage.account_id, account);
  assert.equal((await data(await post('/api/me/browse/page', { state: 'new', query: 'CAFÉ' }))).cards.length, 0);
  assert.equal((await post('/api/me/browse/page', { state: 'flagged' })).status, 400);
  assert.equal((await post('/api/me/browse/suspend', { card_id: detail.card.card_id, revision: detail.card_revision, suspended: false })).status, 409);
  const suspendedDetail = await data(await post('/api/me/browse/detail', { card_id: detail.card.card_id }));
  assert.deepEqual(suspendedDetail.note, detail.note); assert.equal(suspendedDetail.card.state, 'suspended');
  const restoredCard = await data(await post('/api/me/browse/suspend', { card_id: detail.card.card_id, revision: suspendedDetail.card_revision, suspended: false }));
  assert.equal(restoredCard.state, 'new');
  assert.equal((await data(await post('/api/me/browse/page', { state: 'suspended', query: 'CAFÉ' }))).cards.length, 0);
  assert.equal((await data(await post('/api/me/browse/page', { flagged: true, query: 'CAFÉ' }))).cards.length, 0);

  const edited = await data(await post('/api/me/browse/edit', {
    note_id: created.note_id, revision: detail.note.revision, fields: { Front: 'Changed café' },
  }));
  assert.notEqual(edited.revision, detail.note.revision);
  assert.equal((await post('/api/me/browse/edit', {
    note_id: created.note_id, revision: detail.note.revision, fields: { Front: 'stale' },
  })).status, 409);
  assert.equal((await post('/api/me/browse/delete', {
    note_id: created.note_id, revision: detail.note.revision, confirmation: detail.confirmation,
  })).status, 409);
  const usage = await data(await get('/api/me/storage'));
  assert.equal(usage.media_bytes, Buffer.byteLength('generated attachment'));
  assert.equal(usage.total_bytes, usage.collection_bytes + usage.media_bytes);
  await data(await post(`/api/me/backups/${daily.id}/restore`, {}));
  // Online restore keeps browser login and host keys; it fences old generation handles.
  assert.equal((await post('/api/me/browse/create', {
    generation: catalog.generation, deck_id: '1', note_type_id: '10', fields: { Front: 'old generation' },
  })).status, 409);
  assert.equal((await data(await post('/api/me/browse/page', {}))).cards.length, 0);
  const history = await data(await get('/api/me/backups'));
  const safety = history.backups.find(p => p.kind === 'before_restore');
  assert.ok(safety);
  await data(await post(`/api/me/backups/${safety.id}/restore`, {}));
  const restored = await data(await post('/api/me/browse/page', { query: 'Changed café' }));
  assert.equal(restored.cards.length, 1);
  const restoredUsage = await data(await get('/api/me/storage'));
  assert.equal(restoredUsage.media_bytes, usage.media_bytes);
  const downloaded = await native('/sync/download', {}, key);
  assert.ok(downloaded.includes(Buffer.from([0, 1, 255])), 'opaque payload survives recovery');
  assert.ok(downloaded.includes(Buffer.from('generated_opaque')), 'unknown table survives recovery');
  let exact = 9007199254740993n;
  const rowid = [Number(exact & 127n)];
  while ((exact >>= 7n) > 0n) rowid.unshift(Number(exact & 127n) | 128);
  assert.ok(downloaded.includes(Buffer.from(rowid)), 'opaque rowid keeps exact i64 bits');
  const latest = await data(await post('/api/me/browse/detail', { card_id: restored.cards[0].card_id }));
  await data(await post('/api/me/browse/delete', {
    note_id: latest.note.note_id, revision: latest.note.revision, confirmation: latest.confirmation,
  }));
  assert.equal((await data(await post('/api/me/browse/page', {}))).cards.length, 0);
  const remote = { endpoint: 'https://store.invalid', bucket: 'generated', region: 'auto', access_key_id: 'generated', secret_access_key: 'never-persist-this' };
  const statusBefore = await data(await get('/api/admin/backup-storage'));
  assert.equal((await post('/api/admin/backup-storage', remote)).status, 503);
  const statusAfter = await data(await get('/api/admin/backup-storage'));
  assert.deepEqual(statusAfter, statusBefore);
  assert.equal(statusAfter.current_storage, 'disk');
  assert.equal(statusAfter.remote_points, 0);
  assert.equal(JSON.stringify(statusAfter).includes(remote.secret_access_key), false);
  // Exercise the real service dispatcher, rather than a mocked list-shaped
  // response. Reset must give the confirmation handler its fresh target row.
  const beforeReset = (await data(await get('/api/admin/accounts'))).accounts.find(a => a.id === account);
  assert.ok(beforeReset.storage.media_bytes > 0);
  assert.ok((await data(await get('/api/me/backups'))).backups.length > 0);
  const reset = await data(await post(`/api/admin/accounts/${account}/reset-data`, {}));
  assert.deepEqual(Object.keys(reset).sort(), Object.keys(beforeReset).sort());
  for (const key of ['id', 'username', 'role', 'enabled', 'provisioning_state']) assert.equal(reset[key], beforeReset[key]);
  assert.ok(reset.storage.collection_bytes > 0);
  assert.equal(reset.storage.media_bytes, 0);
  assert.equal(reset.storage.total_bytes, reset.storage.collection_bytes);
  assert.deepEqual(reset, (await data(await get('/api/admin/accounts'))).accounts.find(a => a.id === account));
  assert.equal((await data(await get('/api/me/backups'))).backups.length, 0);
  assert.equal((await data(await post('/api/me/browse/page', {}))).cards.length, 0);
  // Existing browser and native credentials still work after self/sole-admin reset.
  assert.equal((await data(await get('/api/me'))).id, account);
  assert.ok((await native('/sync/download', {}, key)).length > 0);

}
