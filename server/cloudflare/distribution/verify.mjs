// SPDX-License-Identifier: MIT
// Actual standalone Wrangler and Worker. Run only in Docker with network=none.
import assert from 'node:assert/strict';
import { cp, mkdir, open, readFile, rm, writeFile } from 'node:fs/promises';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { request } from 'node:https';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { versions, sha256, validateBundle } from './npm-tools.mjs';

assert.equal(process.argv.length, 5);
const [bundle, deps, evidence] = process.argv.slice(2);
const root = '/tmp/standalone';
const report = { schema: 1, dry_run: false, https: false, health: false, setup: false, assets: 0, missing: false, passed: false };
await mkdir(evidence, { recursive: true });
let child;
const logs = [];

function signalGroup(workerProcess, signal) {
  if (!workerProcess?.pid) return;
  try { process.kill(-workerProcess.pid, signal); }
  catch (error) { if (error.code !== 'ESRCH') throw error; }
}
async function stop() {
  if (!child?.pid) return;
  const workerProcess = child;
  const exited = workerProcess.exitCode !== null || workerProcess.signalCode !== null
    ? Promise.resolve() : new Promise(resolve => workerProcess.once('exit', resolve));
  signalGroup(workerProcess, 'SIGTERM');
  const deadline = setTimeout(() => signalGroup(workerProcess, 'SIGKILL'), 5000);
  try { await exited; }
  finally { clearTimeout(deadline); signalGroup(workerProcess, 'SIGKILL'); }
}
async function start(args, logName) {
  const log = await open(join(evidence, logName), 'w'); logs.push(log);
  child = spawn('node', [join(root, 'node_modules/wrangler/bin/wrangler.js'), ...args], {
    cwd: root, env: { ...process.env, HOME: '/tmp/home', XDG_CONFIG_HOME: '/tmp/home/config',
      XDG_CACHE_HOME: '/tmp/home/cache', CI: 'true', WRANGLER_SEND_METRICS: 'false',
      npm_config_offline: 'true' }, stdio: ['ignore', log.fd, log.fd], detached: true,
  });
  const exited = new Promise((resolve, reject) => {
    child.once('error', reject); child.once('exit', (code, signal) => resolve({ code, signal }));
  });
  // Attach a rejection handler immediately, including while readiness is polled.
  exited.catch(() => {});
  return { exited };
}
function get(path) {
  return new Promise((resolve, reject) => {
    // Only the isolated loopback TLS listener has this certificate exception.
    const req = request({ hostname: '127.0.0.1', port: 18787, method: 'GET', path,
      rejectUnauthorized: false, timeout: 5000 }, res => {
      const chunks = []; let size = 0;
      res.on('data', chunk => { size += chunk.length; if (size > 64 * 1024 * 1024) res.destroy(Error('response too large')); else chunks.push(chunk); });
      res.on('error', reject);
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, bytes: Buffer.concat(chunks) }));
    });
    req.on('timeout', () => req.destroy(Object.assign(Error('HTTPS request timeout'), { code: 'ETIMEDOUT' })));
    req.on('error', reject); req.end();
  });
}
function secure(response, frame = false) {
  assert.equal(response.headers['x-content-type-options'], 'nosniff');
  assert.equal(response.headers['referrer-policy'], 'no-referrer');
  assert.equal(response.headers['cache-control'], 'no-store');
  assert.equal(response.headers['x-frame-options'], frame ? undefined : 'DENY');
  assert.equal(response.headers['content-security-policy'], frame
    ? "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'"
    : "default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; frame-src 'self'; media-src 'self' blob:");
  if (frame) assert.equal(response.headers['content-type'], 'text/html; charset=utf-8');
}
function api(response) {
  assert.equal(response.status, 200); secure(response);
  assert.match(response.headers['content-type'] ?? '', /^application\/json(?:;|$)/);
  assert.equal(response.headers['cache-control'], 'no-store');
  return JSON.parse(response.bytes);
}
async function ready() {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    assert(child.exitCode === null && child.signalCode === null, 'Wrangler exited before HTTPS readiness');
    try { return await get('/health'); }
    catch (error) {
      if (!['ECONNREFUSED', 'ECONNRESET', 'ETIMEDOUT', 'EPIPE'].includes(error.code)) throw error;
      await delay(200); // Transport readiness only; HTTP assertions never retry.
    }
  }
  throw Error('Wrangler HTTPS readiness deadline exceeded');
}

try {
  assert(!process.env.CLOUDFLARE_API_TOKEN && !process.env.CLOUDFLARE_API_KEY && !process.env.CLOUDFLARE_ACCOUNT_ID);
  const { files, assets } = await validateBundle(bundle);
  await mkdir(root);
  for (const name of files) {
    await mkdir(join(root, name, '..'), { recursive: true });
    await cp(join(bundle, name), join(root, name));
  }
  await validateBundle(root);
  const installed = JSON.parse(await readFile(join(deps, 'install.json'), 'utf8'));
  assert.equal(installed.package_sha256, sha256(await readFile(join(root, 'package.json'))));
  assert.equal(installed.lock_sha256, sha256(await readFile(join(root, 'package-lock.json'))));
  assert.deepEqual(installed.tools, versions);
  await cp(join(deps, 'node_modules'), join(root, 'node_modules'), { recursive: true, verbatimSymlinks: true });
  for (const name of ['wrangler', 'miniflare']) {
    const metadata = JSON.parse(await readFile(join(root, 'node_modules', name, 'package.json'), 'utf8'));
    assert.equal(metadata.version, versions[name]);
  }
  const config = ['--config', join(root, 'wrangler.toml')];
  const { exited: dry } = await start(['deploy', '--dry-run', '--outdir', '/tmp/dry-run', ...config], 'dry-run.log');
  const dryProcess = child;
  const timeout = setTimeout(() => signalGroup(dryProcess, 'SIGKILL'), 120_000);
  try { assert.deepEqual(await dry, { code: 0, signal: null }, 'Wrangler dry-run failed'); }
  finally { clearTimeout(timeout); await stop(); }
  report.dry_run = true;
  await writeFile(join(root, '.dev.vars'), `SETUP_SECRET=${randomBytes(32).toString('base64url')}\n`,
    { mode: 0o600, flag: 'wx' });
  // Dev repeats the approved preparation after dry-run; HTTPS must match the
  // original full-byte inventory, including reconstructed JS notice banners.
  await start(['dev', '--local', '--ip', '127.0.0.1', '--port', '18787',
    '--inspector-port', '18788', '--local-protocol', 'https',
    '--https-key-path', '/tls/key.pem', '--https-cert-path', '/tls/cert.pem',
    '--persist-to', '/tmp/state', ...config], 'dev.log');
  const health = api(await ready());
  assert(health && typeof health === 'object' && !Array.isArray(health) && Object.keys(health).length > 0);
  report.https = true; report.health = true;
  // Passkeys need a host name, and this origin is an IP address.
  assert.deepEqual(api(await get('/api/status')), { data: { deployment: 'cloudflare', setup_required: true, passkeys: false } }); report.setup = true;
  const index = assets.find(asset => asset.path === '/index.html'); assert(index);
  for (const asset of assets) {
    const frame = asset.path === '/card-frame.html';
    const response = await get(frame ? '/study/card-frame' : asset === index ? '/' : asset.path);
    assert.equal(response.status, 200, `asset route failed: ${asset.path}`); secure(response, frame);
    assert.equal(response.bytes.length, asset.bytes);
    assert.equal(sha256(response.bytes), asset.sha256, `asset bytes differ: ${asset.path}`);
    report.assets++;
  }
  for (const missing of ['/index.html', '/assets/meguri-does-not-exist.js', '/meguri-distribution-missing']) {
    const response = await get(missing); assert.equal(response.status, 404); secure(response);
  }
  report.missing = true; report.passed = true;
} catch (error) {
  // Failure messages contain only public logical package paths or fixed probes.
  report.error = error.message;
  process.exitCode = 1;
} finally {
  try { await stop(); }
  finally { await rm(join(root, '.dev.vars'), { force: true }); }
  await Promise.all(logs.map(log => log.close()));
  await writeFile(join(evidence, 'smoke.json'), JSON.stringify(report, null, 2) + '\n');
}
