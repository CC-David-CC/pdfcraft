import assert from 'node:assert/strict';
import test from 'node:test';
import {pdfcraftServer,pdfWriter} from '../mcp.mjs';
import {createChatEditor} from '../chat-editor.mjs';

test('the private editor registers no duplicate hand-written model actions',()=>{
  const editor=createChatEditor({});
  assert.deepEqual(editor.commands,[]);
});

function fixture() {
  const signal=new AbortController();
  const owner={instanceId:'view',sessionId:'one',documentId:'42',resourceId:'Documents/Three.pdf'};
  const state={owner,input:0,revision:'1',binding:'revision-a'};
  const calls=[],issued=[],copies=[];
  const env={
    state,calls,issued,copies,signal,attached:true,
    read:async()=>structuredClone(state),
    context:()=>structuredClone(state),
    authorize:async(token,target)=>{
      issued.push(target);
      await env.onAuthorize?.();
      return token.granted;
    },
    dispatch:async params=>{
      calls.push(params);
      if (params.revision!==state.revision) throw Error('Revision changed');
      if (params.name==='page_rotate') state.revision=String(Number(state.revision)+1);
      if (params.name==='doc_save_copy') return {revision:state.revision,copy:'bytes'};
      if (params.name==='ui_state') return {active:{doc:42},documents:[{doc:42}],agents:'private',hostDocumentState:'private'};
      return {doc:42};
    },
    saveCopy:async(path,before,signal,guard,prepare)=>{
      guard();
      copies.push({path,prepared:await prepare()});
      return {bytes:17,sha256:'a'.repeat(64),acceptedRevision:'01234567-89ab-4cde-8000-111111111111.1'};
    }
  };
  env.open=async()=>{
    const writer=await pdfWriter(env)(signal.signal,()=>env.attached,()=>{});
    return (name,args={},grant={granted:true})=>writer.write('pdfcraft-mcp',{name,arguments:args},grant,()=>{});
  };
  return env;
}

test('the writer consumes one exact grant per request and never accepts a guest engine ID',async()=>{
  const e=fixture(), send=await e.open(), grant={granted:true};
  await send('page_rotate',{pages:[2],degrees:90},grant);
  assert.deepEqual(e.issued,[{...e.state.owner,operation:'pdfcraft-mcp'}]);
  assert.deepEqual(e.calls,[{name:'page_rotate',arguments:{doc:42,pages:[2],degrees:90},documentId:'42',revision:'1'}]);
  await assert.rejects(send('page_rotate',{},grant));
  await assert.rejects(send('page_rotate',{doc:42}));
  await assert.rejects(send('doc_info',{},{granted:false}));
  assert.equal(e.calls.length,1);
});

test('a human edit fences the writer until the linked PDF is inspected again',async()=>{
  const e=fixture(),send=await e.open();
  e.state.revision='7';
  assert.deepEqual(await send('edit_undo'),{status:'document-changed',applied:false});
  assert.deepEqual(e.calls,[]);
  await send('doc_list');
  await send('edit_undo');
  assert.deepEqual(e.calls.map(c=>c.arguments),[{}, {doc:42}]);
  e.state.binding='revision-b';
  await assert.rejects(send('doc_list'));
});

test('input, cancellation, closing, and owner or resource changes during a grant block dispatch',async()=>{
  for(const disturb of [e=>e.state.input++,e=>e.signal.abort(),e=>e.attached=false,
    e=>e.state.owner.sessionId='two',e=>e.state.owner.resourceId='Documents/Other.pdf',
    e=>e.state.owner.documentId='43',e=>e.state.binding='replaced']) {
    const e=fixture(),send=await e.open();
    e.onAuthorize=()=>disturb(e);
    await assert.rejects(send('page_rotate',{pages:[1],degrees:90}));
    assert.deepEqual(e.calls,[]);
  }
});

test('no parallel or replayed delivery and no consumption of a second grant during a call',async()=>{
  const e=fixture(),send=await e.open();
  let resume;
  e.onAuthorize=()=>new Promise(resolve=>{resume=resolve;});
  const pending=send('doc_inspect');
  await new Promise(resolve=>setImmediate(resolve));
  await assert.rejects(send('page_rotate'));
  assert.equal(e.issued.length,1);
  resume();
  await pending;
  assert.deepEqual(e.calls.map(c=>c.name),['doc_inspect']);
});

test('the Files writer owns the destination and window reads omit private profile data',async()=>{
  const e=fixture(),send=await e.open();
  const path='/workspace/Documents/Result.pdf';
  const response=await send('doc_save_copy',{path});
  assert.deepEqual(e.copies,[{path:'Documents/Result.pdf',prepared:{revision:'1',copy:'bytes'}}]);
  assert.deepEqual(e.calls[0].arguments,{doc:42});
  assert.equal(response.status,'copied');
  assert.deepEqual(response.copyVersion,{sha256:'a'.repeat(64),acceptedRevision:'01234567-89ab-4cde-8000-111111111111.1'});
  assert.ok(Object.isFrozen(response.copyVersion));
  assert.equal(JSON.stringify(response.content).includes(response.copyVersion.sha256),false);
  assert.equal(JSON.stringify(response.content).includes(response.copyVersion.acceptedRevision),false);
  assert.deepEqual(JSON.parse(response.content[0].text),{doc:42,bytes:17,path,savedCopy:true});
  const state=await send('ui_state');
  assert.deepEqual(JSON.parse(state.content[0].text),{active:{doc:42},documents:[{doc:42}]});
});

function server() {
  const calls=[];
  const current={app:'pdfcraft',window:'91',link:'link-a',path:'Documents/Three.pdf'};
  const api={
    state:()=>({linked:current}),
    async pdfcraft(link,name,args,signal,request) {
      calls.push({link,name,args,request});
      const doc={doc:42,path:'Three.pdf',latestHumanEdit:{editId:'42-0-1-2'}};
      const value=name==='doc_inspect'?{document:doc,currentPage:2}:{documents:[doc]};
      return {content:[{type:'text',text:JSON.stringify(value)}]};
    }
  };
  const handler=pdfcraftServer((catalog,dispatch)=>dispatch,[],api);
  return {current,calls,api,call:(name,args,link='link-a')=>handler(name,args,link,new AbortController().signal,{operation:'op-1'})};
}

test('scoped document and edit IDs survive nested replies and cannot address a sibling',async()=>{
  const {call,calls}=server();
  const answer=await call('doc_inspect',{});
  const info=JSON.parse(answer.result.content[0].text).documents[0];
  assert.deepEqual(info.document,{doc:91,path:'/workspace/Documents/Three.pdf',latestHumanEdit:{editId:'91-42-0-1-2'}});
  for(const args of [{doc:42,editId:'91-42-0-1-2'},{doc:91,editId:'92-42-0-1-2'}])
    assert.ok((await call('undo_human_edit',args)).result.isError);
  assert.ok((await call('page_rotate',{doc:91},'link-old')).result.isError);
  assert.equal(calls.length,1);
  await call('undo_human_edit',{doc:91,editId:'91-42-0-1-2'});
  assert.deepEqual(calls[1],{link:'link-a',name:'undo_human_edit',args:{doc:91,editId:'42-0-1-2'},request:{operation:'op-1'}});
});

test('an invalid copy path never consumes a writer turn or drops the current link',async()=>{
  const {call,calls}=server();
  for(const path of ['Three.pdf','/workspace/../test.pdf','/workspace/Documents/Three.pdf',
    '/workspace/.private/Three.pdf','/workspace/other.zip','/workspace/a\\b.pdf']) {
    assert.ok((await call('doc_save_copy',{doc:91,path})).result.isError);
  }
  assert.equal(calls.length,0);
  assert.equal((await call('doc_list',{})).link,'link-a');
});
