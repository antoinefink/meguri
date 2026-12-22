// SPDX-License-Identifier: MIT
// TEST ENTRY ONLY. Production Wrangler points at worker/index.mjs. No HTTP
// route exposes these synthetic fixture and fault controls.
import worker, { TestInstallation as NativeInstallation } from './installation.mjs';
export default worker;
export class TestInstallation extends NativeInstallation {
  async directFetch(url, init) {
    // Invoke the DO entry point here; Miniflare's proxy fetch uses ingress.
    const response=await super.fetch(new Request(url,init));
    return {status:response.status,body:await response.text()};
  }
  async committedCollection(name) {
    return this.exclusive(async()=>{
      await this.boundary();
      const row=this.store.row(name);
      if (!name.startsWith('collection-') || !row || row.expires!==null) throw Error('fixture committed collection');
      const bytes=new Uint8Array(row.len);
      for (let at=0;at<bytes.length;at+=65536) bytes.set(this.store.page(name,at/65536,row.len).subarray(0,Math.min(65536,bytes.length-at)),at);
      return bytes;
    });
  }
  async metadata() {
    return this.exclusive(async()=>{
    await this.boundary();
    const row=this.store.row('metadata'),bytes=new Uint8Array(row.len);
    for (let at=0;at<bytes.length;at+=65536) bytes.set(this.store.page('metadata',at/65536,row.len).subarray(0,Math.min(65536,bytes.length-at)),at);
    return bytes;
    });
  }
  async replaceMetadata(bytes, preserveRound = false) {
    // Only the rollback regression preserves a round while aging recovery rows;
    // it never changes account authority or the retained collection bytes.
    return this.exclusive(async()=>{
    if (!preserveRound) this.retireRound();
    this.ctx.storage.transactionSync(()=>{
      const prior=this.store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=?','metadata').one().n;
      this.store.sql.exec('DELETE FROM blocks WHERE file=?','metadata');
      this.store.sql.exec('UPDATE usage SET bytes=bytes-? WHERE id=1',prior*65536);
      for (let at=0;at<bytes.length;at+=65536) {
        const page=new Uint8Array(65536);page.set(bytes.subarray(at,at+65536));this.store.put('metadata',at/65536,page);
      }
      this.store.sql.exec('UPDATE files SET len=? WHERE name=?',bytes.length,'metadata');
    });
    });
  }
  // Arms the fault once the next request body has been read in full, so it hits
  // that request's own publication instead of the admission before its body.
  failPublicationAfterBody() {this.failAfterBody=true;}
  failPublicationOnce() {
    const put=this.store.put.bind(this.store);
    this.store.put=(name,...args)=>{
      if(name==='metadata') {this.store.put=put;throw Error('synthetic publication fault');}
      return put(name,...args);
    };
  }
  run(command,fields=[]) {
    if(command===14 && fields[0]==='delete')this.browseCleanupCalls=(this.browseCleanupCalls??0)+1;
    return super.run(command,fields);
  }
  counters() {return {passwords:this.passwords,exports:this.exports,round:Boolean(this.round),owner:this.roundOwner,browseCleanupCalls:this.browseCleanupCalls??0};}
  async reserveStage() {
    return this.exclusive(async()=>{
    await this.boundary();
    const r=this.run(16,[JSON.stringify({method:'GET',path:'/api/status',query:'',origin:'https://worker.test',headers:{}})]);
    if(r.status!==200)throw Error('fixture admission failed');return r.file;
    });
  }
  exportCapacity(n) {this.exports=n;}
  async shortExport(path, token) {
    const read=this.store.readResponse.bind(this.store);
    this.store.readResponse=(...args)=>{this.store.readResponse=read;return null;};
    // Keep the real service/response/cleanup path, but inspect the body before
    // undici transports it. Discard bounded chunks without buffering the file.
    const response=await super.fetch(new Request(`https://worker.test${path}`,{
      headers:{'meguri-binding-version':'2',authorization:`Bearer ${token}`},
    }));
    const reader=response.body.getReader();let bodyRejected=false;
    try {while(!(await reader.read()).done) {}}
    catch {bodyRejected=true;}
    finally {reader.releaseLock();}
    return {status:response.status,bodyRejected};
  }
  watchBodies(n) {
    this.bodyWatch={remaining:n,stages:new Set()};
    this.bodyObserved=new Promise(resolve=>{this.bodyResolve=resolve;});
  }
  readBody(request,stage,...args) {
    // Observe actual reader progress even when a partial block stays buffered.
    // This instrumentation exists only in the test entry module.
    const watch=this.bodyWatch;
    if(watch && request.body) {
      const getReader=request.body.getReader.bind(request.body);
      request.body.getReader=(...options)=>{
        const reader=getReader(...options),read=reader.read.bind(reader);
        reader.read=async()=>{
          const result=await read();
          if(!result.done && result.value?.length && !watch.stages.has(stage)) {
            watch.stages.add(stage);
            if(--watch.remaining===0) {this.bodyWatch=null;this.bodyResolve();}
          }
          return result;
        };
        return reader;
      };
    }
    const read=super.readBody(request,stage,...args);
    if(!this.failAfterBody)return read;
    this.failAfterBody=false;
    return read.then(result=>{this.failPublicationOnce();return result;});
  }
  async bodiesObserved() {await this.bodyObserved;}
  async removeBlock(name,id) {
    return this.exclusive(async()=>{
      await this.boundary();
      return this.ctx.storage.transactionSync(()=>{
        const count=this.store.sql.exec('SELECT count(*) AS n FROM blocks WHERE file=? AND id=?',name,id).one().n;
        this.store.sql.exec('DELETE FROM blocks WHERE file=? AND id=?',name,id);
        this.store.sql.exec('UPDATE usage SET bytes=bytes-? WHERE id=1',count*65536);
        return count;
      });
    });
  }
  async maintenance() {return this.exclusive(async()=>{await this.maintain();await this.schedule();});}
  async sweep() {return this.exclusive(async()=>{await this.boundary();for(let n=0;n<8;n++)this.store.sweep(Date.now());await this.schedule();});}
  files() {return this.store.sql.exec('SELECT name,len,expires FROM files ORDER BY name').toArray();}
}
