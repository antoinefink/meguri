// SPDX-License-Identifier: MIT
// Fixed local inputs only. No package imports, subprocesses, or network.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstat, mkdir, mkdtemp, readFile, readdir, rename, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

assert.equal(process.argv.length, 2, 'prepare-assets takes no arguments');
const root = dirname(fileURLToPath(import.meta.url));
const limit = 64 * 1024 * 1024;
async function noLinks(path) {
  const parent = dirname(path);
  if (parent !== path) await noLinks(parent);
  assert(!(await lstat(path)).isSymbolicLink(), 'symlink refused');
}
async function regular(path) {
  await noLinks(path);
  const stat = await lstat(path);
  assert(stat.isFile() && stat.nlink === 1 && stat.size > 0 && stat.size <= limit, 'invalid asset input');
  const bytes = await readFile(path);
  assert.equal(bytes.length, stat.size, 'input changed during read');
  return bytes;
}
async function inventory(directory, prefix = '', depth = 0) {
  assert(depth <= 2, 'asset nesting exceeded');
  await noLinks(directory);
  assert((await lstat(directory)).isDirectory());
  const result = [];
  for (const name of (await readdir(directory)).sort()) {
    assert(/^[A-Za-z0-9_.-]{1,200}$/.test(name) && name !== '.' && name !== '..', 'unsafe asset name');
    const path = join(directory, name), stat = await lstat(path);
    assert(!stat.isSymbolicLink(), 'asset symlink refused');
    if (stat.isDirectory()) result.push(...await inventory(path, `${prefix}${name}/`, depth + 1));
    else { assert(stat.isFile() && stat.nlink === 1); result.push(`${prefix}${name}`); }
    assert(result.length < 4096);
  }
  assert(result.length > 0, 'empty asset directory');
  return result.sort();
}
function assetPath(path) {
  if (path === '/index.html') return true;
  if (typeof path !== 'string' || !path.startsWith('/assets/')) return false;
  const name = path.slice(8);
  return name.length <= 200 && !name.startsWith('.')
    && /^[A-Za-z0-9_.-]+-[A-Za-z0-9_-]{8,}\.(js|css|png|woff2)$/.test(name);
}
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
await noLinks(resolve(process.argv[1]));
assert.equal(resolve(process.argv[1]), join(root, 'prepare-assets.mjs'), 'script path differs');
await noLinks(root);
const assets = JSON.parse(await regular(join(root, 'assets.json')));
assert(Array.isArray(assets) && assets.length > 0 && assets.length < 4096);
const banner = Buffer.concat([Buffer.from('/*!\nSPDX-License-Identifier: MIT\n'),
  await regular(join(root, 'notices/web-third-party.txt')), Buffer.from('\n'),
  await regular(join(root, 'notices/web-runtime.txt')), Buffer.from('\n*/')]);
const pointer = Buffer.from('/*! SPDX-License-Identifier: MIT; licenses: ../../notices/web-third-party.txt, ../../notices/web-runtime.txt */\n');
const output = new Map();
let total = 0, scripts = 0;
for (const asset of assets) {
  assert.deepEqual(Object.keys(asset).sort(), ['bytes', 'path', 'sha256']);
  assert(assetPath(asset.path), 'asset path refused');
  assert.match(asset.sha256, /^[a-f0-9]{64}$/);
  assert(Number.isSafeInteger(asset.bytes) && asset.bytes > 0 && asset.bytes <= limit);
  const name = asset.path.slice(1);
  assert(!output.has(name), 'duplicate asset');
  let bytes = await regular(join(root, 'public', name));
  if (name.endsWith('.js')) {
    scripts++;
    assert(bytes.subarray(0, pointer.length).equals(pointer), 'JS notice pointer differs');
    bytes = Buffer.concat([banner, bytes.subarray(pointer.length)]);
  }
  assert.equal(bytes.length, asset.bytes, 'asset length differs');
  assert.equal(digest(bytes), asset.sha256, 'asset SHA256 differs');
  total += bytes.length;
  assert(total <= 256 * 1024 * 1024);
  output.set(name, bytes);
}
assert(scripts > 0 && output.has('index.html'));
const names = [...output.keys()].sort();
assert.deepEqual(await inventory(join(root, 'public')), names, 'unlisted public file');

// Build into a fresh sibling, then publish to Wrangler's fixed directory.
// Retain the preceding generation: never recursively delete an existing path.
const cache = join(root, '.wrangler-assets');
try { await mkdir(cache); } catch (error) { if (error.code !== 'EEXIST') throw error; }
await noLinks(cache);
assert((await lstat(cache)).isDirectory());
const current = join(cache, 'public');
let previous = false;
try { await lstat(current); previous = true; } catch (error) { if (error.code !== 'ENOENT') throw error; }
if (previous) {
  for (const name of await inventory(current)) {
    assert(assetPath(`/${name}`), 'unexpected previous output');
    await regular(join(current, name));
  }
}
const run = await mkdtemp(join(cache, 'run-'));
const next = join(run, 'next');
await mkdir(next);
for (const [name, bytes] of output) {
  await mkdir(dirname(join(next, name)), { recursive: true });
  await writeFile(join(next, name), bytes, { flag: 'wx' });
}
if (previous) await rename(current, join(run, 'previous'));
await rename(next, current);
