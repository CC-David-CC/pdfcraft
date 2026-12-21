/** The build generates the web tool catalog from the native registry. The
 * desktop owns window IDs. The Rust session owns document IDs and history. */
const text = value => ({type:'text',text:JSON.stringify(value)});
const result = value => ({content:[text(value)],isError:false});
const refused = message => ({content:[{type:'text',text:message}],isError:true});
const changed = () => refused('Check the linked PdfCraft window and inspect the PDF again before editing.');
function requireCurrent(ok) {
  if (!ok) throw Error('The current PDF, revision or request changed.');
}
function workspacePdf(path) {
  requireCurrent(typeof path==='string' && path.length<=2048 && path.startsWith('/workspace/') &&
    /[.]pdf$/i.test(path) && path.slice(11).split('/').every(part=>part && part.length<=255 &&
      !part.startsWith('.') && !/[\u0000-\u001f\u007f\\]/.test(part)));
  return path.slice(11);
}
function describe(value,window,path) {
  // A returned document summary may be nested in a mutation or a listing.
  // Never send an iframe-local ID back as the next tool's target.
  if (Array.isArray(value)) return value.map(v=>describe(v,window,path));
  if (!value || typeof value!=='object') return value;
  const out=Object.fromEntries(Object.entries(value).map(([k,v])=>[k,describe(v,window,path)]));
  if (Number.isSafeInteger(out.doc)) {
    out.doc=window;
    if (typeof out.latestHumanEdit?.editId==='string')
      out.latestHumanEdit.editId=window+'-'+out.latestHumanEdit.editId;
    if (Object.hasOwn(out,'path') && !out.savedCopy) out.path=path;
  }
  return out;
}

export function pdfcraftServer(appServer,tools,api) {
  return appServer(tools,async(name,args,link,signal,request)=>{
    let current=api.state().linked;
    const opening=name==='doc_open';
    if (opening) {
      if (current || Object.keys(args).length!==1) return {result:changed()};
      const path=workspacePdf(args.path);
      const w=await api.open(args.path,signal);
      signal.throwIfAborted();
      if (w.app!=='pdfcraft' || !w.next || api.state().linked) return {result:changed()};
      const target=await api.share(w.window,signal);
      signal.throwIfAborted();
      current=api.state().linked;
      if (!current || target.link!==current.link || current.window!==w.window || current.path!==path) return {result:changed()};
      link=target.link;
    }
    if (!current && name==='doc_list') return {link:null,result:result({documents:[]})};
    if (name==='doc_list' && current?.app==='pdfcraft' && !link) link=current.link;
    const window=Number(current?.window);
    if (!link || current?.app!=='pdfcraft' || current.link!==link || !Number.isSafeInteger(window) ||
        window<1 || (args.doc!==undefined && args.doc!==window)) return {result:changed()};
    if (name==='doc_save_copy') {
      try {
        if (workspacePdf(args.path)===current.path) return {result:refused('Choose a new PDF path for the copy.')};
      } catch {return {result:refused('Choose a new .pdf file under /workspace.')};}
    }
    if (name==='undo_human_edit') {
      // Every hosted window can start with the same local document and
      // generation. Bind the observed edit to this external window too.
      const prefix=window+'-';
      if (typeof args.editId!=='string' || !args.editId.startsWith(prefix)) return {result:changed()};
      args={...args,editId:args.editId.slice(prefix.length)};
    }
    const reply=await api.pdfcraft(link,name,args,signal,request);
    signal.throwIfAborted();
    const now=api.state().linked;
    if (reply.applied===false) {
      const same=now?.app==='pdfcraft' && now.window===current.window && now.path===current.path;
      return {result:changed(),link:same && reply.link===now.link ? now.link : null};
    }
    if (now?.app!=='pdfcraft' || now.link!==link || now.window!==current.window || now.path!==current.path)
      return {result:changed(),link:null};
    requireCurrent(Array.isArray(reply.content));
    const path=current.path && current.path!=='Untitled'?'/workspace/'+current.path:null;
    const content=reply.content.map(block=>{
      if (reply.isError || block.type!=='text') return block;
      let value=describe(JSON.parse(block.text),window,path);
      if (opening) {
        requireCurrent(value.documents?.length===1);
        value=value.documents[0];
      } else if (name==='doc_inspect' && args.doc===undefined) {
        value={documents:[value],currentPage:value.currentPage};
      }
      return text(value);
    });
    return {link,result:{content,isError:reply.isError===true}};
  });
}

function content(value) {
  if (!Object.hasOwn(value??{},'base64')) return result(value);
  const {base64,...metadata}=value;
  requireCurrent(typeof base64==='string' && base64.startsWith('iVBORw0KGgo') && base64.length<=4*1024*1024);
  return {content:[{type:'image',data:base64,mimeType:'image/png'},text(metadata)],isError:false};
}

const inspect = new Set(['doc_list','doc_info','doc_inspect']);
const windowReads = new Set(['ui_state','ui_inspect','ui_screenshot']);
function windowState(state,doc) {
  requireCurrent(state.active?.doc===doc && state.documents?.length===1 && state.documents[0].doc===doc);
  // The profile, recent files, the host's private revision and agent-folder
  // settings are outside the selected document.
  const {active,documents,mode,window,quick_tool,side_panels,theme}=state;
  return {active,documents,mode,window,quick_tool,side_panels,theme};
}
const sameTarget=(a,b)=>a.binding===b.binding && ['instanceId','sessionId','documentId','resourceId'].every(k=>a.owner[k]===b.owner[k]);

/** Only the desktop can issue a one-use write grant. A human may edit while
 * linked. Re-inspection advances the writer after a revision change. */
export function pdfWriter({read,readRevision,context,authorize,dispatch,saveCopy,pageTurn}) {
  const used=new WeakSet();
  return async function openWriter(signal,attached,check) {
    let previous=await read(),busy=false;
    signal.throwIfAborted();
    check();
    return {async write(operation,input,candidate,valid) {
      requireCurrent(!busy && operation==='pdfcraft-mcp' && candidate && !used.has(candidate));
      used.add(candidate);
      const {name,arguments:args}=structuredClone(input);
      requireCurrent(typeof name==='string' && /^[a-z][a-z0-9_]{0,63}$/.test(name) && args && typeof args==='object' &&
        !Array.isArray(args) && !Object.hasOwn(args,'doc') && JSON.stringify(args).length<=32768);
      const active=()=>{signal.throwIfAborted();requireCurrent(attached());valid();};
      active();
      busy=true;
      try {
        const turn=pageTurn?.();
        if (turn) {
          requireCurrent(sameTarget(previous,turn));
          // Never queue an edit or wait on a dialog. Only an explicit
          // document inspection may follow a confirmed human rotation.
          const safe=turn.rotate ? turn.confirmed && inspect.has(name) :
            (inspect.has(name) || windowReads.has(name)) && previous.revision===turn.revision;
          const deadline=Date.now()+1500;
          for (let i=0; safe && !turn.finished && !turn.stale && turn.untouched() && i<60 && Date.now()<deadline; i++) {
            await new Promise(resolve=>setTimeout(resolve,25));
            active();
          }
          if (!safe || !turn.finished || !turn.verified || turn.stale || !turn.untouched() || Date.now()>deadline) {
            // The host also requires the one-use grant for a pre-dispatch refusal.
            requireCurrent(await authorize(candidate,{...turn.owner,operation})===true);
            active();
            return refused(turn.rotate ?
              'The request was not run. Finish rotating the page and use doc_inspect before editing.' :
              'The request was not run. Check the PDF after page navigation finishes.');
          }
        }
        const before=await read();
        active();
        requireCurrent(sameTarget(previous,before));
        if (turn) requireCurrent(before.input===turn.input && before.revision===turn.revision &&
          before.lifecycleRevision===turn.finished);
        requireCurrent(await authorize(candidate,{...before.owner,operation})===true);
        const recheck=!turn && inspect.has(name) && before.input!==previous.input;
        const guard=()=>{
          active();
          const target=context();
          if (turn) requireCurrent(target.lifecycleRevision===turn.finished);
          if (recheck) requireCurrent(target.hostEpoch===before.hostEpoch);
          requireCurrent(sameTarget(before,target) && before.input===target.input);
        };
        guard();
        if (!inspect.has(name) && previous.revision!==before.revision)
          return {applied:false,status:'document-changed'};
        const doc=Number(before.owner.documentId);
        requireCurrent(Number.isSafeInteger(doc) && doc>0);
        const revision=recheck ? await readRevision(doc) : before.revision;
        if (recheck) {
          guard();
          requireCurrent(BigInt(revision)>=BigInt(before.revision) && BigInt(revision)>=BigInt(previous.revision));
        }
        // doc_open has already opened and linked this exact Files resource.
        // Resolve its summary using the same grant and operation identity.
        if (name==='doc_open')
          requireCurrent(Object.keys(args).length===1 && workspacePdf(args.path)===before.owner.resourceId);
        const invoke=arguments_=>dispatch({name:name==='doc_open'?'doc_list':name,arguments:arguments_,
          documentId:before.owner.documentId,revision});
        if (name==='doc_save_copy') {
          requireCurrent(Object.keys(args).length===1);
          const path=workspacePdf(args.path);
          const saved=await saveCopy(path,before,signal,guard,()=>invoke({doc}));
          guard();
          const after=await read();
          guard();
          requireCurrent(after.revision===before.revision);
          // Only the desktop needs a version pin to reopen this exact copy.
          // File versions never travel in the function output or transcript.
          requireCurrent(Number.isSafeInteger(saved?.bytes) && saved.bytes>0 &&
            typeof saved.sha256==='string' && /^[0-9a-f]{64}$/.test(saved.sha256) &&
            typeof saved.acceptedRevision==='string' &&
            /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\.[1-9][0-9]{0,18}$/.test(saved.acceptedRevision));
          const copyVersion=Object.freeze({sha256:saved.sha256,acceptedRevision:saved.acceptedRevision});
          return {status:'copied',copyVersion,...result({doc,path:args.path,savedCopy:true,bytes:saved.bytes})};
        }
        let value;
        try {
          value=await invoke(name==='doc_open'?{}:name==='doc_list'?args:{...args,doc});
        } catch {
          // An engine refusal does not entitle the caller to retry against a
          // potentially newer document. Preserve the old revision fence.
          guard();
          await read();
          guard();
          return refused('PdfCraft could not confirm this operation. Check the arguments, active edit and history in doc_inspect.');
        }
        guard();
        const after=await read();
        guard();
        if (inspect.has(name) || windowReads.has(name)) requireCurrent(revision===after.revision);
        if (name==='ui_state') value=windowState(value,doc);
        previous=after;
        return content(value);
      } finally {busy=false;}
    }};
  };
}
