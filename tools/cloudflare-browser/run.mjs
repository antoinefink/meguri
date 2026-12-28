// SPDX-License-Identifier: MIT
// One network=none container: unchanged production package, real workerd/SQLite
// DO and Chromium. Only allowlisted evidence crosses the tmpfs boundary.
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { cp, mkdir, open, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { spawn, spawnSync } from 'node:child_process';
import { request } from 'node:https';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { sha256, validateBundle, versions } from '/distribution-tools/npm-tools.mjs';
import { flows } from './flows.mjs';

const root = '/tmp/standalone', browserRoot = '/tmp/browser', state = '/tmp/state';
const origin = 'https://127.0.0.1:18787';
const report = { schema: 1, passed: false, cleanup: false, phase: 'inputs', checks: [],
  sqlite_databases: 0, counts: { total: 8, completed: 0, passed: 0, failed: 0 }, api: [] };
let worker, workerDone, stopping, workerError = false, cancelled = false, cleanupFailed = false;
const cancellation = new AbortController();
let setupSecret;
// No child output is retained: Wrangler bindings, browser errors and npm output
// can contain capabilities. Fixed phase names and API statuses are sufficient.
function command(program, args, cwd) {
  const result = spawnSync(program, args, { cwd, env: process.env, stdio: 'ignore', timeout: 120_000 });
  assert(!result.error && result.status === 0, 'local command failed');
}
function get(path) {
  return new Promise((resolve, reject) => {
    const req = request(origin + path, { rejectUnauthorized: false, timeout: 5000 }, res => {
      const chunks = []; let size = 0;
      res.on('data', chunk => {
        size += chunk.length;
        if (size > 64 * 1024 * 1024) res.destroy(Error('response too large'));
        else chunks.push(chunk);
      });
      res.on('error', reject);
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, bytes: Buffer.concat(chunks) }));
    });
    req.on('error', reject);
    req.on('timeout', () => req.destroy(Object.assign(Error('HTTPS timeout'), { code: 'ETIMEDOUT' })));
    req.end();
  });
}
async function stop() {
  if (!worker) return;
  if (stopping) return stopping;
  stopping = stopWorker();
  return stopping;
}
async function stopWorker() {
  const pid = worker.pid;
  if (!pid) { await workerDone; return; }
  // Wrangler spawns workerd; close the whole owned process group.
  function signal(value) { try { process.kill(-pid, value); } catch (error) { if (error.code !== 'ESRCH') throw error; } }
  let timeout;
  try {
    signal('SIGTERM');
    await Promise.race([workerDone, new Promise(resolve => { timeout = setTimeout(resolve, 5000); })]);
  } finally { clearTimeout(timeout); signal('SIGKILL'); await workerDone; }
}
function cancel() {
  cancelled = true;
  cancellation.abort();
  void stop().catch(() => { cleanupFailed = true; });
}
for (const signal of ['SIGTERM', 'SIGINT']) process.once(signal, cancel);
const deadline = setTimeout(cancel, 300_000);

try {
  assert.equal(process.version, 'v26.13.1');
  assert(!Object.keys(process.env).some(key => /^(CLOUDFLARE_|CF_API_|AWS_)/.test(key)));
  const { files, assets } = await validateBundle('/bundle');
  await mkdir(root, { mode: 0o700 });
  for (const name of files) {
    await mkdir(join(root, name, '..'), { recursive: true });
    await cp(join('/bundle', name), join(root, name));
  }
  await validateBundle(root);
  const install = JSON.parse(await readFile('/worker-deps/install.json', 'utf8'));
  assert.equal(install.schema, 1);
  assert.equal(install.package_sha256, sha256(await readFile(join(root, 'package.json'))));
  assert.equal(install.lock_sha256, sha256(await readFile(join(root, 'package-lock.json'))));
  assert.deepEqual(install.tools, versions);
  // Retain links internal to npm's installed graph, never alter the input install.
  await cp('/worker-deps/node_modules', join(root, 'node_modules'), { recursive: true, verbatimSymlinks: true });
  for (const name of ['wrangler', 'miniflare']) {
    assert.equal(JSON.parse(await readFile(join(root, 'node_modules', name, 'package.json'))).version, versions[name]);
  }
  const config = await readFile(join(root, 'wrangler.toml'), 'utf8');
  assert.match(config, /new_sqlite_classes\s*=\s*\["MeguriInstallation"\]/);
  await writeFile('/evidence/package.json', JSON.stringify({
    provenance_sha256: sha256(await readFile(join(root, 'provenance.json'))),
    worker_tools: versions, assets: assets.length,
  }, null, 2) + '\n');

  report.phase = 'offline-browser-dependencies';
  await mkdir(browserRoot, { mode: 0o700 });
  for (const name of ['package.json', 'package-lock.json']) {
    const bytes = await readFile('/frontend/' + name);
    assert.deepEqual(bytes, await readFile('/web-deps/' + name));
    await writeFile(join(browserRoot, name), bytes);
  }
  await cp('/web-deps/cache', '/tmp/npm-cache', { recursive: true });
  command('npm', ['ci', '--offline', '--ignore-scripts', '--no-audit', '--no-fund',
    '--engine-strict', '--fetch-retries=0', '--cache=/tmp/npm-cache'], browserRoot);
  await rm('/tmp/npm-cache', { recursive: true, force: true });
  const lock = JSON.parse(await readFile(join(browserRoot, 'package-lock.json')));
  const browserVersions = {};
  for (const name of ['@playwright/test', 'playwright', 'playwright-core']) {
    const installed = JSON.parse(await readFile(join(browserRoot, 'node_modules', name, 'package.json'))).version;
    assert.equal(installed, lock.packages['node_modules/' + name].version);
    browserVersions[name] = installed;
  }
  await writeFile('/evidence/browser-dependencies.json', JSON.stringify({
    lock_sha256: sha256(await readFile(join(browserRoot, 'package-lock.json'))), versions: browserVersions,
    browsers: JSON.parse(await readFile(join(browserRoot, 'node_modules/playwright-core/browsers.json'))),
  }, null, 2) + '\n');

  report.phase = 'https-worker-start';
  await mkdir('/tmp/tls', { mode: 0o700 });
  command('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
    '-subj', '/CN=localhost', '-addext', 'subjectAltName=DNS:localhost,IP:127.0.0.1',
    '-keyout', '/tmp/tls/key.pem', '-out', '/tmp/tls/cert.pem'], '/tmp/tls');
  setupSecret = randomBytes(32).toString('base64url');
  assert.match(setupSecret, /^[A-Za-z0-9_-]{43}$/);
  // Runtime fixture only. Never copied into the shipped package or evidence.
  await writeFile(join(root, '.dev.vars'), `SETUP_SECRET=${setupSecret}\n`, { mode: 0o600 });
  await mkdir(state, { mode: 0o700 });
  cancellation.signal.throwIfAborted();
  worker = spawn('node', [join(root, 'node_modules/wrangler/bin/wrangler.js'),
    'dev', '--local', '--ip', '127.0.0.1', '--port', '18787', '--inspector-port', '18788',
    '--local-protocol', 'https', '--https-key-path', '/tmp/tls/key.pem',
    '--https-cert-path', '/tmp/tls/cert.pem', '--persist-to', state,
    '--config', join(root, 'wrangler.toml')], {
    cwd: root, env: process.env, stdio: 'ignore', detached: true,
  });
  workerDone = new Promise(resolve => {
    worker.once('exit', resolve);
    worker.once('error', () => { workerError = true; resolve(); });
  });
  let health;
  const readyDeadline = Date.now() + 60_000;
  while (Date.now() < readyDeadline) {
    assert(!cancelled && !workerError && worker.exitCode === null && worker.signalCode === null);
    try { health = await get('/health'); break; }
    catch (error) {
      if (!['ECONNREFUSED', 'ECONNRESET', 'ETIMEDOUT', 'EPIPE'].includes(error.code)) throw error;
      await delay(200); // Listener readiness only. No HTTP assertion or flow retries.
    }
  }
  assert.equal(health?.status, 200);
  report.phase = 'production-assets';
  for (const asset of assets) {
    const frame = asset.path === '/card-frame.html';
    const response = await get(frame ? '/study/card-frame' : asset.path === '/index.html' ? '/' : asset.path);
    assert.equal(response.status, 200);
    assert.equal(response.headers['x-content-type-options'], 'nosniff');
    assert.equal(response.headers['referrer-policy'], 'no-referrer');
    assert.equal(response.headers['cache-control'], 'no-store');
    assert.equal(response.headers['x-frame-options'], frame ? undefined : 'DENY');
    assert.equal(response.headers['content-security-policy'], frame
      ? "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'"
      : "default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; frame-src 'self'; media-src 'self' blob:");
    if (frame) assert.equal(response.headers['content-type'], 'text/html; charset=utf-8');
    assert.equal(response.bytes.length, asset.bytes);
    assert.equal(sha256(response.bytes), asset.sha256);
  }
  report.phase = 'browser-launch';
  await flows({ origin, setupSecret, report, browserRoot, signal: cancellation.signal });
  report.phase = 'sqlite-durable-object';
  // Observe actual Miniflare DO persistence, without reading rows or injecting SQL.
  async function databases(directory) {
    for (const entry of await readdir(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name);
      if (entry.isDirectory()) await databases(path);
      else if (entry.isFile() && entry.name.endsWith('.sqlite')) {
        const file = await open(path, 'r');
        try {
          const bytes = Buffer.alloc(16); await file.read(bytes, 0, 16, 0);
          assert.equal(bytes.toString(), 'SQLite format 3\0'); report.sqlite_databases++;
        } finally { await file.close(); }
      }
    }
  }
  await databases(join(state, 'v3/do'));
  assert(report.sqlite_databases > 0);
  assert(!cancelled && !workerError && worker.exitCode === null && worker.signalCode === null);
  // Package remains a separately validated production input after fixture work.
  await validateBundle('/bundle');
  report.passed = true;
} catch {
  // Do not export thrown messages/stacks, DOM, URLs, credentials or bindings.
  report.failure = 'See phase and API statuses; fix the production contract or prepare the named offline inputs, then invoke a fresh run.';
  report.next = {
    inputs: 'Use an intact passing assembly with product/ and its matching npm-deps/ installed Wrangler graph.',
    'offline-browser-dependencies': 'Run sync-web-deps --install with the current frontend lock; the offline cache must contain every locked archive.',
    'https-worker-start': 'Check standalone Wrangler config/modules, local HTTPS support and SETUP_SECRET binding; no remote fallback is permitted.',
    'production-assets': 'The production Worker must serve every assets.json entry byte-for-byte, with the security headers.',
    'browser-launch': 'Run sync-web-image and sync-web-browser-install for the current locked Playwright graph.',
    setup: 'The setup fragment must clear before bootstrap, then the setup form must create the administrator and show Sign in.',
    'admin-login': 'Login must set a secure session and load Collection, storage and account-bound empty backup history.',
    'backup-storage-cloudflare': 'The backup storage API must return HTTP 200 with Durable Object status, and its page must expose no credential fields.',
    'admin-invitation': 'Accounts must list the administrator and create a same-origin one-time invitation link.',
    'member-claim-and-login': 'The invitation must create a member who can sign in and read their own Collection without admin navigation.',
    'backup-history-read': 'Refresh history must return the member account_id and an empty backups array, rendered as 0 backups available.',
    'browser-collection-read': 'Browse catalog, initial page and explicit search must return account-bound empty results through the unchanged typed frontend.',
    'logout-and-admin-member-action': 'Logout must clear the cookie; disabling the member must survive reload and reject subsequent member login.',
    'sqlite-durable-object': 'Wrangler must persist real SQLite DO files under the fresh --persist-to directory (v3/do).',
  }[report.phase];
  report.passed = false;
} finally {
  clearTimeout(deadline);
  try { await stop(); } catch { cleanupFailed = true; }
  setupSecret = undefined;
  const removed = await Promise.allSettled([root, browserRoot, state, '/tmp/tls', '/tmp/npm-cache']
    .map(path => rm(path, { recursive: true, force: true })));
  report.cleanup = !cleanupFailed && removed.every(result => result.status === 'fulfilled');
  if (!report.cleanup) report.passed = false;
  if (cancelled) { report.passed = false; report.failure = 'Cancelled or exceeded the five minute job deadline.'; }
  await writeFile('/evidence/browser.json', JSON.stringify(report, null, 2) + '\n');
  process.stderr.write(`Cloudflare browser: ${report.passed ? 'passed' : 'failed'} (${report.phase}); see evidence/browser.json\n`);
  process.exitCode = report.passed ? 0 : 1;
}
