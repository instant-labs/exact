const firstHoverMount=!r._hover,hover=r._hover??={};
if(firstHoverMount)addEventListener('pageshow',restoreHover);
let retiredHover;
function hoverActive(){return hover.active??=new Map();}
function hoverTop(){let top=null;for(const s of hoverActive().values())top=s;return top;}
function retireHover(node,owner){
  const active=hover.active;
  if(active?.has(node))(retiredHover??=[]).push({...active.get(node),owns:owner?.()});
}
function releaseHover(){
  if(!retiredHover?.length)return;
  const active=hover.active;
  for(const sample of retiredHover){
    active?.delete(sample.node);
    if(hover.hot?.node===sample.node)hover.hot=hoverTop();
  }
  (hover.removed??=[]).push(...retiredHover);
  retiredHover=undefined;
  hoverFrame();
}
function hoverLive(sample){return sample&&!sample.node._retired&&r.contains(sample.node);}
function hoverLeave(sample){
  if(!sample.owns||sample.owns())sample.deliver({type:'pointerleave',target:sample.node,stopPropagation(){}});
}
function restoreHover(event){
  if(!event.persisted)return;
  const samples=[...(hover.removed??[]),...(hover.active?hover.active.values():[])];
  if(hover.pending!==undefined)cancelAnimationFrame(hover.pending);
  hover.pending=undefined;
  hover.queue?.clear();
  hover.removed=null;
  hover.active?.clear();
  hover.hot=null;
  if(r.isConnected)for(const sample of samples)hoverLeave(sample);
}
function hoverFrame(){
  if(hover.pending!==undefined)return;
  hover.pending=requestAnimationFrame(()=>{
    hover.pending=undefined;
    if(!r.isConnected){hover.queue?.clear();hover.removed=null;hover.active?.clear();hover.hot=null;return;}
    const removed=hover.removed;
    if(removed?.length){
      hover.removed=null;
      for(const sample of removed)hoverLeave(sample);
    }else if(hover.queue?.size){
      const batch=[...hover.queue.values()];
      hover.queue.clear();
      const active=hoverActive();
      for(const sample of batch){
        if(!hoverLive(sample))continue;
        const had=active.get(sample.node),oldHot=hover.hot;
        if(sample.event.type==='pointerenter'){
          active.set(sample.node,sample);
          hover.hot=sample;
        }else{
          active.delete(sample.node);
          if(hover.hot?.node===sample.node)hover.hot=hoverTop();
        }
        const result=sample.deliver(sample.event);
        if(result==='CommitRefused'||result==='Dropped'||result==='OwnerGone'){
          if(had)active.set(sample.node,had);else active.delete(sample.node);
          hover.hot=oldHot;
        }
      }
    }
    if(hover.removed?.length||hover.queue?.size)hoverFrame();
  });
}
function queueHover(node,deliver,event){
  if(node._retired||!r.contains(node)||event.pointerType==='touch'&&(event.type!=='pointerleave'||!hover.active?.has(node)))return;
  (hover.queue??=new Map()).set(node,{node,deliver,event});
  hoverFrame();
}
