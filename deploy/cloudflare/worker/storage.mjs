// SPDX-License-Identifier: MIT
// Platform block binding. This module does not interpret protocol or account JSON.
export const BLOCK = 65536;
const FILE_MAX = 64 * 1024 * 1024;
const DIRTY_MAX = 16 * 1024 * 1024;
// 64 KiB blobs occupy about 17 SQLite pages. Keep physical headroom for
// fragmentation and indexes, plus one file each for stages and metadata.
const STORAGE_MAX = 768 * 1024 * 1024;
const TEMP_MS = 120000;
const decoder = new TextDecoder('utf-8', { fatal: true });
const identifier = /^(metadata|(?:collection|stage|blob|response)-[A-Za-z0-9_-]{43})$/;
function checked(n, maximum = FILE_MAX) {
  if (!Number.isSafeInteger(n) || n < 0 || n > maximum) throw Error('binding bounds');
  return n;
}
// Only confirmed file damage has this type; SQL failures retain their identity.
export class FileCorruption extends Error {
  constructor(file, message) { super(message); this.file = file; }
}
export class Storage {
  constructor(ctx) {
    this.ctx = ctx;
    this.sql = ctx.storage.sql;
    this.sql.exec('CREATE TABLE IF NOT EXISTS binding_version(id INTEGER PRIMARY KEY, version INTEGER NOT NULL)');
    this.sql.exec('INSERT OR IGNORE INTO binding_version VALUES(1,1)');
    if (this.sql.exec('SELECT version FROM binding_version WHERE id=1').one().version !== 1) throw Error('binding version');
    this.sql.exec('CREATE TABLE IF NOT EXISTS files(name TEXT PRIMARY KEY, len INTEGER NOT NULL, expires INTEGER)');
    this.sql.exec('CREATE INDEX IF NOT EXISTS files_expiry ON files(expires) WHERE expires IS NOT NULL');
    this.sql.exec('CREATE TABLE IF NOT EXISTS blocks(file TEXT NOT NULL, id INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(file,id)) WITHOUT ROWID');
    this.sql.exec('CREATE TABLE IF NOT EXISTS usage(id INTEGER PRIMARY KEY, bytes INTEGER NOT NULL)');
    this.sql.exec('INSERT OR IGNORE INTO usage VALUES(1,0)');
    this.sql.exec("INSERT OR IGNORE INTO files VALUES('metadata',0,NULL)");
  }
  row(name) {
    if (!identifier.test(name)) throw Error('binding name');
    return this.sql.exec('SELECT len,expires FROM files WHERE name=?', name).toArray()[0];
  }
  capacity(bytes, name) {
    checked(bytes, STORAGE_MAX);
    const used = this.sql.exec('SELECT bytes FROM usage WHERE id=1').one().bytes;
    let maximum = STORAGE_MAX;
    if (name !== 'metadata' && used + bytes > STORAGE_MAX - 2 * FILE_MAX) {
      const metadata = this.sql.exec("SELECT count(*) AS n FROM blocks WHERE file='metadata'").one().n * BLOCK;
      maximum -= Math.max(0, FILE_MAX - metadata);
      if (!name?.startsWith('stage-')) {
        const stages = this.sql.exec("SELECT count(*) AS n FROM (SELECT 1 FROM blocks WHERE file>='stage-' AND file<'stage.' LIMIT ?)", FILE_MAX / BLOCK).one().n * BLOCK;
        maximum -= Math.max(0, FILE_MAX - stages);
      }
    }
    if (used + bytes > maximum) throw Error('storage budget');
  }
  page(name, id, len) {
    if (id * BLOCK >= len) return new Uint8Array(BLOCK);
    const row = this.sql.exec('SELECT data FROM blocks WHERE file=? AND id=?', name, id).toArray()[0];
    if (!row) {
      if (id * BLOCK < len) throw new FileCorruption(name, 'missing block');
      return new Uint8Array(BLOCK);
    }
    const data = new Uint8Array(row.data);
    if (data.length !== BLOCK) throw new FileCorruption(name, 'block shape');
    return data;
  }
  put(name, id, data) {
    if (data.length !== BLOCK) throw Error('block shape');
    const exists = this.sql.exec('SELECT 1 FROM blocks WHERE file=? AND id=?', name, id).toArray().length;
    if (!exists) {
      this.capacity(BLOCK, name);
      this.sql.exec('UPDATE usage SET bytes=bytes+? WHERE id=1', BLOCK);
    }
    this.sql.exec('INSERT INTO blocks VALUES(?,?,?) ON CONFLICT(file,id) DO UPDATE SET data=excluded.data', name, id, data.slice().buffer);
  }
  create(name, now) {
    if (!identifier.test(name) || name === 'metadata') throw Error('binding name');
    this.capacity(0, name);
    this.sql.exec('INSERT INTO files VALUES(?,0,?)', name, now + TEMP_MS);
  }
  writePrivate(name, at, input, now) {
    const row = this.row(name);
    if (!row || row.expires === null || row.expires <= now) throw Error('private file lease');
    checked(at); checked(input.length); checked(at + input.length);
    if (!input.length) return;
    this.ctx.storage.transactionSync(() => {
      const zero = new Uint8Array(BLOCK);
      for (let id = Math.ceil(row.len / BLOCK); id < Math.floor(at / BLOCK); id++) this.put(name, id, zero);
      for (let j = 0; j < input.length;) {
        const id = Math.floor(at / BLOCK), offset = at % BLOCK, n = Math.min(BLOCK - offset, input.length - j);
        const full = offset === 0 && n === BLOCK;
        const page = full ? input.subarray(j, j + n) : this.page(name, id, row.len).slice();
        if (!full) page.set(input.subarray(j, j + n), offset);
        this.put(name, id, page);
        j += n; at += n;
      }
      this.sql.exec('UPDATE files SET len=max(len,?), expires=? WHERE name=?', at, now + TEMP_MS, name);
    });
  }
  sweep(now) {
    // Only binding-owned expiring files are candidates; live pointers have NULL
    // expiry and snapshots have independent bytes. No filename-pattern cleanup.
    const rows = this.sql.exec('SELECT name FROM files WHERE expires IS NOT NULL AND expires<=? ORDER BY expires LIMIT 32', now).toArray();
    this.ctx.storage.transactionSync(() => {
      let remaining = 128;
      for (const { name } of rows) {
        const ids = this.sql.exec('SELECT id FROM blocks WHERE file=? ORDER BY id LIMIT ?', name, remaining).toArray();
        if (ids.length) {
          this.sql.exec('DELETE FROM blocks WHERE file=? AND id<=?', name, ids.at(-1).id);
          this.sql.exec('UPDATE usage SET bytes=bytes-? WHERE id=1', ids.length * BLOCK);
          remaining -= ids.length;
        }
        if (!this.sql.exec('SELECT 1 FROM blocks WHERE file=? LIMIT 1', name).toArray().length) this.sql.exec('DELETE FROM files WHERE name=? AND expires<=?', name, now);
        if (!remaining) break;
      }
    });
  }
  nextExpiry() { return this.sql.exec('SELECT expires FROM files WHERE expires IS NOT NULL ORDER BY expires LIMIT 1').toArray()[0]?.expires; }
  retireResponse(name) {
    if (!name.startsWith('response-')) throw Error('response name');
    this.retirePrivate(name);
  }
  retireStage(name) {
    if (!name.startsWith('stage-')) throw Error('stage name');
    this.retirePrivate(name);
  }
  retirePrivate(name) {
    const row = this.row(name);
    if (!row) return;
    if (row.expires === null) throw Error('private lease');
    this.ctx.storage.transactionSync(() => {
      const count = this.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', name).one().n;
      this.sql.exec('DELETE FROM blocks WHERE file=?', name);
      this.sql.exec('DELETE FROM files WHERE name=?', name);
      this.sql.exec('UPDATE usage SET bytes=bytes-? WHERE id=1', count * BLOCK);
    });
  }
  resize(name, length, now) {
    checked(length);
    const row = this.row(name);
    if (!row || row.expires !== null && row.expires <= now) throw Error('file lease');
    const end = Math.ceil(length / BLOCK);
    const count = this.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=? AND id>=?', name, end).one().n;
    this.sql.exec('DELETE FROM blocks WHERE file=? AND id>=?', name, end);
    this.sql.exec('UPDATE usage SET bytes=bytes-? WHERE id=1', count * BLOCK);
    if (length < row.len && length % BLOCK) {
      const tail = this.page(name, end - 1, row.len).slice(); tail.fill(0, length % BLOCK); this.put(name, end - 1, tail);
    }
    for (let id = Math.ceil(row.len / BLOCK); id < end; id++) this.put(name, id, new Uint8Array(BLOCK));
    this.sql.exec('UPDATE files SET len=?,expires=? WHERE name=?', length, row.expires === null ? null : now + TEMP_MS, name);
  }
  readResponse(name, at, now) {
    const row = this.row(name);
    if (!row || row.expires === null || row.expires <= now) throw Error('response lease');
    if (at >= row.len) return null;
    const id = Math.floor(at / BLOCK), offset = at % BLOCK, n = Math.min(BLOCK - offset, row.len - at);
    return this.page(name, id, row.len).slice(offset, offset + n);
  }
}
export class BlockRuntime {
  constructor(wasm, store) {
    this.store = store; this.files = new Map(); this.now = 0; this.privatePage = null; this.checkpoint = null; this.poisoned = false;
    const view = (p, n) => {
      checked(p, 96 * 1024 * 1024); checked(n, FILE_MAX);
      const memory = this.instance.exports.memory.buffer;
      if (p + n > memory.byteLength) throw Error('memory bounds');
      return new Uint8Array(memory, p, n);
    };
    const name = (p, n) => {
      if (n > 96) throw Error('binding name');
      const s = decoder.decode(view(p, n)); if (!identifier.test(s)) throw Error('binding name'); return s;
    };
    this.instance = new WebAssembly.Instance(wasm, { host: {
      now_ms: () => BigInt(this.now), monotonic_ms: () => performance.now(),
      entropy: (p, n) => { for (let j = 0; j < n; j += 65536) crypto.getRandomValues(view(p + j, Math.min(65536, n - j))); },
      // Expired rows may still own blocks during a partial sweep. Only an
      // absent row confirms complete reclamation; SQL errors remain errors.
      file_reclaimed: (p, n) => { try { return store.row(name(p, n)) ? 0 : 1; } catch { return -1; } },
      file_size: (p, n) => { try { return this.entry(name(p, n)).len; } catch { return -1; } },
      file_read: (p, n, at, out, length) => {
        try { this.read(name(p, n), at, view(out, length)); return 0; } catch { return 1; }
      },
      file_write: (p, n, at, input, length) => {
        try { this.write(name(p, n), at, view(input, length)); return 0; } catch { return 1; }
      },
      file_truncate: (p, n, length) => {
        try { this.truncate(name(p, n), length); return 0; } catch { return 1; }
      },
      file_create: (p, n) => {
        try { const key = name(p, n); store.create(key, this.now); this.files.set(key, { len: 0, base: 0, dirty: new Map(), fresh: true }); return 0; } catch { return 1; }
      },
      file_publish: (p, n) => { try { this.entry(name(p, n)).publish = true; return 0; } catch { return 1; } },
      file_retire: (p, n) => { try { this.retire(name(p, n)); return 0; } catch { return 1; } },
      file_copy: (p, n, q, m) => { try { this.copy(name(p, n), name(q, m)); return 0; } catch { return 1; } },
    }});
  }
  retire(name) {
    if (name === 'metadata') throw Error('metadata retirement');
    // Missing files are already reclaimed. Expired rows may still have blocks
    // in the bounded sweeper, which owns their remaining physical deletion.
    // A row-read fault must propagate; it cannot masquerade as either state.
    const row = this.store.row(name);
    if (!row || row.expires !== null && row.expires <= this.now) return;
    this.entry(name).retire = true;
  }
  entry(name) {
    let f = this.files.get(name);
    if (!f) {
      const row = this.store.row(name); if (!row) throw Error('missing file');
      if (row.expires !== null && row.expires <= this.now) throw Error('file lease');
      f = { len: checked(row.len), base: row.len, dirty: new Map(), fresh: row.expires !== null }; this.files.set(name, f);
    }
    return f;
  }
  read(name, at, output) {
    const f = this.entry(name); checked(at); checked(at + output.length);
    if (at + output.length > f.len) throw Error('short file');
    for (let j = 0; j < output.length;) {
      const id = Math.floor(at / BLOCK), offset = at % BLOCK, n = Math.min(BLOCK - offset, output.length - j);
      const page = this.page(name, f, id);
      output.set(page.subarray(offset, offset + n), j); at += n; j += n;
    }
  }
  write(name, at, input) {
    const f = this.entry(name); checked(at); checked(at + input.length);
    if (!input.length) return;
    if (f.fresh) {
      for (let j = 0; j < input.length;) {
        const id = Math.floor(at / BLOCK), offset = at % BLOCK, n = Math.min(BLOCK - offset, input.length - j);
        if (this.privatePage?.key !== name || this.privatePage.id !== id) {
          this.flushPrivate(); this.privatePage = { key: name, id, page: this.store.page(name, id, f.base).slice() };
        }
        this.privatePage.page.set(input.subarray(j, j + n), offset);
        at += n; j += n; f.len = Math.max(f.len, at);
        if (at % BLOCK === 0) this.flushPrivate();
      }
      return;
    }
    for (let j = 0; j < input.length;) {
      const id = Math.floor(at / BLOCK), offset = at % BLOCK, n = Math.min(BLOCK - offset, input.length - j);
      const prior = f.dirty.get(id);
      const shared = this.checkpoint?.get(name)?.dirty.get(id) === prior;
      if ((!prior || shared) && this.dirtyBytes() + BLOCK > DIRTY_MAX) throw Error('dirty budget');
      const page = prior && !shared ? prior : this.page(name, f, id).slice();
      page.set(input.subarray(j, j + n), offset); f.dirty.set(id, page); at += n; j += n;
    }
    f.len = Math.max(f.len, at);
  }
  page(name, f, id) {
    if (this.privatePage?.key === name && this.privatePage.id === id) return this.privatePage.page;
    const dirty = f.dirty.get(id); if (dirty) return dirty;
    const page = this.store.page(name, id, f.base);
    if (id * BLOCK < f.base && (id + 1) * BLOCK > f.base) {
      const tail = page.slice(); tail.fill(0, f.base % BLOCK); return tail;
    }
    return page;
  }
  flushPrivate() {
    const pending = this.privatePage; if (!pending) return;
    const f = this.files.get(pending.key);
    const n = Math.min(BLOCK, f.len - pending.id * BLOCK);
    try {
      this.store.writePrivate(pending.key, pending.id * BLOCK, pending.page.subarray(0, n), this.now);
      f.base = Math.max(f.base, f.len);
    } catch (e) {
      f.len = f.base;
      throw e;
    } finally { this.privatePage = null; }
  }
  truncate(name, length) {
    const f = this.entry(name); checked(length);
    if (f.fresh) {
      this.flushPrivate();
      this.store.ctx.storage.transactionSync(() => this.store.resize(name, length, this.now));
      f.len = length; f.base = length; return;
    }
    if (length < f.len) {
      for (const id of f.dirty.keys()) if (id * BLOCK >= length) f.dirty.delete(id);
      if (length % BLOCK) {
        const id = Math.floor(length / BLOCK), page = this.page(name, f, id).slice();
        if (this.dirtyBytes() + BLOCK > DIRTY_MAX) throw Error('dirty budget');
        page.fill(0, length % BLOCK); f.dirty.set(id, page);
      }
      f.base = Math.min(f.base, length);
    }
    f.len = length; f.truncated = true;
  }
  dirtyBytes(additional = null) {
    const pages = new Set();
    for (const files of [this.files, this.checkpoint, additional]) if (files) for (const f of files.values()) for (const page of f.dirty.values()) pages.add(page);
    return pages.size * BLOCK;
  }
  copy(source, destination) {
    this.flushPrivate();
    const a = this.entry(source), b = this.entry(destination);
    if (!b.fresh || b.len !== 0) throw Error('copy destination');
    this.store.ctx.storage.transactionSync(() => {
      const base = Math.min(a.base, a.len), end = Math.ceil(a.len / BLOCK);
      const count = this.store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=? AND id<?', source, Math.ceil(base / BLOCK)).one().n;
      this.store.capacity(count * BLOCK, destination);
      this.store.sql.exec('INSERT INTO blocks SELECT ?,id,data FROM blocks WHERE file=? AND id<?', destination, source, Math.ceil(base / BLOCK));
      const copied = this.store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?', destination).one().n;
      this.store.sql.exec('UPDATE usage SET bytes=bytes+? WHERE id=1', copied * BLOCK);
      if (base % BLOCK && base < a.len && !a.dirty.has(Math.floor(base / BLOCK))) this.store.put(destination, Math.floor(base / BLOCK), this.page(source, a, Math.floor(base / BLOCK)));
      const zero = new Uint8Array(BLOCK);
      for (let id = Math.ceil(base / BLOCK); id < end; id++) if (!a.dirty.has(id)) this.store.put(destination, id, zero);
      for (const [id, page] of a.dirty) if (id * BLOCK < a.len) this.store.put(destination, id, page);
      this.store.sql.exec('UPDATE files SET len=? WHERE name=?', a.len, destination);
    });
    b.len = a.len; b.base = a.len;
  }
  publish(status) {
    if (status >= 400) this.privatePage = null;
    else this.flushPrivate();
    const ready = [...this.files].filter(([key, f]) => f.publish && (status < 400 || key === 'metadata'));
    this.store.ctx.storage.transactionSync(() => {
      for (const [key, f] of ready) {
        const row = this.store.row(key); if (!row) throw Error('missing publication');
        if (row.expires !== null && row.expires <= this.now) throw Error('publication lease');
        if (f.truncated) {
          this.store.resize(key, Math.min(f.base, f.len), this.now);
        }
        const zero = new Uint8Array(BLOCK);
        for (let id = Math.ceil(f.base / BLOCK); id < Math.ceil(f.len / BLOCK); id++) if (!f.dirty.has(id)) this.store.put(key, id, zero);
        for (const [id, page] of f.dirty) if (id * BLOCK < f.len) this.store.put(key, id, page);
        this.store.sql.exec('UPDATE files SET len=?,expires=NULL WHERE name=?', f.len, key);
      }
      if (status < 400) for (const [key, f] of this.files) if (f.retire) {
        this.store.sql.exec('UPDATE files SET expires=? WHERE name=? AND name!=?', this.now + TEMP_MS, key, 'metadata');
      }
    });
    for (const [key, f] of ready) { f.dirty.clear(); f.base = f.len; f.fresh = false; f.truncated = false; f.publish = false; }
    if (status >= 400) {
      // Only metadata (admission buckets/stage cleanup) can commit an error.
      // Preserve pages from earlier successful round steps, never flags or
      // writes from this failed operation, including failures from outsiders.
      this.files = new Map([...(this.checkpoint ?? [])].filter(([key]) => key !== 'metadata'));
      return;
    }
    for (const [key, f] of this.files) {
      f.retire = false;
      if (key === 'metadata' || f.fresh || (!f.dirty.size && !f.truncated)) this.files.delete(key);
    }
  }
  run(command, fields, now) {
    if (this.poisoned) throw Error('retired runtime');
    this.now = checked(now, Number.MAX_SAFE_INTEGER);
    this.checkpoint = new Map([...this.files].map(([key, f]) => [key, { ...f, dirty: new Map(f.dirty) }]));
    try {
    const encoded = fields.map(s => new TextEncoder().encode(s));
    const n = encoded.reduce((sum, b) => sum + b.length + 4, 0);
    if (n > 16384) throw Error('control bounds');
    const x = this.instance.exports, p = x.input(n);
    if (!p && n) throw Error('control allocation');
    const data = new Uint8Array(x.memory.buffer, p, n), lengths = new DataView(data.buffer, p, n);
    let at = 0; for (const b of encoded) { lengths.setUint32(at, b.length, true); at += 4; data.set(b, at); at += b.length; }
    const status = x.op(command);
    this.publish(status);
    const active = Boolean(x.active());
    if (!active) this.files.clear();
    return { status, kind: x.kind(), active, original: x.original_size().toString(),
      bytes: new Uint8Array(x.memory.buffer, x.output(), x.output_len()).slice(),
      owner: decoder.decode(new Uint8Array(x.memory.buffer, x.identity(), x.identity_len())),
      file: decoder.decode(new Uint8Array(x.memory.buffer, x.file(), x.file_len())) };
    } catch (e) {
      // A failed SQL transaction must never be retried from armed overlays.
      this.poisoned = true; this.files.clear(); this.privatePage = null; throw e;
    } finally { this.checkpoint = null; }
  }
}
