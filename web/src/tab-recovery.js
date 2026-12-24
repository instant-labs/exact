const doc=root.getRootNode();
const groups=Object.keys(rules).map(r=>'[role='+r+']').join(',');
const group=n=>n?.closest?.(groups);
const mount=root.nodeType===1?root:null;
/*menus{*/const automatic=p=>p?.role==='menu'&&p.popover==='auto';
const opens=n=>n?.commandForElement?/^(show|toggle)-popover$/i.test(n.command)&&n.commandForElement:
    n?.popoverTargetAction!=='hide'&&n?.popoverTargetElement;
let opened,last;/*}else{*//*}menus*/
function takes(p,i){
    const {axis,orient}=rules[p.role];
    return axis&&(axis==='both'||!(i%2)===(axis==='vertical'||orient&&p.ariaOrientation==='vertical'));
}
function members(p){
    const {selector,direct}=rules[p.role];
    return [...p.querySelectorAll('button,a[href]')].filter(n=>
        (direct?n.parentNode:group(n))===p&&n.matches(selector));
}
const eligible=n=>!n.closest(':disabled:not(fieldset),[inert],[aria-disabled=true],dialog:not([open])')&&
    n.checkVisibility({visibilityProperty:1})&&[...n.getClientRects()].some(r=>r.width*r.height);
/*replace{*/
const controls=n=>(n.dataset.exactRefAriaControls??n.getAttribute('aria-controls'))?.match(/[^\t\n\f\r ]+/g);
function tabFor(all,id){
    let tab;
    for(const n of all){
        const ids=controls(n);
        if(!ids?.includes(id))continue;
        if(tab||ids.length>1)return;
        tab=n;
    }
    return tab;
}
function uniquePanel(all,stop){
    const id=controls(stop)?.[0];
    if(id&&tabFor(all,id))return id;
}
/*}else{*//*}replace*/
const shows=n=>!n||n.checkVisibility()||getComputedStyle(n).display==='contents'&&shows(n.parentElement);
const state=new WeakMap();
let focused=doc.activeElement;
function update(p){
    if(!p?.isConnected||!root.contains(p)||p.hasAttribute('data-exact-key')||
        p.closest('[data-exact-tabs]')!==mount)return;
    const prev=state.get(p),old=prev?.stop;
    if(!old&&!shows(p))return;
    const all=/*panels{*/p.role==='tablist'?members(p):[]/*}else{*/members(p)/*}panels*/;
    const live=all.filter(eligible),active=doc.activeElement;
    /*panels{*/
    if(!all.some(n=>n.getAttribute('aria-controls')?.split(/\s+/)
        .some(id=>doc.getElementById(id)?.role==='tabpanel'))){
        if(prev){
            state.delete(p);
            for(const n of prev.all)n.removeAttribute('tabindex');
        }
        return;
    }
    /*}else{*//*}panels*/
    const lost=old&&old===focused&&!live.includes(old);
    const take=lost&&(!active||active===doc.body||active===old);
    const {entry}=rules[p.role];
    let stop=live.includes(active)?active:null;
    /*panels{*//*}else{*/if(!stop&&p.role==='toolbar')stop=live.find(n=>n.tabIndex===0);/*}panels*/
    const chosen=!stop&&entry&&live.find(n=>n.getAttribute(entry)==='true');
    if(!take&&chosen)stop=chosen;
    /*replace{*/
    if(!stop&&prev?.id&&!old.isConnected){
        const replacement=tabFor(all,prev.id);
        if(live.includes(replacement))stop=replacement;
    }
    /*}else{*//*}replace*/
    /*panels{*//*}else{*/if(!stop&&live.includes(old))stop=old;/*}panels*/
    if(!stop&&/*panels{*/lost/*}else{*/old/*}panels*/){
        const i=prev.all.indexOf(old);
        const remaining=new Set(live);
        stop=prev.all.slice(i+1).find(n=>remaining.has(n))||
            prev.all.slice(0,i).findLast(n=>remaining.has(n));
    }
    stop??=chosen||live[0];
    state.set(p,{all,stop
        /*replace{*/,id:p.role==='tablist'&&stop&&uniquePanel(all,stop)/*}else{*//*}replace*/
    });
    for(const n of all){
        const index=n===stop?0:-1;
        if(n.tabIndex!==index)n.tabIndex=index;
    }
    if(lost)focused=null;
    if(take)stop?.focus();
    /*menus{*/if(p===opened){
        const enter=p.matches(':popover-open')&&!p.contains(active)&&
            (document.activeElement===document.body||opens(active)===p);
        if(enter&&!live.length)return;
        opened=null;
        if(enter)live.at(last===p?-1:0).focus();
        if(p===last)last=null;
    }/*}else{*//*}menus*/
}
const waiting=new Set();
let due=false;
function flush(){
    due=false;
    for(const p of waiting){
        waiting.delete(p);
        update(p);
    }
}
function later(p){
    if(focused&&(p.contains(focused)||state.get(p)?.stop===focused)){
        update(p);
        return;
    }
    waiting.add(p);
    if(due)return;
    due=true;
    requestAnimationFrame(()=>requestAnimationFrame(flush));
}
root.addEventListener('keydown',flush,true);
root.addEventListener('focusin',e=>update(group(focused=e.target)));
root.addEventListener('focusout',({target,relatedTarget})=>{
    if(relatedTarget)focused=null;
    queueMicrotask(()=>{
        if(focused===target&&eligible(target))focused=null;
        const p=group(target);
        if(p&&rules[p.role].entry&&group(relatedTarget)!==p)update(p);
    });
});
function scan(node,add){
    if(node.matches?.(groups))add(node);
    node.querySelectorAll?.(groups).forEach(add);
}
new MutationObserver(records=>{
    const dirty=new Set(),add=p=>dirty.add(p);
    /*panels{*/
    const panel='[role=tabpanel]';
    if(records.some(({target,attributeName:a,addedNodes,removedNodes})=>a?
        a==='role'&&target.id||a==='id'&&target.role==='tabpanel':
        [...addedNodes,...removedNodes].some(n=>n.matches?.(panel)||n.querySelector?.(panel))))
        root.querySelectorAll('[role=tablist]').forEach(add);
    /*}else{*//*}panels*/
    for(const {target,addedNodes,attributeName} of records){
        const p=group(target);
        if(p){
            const kept=attributeName==='tabindex'&&state.get(p);
            if(kept&&kept.all.includes(target)&&target.tabIndex===(target===kept.stop?0:-1))continue;
            add(p);
        }
        for(const n of addedNodes)scan(n,add);
        if(attributeName&&!p&&target.childElementCount)scan(target,add);
    }
    dirty.forEach(later);
}).observe(root,{subtree:true,childList:true,attributeFilter:[
    /*replace{*/'aria-controls','data-exact-ref-aria-controls',/*}else{*//*}replace*/
    'role','disabled','aria-disabled','aria-selected',/*panels{*/'aria-controls','id'/*}else{*/'aria-checked'/*}panels*/,'inert','open','hidden','tabindex','style','class']});
root.addEventListener('toggle',({target:p,newState})=>{
    /*menus{*/if(p===opened)opened=null;
    if(newState==='open'&&automatic(p))return p.addEventListener('toggle',()=>{
        opened=p;
        scan(p,update);
    },{once:true});
    if(p===last)last=null;/*}else{*//*}menus*/
    scan(p,later);
},true);
root.querySelectorAll(groups).forEach(later);
