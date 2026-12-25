function seek([id,item,block,inline,behavior,,offset],key){
  focusById(id,key,node=>{
    const expected=JSON.stringify(item);
    const match=key=>{
      const raw=windowItemKey(key??'');
      return raw&&raw.slice(0,raw.lastIndexOf(':'))===expected;
    };
    const state=typeof windowLists==='undefined'?null:windowLists.get(node);
    if(!state){
      const row=[...node.children].find(child=>match(child._k??child.dataset.k));
      if(!row)return;
      row.scrollIntoView({block:block??'start',inline:inline??'nearest',behavior:offset?'instant':behavior??'auto'});
      if(offset)node.scrollBy({top:offset,behavior:'instant'});
      return;
    }
    const i=state.next.findIndex(row=>match(row.key));
    if(i<0)return;
    windowBand(node,state);
    const {port,rail,offsetAt}=state;
    function place(){
      const start=offsetAt(i),end=offsetAt(i+1)-port.clientHeight;
      const y=port===node?port.scrollTop:-rail.getBoundingClientRect().top;
      const nearest=Math.max(Math.min(start,end),Math.min(y,Math.max(start,end)));
      const top=(block==='end'?end:block==='center'?(start+end)/2:block==='nearest'?nearest:start)+(offset??0);
      (port===node?node:window).scrollTo({top:port===node?top:scrollY+top-y,behavior:behavior??'auto'});
      windowBand(node,state);
    }
    place();
    // Newly mounted rows can wrap. Settle this band before the next focus command.
    if(state.resize&&behavior!=='smooth'&&!offset&&state.slots.has(i)){
      const sizes=[...state.slots.values()].map(target=>({target,contentRect:{height:parseFloat(getComputedStyle(target).height)}}));
      if(state.resize(sizes)){
        windowBand(node,state);
        place();
      }
    }
  });
}
