const pointerHandlers=new WeakMap();
let activePointer;
function retirePointer(node){
  if(activePointer?.node!==node)return;
  const {id,off}=activePointer;
  activePointer=null;
  off?.();
  if(node.hasPointerCapture(id))node.releasePointerCapture(id);
}
function attachPointer(node,type,run){
  let handlers=pointerHandlers.get(node);
  if(!handlers){
    handlers={};
    pointerHandlers.set(node,handlers);
  }
  handlers[type]=run;
  const complete=handlers.pointerdown&&handlers.pointermove&&handlers.pointerup;
  const dispatch=(kind,e)=>{
    if(!e.isPrimary||node._retired)return;
    const id=e.pointerId,drag=activePointer;
    if(drag&&(drag.node!==node||drag.id!==id))return;
    if(!(handlers.pointerdown&&handlers.pointermove&&handlers.pointerup))return handlers[kind]?.(e);
    if(kind==='pointerdown'){
      if(drag||e.button!==0)return;
      handlers.suppress=null;
      // Defer setPointerCapture until movement exceeds a small drag threshold so a simple click on an inner link
      // does not retarget pointerup/click onto the outer draggable container.
      const onWinMove=ev=>{if(activePointer?.node===node&&!activePointer.captured&&ev.pointerId===id&&!node.contains(ev.target))dispatch('pointermove',ev);};
      const onWinUp=ev=>{if(activePointer?.node===node&&!activePointer.captured&&ev.pointerId===id&&!node.contains(ev.target))dispatch('pointerup',ev);};
      const onWinCancel=ev=>{if(activePointer?.node===node&&!activePointer.captured&&ev.pointerId===id&&!node.contains(ev.target))cancel(ev);};
      window.addEventListener('pointermove',onWinMove,true);
      window.addEventListener('pointerup',onWinUp,true);
      window.addEventListener('pointercancel',onWinCancel,true);
      activePointer={node,id,x:e.clientX,y:e.clientY,captured:false,off(){
        window.removeEventListener('pointermove',onWinMove,true);
        window.removeEventListener('pointerup',onWinUp,true);
        window.removeEventListener('pointercancel',onWinCancel,true);
      }};
    }else if(drag){
      const dist=Math.hypot(e.clientX-drag.x,e.clientY-drag.y);
      if(kind==='pointermove'&&!drag.captured&&dist>2){
        drag.captured=true;
        drag.off?.();
        drag.off=null;
        try{node.setPointerCapture(id);}catch{}
      }
      if(dist>4)handlers.suppress=id;
      if(kind==='pointerup')retirePointer(node);
    }else if(kind==='pointerup')return;
    handlers[kind]?.(e);
  };
  node.addEventListener(type,e=>dispatch(type,e));
  if(!complete)return;
  const cancel=e=>{
    if(activePointer?.node!==node||activePointer.id!==e.pointerId)return;
    handlers.suppress=e.pointerId;
    retirePointer(node);
    handlers.pointerup(e);
  };
  node.addEventListener('pointercancel',cancel);
  node.addEventListener('lostpointercapture',cancel);
  node.addEventListener('click',e=>{
    if(e.detail&&handlers.suppress===e.pointerId){
      handlers.suppress=null;
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  },true);
}
