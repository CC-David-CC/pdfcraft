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

async function fixture({write,resource=null,authorize:policy,rejectAck=false,temporary=false,pdf=null}={}){
  const origin='https://example.test',window=new EventTarget(),authority={};
  let frame,dirty=true,revision=1,next=0;const pending=new Map(),calls=[],writes=[];
  const state=()=>({hostDocumentVersion:1,hostOwnsDocuments:true,hostDocumentState:{active:'1',documents:[{id:'1',revision:String(revision),dirty,pendingSaves:pending.size}]}});
  const emit=value=>{const event=new Event('message');Object.defineProperties(event,{origin:{value:origin},source:{value:frame.contentWindow},data:{value}});window.dispatchEvent(event);};
  const endpoint={async request(method,args){
    calls.push({method,args});
    if(method==='ui.state')return pdf ? {...state(),dialog:pdf.dialog,
      active:{doc:1,page:pdf.page,selected_pages:pdf.selected},documents:[{doc:1,active:true,pages:pdf.angles.length}]} : state();
    assert.equal(method,'ui.documentHost');
    const {command,params={}}=args;
    if(pdf && command==='document.inspect')return {id:1,pages:pdf.angles.map(rotation=>({rotation}))};
    if(pdf && (command==='view.next_page'||command==='view.previous_page')){
      pdf.page+=command==='view.next_page'?pdf.step:-pdf.step;
      return {ran:command};
    }
    if(pdf && (command==='page.rotate'||command==='page.rotate_ccw')){
      if(!pdf.noop){
        const increment=command==='page.rotate'?90:270;
        for(const page of pdf.selected.length?pdf.selected:[pdf.page])pdf.angles[page-1]=(pdf.angles[page-1]+increment)%360;
        dirty=true;revision++;
      }
      return {ran:command};
    }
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

// Exercise the WebOS controls through the same synthetic native endpoint.
async function pagesFixture(t,options={}){
  const pdf={page:2,selected:[],angles:[0,0,0],step:1};
  const gates=[];
  const f=await fixture({pdf,temporary:!!options.guest,authorize:async (caller,target)=>{
    gates.push(target);
    return caller===f.authority && (options.allow?.(target.operation,pdf)??true);
  }});
  t.after(()=>f.view.dispose());
  const group=f.view.element.children.find(node=>node.className==='webos-pdfcraft-pages');
  const activate=async (root,label)=>{
    const button=root.children.find(n=>n.textContent===label);
    assert.ok(button,label);
    button.dispatchEvent(new Event('click'));
    await new Promise(resolve=>setImmediate(resolve));
  };
  const tap=label=>activate(group,label);
  const dialog=()=>f.view.element.children.at(-1);
  const choose=label=>activate(dialog().children.at(-1),label);
  const note=()=>group.children.at(-1).textContent;
  return {...f,pdf,gates,tap,dialog,choose,note};
}

test('Navigation uses the native spread and stops at the boundary',async t=>{
  const f=await pagesFixture(t,{guest:true});
  f.pdf.page=1;f.pdf.step=2;
  await f.tap('Next page');
  assert.match(f.note(),/3 of 3/);
  await f.tap('Next page');
  await f.tap('Previous page');
  assert.match(f.note(),/1 of 3/);
  assert.deepEqual(f.gates.map(x=>x.operation),['view.next_page','view.previous_page']);
  assert.equal(f.writes.length,0);
});

test('A confirmed turn edits one page under its original file authority and leaves Save explicit',async t=>{
  const f=await pagesFixture(t);
  const path='Reports/Agenda.pdf';
  await f.view.execute(f.request('file.saveAs',{path}),f.authority);
  const revision=f.view.fileBinding.snapshot().revision;
  f.gates.length=0;
  await f.tap('Rotate page…');
  assert.match(f.dialog().children[0].textContent,/page 2/);
  await f.choose('90° right');
  assert.deepEqual(f.pdf.angles,[0,90,0]);
  assert.match(f.note(),/page 2 rotated right/i);
  assert.match(f.status(),/unsaved/i);
  assert.deepEqual(f.gates.map(x=>x.operation),['document.inspect','page.rotate','document.inspect']);
  assert.ok(f.gates.every(x=>x.resourceId===path&&x.documentId==='1'&&x.instanceId==='view'&&x.sessionId==='session'));
  assert.equal(f.view.fileBinding.snapshot().revision,revision);
  assert.equal(f.writes.length,1);
  await f.tap('Rotate page…');await f.choose('90° left');
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  assert.match(f.note(),/rotated left/i);
});

test('A cancelled, busy, or multi-page selection never dispatches a turn',async t=>{
  const f=await pagesFixture(t,{guest:true});
  await f.tap('Rotate page…');await f.tap('Next page');
  await f.choose('Cancel');
  assert.equal(f.pdf.page,2);
  f.pdf.selected=[1,2];await f.tap('Rotate page…');
  assert.match(f.note(),/selection/i);
  f.pdf.selected=[];f.pdf.dialog='preferences';await f.tap('Next page');
  assert.match(f.note(),/finish/i);
  assert.equal(f.gates.length,0);
});

test('A page change during authorization cancels the edit even on the same document',async t=>{
  const f=await pagesFixture(t,{allow(command,pdf){if(command==='page.rotate')pdf.page=3;}});
  await f.tap('Rotate page…');await f.choose('90° right');
  assert.match(f.note(),/page changed/i);
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  assert.ok(!f.calls.some(x=>x.args.command==='page.rotate'));
});

test('The control cannot bypass rejected authority or retry as a raw native command',async t=>{
  const f=await pagesFixture(t,{allow:command=>command!=='page.rotate_ccw'});
  await f.tap('Rotate page…');await f.choose('90° left');
  assert.match(f.note(),/denied/i);
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  assert.ok(!f.calls.some(x=>x.args.command==='page.rotate_ccw'));
});

test('A handled command is not a rotation unless the native angle changed',async t=>{
  const f=await pagesFixture(t);
  f.pdf.noop=true;
  await f.tap('Rotate page…');await f.choose('90° right');
  assert.match(f.note(),/could not verify/i);
  assert.deepEqual(f.pdf.angles,[0,0,0]);
});

test('Navigation is unavailable while a save outcome or a session pause is pending',async t=>{
  const f=await pagesFixture(t);
  f.pending.set(1,{});
  await f.tap('Next page');
  assert.equal(f.pdf.page,2);
  f.pending.clear();await f.view.inspect();
  const lease=await f.view.lifecycle.quiesce();
  await f.tap('Next page');
  assert.equal(f.gates.length,0);
  lease.release();
  // The native unpause is acknowledged asynchronously.
  await new Promise(resolve=>setImmediate(resolve));
  await f.tap('Next page');
  assert.equal(f.pdf.page,3);
});
