const windowSights=new WeakMap();
function windowObserveIntersection(node,run){
  queueMicrotask(()=>{
    if(!r.contains(node))return;
    let root=node.parentElement;
    for(;root&&root!==r;root=root.parentElement){
      const state=typeof windowLists==="undefined"?null:windowLists.get(root);
      if(state&&state.port!==root)continue;
      const {overflowX,overflowY}=getComputedStyle(root);
      if(/auto|scroll|hidden/.test(overflowX)||/auto|scroll|hidden/.test(overflowY))break;
    }
    if(root===r||root===document.scrollingElement)root=null;
    const rootMargin=node.dataset.exactIntersectMargin||"0px",port=root??document;
    let observers=windowSights.get(port);
    if(!observers)windowSights.set(port,observers=new Map());
    if(!observers.has(rootMargin))observers.set(rootMargin,new IntersectionObserver(windowSee,{root,rootMargin}));
    const observer=observers.get(rootMargin);
    node._windowIntersection?.disconnect();
    node._windowIntersection={observer,run,disconnect(){observer.unobserve(node)}};
    observer.observe(node);
  });
}
function windowSee(entries,observer){
  const tell=({target,isIntersecting,intersectionRatio})=>{
    const sight=target._windowIntersection;
    if(!r.contains(target)||sight.observer!==observer)observer.unobserve(target);
    else sight.run({isIntersecting,intersectionRatio,stopPropagation(){},preventDefault(){}});
  };
  /*sights.join{*/const bodies=joined=[];
  let told;
  try{told=entries.filter(entry=>{const before=bodies.length;tell(entry);return bodies.length>before;});}finally{joined=null;}
  if(!told.length)return;
  let ran=0,alone=false/*sights.route*/;
  const from=i=>()=>{
    if(i&&(alone/*sights.moved*/))return;
    ran=i+1;
    bodies[i]();
    if(ran<bodies.length)return from(ran);
  };
  const result=turn(from(0));
  if(told.length===1)return;
  alone=result!=='Accepted';
  told.slice(result==='CommitRefused'?0:alone?1:ran).forEach(tell);/*}else{*/entries.forEach(tell);/*}sights.join*/
}
