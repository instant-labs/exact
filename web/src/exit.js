// Take the box before a replacement can move it. Only the copy outlives the row.
function playExits(parent,rows){
  const reduced=matchMedia('(prefers-reduced-motion: reduce)');
  const keep=new Set(rows.map(row=>row.key));
  for(const [node,animation] of parent._exits){
    if(keep.has(node._k??node.dataset.k))continue;
    parent._exits.delete(node);
    if(reduced.matches)continue;
    const {left,top,width,height}=node.getBoundingClientRect();
    if(!width||!height)continue;
    const copy=node.cloneNode(true),css=getComputedStyle(node);
    /*fields{*/
    // Cloning a field keeps its edited value. Restore its viewport after layout.
    const fields='input,textarea';
    const offsets=Array.from(node.querySelectorAll(fields),field=>[field.scrollLeft,field.scrollTop]);
    /*}else{*//*}fields*/
    copy.inert=true;
    copy.setAttribute('aria-hidden','true');
    for(const element of [copy,...copy.querySelectorAll('*')]){
      for(const attr of element.getAttributeNames()){
        if(/^data-(destructive|exact-(layout|control|mode|ink|material|blur|own-ink))$/.test(attr))continue;
        if(attr.startsWith('data-')||['id','name','form','autofocus'].includes(attr))element.removeAttribute(attr);
      }
    }
    /*modes{*/
    for(const name of css)if(name.startsWith('--exact-mode-'))copy.style.setProperty(name,css.getPropertyValue(name));
    /*}else{*//*}modes*/
    for(const name of ['font','lineHeight','color','colorScheme','direction','textAlign',
                       'letterSpacing','wordSpacing','whiteSpace'])copy.style[name]=css[name];
    Object.assign(copy.style,{
      position:'fixed',margin:0,inset:'auto',left:left+'px',top:top+'px',
      boxSizing:'border-box',width:width+'px',height:height+'px',
      pointerEvents:'none',transition:'none',animation
    });
    document.documentElement.append(copy);
    /*fields{*/copy.querySelectorAll(fields).forEach((field,i)=>field.scroll(...offsets[i]));/*}else{*//*}fields*/
    function retire(){
      copy.remove();
      reduced.removeEventListener('change',retire);
      removeEventListener('pagehide',retire);
    }
    reduced.addEventListener('change',retire);
    addEventListener('pagehide',retire);
    Promise.allSettled(copy.getAnimations().map(a=>a.finished)).then(retire);
  }
}
