// SPDX-License-Identifier: MIT
// No lifecycle scripts, npx, remote execution, or unpinned package commands.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { cp, lstat, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const registryURL = 'https://registry.npmjs.org/';
export const versions = { wrangler: '4.175.0', miniflare: '5.20261210.1' };
export const templateNames = ['wrangler.toml', 'package.json', '.dev.vars.example', '.gitignore',
  'LICENSE', 'DEPLOY.md', 'package-lock.json', 'wrangler-notices.txt', 'registry-verification.json', 'prepare-assets.mjs'];
export const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
// Independent reviewed literals: never derive these from package manifests or templates.
const executionPins = {
  'prepare-assets.mjs': '575a415a51492eb18a1ee5423f9517258cf055252a71e536cb816734e6badded',
  'wrangler.toml': '75d92ee8752a64f31c30b12793f2c4e4b566ba61c067340b73e3eff81be55249',
};
const json = async path => JSON.parse(await readFile(path, 'utf8'));
const jsonWrite = (path, value) => writeFile(path, JSON.stringify(value, null, 2) + '\n');

function command(program, args, cwd) {
  const result = spawnSync(program, args, { cwd, env: process.env, encoding: 'utf8',
    timeout: 180_000, maxBuffer: 16 * 1024 * 1024 });
  if (result.status !== 0 || result.error) {
    process.stderr.write(result.stderr ?? '');
    throw new Error(`${program} operation failed`);
  }
  return result.stdout;
}
export function validateLock(lock, registry) {
  assert.equal(lock.lockfileVersion, 3);
  assert.equal(lock.name, 'meguri-sync-cloudflare');
  assert.equal(lock.version, '0.1.0');
  assert.deepEqual(lock.packages[''].devDependencies, { wrangler: versions.wrangler });
  assert.equal(lock.packages[''].name, lock.name);
  assert.equal(lock.packages[''].version, lock.version);
  for (const [path, entry] of Object.entries(lock.packages)) {
    if (!path) continue;
    assert.match(path, /^node_modules\/(?:[A-Za-z0-9_@.-]+\/)*[A-Za-z0-9_@.-]+$/);
    assert(!path.split('/').some(part => part === '.' || part === '..'));
    assert.equal(entry.link, undefined);
    assert.equal(entry.inBundle, undefined);
    const url = new URL(entry.resolved);
    assert.equal(url.origin + '/', registryURL);
    assert.equal(url.username + url.password + url.search + url.hash, '');
    assert(url.pathname.endsWith('.tgz') && !entry.resolved.includes('%') && !entry.resolved.includes('/../'));
    assert.match(entry.integrity, /^sha512-[A-Za-z0-9+/]{86}==$/);
    assert.match(entry.version, /^[0-9][A-Za-z0-9.+-]*$/);
    if (path.endsWith('/miniflare')) assert.equal(entry.version, versions.miniflare);
    if (path.endsWith('/wrangler')) assert.equal(entry.version, versions.wrangler);
  }
  assert.equal(registry.schema, 1);
  assert.equal(registry.registry, registryURL);
  for (const name of ['wrangler', 'miniflare']) {
    const entry = lock.packages[`node_modules/${name}`], official = registry[name];
    assert.equal(entry.version, versions[name]);
    assert.equal(official.name, name);
    assert.equal(official.version, versions[name]);
    assert.equal(official.dist.tarball, entry.resolved);
    assert.equal(official.dist.integrity, entry.integrity);
  }
  assert.equal(registry.wrangler.dependencies.miniflare, versions.miniflare);
}

async function noLinks(path) {
  const parent = resolve(path, '..');
  if (parent !== path) await noLinks(parent);
  assert(!(await lstat(path)).isSymbolicLink(), 'package symlink');
}
async function regular(path) {
  await noLinks(resolve(path));
  const stat = await lstat(path);
  assert(stat.isFile() && !stat.isSymbolicLink() && stat.nlink === 1 && stat.size > 0 && stat.size <= 64 * 1024 * 1024,
    'expected a bounded nonempty regular file');
  return readFile(path);
}
async function filesUnder(root, prefix = '', depth = 0) {
  assert(depth <= 6, 'package directory nesting exceeded');
  const files = [];
  const names = await readdir(join(root, prefix));
  assert(names.length, 'empty package directory');
  for (const name of names.sort()) {
    assert.match(name, /^[A-Za-z0-9_.@-]{1,200}$/);
    assert(name !== '.' && name !== '..');
    const path = prefix ? `${prefix}/${name}` : name;
    const stat = await lstat(join(root, path));
    assert(!stat.isSymbolicLink(), 'package symlink');
    if (stat.isDirectory()) files.push(...await filesUnder(root, path, depth + 1));
    else { assert(stat.isFile(), 'special package file'); files.push(path); }
    assert(files.length <= 4096);
  }
  return files.sort();
}
function allowed(name) {
  return templateNames.includes(name) || ['assets.json', 'provenance.json', 'SHA256SUMS'].includes(name)
    || /^worker\/[A-Za-z0-9_][A-Za-z0-9_.-]*\.mjs$/.test(name) || name === 'worker/engine.wasm'
    || name === 'public/index.html' || name === 'public/card-frame.html'
    || /^public\/assets\/card-math-[a-f0-9]{64}\.json$/.test(name)
    || /^public\/assets\/[A-Za-z0-9_-][A-Za-z0-9_.-]*-[A-Za-z0-9_-]{8,}\.(js|css|png|woff2)$/.test(name)
    || /^licenses\/[A-Za-z0-9_][A-Za-z0-9_.-]*\.txt$/.test(name)
    || /^notices\/(web-runtime|web-dependencies|web-third-party|engine-dependencies)\.txt$/.test(name);
}

// Used before npm install and before isolated dev/browser checks execute package
// code. Reviewed execution pins supplement source-bound Rust comparison.
export async function validateBundle(root) {
  await noLinks(resolve(root));
  const files = await filesUnder(root);
  assert(files.every(allowed), 'package allowlist differs');
  const manifest = await json(join(root, 'provenance.json'));
  assert.equal(manifest.schema, 1);
  assert.match(manifest.source_revision, /^[a-f0-9]{40}$/);
  assert.deepEqual(manifest.tools, versions);
  assert.deepEqual(files, [...Object.keys(manifest.files), 'provenance.json', 'SHA256SUMS'].sort());
  const content = new Map();
  let total = 0;
  for (const name of files) {
    const bytes = await regular(join(root, name));
    content.set(name, bytes);
    total += bytes.length;
    assert(total <= 256 * 1024 * 1024);
    if (manifest.files[name]) assert.deepEqual(manifest.files[name], { bytes: bytes.length, sha256: sha256(bytes) });
  }
  const sums = files.filter(name => name !== 'SHA256SUMS')
    .map(name => `${sha256(content.get(name))}  ${name}\n`).join('');
  assert.equal(content.get('SHA256SUMS').toString(), sums);
  for (const [name, expected] of Object.entries(executionPins)) {
    assert(content.has(name), `missing pinned execution input: ${name}`);
    assert.equal(sha256(content.get(name)), expected, `reviewed execution pin differs: ${name}`);
  }
  const pkg = JSON.parse(content.get('package.json'));
  assert.deepEqual(pkg.devDependencies, { wrangler: versions.wrangler });
  assert.equal(pkg.scripts, undefined);
  assert.equal(pkg.type, 'module');
  assert.equal(pkg.engines, undefined);
  assert.equal(pkg.packageManager, undefined);
  assert.equal(content.get('.dev.vars.example').toString().split('\n').filter(line => line && !line.startsWith('#')).join('\n'), 'SETUP_SECRET=');
  validateLock(JSON.parse(content.get('package-lock.json')), JSON.parse(content.get('registry-verification.json')));
  const assets = JSON.parse(content.get('assets.json'));
  assert(Array.isArray(assets) && assets.length > 0 && assets.length < 4096);
  // Deliberately reconstruct here, without importing/executing any package module.
  const banner = Buffer.concat([Buffer.from('/*!\nSPDX-License-Identifier: MIT\n'),
    content.get('notices/web-third-party.txt'), Buffer.from('\n'),
    content.get('notices/web-runtime.txt'), Buffer.from('\n*/')]);
  const pointer = Buffer.from('/*! SPDX-License-Identifier: MIT; licenses: ../../notices/web-third-party.txt, ../../notices/web-runtime.txt */\n');
  let scripts = 0;
  for (const asset of assets) {
    assert.deepEqual(Object.keys(asset).sort(), ['bytes', 'path', 'sha256']);
    assert.equal(typeof asset.path, 'string');
    assert(allowed(`public${asset.path}`) && asset.path.startsWith('/'));
    assert.match(asset.sha256, /^[a-f0-9]{64}$/);
    assert(Number.isSafeInteger(asset.bytes) && asset.bytes > 0 && asset.bytes <= 64 * 1024 * 1024);
    let bytes = content.get(`public${asset.path}`);
    assert(bytes, 'asset missing from package');
    if (asset.path.endsWith('.js')) {
      scripts++;
      assert(bytes.subarray(0, pointer.length).equals(pointer), 'JS notice pointer differs');
      bytes = Buffer.concat([banner, bytes.subarray(pointer.length)]);
    }
    assert.equal(asset.bytes, bytes.length);
    assert.equal(asset.sha256, sha256(bytes));
  }
  assert(scripts > 0 && assets.some(a => a.path === '/index.html'));
  assert.deepEqual(files.filter(name => name.startsWith('public/')), assets.map(a => `public${a.path}`).sort());
  return { files, assets };
}

async function notices(root, lock) {
  const inventory = [], sections = [];
  for (const [path, entry] of Object.entries(lock.packages).sort(([a], [b]) => a.localeCompare(b, 'en'))) {
    if (!path) continue;
    const directory = join(root, path);
    let metadata;
    try { metadata = await json(join(directory, 'package.json')); }
    catch (error) {
      if (error.code !== 'ENOENT' || !entry.optional) throw error;
      inventory.push({ path, version: entry.version, optional_not_installed: true });
      continue;
    }
    const name = path.slice(path.lastIndexOf('node_modules/') + 'node_modules/'.length);
    assert.equal(metadata.name, name);
    assert.equal(metadata.version, entry.version);
    const texts = [], names = [];
    for (const file of (await readdir(directory)).sort()) {
      if (!/^(licen[sc]e|copying|notice|third[-_]?party[-_]?licen[sc]es?)([._-]|$)/i.test(file)) continue;
      const stat = await lstat(join(directory, file));
      if (stat.isDirectory()) continue;
      texts.push((await regular(join(directory, file))).toString('utf8'));
      names.push(file);
    }
    const present = texts.some(text => text.trim());
    inventory.push({ path, name, version: entry.version, integrity: entry.integrity,
      license: metadata.license ?? null, notice_files: names, license_text_present: present, tooling_only: true });
    sections.push(`\n===== ${name}@${entry.version} (${metadata.license ?? 'UNKNOWN'}) =====\n${texts.join('\n')
      || 'No full license text in this installed tooling archive. No dependency source or binary is redistributed; review this inventory before lock adoption.'}`);
  }
  return { inventory, text: 'Wrangler tooling acquisition notices. No node_modules source or binaries are redistributed.\n'
    + 'Includes complete packaged license/notice files when present; missing-text and optional-not-installed records require independent review.\n'
    + sections.join('\n') + '\n' };
}

const npmFlags = ['--ignore-scripts', '--no-audit', '--no-fund', '--fetch-retries=0', `--registry=${registryURL}`];
async function main(mode, source, output) {
  assert(['resolve', 'install'].includes(mode), 'expected resolve or install');
  await mkdir(output, { recursive: true });
  const work = '/tmp/npm-project';
  await mkdir(work); // Fresh container only; never reuse an ambient install.
  if (mode === 'resolve') {
    await cp(join(source, 'package.json'), join(work, 'package.json'));
    const registry = { schema: 1, registry: registryURL };
    for (const name of ['wrangler', 'miniflare']) {
      const official = JSON.parse(command('npm', ['view', `${name}@${versions[name]}`, '--json', ...npmFlags], work));
      assert.equal(official.name, name); assert.equal(official.version, versions[name]);
      registry[name] = { name, version: official.version,
        dist: { tarball: official.dist.tarball, integrity: official.dist.integrity } };
      if (name === 'wrangler') registry[name].dependencies = { miniflare: official.dependencies?.miniflare };
    }
    assert.equal(registry.wrangler.dependencies.miniflare, versions.miniflare);
    command('npm', ['install', '--package-lock-only', ...npmFlags], work);
    const lock = await json(join(work, 'package-lock.json'));
    validateLock(lock, registry);
    command('npm', ['ci', ...npmFlags], work);
    const report = await notices(work, lock);
    await cp(join(work, 'package-lock.json'), join(output, 'package-lock.json'));
    await jsonWrite(join(output, 'registry-verification.json'), registry);
    await jsonWrite(join(output, 'npm-inventory.json'), report.inventory);
    await writeFile(join(output, 'wrangler-notices.txt'), report.text);
  } else {
    const { files } = await validateBundle(source);
    for (const name of files) {
      await mkdir(join(work, name, '..'), { recursive: true });
      await cp(join(source, name), join(work, name));
    }
    await validateBundle(work);
    command('npm', ['ci', ...npmFlags], work);
    assert.equal((await json(join(work, 'node_modules/wrangler/package.json'))).version, versions.wrangler);
    assert.equal((await json(join(work, 'node_modules/miniflare/package.json'))).version, versions.miniflare);
    await cp(join(work, 'node_modules'), join(output, 'node_modules'), { recursive: true, verbatimSymlinks: true });
    await jsonWrite(join(output, 'install.json'), {
      schema: 1, package_sha256: sha256(await readFile(join(source, 'package.json'))),
      lock_sha256: sha256(await readFile(join(source, 'package-lock.json'))), tools: versions,
    });
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv.length !== 5) throw new Error('Usage: npm-tools.mjs resolve|install source output');
  await main(...process.argv.slice(2));
}
