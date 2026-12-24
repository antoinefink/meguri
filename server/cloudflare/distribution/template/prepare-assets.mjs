// SPDX-License-Identifier: MIT
// Fixed local inputs only. No package imports, subprocesses, or network.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstat, mkdir, mkdtemp, readFile, readdir, realpath, rename, rm, writeFile } from 'node:fs/promises';
import { basename, dirname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

assert.equal(process.argv.length, 2, 'prepare-assets takes no arguments');
const root = dirname(fileURLToPath(import.meta.url));
const limit = 64 * 1024 * 1024;
async function noLinks(path) {
  assert(path === root || path.startsWith(root + sep), 'path outside package');
  if (path !== root) await noLinks(dirname(path));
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
  if (path === '/index.html' || path === '/card-frame.html') return true;
  if (typeof path !== 'string' || !path.startsWith('/assets/')) return false;
  const name = path.slice(8);
  return name.length <= 200 && !name.startsWith('.')
    && (/^card-math-[a-f0-9]{64}\.json$/.test(name)
      || /^[A-Za-z0-9_.-]+-[A-Za-z0-9_-]{8,}\.(js|css|png|woff2)$/.test(name));
}
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
// Resolve host ancestors (for example macOS /tmp), never the script itself.
const invoked = resolve(process.argv[1]);
const script = join(await realpath(dirname(invoked)), basename(invoked));
assert.equal(script, join(root, 'prepare-assets.mjs'), 'script path differs');
await regular(script);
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

// Reuse only an exact verified generation. Upgrades belong in a fresh package.
const cache = join(root, '.wrangler-assets');
try { await mkdir(cache); } catch (error) { if (error.code !== 'EEXIST') throw error; }
await noLinks(cache);
assert((await lstat(cache)).isDirectory());
const current = join(cache, 'public');
let exists = false;
try { await lstat(current); exists = true; } catch (error) { if (error.code !== 'ENOENT') throw error; }
if (exists) {
  try {
    assert.deepEqual(await inventory(current), names, 'existing output inventory differs');
    for (const [name, bytes] of output) {
      assert((await regular(join(current, name))).equals(bytes), 'existing output bytes differ');
    }
  } catch (error) {
    throw new Error('Existing asset output differs or is unsafe; deploy upgrades from a fresh verified package directory. Previous data was preserved.', { cause: error });
  }
} else {
  // The fresh sibling becomes public in one atomic rename, with no run directory.
  const next = await mkdtemp(join(cache, 'public-'));
  try {
    for (const [name, bytes] of output) {
      await mkdir(dirname(join(next, name)), { recursive: true });
      await writeFile(join(next, name), bytes, { flag: 'wx' });
    }
    await rename(next, current);
  } catch (error) {
    // Only this invocation's unpublished staging directory is ours to remove.
    await rm(next, { recursive: true, force: true });
    throw error;
  }
}
