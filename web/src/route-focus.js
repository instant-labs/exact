function routeArrive(visit){
  /*native-pop{*/entry/*}else{*/const entry/*}native-pop*/=historyEntry();
  requestAnimationFrame(()=>{
    const active=/*embed{*/r.getRootNode()/*}else{*/document/*}embed*/.activeElement;
    if(routeTop()!==visit||historyEntry()!==/*native-pop{*/entry/*}else{*/entry/*}native-pop*/||active?.isConnected&&!active.matches('body,[inert],[inert] */*arrival.cover*/')/*arrival.overlay*/)return;
    const pane=/*arrival.pane*/;
    /*arrival-autofocus{*/for(const el of pane?.querySelectorAll('[autofocus]:not(:disabled)')??[]){
      if(!routeVisible(el))continue;
      el.focus({preventScroll:true});
      if(el.matches(':focus'))return;
    }
    /*}else{*//*}arrival-autofocus*/const heading=pane?.querySelector(':scope>header :is(h1,h2,h3,h4,h5,h6,[role=heading])');
    const node=routeVisible(heading)?heading:pane;
    if(routeVisible(node)){
      if(!node.hasAttribute('tabindex'))node.tabIndex=-1;
      node.focus({preventScroll:true});
    }
  });
}
/*stack-hash{*//* A deep link can arrive before its target. Check after accepted turns until
the target mounts. User input and Back take priority over a pending jump. */
let routeAnchor,anchorFrame,anchorNode;
for(const type of ['pointerdown','keydown','wheel'])
  r.addEventListener(type,()=>routeAnchor=anchorNode=null,{capture:true,passive:true});
function routeJump(changed,hash){
  if(changed){
    routeAnchor=anchorNode=null;
    if(hash)try{routeAnchor=decodeURIComponent(hash)}catch{routeAnchor=hash}
  }
  if(!routeAnchor||anchorFrame||anchorNode?.isConnected)return;
  anchorFrame=requestAnimationFrame(()=>{
    anchorFrame=0;
    if(!routeAnchor||!r.isConnected)return;
    const node=r.getRootNode().getElementById(routeAnchor);
    if(!r.contains(node)||!routeVisible(node)||node.closest('[aria-busy=true]'))return;
    /* Follow remounts only while no other control has claimed focus. */
    if(anchorNode&&document.activeElement!==document.body){routeAnchor=anchorNode=null;return}
    anchorNode=node;
    /* A found anchor now owns scroll, even if a saved scroller is still missing. */
    /*route-scroll{*//*scroll-task{*/scrollCancel();/*}else{*/routeScrollCancel();/*}scroll-task*//*}else{*//*}route-scroll*/
    if(node.tabIndex<0&&!node.hasAttribute('tabindex'))node.tabIndex=-1;
    node.focus({preventScroll:true});
    node.scrollIntoView();
  });
}
/*}else{*//*}stack-hash*/
/*shell-travel{*//* A refreshed row can disappear for one or more turns. Keep its focus only
while the visit, public ID and row key still match and no user has moved on. */
let routeControl;
r.addEventListener('focusin',({target})=>{
  const key=target._k??target.dataset?.k;
  routeControl=target.id&&target.tabIndex>=0&&key?.includes('[')?
    {id:target.id,key,node:target}:null;
},true);
r.addEventListener('focusout',({target})=>{
  if(routeControl?.node===target)queueMicrotask(()=>{
    if(routeControl?.node===target&&target.isConnected&&document.activeElement!==target)routeControl=null;
  });
},true);
for(const type of ['pointerdown','keydown','wheel'])
  r.addEventListener(type,()=>{if(!routeControl?.node?.isConnected)routeControl=null},{capture:true,passive:true});
function routeKeepControl(moved){
  if(moved){routeControl=null;return}
  const saved=routeControl;
  if(!saved||saved.node?.isConnected||saved.waiting)return;
  saved.node=null;
  saved.waiting=true;
  requestAnimationFrame(()=>{
    saved.waiting=false;
    if(routeControl!==saved||!r.isConnected||document.activeElement!==document.body)return;
    const node=r.getRootNode().getElementById(saved.id);
    if(node&&(node._k??node.dataset.k)===saved.key&&r.contains(node)&&routeVisible(node))node.focus({preventScroll:true});
  });
}
/*}else{*//*}shell-travel*/
