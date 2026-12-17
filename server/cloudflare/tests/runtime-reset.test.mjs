// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes, createHash } from 'node:crypto';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { server, claim, Client, fixture } from './client.mjs';

for (const cleanupFault of [false, true]) {
  test(`in-place runtime replacement retires transfers and preserves grants (cleanup fault: ${cleanupFault})`, async t => {
    const dir=await mkdtemp(join(tmpdir(),'meguri-runtime-reset-'));
    const s=await server(join(dir,'state'),undefined,{harness:true,mcp:true});
    t.after(async()=>{await s.stop();await rm(dir,{recursive:true,force:true});});
    const control=await s.control();
    async function metadata(operation) {
      const path=join(dir,'metadata.sqlite');
      await writeFile(path,new Uint8Array(await control.metadata()));
      const db=new DatabaseSync(path);
      try {operation(db);} finally {db.close();}
      await control.replaceMetadata(new Uint8Array(await readFile(path)));
    }
    const claimed=await claim(s);assert.equal(claimed.status,201);
    const account=(await claimed.json()).data.id;
    const client=new Client(s);assert.equal((await client.login()).status,200);
    assert.equal((await client.call('/sync/upload',await fixture())).status,200);
    const access=randomBytes(32).toString('base64url'),grant=randomBytes(32).toString('base64url');
    const hash=createHash('sha256').update(access).digest();
    let grants,tokens;
    await metadata(db=>{
      const state=db.prepare('SELECT generation,epoch FROM accounts WHERE id=?').get(account);
      db.prepare('INSERT INTO cf_oauth_grants VALUES(?,?,?,?,?,?,1,?,?,0)').run(
        grant,account,state.generation,state.epoch,'https://chatgpt.com/oauth/client.json',`${s.origin}/mcp`,Date.now(),Date.now()+3600000);
      db.prepare("INSERT INTO cf_oauth_tokens VALUES(?,?,'access',?,0)").run(hash,grant,Date.now()+900000);
      grants=db.prepare('SELECT * FROM cf_oauth_grants').all();
      tokens=db.prepare('SELECT * FROM cf_oauth_tokens').all();
    });
    async function tool(name,args={}) {
      const response=await s.fetch('/mcp',{method:'POST',headers:{
        'content-type':'application/json',authorization:`Bearer ${access}`,
      },body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});
      assert.equal(response.status,200);
      return (await response.json()).result;
    }
    async function prepare(name) {
      const result=await tool(name);assert.equal(result.isError,false);return result.structuredContent;
    }
    const pending=await prepare('prepare_media_upload');
    const staged=await prepare('prepare_media_upload');
    const download=await prepare('download_collection');
    const audio=Buffer.alloc(834);
    Buffer.from([0xff,0xfb,0x90,0]).copy(audio,0);
    Buffer.from([0xff,0xfb,0x90,0]).copy(audio,417);
    const post=id=>s.fetch('/api/mcp/media-upload',{method:'POST',headers:{
      'content-type':'application/octet-stream',authorization:`Bearer ${id}`,
    },body:audio});
    assert.equal((await post(staged.upload_id)).status,200);
    await metadata(db=>assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_transfers').get().n,3));

    // A real host publication failure poisons and discards the retained engine
    // without disposing the installation or rerunning startup configuration.
    await control.failPublicationOnce();
    assert.equal((await s.fetch('/api/status')).status,503);
    if (cleanupFault) {
      await metadata(db=>db.exec('ALTER TABLE cf_oauth_transfers RENAME TO saved_transfers'));
      assert.equal((await s.fetch('/api/status')).status,503);
      await metadata(db=>{
        assert.equal(db.prepare('SELECT count(*) AS n FROM saved_transfers').get().n,3);
        assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_grants').all(),grants);
        db.exec('ALTER TABLE saved_transfers RENAME TO cf_oauth_transfers');
      });
    }
    // The first request on the replacement rejects an old ticket. Its rollback
    // must not undo the separately committed restart cleanup.
    assert.equal((await s.fetch('/api/mcp/collection-download',{
      headers:{authorization:`Bearer ${download.download_token}`},
    })).status,401);
    await metadata(db=>{
      assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_transfers').get().n,0);
      assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_upload_sizes').get().n,0);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_grants').all(),grants);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_tokens').all(),tokens);
    });
    assert.equal((await post(pending.upload_id)).status,401);
    assert.equal((await post(staged.upload_id)).status,401);
    const attached=await tool('create_note',{deck_id:'1',note_type_id:'10',fields:{Front:'Reset fixture'},
      uploads:[{upload_id:staged.upload_id,field:'Back'}]});
    assert.equal(attached.isError,true);
    assert.equal(attached.structuredContent.error.code,'attachment_unavailable');
    assert.equal((await post((await prepare('prepare_media_upload')).upload_id)).status,200);
    const fresh=await prepare('download_collection');
    const response=await s.fetch('/api/mcp/collection-download',{headers:{authorization:`Bearer ${fresh.download_token}`}});
    assert.equal(response.status,200);await response.arrayBuffer();
    const closedPending=await prepare('prepare_media_upload');
    const closedStaged=await prepare('prepare_media_upload');
    const closedDownload=await prepare('download_collection');
    assert.equal((await post(closedStaged.upload_id)).status,200);
    await control.failPublicationOnce();
    assert.equal((await s.fetch('/api/status')).status,503);
    await metadata(db=>db.exec('UPDATE installation SET closed=1 WHERE id=1'));
    const closedMetadata=new Uint8Array(await control.metadata());
    const closed=await s.fetch('/api/status');assert.equal(closed.status,503);
    assert.equal((await closed.json()).error.code,'admission_closed');
    // Replacement must neither clean transfers nor change any metadata while
    // closed, even across repeated requests. Reopening must still retire them.
    assert.equal((await post(closedPending.upload_id)).status,503);
    assert.deepEqual(new Uint8Array(await control.metadata()),closedMetadata);
    await metadata(db=>{
      assert.equal(db.prepare('SELECT closed FROM installation WHERE id=1').get().closed,1);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_grants').all(),grants);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_tokens').all(),tokens);
      assert.ok(db.prepare('SELECT count(*) AS n FROM cf_oauth_transfers').get().n>=3);
      db.exec('UPDATE installation SET closed=0 WHERE id=1');
    });
    // Use an old ticket as the first command: its rejection cannot roll back
    // replacement cleanup after an engine has been observed while closed.
    assert.equal((await post(closedPending.upload_id)).status,401);
    assert.equal((await post(closedStaged.upload_id)).status,401);
    assert.equal((await s.fetch('/api/mcp/collection-download',{
      headers:{authorization:`Bearer ${closedDownload.download_token}`},
    })).status,401);
    await metadata(db=>{
      assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_transfers').get().n,0);
      assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_upload_sizes').get().n,0);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_grants').all(),grants);
      assert.deepEqual(db.prepare('SELECT * FROM cf_oauth_tokens').all(),tokens);
    });
  });
}
