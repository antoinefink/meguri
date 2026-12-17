// SPDX-License-Identifier: MIT
// Miniflare-only RPC harness. This module is never in the deployment graph.
import { MeguriInstallation } from '../worker/index.mjs';
import { BLOCK } from '../worker/storage.mjs';
export { default } from '../worker/index.mjs';

export class TestInstallation extends MeguriInstallation {
  async abandonUpload(header, abort) {
    const signal = new AbortController();
    let sent = false, cancelled = false;
    const body = new ReadableStream({
      pull(c) {
        if (!sent) { sent = true; c.enqueue(new Uint8Array(BLOCK)); }
        else if (abort) signal.abort();
        else c.error(Error('synthetic abandonment'));
      },
      cancel() { cancelled = true; },
    }, { highWaterMark: 0 });
    // The second read occurs after the first block reached actual object
    // storage. Await fetch's finally, rather than a client-side fetch rejection.
    const response = await super.fetch(new Request('https://synthetic.meguri.test/sync/upload', {
      method: 'POST', headers: { 'meguri-binding-version': '2', 'anki-sync': header },
      body, signal: signal.signal,
    }));
    return { status: response.status, cancelled, inflight: this.inflight,
      stages: this.store.sql.exec("SELECT count(*) AS n FROM files WHERE name GLOB 'stage-*'").one().n };
  }
}
