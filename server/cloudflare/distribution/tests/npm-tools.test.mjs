// SPDX-License-Identifier: MIT
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { mkdtemp, mkdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { versions, registryURL, templateNames, sha256, validateLock, validateBundle } from '../npm-tools.mjs';

function fixturePins() {
  const lock = { name: 'meguri-sync-cloudflare', version: '0.1.0', lockfileVersion: 3,
    packages: { '': { name: 'meguri-sync-cloudflare', version: '0.1.0', devDependencies: { wrangler: versions.wrangler } } } };
  const registry = { schema: 1, registry: registryURL };
  for (const name of ['wrangler', 'miniflare']) {
    const dist = { tarball: `${registryURL}${name}/-/${name}-${versions[name]}.tgz`, integrity: `sha512-${'A'.repeat(86)}==` };
    lock.packages[`node_modules/${name}`] = { version: versions[name], resolved: dist.tarball, integrity: dist.integrity };
    registry[name] = { name, version: versions[name], dist };
  }
  registry.wrangler.dependencies = { miniflare: versions.miniflare };
  return { lock, registry };
}

test('only exact official registry identities and SHA512 locks are admitted', () => {
  const { lock, registry } = fixturePins();
  validateLock(lock, registry);
  for (const change of [
    value => { value.lock.packages['node_modules/wrangler'].resolved = 'https://registry.npmjs.org.attacker.invalid/a.tgz'; },
    value => { value.lock.packages['node_modules/wrangler'].integrity = 'sha1-insecure'; },
    value => { value.registry.wrangler.dependencies.miniflare = '^5.0.0'; },
    value => { value.lock.packages['node_modules/miniflare'].version = '0.0.0'; },
    value => { value.lock.packages['node_modules/local'] = { link: true }; },
    value => { value.lock.packages['node_modules/nested/node_modules/miniflare'] = { ...value.lock.packages['node_modules/miniflare'], version: '0.0.0' }; },
  ]) {
    const changed = structuredClone({ lock, registry }); change(changed);
    assert.throws(() => validateLock(changed.lock, changed.registry));
  }
});

async function bundle(root, change = () => {}) {
  const { lock, registry } = fixturePins();
  const content = new Map();
  for (const name of templateNames) {
    if (['package-lock.json', 'registry-verification.json', 'wrangler-notices.txt'].includes(name)) continue;
    content.set(name, await readFile(new URL(`../template/${name}`, import.meta.url)));
  }
  content.set('package-lock.json', Buffer.from(JSON.stringify(lock)));
  content.set('registry-verification.json', Buffer.from(JSON.stringify(registry)));
  content.set('wrangler-notices.txt', Buffer.from('synthetic MIT tooling notice'));
  content.set('worker/index.mjs', Buffer.from('// SPDX-License-Identifier: MIT\nexport default {};'));
  content.set('worker/storage.mjs', Buffer.from('// SPDX-License-Identifier: MIT\nexport class Storage {}'));
  content.set('worker/engine.wasm', Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]));
  content.set('public/index.html', Buffer.from('<html>synthetic index</html>'));
  content.set('notices/web-third-party.txt', Buffer.from('synthetic third-party license\n'));
  content.set('notices/web-runtime.txt', Buffer.from('synthetic runtime license\n'));
  const banner = Buffer.from('/*!\nSPDX-License-Identifier: MIT\nsynthetic third-party license\n\nsynthetic runtime license\n\n*/');
  const pointer = Buffer.from('/*! SPDX-License-Identifier: MIT; licenses: ../../notices/web-third-party.txt, ../../notices/web-runtime.txt */\n');
  for (const name of ['main-abcdefgh', 'lazy-ijklmnop']) {
    content.set(`public/assets/${name}.js`, Buffer.concat([pointer, Buffer.from(`\nconsole.log('${name}');`)]));
  }
  content.set('public/assets/style-abcdefgh.css', Buffer.from('body { color: black; }'));
  const assets = [...content].filter(([name]) => name.startsWith('public/'))
    .map(([name, bytes]) => {
      const served = name.endsWith('.js') ? Buffer.concat([banner, bytes.subarray(pointer.length)]) : bytes;
      return { path: name.slice(6), bytes: served.length, sha256: sha256(served) };
    });
  content.set('assets.json', Buffer.from(JSON.stringify(assets)));
  change(content);
  const files = Object.fromEntries([...content].map(([name, bytes]) => [name, { bytes: bytes.length, sha256: sha256(bytes) }]));
  content.set('provenance.json', Buffer.from(JSON.stringify({ schema: 1, source_revision: 'a'.repeat(40), tools: versions, files })));
  content.set('SHA256SUMS', Buffer.from([...content].sort(([a], [b]) => a < b ? -1 : 1).map(([name, bytes]) => `${sha256(bytes)}  ${name}\n`).join('')));
  for (const [name, bytes] of content) {
    await mkdir(join(root, name, '..'), { recursive: true }); await writeFile(join(root, name), bytes);
  }
}

test('standalone verifier rejects tampering, extra files and omitted payloads', async () => {
  const root = await mkdtemp(join(tmpdir(), 'mg-bundle-'));
  try {
    await bundle(root); await validateBundle(root);
    await writeFile(join(root, 'unexpected.txt'), 'unlisted file');
    await assert.rejects(() => validateBundle(root));
    await rm(join(root, 'unexpected.txt'));
    await writeFile(join(root, 'public/index.html'), 'tampered');
    await assert.rejects(() => validateBundle(root));
    await bundle(root);
    await rm(join(root, 'worker/engine.wasm'));
    await assert.rejects(() => validateBundle(root));
  } finally { await rm(root, { recursive: true, force: true }); }
});


test('validator reconstructs original bytes without executing package modules', async () => {
  const root = await mkdtemp(join(tmpdir(), 'mg-independent-'));
  try {
    await bundle(root, content => content.set('prepare-assets.mjs', Buffer.from("throw Error('must never execute');")));
    await validateBundle(root);
    for (const change of [
      content => content.set('notices/web-runtime.txt', Buffer.from('changed notice')),
      content => content.set('public/assets/lazy-ijklmnop.js', Buffer.from('missing pointer')),
      content => {
        const assets = JSON.parse(content.get('assets.json'));
        assets[1].bytes++;
        content.set('assets.json', Buffer.from(JSON.stringify(assets)));
      },
    ]) {
      await bundle(root, change);
      await assert.rejects(() => validateBundle(root));
    }
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('preparation restores exact served bytes repeatedly and refuses unsafe inputs', async () => {
  const root = await mkdtemp(join(tmpdir(), 'mg-prepare-'));
  const run = (...args) => spawnSync(process.execPath, [join(root, 'prepare-assets.mjs'), ...args], { cwd: root, encoding: 'utf8' });
  try {
    await bundle(root);
    const { assets } = await validateBundle(root);
    for (let pass = 0; pass < 2; pass++) {
      const result = run(); assert.equal(result.status, 0, result.stderr);
      for (const asset of assets) {
        const bytes = await readFile(join(root, '.wrangler-assets/public', asset.path.slice(1)));
        assert.equal(bytes.length, asset.bytes); assert.equal(sha256(bytes), asset.sha256);
      }
    }
    assert.notEqual(run('../outside').status, 0);
    await writeFile(join(root, 'notices/web-runtime.txt'), 'changed notice');
    assert.notEqual(run().status, 0);
    await bundle(root);
    await rm(join(root, 'public/assets/lazy-ijklmnop.js'));
    await symlink(join(root, 'public/assets/main-abcdefgh.js'), join(root, 'public/assets/lazy-ijklmnop.js'));
    assert.notEqual(run().status, 0);
    await assert.rejects(() => validateBundle(root));
    await rm(join(root, 'public/assets/lazy-ijklmnop.js'));
    await bundle(root);
    await rm(join(root, '.wrangler-assets/public'), { recursive: true });
    await symlink(join(root, 'public'), join(root, '.wrangler-assets/public'));
    assert.notEqual(run().status, 0);
    assert.equal((await readFile(join(root, 'public/index.html'))).toString(), '<html>synthetic index</html>');
  } finally { await rm(root, { recursive: true, force: true }); }
});
