// SPDX-License-Identifier: MIT
// Isolated host tests: real SQLite, synthetic ABI, no Wasm build or network.
import test from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFile } from 'node:fs/promises';
import { Storage, BlockRuntime, BLOCK } from '../worker/storage.mjs';

const key = (prefix, n) => `${prefix}-${String(n).padStart(43, '0')}`;
function host(t) {
  const db = new DatabaseSync(':memory:'); t.after(() => db.close());
  const h = { fault: null, blockWrites: 0, gets: [], alarm: null, onGet: null };
  const sql = {
    exec(query, ...values) {
      h.fault?.(query, values);
      if (query.startsWith('INSERT INTO blocks')) h.blockWrites++;
      const statement = db.prepare(query);
      const rows = statement.columns().length ? statement.all(...values) : (statement.run(...values), []);
      return { toArray: () => rows, one() { assert.equal(rows.length, 1); return rows[0]; } };
    },
    get databaseSize() { return db.prepare('PRAGMA page_count').get().page_count * db.prepare('PRAGMA page_size').get().page_size; },
  };
  let transaction = 0;
  h.ctx = { storage: { sql,
    transactionSync(fn) {
      const savepoint = `host_${++transaction}`; db.exec(`SAVEPOINT ${savepoint}`);
      try { const value = fn(); db.exec(`RELEASE ${savepoint}`); return value; }
      catch (e) { db.exec(`ROLLBACK TO ${savepoint}`); db.exec(`RELEASE ${savepoint}`); throw e; }
    },
    async get(name, options) { h.gets.push({ name, options }); await h.onGet?.(); },
    async setAlarm(at) { h.alarm = at; }, async deleteAlarm() { h.alarm = null; },
  } };
  h.store = new Storage(h.ctx); return h;
}
function file(store, name, bytes, now = 1000, live = false) {
  store.create(name, now); store.writePrivate(name, 0, bytes, now);
  if (live) store.sql.exec('UPDATE files SET expires=NULL WHERE name=?', name);
  return name;
}
function runtime(store, operation) {
  const r = Object.create(BlockRuntime.prototype);
  Object.assign(r, { store, files: new Map(), now: 0, privatePage: null, checkpoint: null, poisoned: false });
  const memory = new WebAssembly.Memory({ initial: 1 });
  r.instance = { exports: { memory, input: () => 4096, op: command => operation(r, command), active: () => 1,
    kind: () => 0, original_size: () => 0n, output: () => 0, output_len: () => 0,
    identity: () => 0, identity_len: () => 0, file: () => 0, file_len: () => 0 } };
  return r;
}
function bytes(r, name, size) { const out = new Uint8Array(size); r.read(name, 0, out); return [...out]; }

test('failed publication flags and pages never leak into a later alarm; outsider errors preserve earlier round pages', t => {
  const { store } = host(t), collection = file(store, key('collection', 1), new Uint8Array([1, 1]), 1000, true);
  const r = runtime(store, (r, command) => {
    if (command === 1) r.write(collection, 0, new Uint8Array([2]));
    if (command === 2) {
      r.write(collection, 1, new Uint8Array([9]));
      Object.assign(r.entry(collection), { publish: true, retire: true, truncated: true });
      r.write('metadata', 0, new Uint8Array([7])); r.entry('metadata').publish = true;
      return 400;
    }
    if (command === 3) r.entry(collection).publish = true;
    return 200;
  });
  r.run(1, [], 1000); r.run(2, [], 1001);
  assert.deepEqual(bytes(r, collection, 2), [2, 1]);
  const f = r.entry(collection); assert.ok(!f.publish && !f.retire && !f.truncated);
  r.run(0, [], 1002);
  assert.deepEqual([...store.page(collection, 0, 2).subarray(0, 2)], [1, 1]);
  assert.equal(store.row(collection).expires, null);
  assert.equal(store.page('metadata', 0, 1)[0], 7, 'error cleanup metadata is intentional');
  r.run(3, [], 1003);
  assert.deepEqual([...store.page(collection, 0, 2).subarray(0, 2)], [2, 1]);
});

test('an injected later SQL failure rolls back earlier publications, retirement and usage; the runtime is poisoned', t => {
  const h = host(t), { store } = h;
  const old = file(store, key('collection', 1), new Uint8Array([1]), 1000, true);
  const fresh = file(store, key('blob', 2), new Uint8Array([2]));
  const used = store.sql.exec('SELECT bytes FROM usage').one().bytes;
  const r = runtime(store, r => {
    r.entry(fresh).publish = true;
    r.write('metadata', 0, new Uint8Array([3])); r.entry('metadata').publish = true;
    r.entry(old).retire = true; return 200;
  });
  h.fault = (query, values) => {
    if (query === 'UPDATE files SET len=?,expires=NULL WHERE name=?' && values[1] === 'metadata') throw Error('injected later publication');
  };
  assert.throws(() => r.run(2, [], 1001), /injected later/); h.fault = null;
  assert.equal(store.row(fresh).expires, 121000);
  assert.equal(store.row('metadata').len, 0); assert.equal(store.row(old).expires, null);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, used);
  assert.equal(r.files.size, 0); assert.equal(r.poisoned, true);
  assert.throws(() => r.run(0, [], 1002), /retired runtime/);
});

test('a failed fresh publication stays private and cannot be promoted by maintenance', t => {
  const { store } = host(t), candidate = key('collection', 1);
  const r = runtime(store, (r, command) => {
    if (command === 2) {
      store.create(candidate, r.now); r.write(candidate, 0, new Uint8Array([9]));
      r.entry(candidate).publish = true; return 400;
    }
    return 200;
  });
  r.run(2, [], 1000); assert.equal(r.files.size, 0);
  r.run(0, [], 1001); assert.equal(store.row(candidate).expires, 121000);
  store.sweep(121000); assert.equal(store.row(candidate), undefined);
});

test('quota exhaustion after an earlier private block rolls back bytes and accounting together', t => {
  const { store } = host(t), stage = key('stage', 1); store.create(stage, 1000);
  const used = 704 * 1024 * 1024 - BLOCK;
  store.sql.exec('UPDATE usage SET bytes=?', used);
  assert.throws(() => store.writePrivate(stage, 0, new Uint8Array(2 * BLOCK), 1000), /storage budget/);
  assert.equal(store.row(stage).len, 0);
  assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', stage).one().n, 0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, used);
});

test('logical quota reserves stage and metadata space and reuses freed blocks despite physical high water', t => {
  const h = host(t), { store } = h, name = file(store, key('blob', 1), new Uint8Array([1]));
  // Model a DO whose SQLite file stayed large after deletion. No production
  // PRAGMA is needed or supported, and the historical size cannot gate reuse.
  Object.defineProperty(store.sql, 'databaseSize', { get: () => 1024 * 1024 * 1024 });
  h.fault = query => { assert.ok(!/\bPRAGMA\b/i.test(query)); };
  new Storage(h.ctx);
  const maximum = 640 * 1024 * 1024;
  store.sql.exec('UPDATE usage SET bytes=?', maximum);
  store.put(name, 0, new Uint8Array(BLOCK).fill(2));
  const next = key('blob', 2); store.create(next, 1000);
  assert.throws(() => store.writePrivate(next, 0, new Uint8Array([3]), 1000), /storage budget/);
  const stage = key('stage', 3); store.create(stage, 1000);
  store.writePrivate(stage, 0, new Uint8Array([4]), 1000);
  store.create(key('blob', 4), 1000);
  assert.throws(() => store.writePrivate(next, 0, new Uint8Array([3]), 1000), /storage budget/);
  store.sql.exec('UPDATE usage SET bytes=?', 704 * 1024 * 1024);
  assert.throws(() => store.writePrivate(stage, BLOCK, new Uint8Array([5]), 1000), /storage budget/);
  const r = runtime(store, r => { r.write('metadata', 0, new Uint8Array([6])); r.entry('metadata').publish = true; return 200; });
  r.run(0, [], 1000);
  assert.equal(store.page('metadata', 0, 1)[0], 6);
  store.sql.exec('UPDATE usage SET bytes=?', maximum + 2 * BLOCK);
  store.retireStage(stage);
  store.sweep(121000);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, maximum);
  store.create(next, 121001);
  store.writePrivate(next, 0, new Uint8Array([7]), 121001);
  assert.equal(store.page(next, 0, 1)[0], 7);
});

test('bulk copy respects the logical reserve and rolls back an over-budget copy', t => {
  const { store } = host(t), source = file(store, key('collection', 1), new Uint8Array(2 * BLOCK).fill(7), 1000, true);
  const destination = key('collection', 2); store.create(destination, 1000);
  const used = 640 * 1024 * 1024 - BLOCK;
  store.sql.exec('UPDATE usage SET bytes=?', used);
  const r = runtime(store, r => { r.copy(source, destination); return 200; });
  assert.throws(() => r.run(2, [], 1000), /storage budget/);
  assert.equal(store.row(destination).len, 0);
  assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', destination).one().n, 0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, used);
  Object.defineProperty(store.sql, 'databaseSize', { get: () => 1024 * 1024 * 1024 });
  store.sql.exec('UPDATE usage SET bytes=?', used - BLOCK);
  runtime(store, r => { r.copy(source, destination); return 200; }).run(2, [], 1001);
  assert.equal(store.row(destination).len, 2 * BLOCK);
  for (const id of [0, 1]) assert.ok(store.page(destination, id, 2 * BLOCK).every(b => b === 7));
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 640 * 1024 * 1024);
});

test('sparse private writes materialize only skipped blocks and roll back holes on quota failure', t => {
  const h = host(t), { store } = h, stage = file(store, key('stage', 1), new Uint8Array([7]));
  const writes = h.blockWrites;
  store.writePrivate(stage, 3 * BLOCK + 2, new Uint8Array([9]), 1001);
  assert.equal(h.blockWrites - writes, 3, 'two holes and one data block');
  const size = 3 * BLOCK + 3;
  assert.equal(store.row(stage).len, size);
  assert.equal(store.page(stage, 0, size)[0], 7);
  for (const id of [1, 2]) assert.ok(store.page(stage, id, size).every(b => b === 0));
  assert.deepEqual([...store.page(stage, 3, size).subarray(0, 4)], [0, 0, 9, 0]);
  const used = 704 * 1024 * 1024 - BLOCK;
  store.sql.exec('UPDATE usage SET bytes=?', used);
  assert.throws(() => store.writePrivate(stage, 6 * BLOCK, new Uint8Array([8]), 1002), /storage budget/);
  assert.equal(store.row(stage).len, size);
  assert.equal(store.row(stage).expires, 121001);
  assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', stage).one().n, 4);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, used);
});

test('sparse runtime writes survive reopening fresh and committed files without redundant block writes', t => {
  for (const live of [false, true]) for (const initial of [0, 1, BLOCK]) {
    const h = host(t), { store } = h, name = file(store, key('collection', 1), new Uint8Array(initial).fill(7), 1000, live);
    const writes = h.blockWrites;
    const r = runtime(store, r => {
      r.write(name, 3 * BLOCK + 2, new Uint8Array([9]));
      const hole = new Uint8Array(BLOCK); r.read(name, BLOCK, hole); assert.ok(hole.every(b => b === 0));
      r.entry(name).publish = true; return 200;
    });
    r.run(2, [], 1001);
    assert.equal(h.blockWrites - writes, initial ? 3 : 4);
    const size = 3 * BLOCK + 3, reopened = runtime(store, () => 200), out = new Uint8Array(size);
    reopened.read(name, 0, out);
    assert.ok(out.subarray(0, initial).every(b => b === 7));
    assert.ok(out.subarray(initial, size - 1).every(b => b === 0));
    assert.equal(out[size - 1], 9);
    assert.equal(store.row(name).expires, null);
    assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 4 * BLOCK);
  }
});

test('failed sparse publication rolls back holes, data, length and usage inside an outer transaction', t => {
  for (const live of [false, true]) {
    const h = host(t), { store } = h, name = file(store, key('collection', 1), new Uint8Array([7]), 1000, live);
    const r = runtime(store, r => { r.write(name, 3 * BLOCK, new Uint8Array([9])); r.entry(name).publish = true; return 200; });
    h.fault = (query, values) => {
      if (query === 'UPDATE files SET len=?,expires=NULL WHERE name=?' && values[1] === name) throw Error('injected sparse publication');
    };
    assert.throws(() => h.ctx.storage.transactionSync(() => r.run(2, [], 1001)), /injected sparse publication/);
    h.fault = null;
    assert.equal(store.row(name).len, 1);
    assert.equal(store.row(name).expires, live ? null : 121000);
    assert.equal(store.page(name, 0, 1)[0], 7);
    assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', name).one().n, 1);
    assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, BLOCK);
  }
});

test('outsider quota failures discard pending private pages while preserving the active round', t => {
  const { store } = host(t), name = file(store, key('collection', 1), new Uint8Array([1]), 1000, true);
  const stage = key('stage', 2); store.create(stage, 1000);
  const r = runtime(store, (r, command) => {
    if (command === 1) r.write(name, 0, new Uint8Array([2]));
    if (command === 2) {
      r.write(stage, 0, new Uint8Array(BLOCK - 1).fill(9));
      assert.throws(() => r.write(stage, BLOCK - 1, new Uint8Array([9])), /storage budget/);
      return 413;
    }
    if (command === 3) r.entry(name).publish = true;
    return 200;
  });
  r.run(1, [], 1000);
  store.sql.exec('UPDATE usage SET bytes=?', 704 * 1024 * 1024);
  assert.equal(r.run(2, [], 1001).status, 413);
  assert.equal(r.poisoned, false); assert.equal(r.privatePage, null);
  assert.deepEqual(bytes(r, name, 1), [2]);
  assert.equal(store.row(stage).len, 0);
  r.run(3, [], 1002);
  assert.equal(store.page(name, 0, 1)[0], 2);
});

test('reopened private files keep expiring identity, truncation and renewed leases across ABI operations', t => {
  const { store } = host(t), stage = file(store, key('stage', 1), new Uint8Array([1, 2, 3, 4]));
  const r = runtime(store, (r, command) => {
    if (command === 1) r.truncate(stage, 2);
    if (command === 2) { assert.equal(r.entry(stage).fresh, true); r.write(stage, 2, new Uint8Array([8])); }
    if (command === 3) r.truncate(stage, 4);
    return 200;
  });
  r.run(1, [], 1000); assert.equal(store.row(stage).len, 2); assert.equal(r.files.size, 0);
  r.run(2, [], 10000); assert.equal(store.row(stage).len, 3); assert.equal(store.row(stage).expires, 130000);
  store.sweep(121001); assert.ok(store.row(stage));
  r.run(3, [], 122000); assert.deepEqual(bytes(r, stage, 4), [1, 2, 8, 0]);
  store.sweep(242000); assert.equal(store.row(stage), undefined);
});

test('private decoder fragments coalesce to blocks and remain readable before flushing', t => {
  const h = host(t), stage = key('stage', 1); h.store.create(stage, 1000);
  const r = runtime(h.store, r => {
    for (let at = 0; at < BLOCK + 17; at += 17) r.write(stage, at, new Uint8Array(Math.min(17, BLOCK + 17 - at)).fill(11));
    const out = new Uint8Array(17); r.read(stage, BLOCK, out); assert.ok(out.every(b => b === 11));
    return 200;
  });
  r.run(2, [], 1000); assert.equal(h.blockWrites, 2); assert.equal(h.store.row(stage).len, BLOCK + 17);
});

test('truncate and regrow do not expose old bytes through a pinned copy or publication', t => {
  const { store } = host(t), source = file(store, key('collection', 1), new Uint8Array(3 * BLOCK).fill(7), 1000, true);
  const destination = key('collection', 2); store.create(destination, 1000);
  const r = runtime(store, r => {
    r.truncate(source, 1); r.write(source, 2 * BLOCK, new Uint8Array([9]));
    r.copy(source, destination); r.entry(source).publish = true; return 200;
  });
  r.run(2, [], 1000);
  for (const name of [source, destination]) {
    assert.equal(store.row(name).len, 2 * BLOCK + 1);
    const first = store.page(name, 0, 2 * BLOCK + 1);
    assert.equal(first[0], 7); assert.ok(first.subarray(1).every(b => b === 0));
    assert.ok(store.page(name, 1, 2 * BLOCK + 1).every(b => b === 0));
    assert.equal(store.page(name, 2, 2 * BLOCK + 1)[0], 9);
  }
});

test('rollback checkpoints share unchanged pages and enforce the combined dirty budget', t => {
  const { store } = host(t), collection = file(store, key('collection', 1), new Uint8Array([1]), 1000, true);
  const page = new Uint8Array(BLOCK).fill(2);
  const r = runtime(store, (r, command) => {
    if (command === 1) for (let id = 0; id < 256; id++) r.write(collection, id * BLOCK, page);
    else { assert.throws(() => r.write(collection, 0, new Uint8Array([3])), /dirty budget/); return 413; }
    return 200;
  });
  r.run(1, [], 1000); assert.equal(r.dirtyBytes(), 16 * 1024 * 1024);
  r.run(2, [], 1001); assert.equal(bytes(r, collection, 1)[0], 2);
  assert.equal(store.page(collection, 0, 1)[0], 1);
});

test('expired large file cleanup uses an expiry index and deletes at most 128 blocks per sweep', t => {
  const { store } = host(t), stage = key('stage', 1); store.create(stage, 1000);
  const page = new Uint8Array(BLOCK);
  for (let id = 0; id < 129; id++) store.put(stage, id, page);
  store.sql.exec('UPDATE files SET len=? WHERE name=?', 129 * BLOCK, stage);
  const plan = store.sql.exec('EXPLAIN QUERY PLAN SELECT name FROM files WHERE expires IS NOT NULL AND expires<=? ORDER BY expires LIMIT 32', 121000).toArray();
  assert.ok(plan.some(row => row.detail.includes('files_expiry')));
  store.sweep(121000); assert.ok(store.row(stage));
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, BLOCK);
  store.sweep(121000); assert.equal(store.row(stage), undefined);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 0); assert.equal(store.nextExpiry(), undefined);
});

test('response reads never write leases, expire absolutely, and retirement deletes bytes immediately', t => {
  const { store } = host(t), response = file(store, key('response', 1), new Uint8Array(BLOCK + 1).fill(8));
  assert.equal(store.readResponse(response, 0, 1001).length, BLOCK);
  assert.equal(store.readResponse(response, BLOCK, 120999).length, 1);
  assert.equal(store.row(response).expires, 121000);
  assert.throws(() => store.readResponse(response, BLOCK, 121000), /response lease/);
  store.retireResponse(response); assert.equal(store.row(response), undefined);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 0);
});

// Import only the JS coordinator under isolated host bindings. No fake platform
// enters production; runtime() is replaced on this test object with a byte ABI.
const coordinatorSource = (await readFile(new URL('../worker/index.mjs', import.meta.url), 'utf8'))
  .replace("import wasm from './engine.wasm';", 'const wasm = null;')
  .replace("import { DurableObject } from 'cloudflare:workers';", 'class DurableObject {}')
  .replace("'./storage.mjs'", JSON.stringify(new URL('../worker/storage.mjs', import.meta.url).href))
  .replace("'./service.mjs'", JSON.stringify(new URL('../worker/service.mjs', import.meta.url).href))
  .replace("'./operator.mjs'", JSON.stringify(new URL('../worker/operator.mjs', import.meta.url).href));
const { MeguriInstallation } = await import(`data:text/javascript;base64,${Buffer.from(coordinatorSource).toString('base64')}`);
function installation(t) {
  const h = host(t), object = Object.create(MeguriInstallation.prototype), stages = new Map(), ops = [];
  h.waiting=[]; h.ctx.waitUntil=promise=>h.waiting.push(promise);
  let serial = 0, active = false, owner = '', pending = false, pendingRetires = false;
  const worker = { poisoned: false, run(command, fields, now) {
    ops.push({ command, fields });
    const result = { status: 200, active, owner, kind: 0, bytes: new Uint8Array(), original: '0', file: '' };
    if (command === 1 || command === 16) {
      const stage = key('stage', ++serial); h.store.create(stage, now); stages.set(stage, { path: command===16?JSON.parse(fields[0]).path:fields[0], owner: fields[1], expires:now+120000 });
      result.owner = fields[0]==='/sync/hostKey'?'':fields[1]; result.file = stage; result.kind=2;
    }
    if (command===19) result.bytes=new Uint8Array([0]);
    if (command===7 || command===17) {
      const id=fields[command===7?0:1], stage=stages.get(id);
      assert.ok(stage && stage.expires>now); assert.ok(h.store.row(id));
      stage.expires=now+120000; h.onRenew?.();
    }
    if (command === 2 || command === 10) {
      const stage = stages.get(fields[command===2?0:1]);
      assert.ok(stage.expires>now); result.owner = stage.owner;
      if (stage.path === '/sync/start') { active = true; owner = stage.owner; }
      else if (stage.path === '/sync/abort') {
        if (stage.owner !== owner) result.status = 409; else active = false;
      } else if (stage.path === '/sync/finish' && (!active || stage.owner !== owner)) {
        result.status = 409; result.bytes = new TextEncoder().encode('invalid_session');
      } else if (['/api/password','/api/login','/api/setup','/api/invitations/claim','/api/resets/claim','/sync/hostKey'].includes(stage.path)) {
        pending = true; pendingRetires = stage.path === '/api/password'; result.kind = 3;
      }
      else if (stage.path.endsWith('downloadFiles') || stage.path === '/sync/download') {
        result.kind = 1; result.file = file(h.store, key('response', ++serial), new Uint8Array(8 * BLOCK), now);
      }
    }
    if (command===10 || command===11) result.headers={'content-type':'application/json'};
    if (command === 3 || command===11) { assert.equal(pending, true); pending = false; if (pendingRetires) active = false; }
    if (command === 20) pending = false;
    if (command === 8) { stages.delete(fields[0]); h.store.sql.exec('UPDATE files SET expires=? WHERE name=?', now, fields[0]); }
    if (command === 9) active = false;
    h.onOperation?.(command,result);
    result.active = active; return result;
  } };
  Object.assign(object, { ctx: h.ctx, env: {}, store: h.store, worker, round: null, roundOwner: '', roundEpoch: 0,
    roundExpires: 0, starting: null, inflight: 0, responseBytes: 0, lock: Promise.resolve(), alarmAt: null,
    serviceInflight:0, uploads:0, exports:0, passwords:0, maintenanceAt:null });
  Object.defineProperty(h, 'pending', { get: () => pending });
  return Object.assign(h, { object, ops, stages });
}
function request(path, owner = 'A', body = '{}') {
  return new Request(`https://synthetic.invalid${path}`, { method: 'POST', headers: { 'meguri-binding-version': '2', 'anki-sync': owner }, body, duplex: 'half' });
}
const deferred = () => { let resolve; const promise = new Promise(r => { resolve = r; }); return { promise, resolve }; };

test('password completion and alarm cannot interleave, and every clock boundary bypasses the cache', async t => {
  const h = installation(t), { object } = h;
  assert.equal((await object.fetch(request('/sync/start'))).status, 200);
  const hashed = deferred(), complete = deferred();
  h.ctx.storage.get = async (name, options) => {
    h.gets.push({ name, options });
    if (h.pending) { hashed.resolve(); await complete.promise; }
  };
  const rotation = object.fetch(new Request('https://synthetic.invalid/api/password',{method:'POST',headers:{'meguri-binding-version':'2',origin:'https://synthetic.invalid','content-type':'application/json'},body:'{}'}));
  await hashed.promise;
  const alarm = object.alarm(); complete.resolve();
  assert.equal((await rotation).status, 200); await alarm;
  const afterHash = h.ops.findLastIndex(op => op.command === 10);
  assert.ok(afterHash >= 0); assert.equal(h.ops[afterHash + 1].command, 11);
  assert.equal(object.round, null); assert.equal(object.roundOwner, '');
  assert.ok(h.gets.every(call => call.options.noCache === true));
});

test('a streamed start reserves fairly; another account cannot replace or download over its owner', async t => {
  const { object, stages } = installation(t), admitted = deferred(); let feed;
  const body = new ReadableStream({ start(c) { feed = c; } });
  const pending = object.fetch(request('/sync/start', 'A', body));
  // Wait on a deterministic coordinator turn, rather than a wall-clock delay.
  const observed = object.exclusive(async () => { if (stages.size) admitted.resolve(); });
  await observed; await admitted.promise;
  assert.equal((await object.fetch(request('/sync/start', 'B'))).status, 429);
  feed.enqueue(new Uint8Array([1])); feed.close(); assert.equal((await pending).status, 200);
  const owner = object.round;
  assert.equal((await object.fetch(request('/sync/download', 'B'))).status, 429);
  assert.equal((await object.fetch(request('/sync/finish', 'B'))).status, 409);
  assert.equal((await object.fetch(request('/sync/abort', 'B'))).status, 409);
  assert.equal(object.round, owner); assert.equal(object.roundOwner, 'A');
});

for (const active of [true, false]) {
  for (const status of [409, 403]) {
    test(`outsider finish with round=${active} returns authoritative ${status} without a snapshot and cleans its stage`, async t => {
      const h = installation(t), { object, stages, store, ops } = h;
      if (active) assert.equal((await object.fetch(request('/sync/start'))).status, 200);
      const round = object.round, epoch = object.roundEpoch, expiry = object.roundExpires;
      ops.length = 0;
      h.onOperation = (command, result) => {
        if (command === 2 && status === 403) {
          result.status = 403; result.bytes = new TextEncoder().encode('stale_authority');
        }
      };
      const response = await object.fetch(request('/sync/finish', 'B'));
      h.onOperation = undefined;
      assert.equal(response.status, status);
      assert.equal(await response.text(), status === 403 ? 'stale_authority' : 'invalid_session');
      assert.equal(response.headers.get('retry-after'), null);
      assert.equal(ops.filter(op => op.command === 2).length, 1);
      assert.equal(ops.filter(op => op.command === 15).length, 0);
      const admitted = ops.find(op => op.command === 8).fields[0];
      assert.equal(stages.size, 0); assert.equal(store.row(admitted), undefined);
      assert.equal(store.nextExpiry(), undefined); assert.equal(object.inflight, 0);
      assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 0);
      assert.equal(object.round, round); assert.equal(object.roundOwner, active ? 'A' : '');
      assert.equal(object.roundEpoch, epoch); assert.equal(object.roundExpires, expiry);
      if (active) assert.equal((await object.fetch(request('/sync/abort', 'A'))).status, 200);
    });
  }
}

test('interrupted outsider bodies clean their spools without retiring the owner', async t => {
  const { object, stages, store } = installation(t);
  assert.equal((await object.fetch(request('/sync/start'))).status, 200); const round = object.round;
  let first = true;
  const body = new ReadableStream({ pull(c) { if (first) { first = false; c.enqueue(new Uint8Array([1])); } else c.error(Error('interrupted')); } });
  assert.equal((await object.fetch(request('/msync/uploadChanges', 'B', body))).status, 503);
  assert.equal(stages.size, 0); assert.equal(store.nextExpiry(), undefined);
  assert.equal(object.round, round); assert.equal(object.roundOwner, 'A'); assert.equal(object.inflight, 0);
});

test('a pending transport cancellation releases its stage and admission before the client finishes cancelling', { timeout: 5000 }, async t => {
  // The stall deadline must not eventually make an incorrect implementation
  // pass. Only releasing the reservation while cancellation is pending counts.
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { object, stages, store } = installation(t), cancelling = deferred(), finishCancel = deferred(), released = deferred();
  t.after(() => finishCancel.resolve());
  let inflight = object.inflight;
  Object.defineProperty(object, 'inflight', {
    get: () => inflight,
    set(value) { inflight = value; if (value === 0) released.resolve(); },
  });
  const abort = new AbortController(); let sent = false;
  const body = new ReadableStream({
    pull(c) { if (!sent) { sent = true; c.enqueue(new Uint8Array(BLOCK)); } else abort.abort(); },
    cancel() { cancelling.resolve(); return finishCancel.promise; },
  }, { highWaterMark: 0 });
  const pending = object.fetch(new Request('https://synthetic.invalid/sync/upload', {
    method: 'POST', headers: { 'meguri-binding-version': '2', 'anki-sync': 'A' },
    body, duplex: 'half', signal: abort.signal,
  }));
  await cancelling.promise; await released.promise;
  assert.equal(stages.size, 0); assert.equal(store.nextExpiry(), undefined); assert.equal(object.inflight, 0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 0);
  finishCancel.resolve(); assert.equal((await pending).status, 400);
});

test('four pinned responses hold admission until cancellation and synchronously reclaim their blocks', async t => {
  const { object, store } = installation(t), responses = [];
  for (let i = 0; i < 4; i++) responses.push(await object.fetch(request('/msync/downloadFiles')));
  assert.ok(responses.every(r => r.status === 200)); assert.equal(object.inflight, 4);
  assert.equal((await object.fetch(request('/msync/begin'))).status, 429);
  await Promise.all(responses.map(r => r.body.cancel()));
  assert.equal(object.inflight, 0); assert.equal(object.responseBytes, 0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes, 0);
  assert.equal((await object.fetch(request('/msync/begin'))).headers.get('meguri-media-download-concurrency'), '4');
});

test('network fragments coalesce before SQL writes and idle installations have no periodic alarm', async t => {
  const h = installation(t); let sent = 0;
  const body = new ReadableStream({ pull(c) {
    const n = Math.min(17, BLOCK + 1 - sent);
    if (n) { sent += n; c.enqueue(new Uint8Array(n).fill(1)); } else c.close();
  } });
  assert.equal((await h.object.fetch(request('/sync/applyChanges', 'A', body))).status, 200);
  assert.equal(h.blockWrites, 2); assert.equal(h.alarm, null); assert.equal(h.object.inflight, 0);
});

test('fragmented web and MCP bodies write once per block through the service path', async t => {
  for(const [path,size] of [['/api/login',1025],['/api/me/browse/page',BLOCK+1],['/mcp',BLOCK+1],['/api/mcp/media-upload',2*BLOCK+1]]) {
    const h=installation(t);let sent=0;
    const body=new ReadableStream({pull(c){
      const n=Math.min(17,size-sent);
      if(n) {sent+=n;c.enqueue(new Uint8Array(n).fill(1));} else c.close();
    }});
    assert.equal((await h.object.fetch(request(path,'A',body))).status,200,path);
    assert.equal(h.blockWrites,Math.ceil(size/BLOCK),path);
    assert.ok(h.ops.some(op=>op.command===10),path);
    assert.equal(h.stages.size,0);assert.equal(h.object.serviceInflight,0);
    assert.equal(h.object.uploads,0);assert.equal(h.object.passwords,0);
    assert.equal(h.store.nextExpiry(),undefined);
  }
});

test('buffered media-upload body progress renews both leases without fragment writes', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:1000});
  const h=installation(t),waiting=deferred();let feed;
  const body=new ReadableStream({start(c){feed=c;},pull(){waiting.resolve();}},{highWaterMark:0});
  const pending=h.object.fetch(request('/api/mcp/media-upload','A',body));
  await waiting.promise;
  const stage=[...h.stages.keys()][0];
  for(let n=0;n<3;n++) {
    const renewed=deferred();h.onRenew=()=>renewed.resolve();
    t.mock.timers.tick(45000);feed.enqueue(new Uint8Array([1]));
    await renewed.promise;await h.object.exclusive(async()=>{});
    assert.equal(h.store.row(stage).len,0);
    assert.ok(h.store.row(stage).expires>Date.now());
    assert.ok(h.stages.get(stage).expires>Date.now());
    assert.equal(h.blockWrites,0);assert.equal(h.object.passwords,0);
  }
  feed.close();assert.equal((await pending).status,200);
  assert.equal(h.blockWrites,1);assert.equal(h.stages.size,0);
});

test('downloads progress beyond 120 seconds, but a 60-second stall releases all reservations', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 1000 });
  const { object,store } = installation(t);
  const response = await object.fetch(request('/msync/downloadFiles')), reader = response.body.getReader();
  assert.equal((await reader.read()).done,false);
  for(let n=0;n<3;n++) {
    t.mock.timers.tick(45000);
    assert.equal((await reader.read()).done,false);
    await object.exclusive(async()=>{});
    assert.ok(store.nextExpiry()>Date.now());
    await object.alarm();
  }
  assert.ok(Date.now()>121000);
  while(!(await reader.read()).done) {}
  await object.exclusive(async()=>{});
  assert.equal(object.inflight,0); assert.equal(object.responseBytes,0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);

  const stalled=await object.fetch(request('/msync/downloadFiles')), blocked=stalled.body.getReader();
  assert.equal((await blocked.read()).done,false);
  await object.exclusive(async()=>{});
  t.mock.timers.tick(60000);
  await assert.rejects(blocked.read(),/stream expired/);
  await object.exclusive(async()=>{});
  assert.equal(object.inflight,0); assert.equal(object.responseBytes,0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);
});

test('only MCP exports expire after five minutes of progress; their stall limit stays 60 seconds', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:1000});
  for (const mcp of [true,false]) {
    const {object,store}=installation(t), size=12*BLOCK;
    const name=file(store,key(mcp?'stage':'response',1),new Uint8Array(size),Date.now());
    const result={status:200,kind:1,file:name,original:String(size),headers:{'content-type':'application/vnd.sqlite3'}};
    object.exports=mcp?1:0;object.inflight=mcp?0:1;
    const response=mcp?object.serviceResponse(result,true):object.response(result,true,false,{held:false,release:()=>object.inflight--});
    assert.equal(response.status,200);
    const reader=response.body.getReader(), reserved=()=>mcp?object.exports:object.inflight;
    assert.equal((await reader.read()).done,false);
    for(let n=0;n<6;n++) {
      t.mock.timers.tick(45000);
      assert.equal((await reader.read()).done,false);
      await object.exclusive(async()=>{});
      assert.ok(store.row(name).expires>Date.now());assert.equal(reserved(),1);
    }
    t.mock.timers.tick(29999);
    assert.equal((await reader.read()).done,false);
    await object.exclusive(async()=>{});
    assert.equal(reserved(),1);
    t.mock.timers.tick(1);
    if(mcp) await assert.rejects(reader.read(),/stream expired/);
    else {
      assert.equal((await reader.read()).done,false);
      t.mock.timers.tick(45000);
      assert.equal((await reader.read()).done,false);
      await object.exclusive(async()=>{});
      assert.equal(reserved(),1,'native transfer remains reserved past five minutes');
      await reader.cancel();
    }
    reader.releaseLock();await object.exclusive(async()=>{});
    assert.equal(reserved(),0);assert.equal(object.responseBytes,0);
    assert.equal(store.row(name),undefined);
    assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);
  }
  const {object,store}=installation(t),size=12*BLOCK;
  const name=file(store,key('stage',2),new Uint8Array(size),Date.now());object.exports=1;
  const response=object.serviceResponse({status:200,kind:1,file:name,original:String(size),headers:{}},true);
  const reader=response.body.getReader();assert.equal((await reader.read()).done,false);
  await object.exclusive(async()=>{});
  t.mock.timers.tick(59999);assert.equal(object.exports,1);
  t.mock.timers.tick(1);await assert.rejects(reader.read(),/stream expired/);
  reader.releaseLock();await object.exclusive(async()=>{});
  assert.equal(object.exports,0);assert.equal(object.responseBytes,0);
  assert.equal(store.row(name),undefined);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);
});

test('partial upload progress renews both leases past 120 seconds; a 60-second stall cleans stage and slot', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:1000});
  const h=installation(t),{object,store,stages}=h; let feed;
  const reading=deferred();
  const body=new ReadableStream({start(c){feed=c;},pull(){reading.resolve();}},{highWaterMark:0});
  const pending=object.fetch(request('/sync/applyChanges','A',body));
  await reading.promise;
  const stage=[...stages.keys()][0];
  for(let n=0;n<3;n++) {
    const renewed=deferred();h.onRenew=()=>renewed.resolve();
    t.mock.timers.tick(45000);feed.enqueue(new Uint8Array([1]));
    await renewed.promise;await object.exclusive(async()=>{});
    assert.ok(store.row(stage).expires>Date.now());
    assert.equal(store.row(stage).len,0,'sub-block progress renews without rewriting blocks');
    await object.alarm(); assert.ok(store.row(stage));
  }
  feed.close();assert.equal((await pending).status,200);
  assert.equal(stages.size,0);assert.equal(object.starting,null);assert.equal(object.inflight,0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);
  await object.exclusive(async()=>object.retireRound());

  const waiting=deferred();
  const stalled=new ReadableStream({start(c){feed=c;},pull(){waiting.resolve();}},{highWaterMark:0});
  const blocked=object.fetch(request('/sync/applyChanges','A',stalled));
  await waiting.promise;
  t.mock.timers.tick(60000);assert.equal((await blocked).status,503);
  assert.equal(stages.size,0);assert.equal(object.starting,null);assert.equal(object.inflight,0);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,0);
});

// Exercise the real service publisher with a byte ABI and real host SQLite.
// This specifically covers inactive-command cleanup in BlockRuntime.run().
const {ServiceRuntime,nativeExecute}=await import(new URL('../worker/service.mjs',import.meta.url));
function serviceRuntime(store,operation,active=()=>0) {
  const r=runtime(store,operation);
  Object.setPrototypeOf(r,ServiceRuntime.prototype);
  Object.assign(r.instance.exports,{headers_len:()=>0,failed:()=>r.logicalFailure?1:0,active});
  return r;
}
test('maintenance keeps SQL faults and metadata damage fatal, and requires rollback for account damage',t=>{
  for(const fault of ['SQL','metadata missing','metadata shape','other command','unrolled damage']) {
    const h=host(t),{store}=h,collection=file(store,key('collection',90),new Uint8Array([1]),1000,true);
    store.put('metadata',0,new Uint8Array(BLOCK));
    store.sql.exec("UPDATE files SET len=1 WHERE name='metadata'");
    const name=fault.startsWith('metadata')?'metadata':collection;
    if(fault==='metadata shape') store.sql.exec('UPDATE blocks SET data=? WHERE file=?',new Uint8Array([1]),name);
    else if(fault!=='SQL') store.sql.exec('DELETE FROM blocks WHERE file=?',name);
    if(fault==='SQL') h.fault=(query,values)=>{
      if(query.startsWith('SELECT data FROM blocks') && values[0]===name) throw Error('missing block');
    };
    const r=serviceRuntime(store,r=>{
      try {r.read(name,0,new Uint8Array(1));assert.fail('expected damaged read');}
      catch {r.logicalFailure=fault!=='unrolled damage';}
      return r.logicalFailure?503:200;
    });
    assert.throws(()=>r.run(fault==='other command'?10:13,[],1001),/missing block|block shape/,fault);
    assert.equal(r.poisoned,true,fault);assert.equal(r.files.size,0,fault);
    h.fault=null;
  }
});
test('inactive service commands publish metadata and files before base cleanup',t=>{
  const {store}=host(t), candidate=key('collection',91);
  const r=serviceRuntime(store,r=>{
    store.create(candidate,r.now); r.write(candidate,0,new Uint8Array([9]));r.entry(candidate).publish=true;
    r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;return 200;
  });
  const result=r.run(10,[],1000);
  assert.equal(result.failed,false);assert.equal(r.files.size,0);
  assert.equal(store.row(candidate).expires,null);assert.equal(store.page(candidate,0,1)[0],9);
  assert.equal(store.page('metadata',0,1)[0],7);
});
test('failed service mutation rolls back private files but publishes accounting and preserves earlier round pages',t=>{
  const {store}=host(t), collection=file(store,key('collection',92),new Uint8Array([1]),1000,true),candidate=key('collection',93);
  const r=serviceRuntime(store,(r,command)=>{
    if(command===1) {r.write(collection,0,new Uint8Array([2]));return 200;}
    store.create(candidate,r.now);r.write(candidate,0,new Uint8Array([9]));r.entry(candidate).publish=true;
    r.write(collection,0,new Uint8Array([8]));r.entry(collection).publish=true;
    r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;r.logicalFailure=true;return 400;
  },()=>1);
  r.run(1,[],1000);assert.equal(r.run(10,[],1001).failed,true);
  assert.equal(store.row(candidate),undefined);assert.equal(store.page(collection,0,1)[0],1);
  assert.deepEqual(bytes(r,collection,1),[2]);assert.equal(store.page('metadata',0,1)[0],7);
  assert.equal(r.poisoned,false);
});


test('native finish rollback discards snapshot accounting; opcode 8 cancels only the restored original state',t=>{
  for (const active of [true,false]) for (const size of [128,2*BLOCK+128]) for (const status of [400,403,409]) {
    const {store}=host(t), collection=file(store,key('collection',101),new Uint8Array([1]),1000,true);
    const retained=file(store,key('collection',102),new Uint8Array([4]),1000,true);
    const snapshot=key('collection',103),stage=file(store,key('stage',104),new Uint8Array([6]));
    // Byte 0 models the stage row; every page also contains a snapshot reference
    // and a generation marker, so mixing post-snapshot and original pages fails.
    const original=new Uint8Array(size).fill(3),postSnapshot=new Uint8Array(size).fill(9);
    for(let at=0;at<size;at+=BLOCK) {
      original.set(new TextEncoder().encode(retained),at+8);
      postSnapshot.set(new TextEncoder().encode(snapshot),at+8);
    }
    original[0]=1;postSnapshot[0]=1;
    let cancellations=0;
    const r=serviceRuntime(store,(r,command)=>{
      r.logicalFailure=false;
      if(command===0) {r.write('metadata',0,original);r.entry('metadata').publish=true;}
      if(command===1) r.write(collection,0,new Uint8Array([2]));
      if(command===15) {
        assert.deepEqual(bytes(r,collection,1),[1]);
        store.create(snapshot,r.now);r.write(snapshot,0,new Uint8Array([5]));r.entry(snapshot).publish=true;
        r.entry(retained).retire=true;
        r.write('metadata',0,postSnapshot);r.entry('metadata').publish=true;
      }
      if(command===2) {
        assert.deepEqual(bytes(r,'metadata',size),[...postSnapshot]);
        r.write(collection,0,new Uint8Array([9]));r.entry(collection).publish=true;
        // The rejected accounting changes only block 0, on top of snapshot
        // references and generations that the outer transaction will undo.
        r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;
        r.logicalFailure=true;return status;
      }
      if(command===8) {
        cancellations++;
        assert.deepEqual(bytes(r,'metadata',size),[...original],'cancel must read only restored metadata');
        r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;
      }
      return 200;
    },()=>r.finishing ? Number(active) : 1);
    r.run(0,[],1000);
    const used=store.sql.exec('SELECT bytes FROM usage').one().bytes;
    r.run(1,[],1000);r.finishing=true;
    const result=nativeExecute(r,'/sync/finish',stage,'header',1001);
    assert.equal(result.status,status);assert.equal(result.failed,true);assert.equal(result.active,active);
    assert.equal(r.poisoned,false);assert.equal(r.privatePage,null);
    assert.equal(store.row(snapshot),undefined);assert.equal(store.page(collection,0,1)[0],1);
    assert.equal(store.row(retained).expires,null);assert.equal(store.page(retained,0,1)[0],4);
    assert.deepEqual(bytes(r,'metadata',size),[...original]);
    assert.equal(cancellations,0);assert.equal(store.page('metadata',0,size)[0],1);
    // Match fetch's finally: cancel stage authority before retiring its spool.
    assert.equal(r.run(8,[stage],1002).status,200);
    if(!active) assert.equal(r.files.size,0);
    store.retireStage(stage);
    const cancelled=original.slice();cancelled[0]=7;
    assert.equal(cancellations,1);assert.deepEqual(bytes(r,'metadata',size),[...cancelled]);
    assert.equal(store.page('metadata',0,size)[0],7,'7 comes only from opcode 8 on original metadata');
    assert.equal(Buffer.from(bytes(r,'metadata',size)).includes(Buffer.from(snapshot)),false);
    assert.equal(store.row(stage),undefined);assert.equal(store.nextExpiry(),undefined);
    assert.equal(store.row('metadata').len,size);
    assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,used-BLOCK);
    assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file NOT IN (SELECT name FROM files)').one().n,0);
    assert.equal(store.sql.exec('SELECT count(*) AS n FROM blocks').one().n*BLOCK,used-BLOCK);
    assert.equal(store.sql.exec('PRAGMA integrity_check').one().integrity_check,'ok');
    if(active) assert.deepEqual(bytes(r,collection,1),[2]);
  }
});

test('200 operator rollback preserves event bytes and only publishes its journal',t=>{
  const {store}=host(t), old=file(store,key('collection',111),new Uint8Array([1]),1000,true);
  const candidate=key('collection',112),event=new TextEncoder().encode('{"events":[{"outcome":"failure"}]}');
  const used=store.sql.exec('SELECT bytes FROM usage').one().bytes;
  const r=serviceRuntime(store,r=>{
    store.create(candidate,r.now);r.write(candidate,0,new Uint8Array([9]));r.entry(candidate).publish=true;
    r.entry(old).retire=true;
    r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;
    r.logicalFailure=true;return 200;
  });
  new Uint8Array(r.instance.exports.memory.buffer).set(event);
  r.instance.exports.output_len=()=>event.length;
  const result=r.run(40,[],1001);
  assert.equal(result.status,200);assert.equal(result.kind,0);assert.equal(result.failed,true);
  assert.equal(result.headers,null);assert.deepEqual(result.bytes,event);
  assert.equal(store.row(candidate),undefined);assert.equal(store.row(old).expires,null);
  assert.equal(store.page('metadata',0,1)[0],7);assert.equal(r.privatePage,null);assert.equal(r.poisoned,false);
  assert.equal(store.sql.exec('SELECT bytes FROM usage').one().bytes,used+BLOCK);
});

test('caught private flush failure restores durable length and disarms publication',t=>{
  for (const at of [0,BLOCK-1]) {
    const h=host(t),name=file(h.store,key('stage',121),new Uint8Array([1]));
    const r=runtime(h.store,r=>{
      const write=h.store.writePrivate;
      h.store.writePrivate=()=>{throw Error('private write fault');};
      if(at===0) {
        r.write(name,at,new Uint8Array([9]));
        assert.throws(()=>r.flushPrivate(),/private write fault/);
      } else assert.throws(()=>r.write(name,at,new Uint8Array([9])),/private write fault/);
      h.store.writePrivate=write;
      assert.equal(r.entry(name).len,1);assert.equal(r.entry(name).base,1);assert.equal(r.privatePage,null);
      r.write('metadata',0,new Uint8Array([7]));r.entry('metadata').publish=true;
      return 200;
    });
    assert.equal(r.run(0,[],1001).status,200);assert.equal(r.poisoned,false);
    assert.equal(h.store.row(name).len,1);assert.equal(h.store.page(name,0,1)[0],1);
    assert.equal(h.store.page('metadata',0,1)[0],7);
  }
});

test('both password preparation and completion hide retained collection overlays',t=>{
  const {store}=host(t),collection=file(store,key('collection',131),new Uint8Array([1]),1000,true);
  const r=serviceRuntime(store,(r,command)=>{
    if(command===1) r.write(collection,0,new Uint8Array([2]));
    else assert.deepEqual(bytes(r,collection,1),[1]);
    return 200;
  },()=>1);
  r.run(1,[],1000);
  for(const command of [10,11]) {
    r.run(command,[],1001);assert.deepEqual(bytes(r,collection,1),[2]);
    assert.equal(store.page(collection,0,1)[0],1);
  }
});

for (const path of ['/api/login','/api/setup','/api/invitations/claim','/api/resets/claim','/sync/hostKey']) {
  for (const interrupted of ['abort','boundary fault']) {
    test(`${path} ${interrupted} clears pending proof without retiring an active round`,async t=>{
      const h=installation(t),{object}=h,abort=new AbortController();
      assert.equal((await object.fetch(request('/sync/start'))).status,200);
      const round=object.round;
      h.onGet=()=>{
        if(h.pending) {
          if(interrupted==='abort') abort.abort();
          else throw Error('proof boundary fault');
        }
      };
      const native=path==='/sync/hostKey';
      const makeRequest=()=>native?request(path):new Request(`https://synthetic.invalid${path}`,{
        method:'POST',headers:{'meguri-binding-version':'2',origin:'https://synthetic.invalid','content-type':'application/json'},body:'{}',
      });
      const response=await object.fetch(new Request(makeRequest(),{signal:abort.signal}));
      assert.equal(response.status,interrupted==='abort'?400:503);
      assert.equal(h.pending,false);assert.equal(object.round,round);assert.equal(object.roundOwner,'A');
      assert.ok(h.ops.some(op=>op.command===20));assert.ok(!h.ops.some(op=>op.command===(native?3:11)));
      h.onGet=null;
      assert.equal((await object.fetch(makeRequest())).status,200);
      assert.equal(h.pending,false);assert.equal(object.round,round);
    });
  }
}

test('an unreadable round fence discards the runtime before the service error',async t=>{
  const h=installation(t),{object}=h;
  assert.equal((await object.fetch(request('/sync/start'))).status,200);
  h.onOperation=(command,result)=>{if(command===21)result.status=503;};
  const response=await object.fetch(new Request('https://synthetic.invalid/api/status',{
    headers:{'meguri-binding-version':'2'},
  }));
  assert.equal(response.status,503);assert.equal(object.round,null);assert.equal(object.worker,null);
  assert.equal(object.roundOwner,'');
});


const {initializeOperator}=await import(new URL('../worker/operator.mjs',import.meta.url));
test('operator rejection waits for durable journal confirmation before logging or failing initialization',async t=>{
  const {ctx}=host(t),syncing=deferred(),confirmed=deferred(),events=[];
  t.mock.method(console,'info',value=>events.push(JSON.parse(value)));
  let calls=0;
  ctx.storage.sync=async()=>{if(++calls===2){syncing.resolve();await confirmed.promise;}};
  const encode=value=>new TextEncoder().encode(JSON.stringify(value));
  const result={status:200,kind:0,bytes:encode({events:[{
    digest:'a'.repeat(43),command:'reopen',outcome:'failure',reason:'operation_failed',replayed:false,
  }]}),failed:true};
  const runtime={run:command=>command===42?{status:200,kind:0,bytes:encode({events:[]})}:result};
  const pending=initializeOperator({ctx,env:{MEGURI_MAINTENANCE:'synthetic'}},runtime);
  await syncing.promise;assert.deepEqual(events,[]);
  confirmed.resolve();assert.equal(await pending,false);
  assert.equal(events.length,1);assert.equal(events[0].reason,'operation_failed');
});


test('edge trusts only Cloudflare client addresses, groups IPv6 /64s and rejects internal spoofing', async () => {
  const {edgeFetch,effectiveClient}=await import('../worker/service.mjs');
  for(const [input,want] of [
    ['192.0.2.1','192.0.2.1'],['::ffff:192.0.2.1','192.0.2.1'],['::FFFF:c000:201','192.0.2.1'],
    ['2001:db8:1:2:3:4:5:6','2001:0db8:0001:0002::/64'],['2001:db8:1:2::7','2001:0db8:0001:0002::/64'],
    [null,'unknown'],['','unknown'],['192.0.2.01','unknown'],['256.0.0.1','unknown'],['127.1','unknown'],
    ['[::1]','unknown'],['::1%lo','unknown'],['::1:443, ::2','unknown'],['1::2::3','unknown'],
    ['1:2:3:4:5:6:7','unknown'],['1:2:3:4:5:6:7:8::','unknown'],[' 192.0.2.1','unknown'],
  ]) assert.equal(effectiveClient(input),want,String(input));
  let forwarded;
  const env={MEGURI:{getByName:()=>({fetch:async r=>{forwarded=r;return new Response('ok');}})}};
  for(const key of ['meguri-client','meguri-binding-version','meguri-anything','x-meguri-internal-client']) {
    forwarded=null;
    assert.equal((await edgeFetch(new Request('https://worker.test/health',{headers:{[key]:'spoof'}}),env)).status,400);
    assert.equal(forwarded,null);
  }
  assert.equal((await edgeFetch(new Request('https://worker.test/health',{headers:{
    'cf-connecting-ip':'::ffff:192.0.2.1','x-forwarded-for':'203.0.113.8',forwarded:'for=203.0.113.8',
  }}),env)).status,200);
  assert.equal(forwarded.headers.get('meguri-client'),'192.0.2.1');
  assert.equal(forwarded.headers.has('x-forwarded-for'),false);
  assert.equal(forwarded.headers.has('forwarded'),false);
  for(const value of [undefined,'not-an-ip']) {
    await edgeFetch(new Request('https://worker.test/health',{headers:value?{'cf-connecting-ip':value}:{}}),env);
    assert.equal(forwarded.headers.get('meguri-client'),'unknown');
  }
});

test('small native and service bodies expire at ten seconds despite dripped progress', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:1000});
  for(const path of [
    ...['hostKey','meta','download','start','chunk','sanityCheck2','finish','abort'].map(p=>'/sync/'+p),
    '/api/setup','/api/login','/api/password','/api/invitations/claim','/api/resets/claim',
    '/oauth/token','/api/mcp/authorization/preview','/api/me/browse/page','/mcp',
  ]) {
    const h=installation(t),waiting=deferred();let feed;
    const body=new ReadableStream({start(c){feed=c;},pull(){waiting.resolve();}},{highWaterMark:0});
    const pending=h.object.fetch(request(path,'A',body));
    await waiting.promise;
    for(let n=0;n<3;n++) {
      t.mock.timers.tick(3000);feed.enqueue(new Uint8Array([1]));
      await h.object.exclusive(async()=>{});
    }
    t.mock.timers.tick(1000);
    const response=await pending;
    assert.equal(response.status,400,path);assert.match(await response.text(),/invalid_request/);
    assert.equal(h.stages.size,0,path);assert.equal(h.object.inflight,0);
    assert.equal(h.object.serviceInflight,0);assert.equal(h.object.anonymousInflight??0,0);
    assert.equal(h.object.anonymousServiceInflight??0,0);assert.equal(h.object.starting,null);
    assert.equal(h.store.nextExpiry(),undefined);
  }
});

test('readBody absolute deadline has an injectable clock and accepts completion before it', async t => {
  for(const end of [9999,10000]) {
    const h=installation(t),stage=key('stage',99);h.store.create(stage,Date.now());
    let now=0,sent=false;
    const body=new ReadableStream({pull(c){
      if(!sent){sent=true;now=end;c.enqueue(new Uint8Array([1]));}else c.close();
    }},{highWaterMark:0});
    const req=request('/sync/meta','A',body),state={};
    assert.equal(await h.object.readBody(req,stage,16384,()=>({status:200}),state,false,10000,()=>now),end<10000?0:400);
    h.object.cancelBody(state);
  }
});

test('anonymous bodies reserve only two native and six service slots and release them on cancellation', async t => {
  const h=installation(t),{object}=h,held=[];
  const hold=async path=>{
    const waiting=deferred();let feed;
    const body=new ReadableStream({start(c){feed=c;},pull(){waiting.resolve();}},{highWaterMark:0});
    const done=object.fetch(request(path,'A',body));await waiting.promise;held.push({feed,done});
  };
  await hold('/sync/hostKey');await hold('/sync/hostKey');
  assert.equal((await object.fetch(request('/sync/hostKey'))).status,429);
  assert.equal((await object.fetch(request('/sync/meta'))).status,200);
  for(let n=0;n<6;n++)await hold('/api/login');
  assert.equal((await object.fetch(request('/api/setup'))).status,429);
  h.onOperation=(command,r)=>{if(command===16)r.owner='validated-account';};
  assert.equal((await object.fetch(request('/api/password'))).status,200);
  assert.equal((await object.fetch(request('/sync/meta'))).status,200);
  for(const item of held)item.feed.error(Error('synthetic cancellation'));
  for(const item of held)assert.equal((await item.done).status,503);
  assert.equal(object.anonymousInflight,0);assert.equal(object.anonymousServiceInflight,0);
  assert.equal(object.inflight,0);assert.equal(object.serviceInflight,0);assert.equal(h.stages.size,0);
  assert.equal(h.store.nextExpiry(),undefined);
});
