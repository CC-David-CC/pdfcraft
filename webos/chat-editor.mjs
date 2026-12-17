/** A private, bounded bridge to the currently visible PDF. Never dispatch caller command names. */
const pageNumber = {type:'integer', minimum:1, maximum:1000000};
const command = (id,description,properties) => ({id,description,
  parameters:{type:'object',properties,required:Object.keys(properties),additionalProperties:false}});
export const commands = [
  command('pdf-inspect-pages','Read the current PDF page number, total pages, rotation and unsaved status.',{}),
  command('pdf-go-to-page','Show a numbered page in the open PDF, starting at 1.',{page:pageNumber}),
  command('pdf-rotate-page','Rotate only the visible current PDF page 90 degrees left or right. Navigate to it first. Leaves the edit unsaved.',
    {page:pageNumber,direction:{type:'string',enum:['left','right']}}),
  command('pdf-history','Undo or redo one edit in the current PDF, including edits made by the user.',
    {direction:{type:'string',enum:['undo','redo']}})
];

function requireCurrent(value) {
  if (!value) throw Error('Return to the PDF, finish the current action and request a fresh review.');
}

function proposal(id,args) {
  const rotate=id==='pdf-rotate-page', navigate=id==='pdf-go-to-page', history=id==='pdf-history';
  requireCurrent((rotate || navigate || history || id==='pdf-inspect-pages') && args && typeof args==='object' && !Array.isArray(args));
  const keys=Reflect.ownKeys(args);
  requireCurrent(keys.length===(rotate ? 2 : navigate || history ? 1 : 0));
  const page=Object.getOwnPropertyDescriptor(args,'page')?.value;
  const direction=Object.getOwnPropertyDescriptor(args,'direction')?.value;
  if (rotate || navigate) requireCurrent(Number.isSafeInteger(page) && page>=1 && page<=1000000);
  if (rotate) requireCurrent(direction==='left' || direction==='right');
  if (history) requireCurrent(direction==='undo' || direction==='redo');
  return {rotate,navigate,page,direction,history};
}

// Navigation and an unposted note can leave the native document revision unchanged.
export function watchInput(frame,signal,manualInput) {
  let epoch=0, composing=false, unloaded=false;
  const win=frame.contentWindow;
  function changed(event) {
    epoch++;
    manualInput?.();
    if (event.type==='pagehide') unloaded=true;
    if (event.type==='compositionstart') composing=true;
    if (event.type==='compositionend') composing=false;
  }
  for (const name of ['keydown','pointerdown','pointerup','beforeinput','input','compositionstart',
    'compositionupdate','compositionend','paste','cut','drop','wheel','pagehide']) {
    win.addEventListener(name,changed,{capture:true,signal});
  }
  const doc=frame.contentDocument;
  return () => {
    requireCurrent(!unloaded && !composing && Number.isSafeInteger(epoch) && frame.contentDocument===doc);
    return epoch;
  };
}

export function createChatEditor({api,context,authorize,dispatch}) {
  function generation() {
    try {return context().input;}
    catch {throw Error('PDF interaction state unavailable.');}
  }

  async function snapshot() {
    const before=context();
    const doc=Number(before.owner.documentId), bridge=api();
    const [view,pdf,focus]=await Promise.all([
      bridge.uiInspect(), bridge.request('document.inspect',{doc}), bridge.request('ui.inspect',{focused:true})
    ]);
    requireCurrent(JSON.stringify(before)===JSON.stringify(context()));
    const host=view.hostDocumentState, active=view.active;
    const current=host?.documents?.find(d=>d.id===before.owner.documentId);
    const visible=view.documents?.find(d=>d.active && d.doc===doc);
    requireCurrent(Number.isSafeInteger(doc) && view.hostDocumentVersion===1 && view.hostOwnsDocuments===true &&
      current && host.active===current.id && current.pendingSaves===0 && typeof current.revision==='string' &&
      /^[0-9]+$/.test(current.revision) && typeof current.dirty==='boolean' && visible && visible.dirty===current.dirty &&
      pdf.id===doc && pdf.state?.active===current.id && pdf.state.documents.some(d=>d.id===current.id &&
        d.revision===current.revision && d.dirty===current.dirty && d.pendingSaves===0) &&
      active?.doc===doc && Array.isArray(pdf.pages) && pdf.pages.length===visible.pages && visible.pages<=1000000 &&
      Number.isSafeInteger(active.page) && active.page>=1 && active.page<=visible.pages);
    requireCurrent(!view.home && !view.dialog && !view.close_prompt && !view.password_prompt && !view.palette_open &&
      !view.progress && !view.combine?.showing && !view.pending_opens?.length && ['select','hand'].includes(view.quick_tool) &&
      !active.auto_scrolling && !active.organize && !active.find_open && !active.comment_composer_open &&
      active.selected_comment==null && active.selected_comments?.length===0 && active.selected_pages?.length===0 &&
      active.cut_pages?.length===0 && !active.page_errors?.length && focus.truncated===false &&
      focus.count===focus.widgets.length && focus.widgets.every(w=>typeof w.role==='string' && !/input|edit/i.test(w.role)));
    const angles=pdf.pages.map(({rotation})=>{
      requireCurrent(Number.isSafeInteger(rotation) && rotation%90===0);
      return (rotation%360+360)%360;
    });
    const result={page:active.page,pages:visible.pages,rotation:angles[active.page-1],dirty:current.dirty};
    const stamp=JSON.stringify([before,current.revision,result,view.mode,view.quick_tool,active.layout,
      focus.widgets.map(w=>[w.id,w.role])]);
    return {stamp,result,angles,revision:current.revision,before};
  }

  async function capture() {
    try {
      const {stamp,before:{owner:{documentId,resourceId}}}=await snapshot();
      return {stamp,documentId,resourceId};
    } catch {return null;}
  }

  // Native history includes the person's own edits. Inspect only command availability.
  async function available(direction) {
    const command=direction==='undo'?'edit.undo':'edit.redo';
    const menu=await api().request('ui.commands',{});
    const entries=menu?.commands?.filter(item=>item.id===command);
    if(entries?.length===1 && typeof entries[0].enabled==='boolean')return entries[0].enabled;
  }

  async function match(request,stamp) {
    const [state,enabled]=await Promise.all([snapshot().catch(()=>null),
      request.history ? available(request.direction).catch(()=>null) : true]);
    requireCurrent(state && state.stamp===stamp && (!request.page || request.page<=state.result.pages) &&
      (!request.rotate || request.page===state.result.page));
    if (enabled===false) throw Object.assign(Error('There is nothing to '+request.direction+' in this PDF.'),{name:'HistoryEmptyError'});
    requireCurrent(enabled===true);
    return state;
  }

  async function review(id,args,stamp) {
    const request=proposal(id,args);
    const {result}=await match(request,stamp);
    const {rotate,navigate,page,direction}=request;
    const rows=[['Current page',result.page+' of '+result.pages],['Current rotation',result.rotation+'°']];
    if (request.history) {
      const action=direction==='undo'?'Undo':'Redo';
      return {title:action+' one PDF edit?',confirmLabel:action,rows,mutation:true,
        message:action+' the latest available step in this PDF. This can affect your own edits on any page.',
        details:'The file stays unsaved. Chat receives only whether the action succeeded.'};
    }
    if (navigate) rows.push(['Show page',String(page)]);
    if (rotate) rows.push(['Rotate page '+page,'90° '+direction]);
    return {
      title:rotate ? 'Rotate the current PDF page?' : navigate ? 'Show another PDF page?' : 'Share PDF page details?',
      confirmLabel:rotate ? 'Rotate page' : navigate ? 'Show page' : 'Share page details',
      rows, mutation:rotate,
      message:rotate ? 'The change stays unsaved. Use Undo in PdfCraft to reverse it.' :
        navigate ? 'PdfCraft will show the requested page without editing the PDF.' : 'The PDF will stay unchanged.',
      details:'Chat receives the page number, page count, rotation and unsaved status. Page text and images stay private.'
    };
  }

  let operation=0;
  function guard(state,sequence,check) {
    let current;
    try {current=context();} catch {current=null;}
    requireCurrent(sequence===operation && JSON.stringify(state.before)===JSON.stringify(current));
    check();
  }

  // Both trusted buttons and authorized chat actions use the PDF's own Undo/Redo.
  // A page insertion or removal can change both the page number and page count.
  async function applyHistory(direction,state,sequence,check) {
    const undo=direction==='undo', command=undo?'edit.undo':'edit.redo';
    await check.refresh?.();
    guard(state,sequence,check);
    try {
      const applied=await dispatch(command);
      const [after,reversible]=await Promise.all([snapshot(),available(undo?'redo':'undo')]);
      requireCurrent(sequence===operation && applied?.ran===command && reversible &&
        after.before.input===state.before.input && JSON.stringify(after.before.owner)===JSON.stringify(state.before.owner) &&
        after.before.binding===state.before.binding && after.revision!==state.revision);
      return {result:{status:undo?'undone':'redone'},stamp:after.stamp};
    } catch {
      throw Error('Could not verify PDF history. Check the document in PdfCraft before continuing.');
    }
  }

  async function history(direction,stamp,check) {
    const sequence=++operation;
    const request=proposal('pdf-history',{direction});
    requireCurrent(typeof check==='function');
    const state=await match(request,stamp);
    await applyHistory(direction,state,sequence,check);
    return true;
  }

  async function execute(id,args,stamp,candidate,check) {
    const sequence=++operation;
    const request=proposal(id,args);
    requireCurrent(candidate!=null && typeof check==='function');
    const {before:{owner}}=await match(request,stamp);
    let permitted;
    try {permitted=await authorize(candidate,{...owner,operation:id});} catch {permitted=false;}
    if (permitted!==true) throw Error('PDF access was not approved.');
    const state=await match(request,stamp);
    const {rotate,navigate,page,direction}=request;
    if (request.history) return applyHistory(direction,state,sequence,check);
    await check.refresh?.();
    guard(state,sequence,check);
    if (!navigate && !rotate) return {result:state.result,stamp};
    try {
      await dispatch(rotate ? (direction==='right' ? 'page.rotate' : 'page.rotate_ccw') : null,page);
      const after=await snapshot();
      requireCurrent(after.before.input===state.before.input && JSON.stringify(after.before.owner)===JSON.stringify(owner) &&
        after.before.binding===state.before.binding && after.result.page===page && after.result.pages===state.result.pages &&
        (rotate ? after.revision!==state.revision && after.result.dirty : after.revision===state.revision));
      if (rotate) state.angles[page-1]=(state.result.rotation+(direction==='right' ? 90 : 270))%360;
      requireCurrent(sequence===operation && after.angles.every((angle,i)=>angle===state.angles[i]));
      return {result:after.result,stamp:after.stamp};
    } catch {
      throw Error('Could not verify the PDF action. Check the current page in PdfCraft before trying again.');
    }
  }
  return Object.freeze({commands,generation,capture,review,execute,history});
}
