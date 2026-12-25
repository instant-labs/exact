function popoverCommand([method,id,source],key){
  const anchor=typeof source==='string'?focusById(source,key,node=>node):source;
  return focusById(id,key,node=>{
    if(node.popover==null)return;
    const open=node.matches(':popover-open');
    if(method==='hidePopover'||open&&method==='togglePopover'){
      if(open)node.hidePopover();
    }else if(!open)node.showPopover(anchor?{source:anchor}:undefined);
    else if(node.ownerDocument.activeElement===node.ownerDocument.body){
      node.querySelector('[autofocus]:not(:disabled)')?.focus({preventScroll:true});
    }
    return node;
  });
}
/*context{*/let contextPress;
// The element that had the focus when each popover opened, whatever opened it.
const contextBefore=new WeakMap();
r.addEventListener('beforetoggle',e=>{
  if(e.newState==='open')contextBefore.set(e.target,r.getRootNode().activeElement);
},true);
function contextPopover(e){
  const trigger=e.target.closest('[data-exact-context]');
  if(!trigger?.dataset.exactContext||!r.contains(trigger))return;
  const root=trigger.getRootNode();
  /*selection{*/
  // Focusing a menu item can clear WebKit's document selection.
  const preserve=()=>{
    const s=document.getSelection();
    if(!s||s.isCollapsed||!trigger.contains(s.anchorNode)||!trigger.contains(s.focusNode))return;
    const {anchorNode:a,anchorOffset:i,focusNode:b,focusOffset:j}=s;
    return ()=>{
      if(s.isCollapsed&&a.isConnected&&b.isConnected&&i<=a.length&&j<=b.length)s.setBaseAndExtent(a,i,b,j);
    };
  };
  const restore=preserve();
  /*}else{*//*}selection*/
  const menu=popoverCommand(['showPopover',trigger.dataset.exactContext,trigger],(trigger._k??trigger.dataset.k)?.replace(/^n[0-9]+/,''));
  if(!menu)return;
  e.preventDefault();
  if(!menu.contains(root.activeElement))
    menu.querySelector('button:enabled:not([aria-disabled=true]),a[href],[tabindex="0"]')?.focus();
  /*selection{*/restore?.();
  /*}else{*//*}selection*/
  contextPress?.abort();
  if(!e.buttons)return;
  // WebKit and Firefox take the release of this press for one outside the menu, and hide the
  // menu before they send pointerup. Show it again there, with the focus it had.
  const press=contextPress=new AbortController(),listen={capture:true,signal:press.signal};
  const before=contextBefore.get(menu),focused=root.activeElement;
  let hidden=0,held,escape;
  // A submenu can stand beside the menu, so listen at the mount.
  r.addEventListener('beforetoggle',e=>{
    if(e.newState!=='closed')return;
    held=root.activeElement;
    // The app can have used the Escape for something else.
    hidden=escape&&!escape.defaultPrevented||e.source?0:e.timeStamp;
    escape=false;
    // A script's hide is over by now. The browser's own still waits for this event.
    queueMicrotask(()=>{if(!menu.matches(':popover-open'))hidden=0;});
  },listen);
  // A second button sends no pointerdown while the first is down.
  for(const type of ['pointerdown','mousedown','pointercancel'])addEventListener(type,()=>press.abort(),listen);
  for(const type of ['keydown','keyup'])
    addEventListener(type,e=>{escape=type==='keydown'&&e.key==='Escape'&&e;},listen);
  addEventListener('pointerup',e=>{
    press.abort();
    // If the focus has left the menu meanwhile, the menu stays closed.
    if(held!==focused&&!menu.contains(held))return;
    if(hidden<e.timeStamp||menu.matches(':popover-open'))return;
    /*selection{*/const again=preserve();
    /*}else{*//*}selection*/
    const quiet=new AbortController();
    // Inside a shadow root, focus that moves between two of its nodes never reaches the window.
    for(const node of [window,root])for(const type of ['blur','focus','focusin','focusout'])
      node.addEventListener(type,e=>e.stopImmediatePropagation(),{capture:true,signal:quiet.signal});
    try{
      if(menu.contains(held)){
        root.activeElement?.blur();
        before?.focus({preventScroll:true});
      }
      // A focus listener that the page added earlier can have removed the menu.
      if(menu.isConnected&&menu.popover)menu.showPopover({source:trigger});
      if(root.activeElement!==held)held?.focus({preventScroll:true});
      /*selection{*/again?.();
    /*}else{*//*}selection*/
    }finally{quiet.abort();}
    // A `beforetoggle` from here on starts a change of the app's own, which it hears of.
    const told=new AbortController();
    for(const type of ['beforetoggle','toggle'])menu.addEventListener(type,e=>{
      if(e.target!==menu)return;
      told.abort();
      if(e.oldState==='open'&&e.newState==='open')e.stopImmediatePropagation();
    },{capture:true,signal:told.signal});
  },listen);
}
r.addEventListener('contextmenu',contextPopover);
/*}else{*//*}context*/
