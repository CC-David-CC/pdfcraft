/** App-owned document choices. All account reads still use the shared service. */
export function canonicalPath(value, {root = false} = {}) {
  if (root && value === '') return value;
  if (typeof value !== 'string' || !value || value.length > 2048 || value.startsWith('/') || value.endsWith('/') ||
      value.split('/').some(p => !p || p === '.' || p === '..' || p.startsWith('.') || /[\0\\]/.test(p))) throw Error('A path relative to My files is required.');
  return value;
}

export function pdfDestination(value, original) {
  const path = canonicalPath(value);
  if (!/[.]pdf$/i.test(path)) throw Error('Choose a file name ending in .pdf.');
  if (path === original) throw Error('Choose a different name for the copy. Use Save to update the original.');
  return path;
}

function copyName(path) {
  const stem = path.replace(/[.]pdf$/i, '');
  const copy = / copy(?: ([0-9]{1,6}))?$/i.exec(stem);
  return (copy ? stem.slice(0,copy.index) + ' copy ' + (Number(copy[1] || 1) + 1) : stem + ' copy') + '.pdf';
}

export function createDialogs({element, signal, check, temporary = false, onChange = () => {}, onClose = () => {}}) {
  let active = null;
  function ask(title, build) {
    check(); if (active) return Promise.reject(Error('Finish the current PdfCraft dialog first.'));
    const node = document.createElement('dialog'), heading = document.createElement('h2'), body = document.createElement('div'), actions = document.createElement('div');
    node.className = 'webos-pdfcraft-close webos-pdfcraft-dialog'; heading.textContent = title;
    heading.id = 'pdfcraft-dialog-' + crypto.randomUUID(); node.setAttribute('aria-labelledby', heading.id); node.append(heading, body, actions); element.append(node);
    return new Promise(resolve => {
      let settled = false;
      const finish = value => { if (settled) return; settled = true; signal.removeEventListener('abort', cancel); active = null; node.close(); node.remove(); if(!signal.aborted)onClose(node.dataset.kind); onChange(); resolve(value); };
      const cancel = () => finish(null); active = node; onChange();
      const button = (label, value, action) => {
        const b = document.createElement('button'); b.type = 'button'; b.textContent = label;
        b.addEventListener('click', () => action ? action() : finish(value)); actions.append(b); return b;
      };
      node.addEventListener('cancel', event => {event.preventDefault(); cancel();}); signal.addEventListener('abort', cancel, {once:true});
      build({node,body,button,finish,valid:()=>!settled&&!signal.aborted}); node.showModal();
      node.querySelector('input,button')?.focus();
    });
  }
  return Object.freeze({
    get active() { return active !== null; },
    rotate(page) {
      return ask('Rotate page ' + page + '?', ({node,button}) => {
        node.dataset.kind = 'rotate';
        button('Cancel',null);
        button('90° left','page.rotate_ccw');
        button('90° right','page.rotate');
      });
    },
    path(initial, original) {
      return ask('Save As', ({node,body,button,finish}) => {
        node.dataset.kind = 'path'; const label = document.createElement('label'), input = document.createElement('input'), error = document.createElement('p');
        label.textContent = temporary ? 'File name in My files' : 'Account file path';
        input.value = original ? copyName(original) : initial;
        input.required = true;
        input.addEventListener('focus', () => {
          const start = input.value.lastIndexOf('/') + 1;
          const end = input.value.replace(/[.]pdf$/i, '').length;
          input.setSelectionRange(start, end);
        }, {once:true});
        label.append(input);
        body.append(label);
        if (temporary) {
          const hint = document.createElement('p');
          hint.id = 'pdfcraft-hint-' + crypto.randomUUID();
          hint.textContent = 'Saved files stay in this tab. Download a copy from Files before leaving.';
          input.setAttribute('aria-describedby',hint.id);
          body.append(hint);
        }
        error.setAttribute('role','alert');
        body.append(error);
        const save = () => {
          try {
            const path = canonicalPath(input.value);
            const name = path.split('/').at(-1);
            const ext = original?.match(/[.]pdf$/i)?.[0] || '.pdf';
            finish(pdfDestination(name.includes('.') ? path : path + ext, original));
          } catch (e) {
            error.textContent = e.message;
            input.focus();
          }
        };
        input.addEventListener('keydown',event=>{if(event.key==='Enter'){event.preventDefault();save();}});
        button('Save',null,save); button('Cancel',null);
      });
    },
    recover(path, needsCopy) {
      return ask('Recover unsaved PdfCraft document?', ({node,body,button}) => {
        node.dataset.kind = 'recovery'; const message=document.createElement('p');
        message.textContent='A browser-local draft for '+(path||'an untitled document')+' is available. It is not a confirmed account save.'+
          (needsCopy?' The saved file changed or could not be verified; recovered work will require Save As.':'');
        body.append(message); button('Recover draft','recover'); button('Discard draft','discard'); button('Later',null);
      });
    },
    close() {
      return ask('Save changes before closing PdfCraft?', ({node,body,button}) => {
        node.dataset.kind='close'; const message=document.createElement('p');message.textContent='This document has unsaved changes.';body.append(message);
        button('Save','save');button('Discard changes','discard');button('Cancel',null);
      });
    },
    open(files, directory='') {
      return ask(temporary ? 'Open from My files' : 'Open account document', ({node,body,button,finish,valid}) => {
        node.dataset.kind='open'; const breadcrumb=document.createElement('p'), up=document.createElement('button'), list=document.createElement('div'), status=document.createElement('p');
        up.type='button';up.textContent='Up';status.setAttribute('role','status');list.className='webos-pdfcraft-file-list';body.append(breadcrumb,up,list,status);let generation=0, current='';
        async function load(path) {
          const version=++generation;try {
            canonicalPath(path,{root:true});check();status.textContent='Loading files…';up.disabled=true;
            const result=await files.list(path);check();if(!valid()||version!==generation)return;
            current=path;breadcrumb.textContent='My files'+(path?' / '+path:'');up.disabled=!path;list.replaceChildren();
            for(const entry of result.entries){
              const target=canonicalPath((path?path+'/':'')+entry.name), b=document.createElement('button');b.type='button';b.textContent=entry.name;b.dataset.path=target;
              b.addEventListener('click',()=>entry.directory?void load(target):finish({kind:'account',path:target}));list.append(b);
            }
            status.textContent=result.entries.length?'Choose a document or folder.':'This folder is empty.';
          } catch(error) {if(valid()&&version===generation){status.textContent=error.message;up.disabled=!current;}}
        }
        up.addEventListener('click',()=>void load(current.includes('/')?current.slice(0,current.lastIndexOf('/')):''));
        const input=document.createElement('input');input.type='file';input.accept='.pdf,application/pdf';input.hidden=true;body.append(input);
        input.addEventListener('change',()=>{const file=input.files?.[0];if(!file)return;if(file.size>128*1024*1024){status.textContent='File exceeds 128 MiB.';return;}finish({kind:'import',file});});
        button('Import from this device',null,()=>{input.value='';if(typeof input.showPicker==='function')input.showPicker();else input.click();});button('Cancel',null);
        void load(directory);
      });
    }
  });
}
