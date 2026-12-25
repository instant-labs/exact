function $sourceCall(fn,args,receiver){
  const pure=fn.pure===true, value=Reflect.apply(fn,receiver,args);
  if(!pure)return value;
  if(value instanceof ReadableStream)value.cancel().catch(()=>{});
  else if(typeof value?.then==='function')Promise.resolve(value).catch(()=>{});
  else return value;
  throw TypeError('A pure source must return a synchronous value');
}
// Readers belong to committed requests. Retire after commit so rollback leaves
// the previous reader live. A late module may return a stream after retirement.
const $readers=new Map();
function $retireSources(all=false){
  for (const [i,{seq,reader}] of $readers) {
    if (all||resources[i]?.seq!==seq) {
      $readers.delete(i);
      reader.cancel().catch(()=>{});
    }
  }
}
addEventListener('pagehide',e=>{if(!e.persisted)$retireSources(true)});
r.addEventListener('exact-retire',()=>{hidden=true;$retireSources(true)});
async function $sourceResult(i, seq, value, settle){
  if (!(value instanceof ReadableStream)) return settle(true,value);
  if (hidden || resources[i]?.seq!==seq) return value.cancel().catch(()=>{});
  let reader;
  try {
    let replied=false;
    reader=value.getReader();
    $readers.set(i,{seq,reader});
    for (;;) {
      const {done,value}=await reader.read();
      if ($readers.get(i)?.reader!==reader) break;
      if (done) {
        if (!replied) settle(false,Error("Stream ended without a reply"));
        break;
      }
      replied=true;
      settle(true,value);
    }
  } catch (e) {
    settle(false,e);
  } finally {
    reader?.releaseLock();
    if ($readers.get(i)?.reader===reader) $readers.delete(i);
  }
}
