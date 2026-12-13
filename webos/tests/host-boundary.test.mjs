/** Transport/authorization tests use a synthetic endpoint; native PDF fidelity is tested separately. */
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {webcrypto} from 'node:crypto';
import vm from 'node:vm';

class Element extends EventTarget {
  children=[];dataset={};
  append(...nodes){this.children.push(...nodes);}
  setAttribute(){} remove(){} showModal(){} close(){} focus(){}
  querySelector(){return null;}
}

async function fixture({write,resource=null,authorize:policy,rejectAck=false,temporary=false}={}){
  const origin='https://example.test',window=new EventTarget(),authority={};
  let frame,dirty=true,revision=1,next=0;const pending=new Map(),calls=[],writes=[];
  const state=()=>({hostDocumentVersion:1,hostOwnsDocuments:true,hostDocumentState:{active:'1',documents:[{id:'1',revision:String(revision),dirty,pendingSaves:pending.size}]}});
  const emit=value=>{const event=new Event('message');Object.defineProperties(event,{origin:{value:origin},source:{value:frame.contentWindow},data:{value}});window.dispatchEvent(event);};
  const endpoint={async request(method,args){
    calls.push({method,args});
    if(method==='ui.state')return state();
    assert.equal(method,'ui.documentHost');
    const {command,params={}}=args;
    if(command==='document.recoverySnapshot')return {version:1,revision:String(revision),data:btoa('%PDF-1.7\nsynthetic transport payload')};
    if(command==='file.new'||command==='file.open')return {id:1};
    if(command==='document.pendingSave')return {path:pending.get(params.ticket)?.path??null,document:1};
    if(command==='ui.hostSaveResult'){
      assert(pending.has(params.ticket));
      if(rejectAck&&params.outcome==='saved')return {saved:false};
      if(params.outcome==='unknown')throw Error('Unknown outcome remains pending');
      const old=pending.get(params.ticket);pending.delete(params.ticket);
      if(params.outcome==='saved')dirty=old.revision!==revision;
      return {saved:params.outcome==='saved',clean:!dirty};
    }
    if(command==='file.save'||command==='file.saveAs'){
      const ticket=++next;pending.set(ticket,{path:params.path,revision});
      queueMicrotask(()=>emit({type:'pdfcraft:save',id:'pdfcraft-save-'+ticket,documentId:'1',revision:String(revision),
        name:'Report.pdf',bytes:new ArrayBuffer(1),saveAs:command==='file.saveAs',documentSave:true,operation:command}));
      return {pendingSave:ticket};
    }
    if(command==='test.edit'){dirty=true;revision++;return {edited:true};}
    if(command==='ui.backstage')return {};
    return {};
  }};
  const document=Object.assign(new EventTarget(),{createElement(tag){const node=new Element();node.tagName=tag;if(tag==='iframe'){frame=node;node.contentWindow={pdfcraft:endpoint,focus(){},postMessage(){}};}return node;}});
  const context=vm.createContext({window,document,location:{origin,href:origin+'/'},URL,AbortController,DOMException,setTimeout,clearTimeout,
    structuredClone,Blob,ArrayBuffer,Uint8Array,TextEncoder,TextDecoder,btoa,queueMicrotask,crypto:webcrypto,
    MutationObserver:class{observe(){} disconnect(){}}});
  const module=new vm.SourceTextModule(await readFile(new URL('../index.mjs',import.meta.url),'utf8'),{context});
  await module.link(async name=>name==='./style.css'?new vm.SyntheticModule([],()=>{},{context}):
    new vm.SourceTextModule(await readFile(new URL('../'+name.slice(2),import.meta.url),'utf8'),{context}));
  await module.evaluate();
  const view=module.namespace.mount({instanceId:'view',sessionId:'session',profileId:'account-A',url:'/pdfcraft/index.html',authority,resource,
    authorize:async(candidate,target)=>policy?policy(candidate,target):candidate===authority,
    files:{temporary,check(){},async version(){return {sha256:'b'.repeat(64)};},async read(){return {sha256:'b'.repeat(64),data:new Uint8Array([1])};},
      async write(path,bytes,previous){writes.push({path,previous});return write?write(path,bytes,previous):{sha256:'a'.repeat(64)};}}});
  emit({type:'pdfcraft:ready'});await view.ready;calls.length=0;
  const request=(command,args={},resourceId=view.fileBinding.snapshot().path||'draft:1')=>({instanceId:'view',sessionId:'session',documentId:'1',resourceId,command,args});
  const status=()=>view.element.children.find(child=>child.tagName==='footer').children[0].textContent;
  return {view,calls,writes,authority,request,pending,endpoint,status,emit};
}

test('caller and exact instance/session/resource authorization precede native dispatch',async t=>{
  const f=await fixture();t.after(()=>f.view.dispose());
  await assert.rejects(f.view.execute(f.request('test.edit')),/authorization/i);
  await assert.rejects(f.view.execute(f.request('test.edit'),{}),/denied/i);
  await assert.rejects(f.view.execute({...f.request('test.edit'),sessionId:'other'},f.authority),/target/i);
  await assert.rejects(f.view.execute(f.request('test.edit',{},'other.pdf'),f.authority),/denied|resource/i);
  assert.equal(f.calls.length,0);
});

test('Save As adopts a confirmed binding and subsequent Save uses its server revision',async t=>{
  const f=await fixture();t.after(()=>f.view.dispose());
  const result=await f.view.execute(f.request('file.saveAs',{path:'Documents/Report.pdf'}),f.authority);
  assert.equal(result.path,'Documents/Report.pdf');assert.equal(f.view.fileBinding.snapshot().revision,'a'.repeat(64));
  await f.view.execute(f.request('file.save',{path:result.path}),f.authority);
  assert.deepEqual(f.writes,[{path:result.path,previous:null},{path:result.path,previous:'a'.repeat(64)}]);
  assert.equal(f.pending.size,0);
});

test('public document commands cannot impersonate a durable storage acknowledgement',async t=>{
  const f=await fixture();t.after(()=>f.view.dispose());
  for(const command of ['ui.hostSaveResult','document.pendingSave','document.openResult','ui.hostPause','document.restoreSnapshot']){
    await assert.rejects(f.view.execute(f.request(command,{ticket:1,outcome:'saved',path:'Documents/Fake.pdf'}),f.authority),/Desktop/);
  }
  assert.equal(f.calls.length,0);assert.equal(f.writes.length,0);
});

test('name collision leaves the old identity and unsaved work intact',async t=>{
  const f=await fixture({write:async()=>{throw Object.assign(Error('Name collision'),{status:409});}});t.after(()=>f.view.dispose());
  await assert.rejects(f.view.execute(f.request('file.saveAs',{path:'Documents/Exists.pdf'}),f.authority),/collision/);
  assert.equal(f.view.fileBinding.snapshot().path,null);assert.equal((await f.view.inspect()).dirty,true);
  assert.equal(f.pending.size,0);
});

test('unknown server outcome retains the native pending save and refuses a duplicate write',async t=>{
  const f=await fixture({write:async()=>{throw Object.assign(Error('Connection interrupted'),{outcome:'unknown'});}});t.after(()=>f.view.dispose());
  await assert.rejects(f.view.execute(f.request('file.saveAs',{path:'Documents/Maybe.pdf'}),f.authority),/interrupted/);
  assert.equal(f.pending.size,1);assert.equal(f.view.fileBinding.snapshot().path,null);
  await f.view.inspect();
  assert.match(f.status(),/outcome is unknown/i);
  assert.equal(await f.view.requestClose(),false);
});

test('an edit during storage remains dirty after its earlier version is acknowledged',async t=>{
  let release,entered;const waiting=new Promise(resolve=>{entered=resolve;});
  const f=await fixture({write:async()=>{entered();return new Promise(resolve=>{release=()=>resolve({sha256:'a'.repeat(64)});});}});t.after(()=>f.view.dispose());
  const save=f.view.execute(f.request('file.saveAs',{path:'Documents/Report.pdf'}),f.authority);await waiting;
  await f.endpoint.request('ui.documentHost',{command:'test.edit'});release();await save;
  assert.equal((await f.view.inspect()).dirty,true);assert.equal(f.view.fileBinding.snapshot().path,'Documents/Report.pdf');
  assert.match(f.status(),/unsaved changes/i);
  assert.doesNotMatch(f.status(),/saved to your account/i);
});

test('an unacknowledged native ticket cannot publish the account binding after Storage returns',async t=>{
  const f=await fixture({rejectAck:true});t.after(()=>f.view.dispose());
  await assert.rejects(f.view.execute(f.request('file.saveAs',{path:'Documents/Unacknowledged.pdf'}),f.authority),/acknowledge/);
  assert.equal(f.writes.length,1);assert.equal(f.view.fileBinding.snapshot().path,null);assert.equal(f.pending.size,1);
  assert.equal((await f.view.inspect()).dirty,true);
});

test('Save As cannot reuse the current file, including a native save ticket',async t=>{
  const f=await fixture();t.after(()=>f.view.dispose());
  const path='Documents/Report.pdf';
  await f.view.execute(f.request('file.saveAs',{path}),f.authority);
  const binding=f.view.fileBinding.snapshot();
  await f.view.execute(f.request('test.edit'),f.authority);
  await assert.rejects(f.view.execute(f.request('file.saveAs',{path}),f.authority),/different name/i);
  // The embedded File menu sends a native ticket independently of view.execute.
  await f.endpoint.request('ui.documentHost',{command:'file.saveAs',params:{path}});
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(f.pending.size,0);
  assert.deepEqual(f.writes,[{path,previous:null}]);
  assert.deepEqual(f.view.fileBinding.snapshot(),binding);
  assert.equal((await f.view.inspect()).dirty,true);
  await f.view.execute(f.request('file.save',{path}),f.authority);
  assert.equal(f.writes[1].previous,binding.revision);
  assert.equal((await f.view.inspect()).dirty,false);
});

for(const temporary of [true,false]){
  test((temporary?'Guest':'Account')+' edit replaces a stale save and waits for the next confirmation',async t=>{
    const f=await fixture({temporary});t.after(()=>f.view.dispose());
    const path='Documents/Report.pdf';
    const saved=temporary?/saved in this tab/i:/saved to your account/i;
    await f.view.execute(f.request('file.saveAs',{path}),f.authority);
    assert.match(f.status(),saved);
    await f.view.execute(f.request('test.edit'),f.authority);
    assert.match(f.status(),/unsaved changes/i);
    assert.doesNotMatch(f.status(),saved);
    await f.view.execute(f.request('file.save',{path}),f.authority);
    assert.match(f.status(),saved);
  });
}

test('Guest Save As keeps the folder and rejects the original after suffix completion',async t=>{
  const f=await fixture({temporary:true});t.after(()=>f.view.dispose());
  const path='Documents/Report.PDF';
  await f.view.execute(f.request('file.saveAs',{path}),f.authority);
  await f.view.execute(f.request('test.edit'),f.authority);
  const document=(await f.view.inspect()).documents[0];
  f.emit({type:'pdfcraft:document-request',document:document.id,revision:document.revision,command:'file.saveAs'});
  await new Promise(resolve=>setImmediate(resolve));
  const [,body,actions]=f.view.element.children.at(-1).children;
  const label=body.children[0],input=label.children[0];
  assert.match(label.textContent,/My files/i);
  assert.match(input.value,/^Documents\/Report copy[.]pdf$/i);
  const save=actions.children.find(button=>button.textContent==='Save');
  input.value='Documents/Report';
  save.dispatchEvent(new Event('click'));
  assert.match(body.children.at(-1).textContent,/different name/i);
  assert.deepEqual(f.writes,[{path,previous:null}]);
  input.value='Documents/Revision';
  save.dispatchEvent(new Event('click'));
  await new Promise(resolve=>setImmediate(resolve));
  assert.match(f.writes[1].path,/^Documents\/Revision[.]pdf$/i);
  assert.equal(f.writes[1].previous,null);
});
