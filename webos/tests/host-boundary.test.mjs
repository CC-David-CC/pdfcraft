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

async function fixture({write,resource=null,authorize:policy,rejectAck=false,temporary=false,pdf=null,registerChatEditor,acceptedRevision,recovery}={}){
  const origin='https://example.test',window=new EventTarget(),authority={};
  const undo=[],redo=[];
  let frame,savedAngles,dirty=true,revision=1,next=0;const pending=new Map(),calls=[],writes=[];
  const state=()=>({hostDocumentVersion:1,hostOwnsDocuments:true,hostDocumentState:{active:'1',documents:[{id:'1',revision:String(revision),dirty,pendingSaves:pending.size}]}});
  const emit=value=>{const event=new Event('message');Object.defineProperties(event,{origin:{value:origin},source:{value:frame.contentWindow},data:{value}});window.dispatchEvent(event);};
  const endpoint={async request(method,args){
    calls.push({method,args});
    if(method==='ui.state')return pdf ? {...state(),dialog:pdf.dialog,quick_tool:pdf.tool??'select',
      active:{doc:1,page:pdf.page,selected_pages:pdf.selected,selected_comments:[],cut_pages:[],...pdf.active},
      documents:[{doc:1,active:true,dirty,pages:pdf.angles.length}]} : state();
    if(pdf && method==='ui.commands')return {commands:[
      {id:'edit.undo',enabled:undo.length>0,label:'PRIVATE EDIT'},
      {id:'edit.redo',enabled:redo.length>0,label:'PRIVATE EDIT'}
    ]};
    if(pdf && method==='ui.inspect')return {truncated:false,count:pdf.focus?1:0,widgets:pdf.focus?[pdf.focus]:[]};
    if(pdf && method==='ui.set'){assert.equal(args.key,'page');pdf.page=args.value;return {};}
    assert.equal(method,'ui.documentHost');
    const {command,params={}}=args;
    if(pdf && command==='document.inspect')return {id:1,state:state().hostDocumentState,pages:pdf.angles.map(rotation=>({rotation}))};
    if(pdf && (command==='view.next_page'||command==='view.previous_page')){
      pdf.page+=command==='view.next_page'?pdf.step:-pdf.step;
      return {ran:command};
    }
    if(pdf && (command==='edit.undo'||command==='edit.redo')){
      const [from,to]=command==='edit.undo'?[undo,redo]:[redo,undo];
      if(!pdf.noop && from.length){
        to.push([...pdf.angles]);
        pdf.angles=from.pop();
        if(savedAngles)dirty=pdf.angles.some((angle,i)=>angle!==savedAngles[i]);
        revision++;
      }
      return {ran:command};
    }
    if(pdf && (command==='page.rotate'||command==='page.rotate_ccw')){
      if(!pdf.noop){
        undo.push([...pdf.angles]);redo.length=0;
        const increment=command==='page.rotate'?90:270;
        for(const page of pdf.selected.length?pdf.selected:[pdf.page])pdf.angles[page-1]=(pdf.angles[page-1]+increment)%360;
        dirty=true;revision++;
      }
      return {ran:command};
    }
    if(command==='document.recoverySnapshot')return {version:1,revision:String(revision),data:btoa('%PDF-1.7\nsynthetic transport payload')};
    if(command==='document.restoreSnapshot')return {id:1,saved:false};
    if(command==='file.new'||command==='file.open')return {id:1};
    if(command==='document.pendingSave')return {path:pending.get(params.ticket)?.path??null,document:1};
    if(command==='ui.hostSaveResult'){
      assert(pending.has(params.ticket));
      if(rejectAck&&params.outcome==='saved')return {saved:false};
      if(params.outcome==='unknown')throw Error('Unknown outcome remains pending');
      const old=pending.get(params.ticket);pending.delete(params.ticket);
      if(params.outcome==='saved')dirty=old.revision!==revision;
      if(pdf && params.outcome==='saved' && !dirty)savedAngles=[...pdf.angles];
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
  const document=Object.assign(new EventTarget(),{createElement(tag){const node=new Element();node.tagName=tag;if(tag==='iframe'){frame=node;node.contentWindow=Object.assign(new EventTarget(),{pdfcraft:endpoint,focus(){},postMessage(){}});}return node;}});
  const context=vm.createContext({window,document,location:{origin,href:origin+'/'},URL,AbortController,DOMException,setTimeout,clearTimeout,
    structuredClone,Blob,ArrayBuffer,Uint8Array,TextEncoder,TextDecoder,btoa,queueMicrotask,crypto:webcrypto,
    MutationObserver:class{observe(){} disconnect(){}}});
  const module=new vm.SourceTextModule(await readFile(new URL('../index.mjs',import.meta.url),'utf8'),{context});
  await module.link(async name=>name==='./style.css'?new vm.SyntheticModule([],()=>{},{context}):
    new vm.SourceTextModule(await readFile(new URL('../'+name.slice(2),import.meta.url),'utf8'),{context}));
  await module.evaluate();
  const view=module.namespace.mount({instanceId:'view',sessionId:'session',profileId:'account-A',url:'/pdfcraft/index.html',authority,resource,registerChatEditor,recovery,
    authorize:async(candidate,target)=>policy?policy(candidate,target):candidate===authority,
    files:{temporary,check(){},async version(){return {acceptedRevision,sha256:'b'.repeat(64)};},async read(){return {acceptedRevision,sha256:'b'.repeat(64),data:new Uint8Array([1])};},
      async write(path,bytes,previous,options){writes.push({path,previous});return write?write(path,bytes,previous,options):{sha256:'a'.repeat(64)};}}});
  emit({type:'pdfcraft:ready'});
  if(recovery){
    await new Promise(resolve=>setImmediate(resolve));
    const dialog=view.element.children.at(-1);
    assert.equal(dialog.dataset.kind,'recovery');
    dialog.children.at(-1).children.find(n=>n.textContent==='Recover draft').dispatchEvent(new Event('click'));
  }
  try{await view.ready;}catch(error){view.dispose();throw error;}
  calls.length=0;
  const request=(command,args={},resourceId=view.fileBinding.snapshot().path||'draft:1')=>({instanceId:'view',sessionId:'session',documentId:'1',resourceId,command,args});
  const status=()=>view.element.children.find(child=>child.tagName==='footer').children[0].textContent;
  return {view,frame,calls,writes,authority,request,pending,endpoint,status,emit};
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

test('undo invalidates a rotation confirmation even when focus remains in the editor',async t=>{
  const f=await pagesFixture(t);
  await f.tap('Rotate page…');await f.choose('90° right');
  assert.match(f.note(),/page 2 rotated right/i);
  await f.view.inspect();
  assert.match(f.note(),/page 2 rotated right/i, 'a read of the same page keeps its confirmation');
  await f.view.execute(f.request('edit.undo'),f.authority);
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  assert.equal(f.note(),'');
  assert.match(f.status(),/unsaved/i);
});

test('navigation and canvas refocus retire the previous page message without an edit',async t=>{
  const f=await pagesFixture(t,{guest:true});
  await f.tap('Next page');
  assert.match(f.note(),/3 of 3/);
  f.pdf.page=1;
  await f.view.inspect();
  assert.equal(f.note(),'');
  await f.tap('Next page');
  assert.match(f.note(),/2 of 3/);
  f.view.focus();
  assert.equal(f.note(),'');
  await f.tap('Next page');
  assert.match(f.note(),/3 of 3/);
  f.frame.contentWindow.dispatchEvent(new Event('pointerdown'));
  assert.equal(f.note(),'');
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

const pin='12345678-1234-1234-1234-123456789abc.1';
const resource={path:'Documents/Test.pdf',sha256:'b'.repeat(64),acceptedRevision:pin};

test('same-byte replacement rejects stale open and restore, while layout-only restore binds current version',async t=>{
  for (const restore of [false,true]) {
    await assert.rejects(fixture({resource:{...resource,restore},acceptedRevision:pin+'2'}),/changed/);
    await assert.rejects(fixture({resource:{...resource,restore}}),/changed/);
  }
  const f=await fixture({resource:{path:resource.path,restore:true},acceptedRevision:pin});
  t.after(()=>f.view.dispose());
  assert.equal(f.view.fileBinding.snapshot().acceptedRevision,pin);
  assert.ok(!JSON.stringify(await f.view.inspect()).includes(pin));
});

test('save pins the approved version, uses its new receipt and refuses stale replacement without writing over it',async t=>{
  const options=[];
  const f=await fixture({resource,acceptedRevision:pin,write:async(path,bytes,previous,{previousRevision})=>{
    options.push(previousRevision);
    if (options.length===2) throw Object.assign(Error('Replaced'),{status:409});
    return {sha256:resource.sha256,acceptedRevision:pin+'2'};
  }});
  t.after(()=>f.view.dispose());
  const save=()=>f.view.execute(f.request('file.save',{path:resource.path}),f.authority);
  await save();
  await f.view.execute(f.request('test.edit'),f.authority);
  await assert.rejects(save(),/Replaced/);
  assert.deepEqual(options,[pin,pin+'2']);
  assert.equal(f.view.fileBinding.snapshot().acceptedRevision,pin+'2');
  assert.equal((await f.view.inspect()).dirty,true);
  await f.view.execute(f.request('file.saveAs',{path:'Copy.pdf'}),f.authority);
  assert.equal(options[2],undefined);
  assert.equal(f.writes[2].previous,null);
});

test('missing pin on a bound save is not a confirmed success',async t=>{
  const f=await fixture({resource,acceptedRevision:pin});
  t.after(()=>f.view.dispose());
  await assert.rejects(f.view.execute(f.request('file.save',{path:resource.path}),f.authority),/confirm/);
  assert.equal(f.view.fileBinding.snapshot().acceptedRevision,pin);
  assert.equal(f.pending.size,1);
});

test('old unpinned or replaced recovery drafts require Save As, matching drafts keep identity',async t=>{
  for (const acceptedRevision of [undefined,pin+'2',pin]) {
    const recovery={async load(){return {path:resource.path,revision:resource.sha256,acceptedRevision,
      snapshot:{version:1,data:'JVBERi0'}};},close(){},async write(){}};
    const f=await fixture({acceptedRevision:pin,recovery});
    t.after(()=>f.view.dispose());
    assert.equal((await f.view.inspect()).needsCopy,acceptedRevision!==pin);
    assert.equal(f.view.fileBinding.snapshot().acceptedRevision,acceptedRevision);
    if (acceptedRevision!==pin) {
      await assert.rejects(f.view.execute(f.request('file.save',{path:resource.path}),f.authority),/Save As/);
      assert.equal(f.writes.length,0);
    }
  }
});

async function chatFixture(t,options={}) {
  const pdf={page:1,step:1,angles:[0,0,0],selected:[]};
  let editor;
  const f=await fixture({pdf,resource,acceptedRevision:pin,registerChatEditor:value=>{editor=value;},...options});
  t.after(()=>f.view.dispose());
  return {...f,editor,pdf};
}

async function navigationFixture(t) {
  const issued=[], dispatched=[], gate=Promise.withResolvers(), entered=Promise.withResolvers();
  const f=await chatFixture(t,{authorize:(candidate,target)=>{
    if(target.operation==='pdfcraft-mcp'){
      issued.push(candidate);
      candidate.onAuthorize?.();
    }
    return !candidate.denied;
  }});
  f.pdf.page=2;
  const signal=new AbortController(), writer=await f.editor.openWriter(signal.signal,()=>true,()=>{});
  const native=f.endpoint.request.bind(f.endpoint);
  f.endpoint.request=async(method,params)=>{
    if(method==='ui.mcp'){
      dispatched.push(params);
      assert.equal(params.documentId,'1');
      const view=await native('ui.state');
      return params.name==='ui_state'?view:{doc:1,currentPage:view.active.page};
    }
    if(['view.next_page','view.previous_page'].includes(params?.command)){
      entered.resolve();
      await gate.promise;
    }
    return native(method,params);
  };
  const pages=f.view.element.children.find(node=>node.className==='webos-pdfcraft-pages');
  const tap=label=>pages.children.find(n=>n.textContent===label).dispatchEvent(new Event('click'));
  const send=(name,candidate={},valid=()=>{})=>writer.write('pdfcraft-mcp',{name,arguments:{}},candidate,valid);
  t.after(()=>gate.resolve());
  return {...f,signal,issued,dispatched,gate,entered:entered.promise,tap,send};
}

// ui.state exposes the last reported frame. document.inspect and the linked
// native dispatch both see the current history epoch, including a mode switch.
async function changedHistory(t,disturb=()=>{}) {
  const f=await navigationFixture(t), native=f.endpoint.request.bind(f.endpoint);
  const cached=await native('ui.state'), attempts=[], checks=[];
  f.frame.contentWindow.dispatchEvent(new Event('pointerup'));
  await native('ui.documentHost',{command:'test.edit'});
  f.endpoint.request=async(method,args)=>{
    if(method==='ui.state' && !checks.length && !attempts.length)return cached;
    if(args?.command==='document.inspect'){
      checks.push(args.doc);
      const snapshot=await native(method,args);
      await disturb(f,snapshot);
      return snapshot;
    }
    if(method==='ui.mcp'){
      attempts.push([args.name,args.revision]);
      const actual=(await native('ui.state')).hostDocumentState.documents[0];
      if(actual.revision!==args.revision)throw Error('The linked PDF has changed. Inspect it again.');
    }
    return native(method,args);
  };
  return {...f,checks,attempts};
}

test('after local input a linked re-inspection uses the current revision once, before dispatch',async t=>{
  for(const name of ['doc_inspect','doc_info','doc_list']){
    const f=await changedHistory(t,(f,snapshot)=>{
      // A normal frame report is not a competing command.
      f.emit({type:'pdfcraft:document-state',...snapshot.state});
      snapshot.pages=null;
      snapshot.path='PRIVATE';
    });
    const grant={};
    const reply=await f.send(name,grant);
    assert.equal(reply.isError,false,name);
    assert.doesNotMatch(JSON.stringify(reply),/PRIVATE/);
    assert.deepEqual(f.attempts,[[name,'2']]);
    assert.deepEqual(f.issued,[grant]);
    await assert.rejects(f.send(name,grant));
    assert.equal((await f.send('doc_inspect')).isError,false);
    assert.deepEqual(f.checks,[1]);
  }
});

test('a pending history re-inspection cannot follow new input, other work or a different document',async t=>{
  for(const change of ['session','cancel','input','binding','navigation','id','active','pending','revision']){
    let cancelled=false;
    const f=await changedHistory(t,async(f,snapshot)=>{
      if(change==='session')f.signal.abort();
      if(change==='cancel')cancelled=true;
      if(change==='input')f.frame.contentWindow.dispatchEvent(new Event('keydown'));
      if(change==='binding')await f.view.execute(f.request('file.saveAs',{path:'Documents/Other.pdf'}),f.authority);
      if(change==='navigation'){
        f.tap('Next page');
        await f.entered;
        f.gate.resolve();
        await new Promise(resolve=>setImmediate(resolve));
        assert.equal(f.pdf.page,3);
      }
      if(change==='id')snapshot.id=2;
      if(change==='active')snapshot.state.active='2';
      if(change==='pending')snapshot.state.documents[0].pendingSaves=1;
      if(change==='revision')snapshot.state.documents[0].revision='0';
    });
    const grant={};
    await assert.rejects(f.send('doc_inspect',grant,()=>assert.equal(cancelled,false)),change);
    await assert.rejects(f.send('doc_inspect',grant),change);
    assert.deepEqual(f.checks,[1],change);
    assert.deepEqual(f.attempts,[],change);
    assert.deepEqual(f.issued,[grant],change);
  }
});

test('a private revision read cannot refresh a write or retry a refused inspection',async t=>{
  const f=await changedHistory(t,f=>f.endpoint.request('ui.documentHost',{command:'test.edit'}));
  await assert.rejects(f.send('doc_info',{denied:true}));
  assert.deepEqual(f.checks,[]);
  assert.equal((await f.send('doc_info')).isError,true);
  assert.equal((await f.send('edit_undo')).status,'document-changed');
  assert.deepEqual(f.checks,[1]);
  assert.deepEqual(f.attempts,[['doc_info','2']]);
  for(const name of ['ui_state','edit_undo','page_rotate']){
    const other=await changedHistory(t);
    assert.equal((await other.send(name)).isError,true,name);
    assert.deepEqual(other.checks,[]);
    assert.deepEqual(other.attempts,[[name,'1']]);
  }
});

test('linked PDF reads wait for the actual Next or Previous turn and dispatch once on the settled page',async t=>{
  for(const [label,name,page] of [['Next page','ui_state',3],['Previous page','doc_inspect',1]]){
    const f=await navigationFixture(t), grant={};
    f.tap(label);
    if(page===1)await f.entered;
    const reply=f.send(name,grant);
    await f.entered;
    assert.equal(f.frame.inert,true);
    assert.deepEqual(f.dispatched,[]);
    f.gate.resolve();
    const result=await reply;
    assert.equal(result.isError,false);
    const data=JSON.parse(result.content[0].text);
    assert.equal(data.active?.page??data.currentPage,page);
    assert.deepEqual(f.issued,[grant]);
    await assert.rejects(f.send(name,grant));
    assert.deepEqual(f.dispatched.map(d=>d.name),[name]);
    assert.equal((await f.send('doc_info')).isError,false);
  }
});

test('overlapping edits, navigation and saves are refused immediately with a consumed grant and no replay',async t=>{
  const f=await navigationFixture(t);
  f.tap('Next page');
  await f.entered;
  for(const name of ['page_rotate','page_show','doc_save_copy','edit_undo','ui_click']){
    const grant={};
    const refused=await Promise.race([f.send(name,grant),new Promise(resolve=>setImmediate(resolve))]);
    assert.equal(refused?.isError,true,name);
    assert.match(refused.content[0].text,/not run/i);
    assert.equal(f.issued.at(-1),grant);
    await assert.rejects(f.send(name,grant));
  }
  await assert.rejects(f.send('page_rotate',{denied:true}));
  f.gate.resolve();
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(f.dispatched,[]);
  assert.deepEqual(f.writes,[]);
  assert.equal((await f.send('ui_state')).isError,false);
});

test('cancellation, input, revision changes or another page action invalidate a waiting read',async t=>{
  for(const change of ['session','request','input','revision','turn','binding','denied']){
    const f=await navigationFixture(t);
    f.tap('Next page');
    await f.entered;
    let cancelled=false;
    const stopped=f.send('ui_state',{denied:change==='denied'},()=>assert.equal(cancelled,false))
      .then(result=>result.isError,()=>true);
    if(change==='session')f.signal.abort();
    if(change==='request')cancelled=true;
    if(change==='input')f.frame.contentWindow.dispatchEvent(new Event('keydown'));
    if(change==='revision')await f.endpoint.request('ui.documentHost',{command:'test.edit'});
    if(change==='turn')f.tap('Previous page');
    if(change==='binding')await f.view.execute(f.request('file.saveAs',{path:'Documents/Replacement.pdf'}),f.authority);
    f.gate.resolve();
    assert.equal(await stopped,true,change);
    assert.equal(f.dispatched.length,0,change);
  }
});

test('a change during authorization after navigation still blocks the read',async t=>{
  const f=await navigationFixture(t);
  f.tap('Previous page');
  await f.entered;
  const reply=f.send('ui_state',{onAuthorize:()=>f.emit({type:'pdfcraft:document-state',
    active:'1',documents:[{id:'1',revision:'2',dirty:true,pendingSaves:0}]})});
  f.gate.resolve();
  await assert.rejects(reply,/changed/);
  assert.equal(f.issued.length,1);
  assert.deepEqual(f.dispatched,[]);
});

function chooseRotation(f,label){
  const dialog=f.view.element.children.at(-1);
  assert.equal(dialog.dataset.kind,'rotate');
  dialog.children.at(-1).children.find(n=>n.textContent===label).dispatchEvent(new Event('click'));
}

test('a Rotate confirmation never delays a request or releases its grant for reuse',async t=>{
  const f=await navigationFixture(t);
  f.tap('Rotate page…');
  await new Promise(resolve=>setImmediate(resolve));
  for(const name of ['ui_state','doc_inspect','page_rotate','edit_undo','doc_save_copy']){
    const grant={};
    const reply=await Promise.race([f.send(name,grant),new Promise(resolve=>setImmediate(resolve))]);
    assert.equal(reply?.isError,true,name);
    assert.match(reply.content[0].text,/not run/i);
    assert.equal(f.issued.at(-1),grant);
    await assert.rejects(f.send(name,grant));
  }
  assert.deepEqual(f.dispatched,[]);
  chooseRotation(f,'Cancel');
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  assert.equal((await f.send('doc_inspect')).isError,false);
});

async function heldRotation(t,phase='verify'){
  const f=await navigationFixture(t),native=f.endpoint.request.bind(f.endpoint);
  f.pdf.page=1;
  f.tap('Rotate page…');
  await new Promise(resolve=>setImmediate(resolve));
  chooseRotation(f,'Cancel');
  await new Promise(resolve=>setImmediate(resolve));
  let inspections=0;
  const held=Promise.withResolvers();
  f.endpoint.request=async(method,params)=>{
    const final=params?.command==='document.inspect' && ++inspections===2;
    if(phase==='before'?params?.command==='page.rotate':final){
      held.resolve();
      await f.gate.promise;
    }
    const result=await native(method,params);
    if(final && phase==='pending save')result.state.documents[0].pendingSaves=1;
    return result;
  };
  f.tap('Rotate page…');
  await new Promise(resolve=>setImmediate(resolve));
  chooseRotation(f,'90° right');
  await held.promise;
  assert.deepEqual(f.pdf.angles,[phase==='before'?0:90,0,0]);
  assert.equal(f.frame.inert,true);
  assert.equal((await f.view.inspect()).documents[0].revision,phase==='before'?'1':'2');
  return f;
}

test('a stale write during manual rotation verification is refused once and only a fresh inspection can follow',async t=>{
  for(const name of ['doc_list','doc_info','doc_inspect']){
    const f=await heldRotation(t,name==='doc_info'?'before':'verify');
    for(const op of ['page_rotate','edit_undo','doc_save_copy','ui_click','page_show','ui_state']){
      const grant={};
      const reply=await Promise.race([f.send(op,grant),new Promise(resolve=>setImmediate(resolve))]);
      assert.equal(reply?.isError,true,op);
      assert.match(reply.content[0].text,/not run/i);
      assert.equal(f.issued.at(-1),grant);
      await assert.rejects(f.send(op,grant));
    }
    const grant={};
    const pending=f.send(name,grant);
    await new Promise(resolve=>setImmediate(resolve));
    assert.deepEqual(f.dispatched,[]);
    f.gate.resolve();
    assert.equal((await pending).isError,false);
    await assert.rejects(f.send(name,grant));
    assert.deepEqual(f.dispatched.map(r=>[r.name,r.revision]),[[name,'2']]);
    assert.deepEqual(f.pdf.angles,[90,0,0]);
    assert.deepEqual(f.writes,[]);
  }
});

test('a rejected overlap does not advance the writer revision even after rotation settles',async t=>{
  const f=await heldRotation(t);
  assert.equal((await f.send('page_rotate')).isError,true);
  f.gate.resolve();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal((await f.send('edit_undo')).status,'document-changed');
  assert.deepEqual(f.dispatched,[]);
  assert.equal((await f.send('doc_inspect')).isError,false);
  assert.deepEqual(f.dispatched.map(r=>r.revision),['2']);
});

test('a read following a confirmed rotation still requires an unchanged authorized target and verified angle',async t=>{
  for(const mode of ['session','cancel','denied','input','binding','revision','pending save','another action','angle']){
    const f=await heldRotation(t,mode);
    let cancelled=false;
    const pending=f.send('doc_list',{denied:mode==='denied'},()=>assert.equal(cancelled,false))
      .then(result=>result.isError,()=>true);
    if(mode==='session')f.signal.abort();
    if(mode==='cancel')cancelled=true;
    if(mode==='input')f.frame.contentWindow.dispatchEvent(new Event('keydown'));
    if(mode==='binding')await f.view.execute(f.request('file.saveAs',{path:'Documents/New.pdf'}),f.authority);
    if(mode==='revision')await f.endpoint.request('ui.documentHost',{command:'test.edit'});
    if(mode==='another action')f.tap('Next page');
    if(mode==='angle')f.pdf.angles[0]=180;
    f.gate.resolve();
    assert.equal(await pending,true,mode);
    if(['revision','pending save','another action','angle'].includes(mode))assert.equal(f.issued.length,1,mode);
    assert.deepEqual(f.dispatched,[],mode);
  }
});

test('a stalled page turn expires without a late dispatch or an automatic retry',async t=>{
  const f=await navigationFixture(t);
  f.tap('Next page');
  await f.entered;
  const refusal=await f.send('ui_state');
  assert.equal(refusal.isError,true);
  f.gate.resolve();
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(f.dispatched,[]);
});

async function statusFixture(t,options={}) {
  const recovery={async load(){return {path:null,revision:null,snapshot:{version:1,data:'JVBERi0'}};},
    async write(){},async clear(){},close(){}};
  const f=await chatFixture(t,{recovery,...options});
  const path='Documents/Report.pdf';
  const run=command=>f.view.execute(f.request(command,command.startsWith('file.')?{path}:{}),f.authority);
  const chat=async(id,args)=>f.editor.execute(id,args,(await f.editor.capture()).stamp,f.authority,()=>{});
  const local=()=>f.view.element.children.find(c=>c.tagName==='footer').children[1].textContent;
  await run('file.saveAs');
  await f.view.checkpoint();
  return {...f,recovery,run,chat,local};
}

for(const viaChat of [false,true]){
  test((viaChat?'Chat':'Human')+' PDF edits and history keep the account and recovery messages consistent',async t=>{
    const {view,run,chat,local,status}=await statusFixture(t);
    const step=direction=>viaChat?chat('pdf-history',{direction}):run('edit.'+direction);
    if(viaChat)await chat('pdf-rotate-page',{page:1,direction:'right'});
    else await run('page.rotate');
    await view.checkpoint();
    assert.match(status(),/unsaved changes/i);
    assert.match(local(),/not saved to your account/i);
    await step('undo');
    assert.match(status(),/saved to your account/i);
    assert.doesNotMatch(local(),/not saved/i);
    await step('redo');
    await view.checkpoint();
    assert.match(status(),/unsaved changes/i);
    assert.match(local(),/not saved to your account/i);
  });
}

test('a delayed Save retires the old recovery notice only after confirmation, before cleanup',async t=>{
  const saving=Promise.withResolvers(), confirmed=Promise.withResolvers();
  const {view,recovery,run,local,status}=await statusFixture(t,{write:async(_path,_bytes,previous)=>{
    if(previous){saving.resolve();await confirmed.promise;}
    return {sha256:'a'.repeat(64)};
  }});
  await run('page.rotate');
  await view.checkpoint();
  const clearing=Promise.withResolvers(), release=Promise.withResolvers();
  recovery.clear=async()=>{clearing.resolve();await release.promise;};
  try{
    const save=run('file.save');
    await saving.promise;
    assert.match(status(),/saving to your account/i);
    assert.match(local(),/not saved/i);
    confirmed.resolve();
    await save;
    const checkpoint=view.checkpoint();
    await clearing.promise;
    assert.match(status(),/saved to your account/i);
    assert.doesNotMatch(local(),/not saved/i);
    release.resolve();
    await checkpoint;
  }finally{confirmed.resolve();release.resolve();}
});

test('late recovery success cannot restore an obsolete warning, but a recovery failure remains visible',async t=>{
  const {view,recovery,run,chat,local,status}=await statusFixture(t);
  const writing=Promise.withResolvers(), release=Promise.withResolvers();
  recovery.write=async()=>{writing.resolve();await release.promise;};
  await run('page.rotate');
  const pending=view.checkpoint();
  await writing.promise;
  try{await chat('pdf-history',{direction:'undo'});}finally{release.resolve();}
  await pending;
  assert.match(status(),/saved to your account/i);
  assert.doesNotMatch(local(),/not saved/i);
  recovery.clear=async()=>{throw Error('Cleanup failed');};
  await assert.rejects(view.checkpoint(),/Cleanup failed/);
  await run('edit.redo');
  assert.match(local(),/Cleanup failed/);
  assert.match(status(),/unsaved changes/i);
});

test('chat navigation and rotation are bound to a single current page with no save or public editor handle',async t=>{
  const grants=[];
  const f=await chatFixture(t,{authorize:(candidate,target)=>{grants.push(target);return true;}});
  const {editor}=f;
  assert.equal(f.view.chatEditor,undefined);
  assert.equal((await chatFixture(t,{temporary:true})).editor,undefined);
  const start=await editor.capture();
  assert.equal(start.resourceId,resource.path);
  const rotation={page:2,direction:'left'};
  await assert.rejects(editor.review('pdf-rotate-page',rotation,start.stamp));
  const nav=await editor.review('pdf-go-to-page',{page:2},start.stamp);
  assert.equal(nav.mutation,false);
  assert.equal(f.pdf.page,1);
  let checks=0;
  const run=(id,args,stamp)=>editor.execute(id,args,stamp,f.authority,()=>checks++);
  const next=await run('pdf-go-to-page',{page:2},start.stamp);
  const review=await editor.review('pdf-rotate-page',rotation,next.stamp);
  assert.equal(review.mutation,true);
  assert.match(JSON.stringify(review.rows),/90° left/);
  const after=await run('pdf-rotate-page',rotation,next.stamp);
  assert.deepEqual(f.pdf.angles,[0,270,0]);
  assert.equal((await editor.capture()).stamp,after.stamp);
  const read=await run('pdf-inspect-pages',{},after.stamp);
  assert.deepEqual({...read.result},{page:2,pages:3,rotation:270,dirty:true});
  assert.equal(grants.length,3);
  assert.equal(checks,3);
  assert.deepEqual(grants.map(g=>g.operation),['pdf-go-to-page','pdf-rotate-page','pdf-inspect-pages']);
  assert.ok(grants.every(g=>g.resourceId===resource.path && g.documentId==='1' && g.instanceId==='view' && g.sessionId==='session'));
  await assert.rejects(run('pdf-rotate-page',rotation,next.stamp));
  assert.equal(grants.length,3);
  assert.equal(f.writes.length,0);
});

test('chat rejects malformed proposals, pending native editing, selection and aborted or denied authority',async t=>{
  const f=await chatFixture(t);
  const {stamp}=await f.editor.capture();
  for(const [id,args] of [['page.rotate',{}],['file.save',{}],['pdf-inspect-pages',{path:'other.pdf'}],
    ['pdf-go-to-page',{page:4}],['pdf-go-to-page',{page:'2'}],['pdf-rotate-page',{page:1,direction:'up'}]]) {
    await assert.rejects(f.editor.review(id,args,stamp));
    await assert.rejects(f.editor.execute(id,args,stamp,f.authority,()=>{}));
  }
  for(const active of [{comment_composer_open:true},{selected_pages:[1,2]},{find_open:true},{organize:true}]){
    f.pdf.active=active;
    assert.equal(await f.editor.capture(),null);
  }
  f.pdf.active={};f.pdf.focus={role:'MultilineTextInput'};
  assert.equal(await f.editor.capture(),null);
  f.pdf.focus=null;
  const run=(candidate,check)=>f.editor.execute('pdf-rotate-page',{page:1,direction:'right'},stamp,candidate,check);
  await assert.rejects(run({},()=>{}),/approved/);
  await assert.rejects(run(f.authority,()=>{throw Error('Stopped');}),/Stopped/);
  assert.deepEqual(f.pdf.angles,[0,0,0]);
  f.pdf.noop=true;
  await assert.rejects(run(f.authority,()=>{}),/verify/);
  assert.equal(f.frame.inert,false);
});

test('new manual input, revision, page switch or composition during authorization invalidate an exact approval',async t=>{
  for(const event of ['keydown','beforeinput','pointerdown','paste','drop','compositionstart','revision','navigation']) {
    const f=await chatFixture(t,{authorize:async()=>{
      if(event==='revision')await f.endpoint.request('ui.documentHost',{command:'test.edit'});
      else if(event==='navigation')f.pdf.page=2;
      else f.frame.contentWindow.dispatchEvent(new Event(event));
      return true;
    }});
    const {stamp}=await f.editor.capture();
    await assert.rejects(f.editor.execute('pdf-rotate-page',{page:1,direction:'right'},stamp,f.authority,()=>{}));
    assert.deepEqual(f.pdf.angles,[0,0,0]);
    if(event==='compositionstart')assert.equal(await f.editor.capture(),null);
    f.view.dispose();
    assert.equal(await f.editor.capture(),null);
  }
});

test('the private generation advances synchronously on user input even if selection returns to its prior state',async t=>{
  const {editor,frame,view}=await chatFixture(t);
  const before=editor.generation();
  assert.ok(Number.isSafeInteger(before));
  for(const name of ['keydown','pointerdown','pointerup','beforeinput','paste','drop']) {
    frame.contentWindow.dispatchEvent(new Event(name));
  }
  assert.equal(editor.generation(),before+6);
  frame.contentWindow.dispatchEvent(new Event('compositionstart'));
  assert.throws(()=>editor.generation());
  frame.contentWindow.dispatchEvent(new Event('compositionend'));
  assert.equal(editor.generation(),before+8);
  view.dispose();
  assert.throws(()=>editor.generation());
});

test('trusted history reverses a verified rotation once, even with another edit already in the PDF',async t=>{
  const {editor,authority,pdf,calls,writes}=await chatFixture(t);
  assert.ok(editor.commands.every(c=>!c.id.includes('undo')));
  pdf.angles[2]=90;
  const {stamp}=await editor.capture();
  await assert.rejects(editor.history('undo',stamp,()=>{}),{name:'HistoryEmptyError'});
  await assert.rejects(editor.execute('edit.undo',{},stamp,authority,()=>{}));
  const rotated=await editor.execute('pdf-rotate-page',{page:1,direction:'right'},stamp,authority,()=>{});
  assert.deepEqual(pdf.angles,[90,0,90]);
  const checked=await editor.execute('pdf-inspect-pages',{},rotated.stamp,authority,()=>{});
  assert.equal(checked.stamp,rotated.stamp);
  let checks=0;
  assert.equal(await editor.history('undo',rotated.stamp,()=>checks++),true);
  assert.equal(checks,1);
  assert.deepEqual(pdf.angles,[0,0,90]);
  await assert.rejects(editor.history('undo',rotated.stamp,()=>{}));
  assert.equal(calls.filter(c=>c.args.command==='edit.undo').length,1);
  assert.equal(writes.length,0);
});

test('Undo is invalidated on Stop, input, manual page change, revision, binding, stale stamp or a later command',async t=>{
  for (const reason of ['Stop','input','page','revision','save','stale','navigate','noop']) {
    const {editor,authority,pdf,frame,view,request,endpoint,calls}=await chatFixture(t);
    const {stamp}=await editor.capture();
    const rotated=await editor.execute('pdf-rotate-page',{page:1,direction:'left'},stamp,authority,()=>{});
    if(reason==='input')frame.contentWindow.dispatchEvent(new Event('keydown'));
    if(reason==='page')pdf.page=2;
    if(reason==='revision')await endpoint.request('ui.documentHost',{command:'test.edit'});
    if(reason==='save')await view.execute(request('file.saveAs',{path:'Other.pdf'}),authority);
    if(reason==='navigate')await editor.execute('pdf-go-to-page',{page:2},rotated.stamp,authority,()=>{});
    if(reason==='noop')pdf.noop=true;
    await assert.rejects(editor.history('undo',reason==='stale'?stamp:rotated.stamp,()=>{if(reason==='Stop')throw Error('Stopped');}));
    await assert.rejects(editor.history('undo',rotated.stamp,()=>{throw Error('Still stopped');}));
    assert.equal(calls.filter(c=>c.args.command==='edit.undo').length,reason==='noop'?1:0,reason);
    assert.deepEqual(pdf.angles,[270,0,0]);
  }
});

test('native history is shared by human and chat edits, with one approved action per revision and no history data returned',async t=>{
  const {editor,authority,view,request,pdf,calls,writes}=await chatFixture(t);
  const apply=async(direction,stamp=null)=>{
    const args={direction};
    stamp??=(await editor.capture()).stamp;
    const review=await editor.review('pdf-history',args,stamp);
    assert.equal(review.mutation,true);
    assert.match(review.message,/own edits/);
    assert.ok(!JSON.stringify(review).includes('PRIVATE EDIT'));
    const answer=await editor.execute('pdf-history',args,stamp,authority,()=>{});
    assert.deepEqual({...answer.result},{status:direction==='undo'?'undone':'redone'});
    assert.equal((await editor.capture()).stamp,answer.stamp);
    return answer.stamp;
  };
  const start=(await editor.capture()).stamp;
  for(const args of [{},{direction:'Undo'},{direction:'redo',page:1},{direction:'edit.undo'}]){
    await assert.rejects(editor.review('pdf-history',args,start));
    await assert.rejects(editor.execute('pdf-history',args,start,authority,()=>{}));
  }
  await assert.rejects(apply('undo'),{name:'HistoryEmptyError'});
  await assert.rejects(apply('redo'),{name:'HistoryEmptyError'});
  const first=await editor.execute('pdf-rotate-page',{page:1,direction:'right'},start,authority,()=>{});
  await editor.execute('pdf-inspect-pages',{},first.stamp,authority,()=>{});
  await assert.rejects(editor.execute('pdf-history',{direction:'undo'},first.stamp,{},()=>{}));
  const reversed=await apply('undo',first.stamp);
  assert.deepEqual(pdf.angles,[0,0,0]);
  await assert.rejects(apply('undo'),{name:'HistoryEmptyError'});
  assert.equal(await editor.history('redo',reversed,()=>{}),true);
  await assert.rejects(apply('redo'),{name:'HistoryEmptyError'});
  await view.execute(request('view.next_page'),authority);
  await view.execute(request('page.rotate_ccw'),authority);
  assert.deepEqual(pdf.angles,[90,270,0]);
  const manual=await apply('undo');
  assert.deepEqual(pdf.angles,[90,0,0]);
  await assert.rejects(editor.history('undo',first.stamp,()=>{}));
  assert.equal(await editor.history('undo',manual,()=>{}),true);
  assert.deepEqual(pdf.angles,[0,0,0]);
  await view.execute(request('edit.redo'),authority);
  await apply('redo');
  assert.deepEqual(pdf.angles,[90,270,0]);
  assert.equal(calls.filter(c=>c.args.command==='edit.undo').length,3);
  assert.equal(calls.filter(c=>c.args.command==='edit.redo').length,3);
  assert.equal(writes.length,0);
});

test('the last async permission refresh precedes the synchronous dispatch guard for every operation',async t=>{
  const {editor,authority,frame,calls,pdf}=await chatFixture(t);
  const {stamp}=await editor.capture();
  const rotated=await editor.execute('pdf-rotate-page',{page:1,direction:'right'},stamp,authority,()=>{});
  for (const [id,args] of [['pdf-inspect-pages',{}],['pdf-go-to-page',{page:2}],
    ['pdf-rotate-page',{page:1,direction:'left'}],['pdf-history',{direction:'undo'}],['human',{}]]) {
    let refreshed=false;
    const check=Object.assign(()=>{throw Error('Unexpected dispatch');},{refresh:async()=>{
      refreshed=true;throw Error('Remote withdrawal');
    }});
    const attempt=id==='human'?editor.history('undo',rotated.stamp,check):editor.execute(id,args,rotated.stamp,authority,check);
    await assert.rejects(attempt,/Remote withdrawal/);
    assert.equal(refreshed,true);
  }
  const check=Object.assign(()=>{throw Error('Unexpected dispatch');},{refresh:async()=>{
    frame.contentWindow.dispatchEvent(new Event('keydown'));
  }});
  await assert.rejects(editor.history('undo',rotated.stamp,check),/fresh review/);
  assert.deepEqual(pdf.angles,[90,0,0]);
  assert.equal(pdf.page,1);
  assert.equal(calls.filter(c=>c.args.command==='edit.undo').length,0);
});
