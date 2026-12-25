const focusRows=new WeakMap(), focusEntries=new WeakMap(), focusTargets=new Map();

function refreshFocusTarget(node){
  const row=focusRows.get(node);
  const domId=node.id;
  const id=domId&&r.contains(node)?row?.[0]??domId:null;
  const old=focusEntries.get(node);
  if(old&&old.id===id&&old.key===row?.[1])return;
  if(old){
    const {id,key,group,rowNodes}=old;
    group.nodes.delete(node);
    if(rowNodes){
      rowNodes.delete(node);
      if(!rowNodes.size)group.rows.delete(key);
    }
    if(!group.nodes.size)focusTargets.delete(id);
    focusEntries.delete(node);
  }
  if(!id)return;
  let group=focusTargets.get(id);
  if(!group)focusTargets.set(id,group={nodes:new Set(),rows:new Map()});
  const key=row?.[1];
  let rowNodes;
  if(key){
    rowNodes=group.rows.get(key);
    if(!rowNodes)group.rows.set(key,rowNodes=new Set());
    rowNodes.add(node);
  }
  group.nodes.add(node);
  focusEntries.set(node,{id,key,group,rowNodes});
}

function rememberFocusRow(node,row){
  const next=row.focus;
  if(!next)return;
  const previous=focusRows.get(node);
  if(previous&&previous[0]===next[0]&&previous[1]===next[1])return;
  focusRows.set(node,next);
  refreshFocusTarget(node);
}

function refreshFocusTree(root){
  if(root.id)refreshFocusTarget(root);
  if(!root.firstElementChild)return;
  for(const node of root.querySelectorAll('[id]'))refreshFocusTarget(node);
}

function refreshFocusRecords(records){
  for(const record of records){
    if(record.type==='attributes'){
      refreshFocusTarget(record.target);
    }else{
      for(const node of record.removedNodes)if(node.nodeType===1)refreshFocusTree(node);
      for(const node of record.addedNodes)if(node.nodeType===1)refreshFocusTree(node);
    }
  }
}

const focusObserver=new MutationObserver(refreshFocusRecords);
focusObserver.observe(r,{childList:true,subtree:true,attributes:true,attributeFilter:['id']});
refreshFocusTree(r);

function focusRowTargets(rows,key){
  if(!key)return;
  const row=rows.get(key);
  if(row||key[0]!=='[')return row;
  const path=JSON.parse(key);
  while(path.length>1){
    path.pop();
    const parent=rows.get(JSON.stringify(path));
    if(parent)return parent;
  }
}

/*covered{*/const inCoveredPage=node=>node.closest('COVERED');
function liveTargets(nodes){
  return nodes.size<2?nodes:new Set([...nodes].filter(node=>!inCoveredPage(node)));
}
let commandVisit=null;
function commandTargets({nodes,rows},key){
  const row=focusRowTargets(rows,key);
  const only=keep=>new Set([...nodes].filter(keep));
  if(commandVisit!==null&&commandVisit!==routeTop()[0]){
    const under=node=>node.closest('UNDER');
    if(row&&![...row].some(under))return row;
    const opened=only(node=>!under(node));
    if(opened.size)return opened;
  }
  if(row)return row;
  const own=page=>(page?._k??page?.dataset.k)?.replace(/^n[0-9]+/,'').slice(0,-1);
  const holds=page=>own(page)&&key?.startsWith(own(page));
  return only(node=>{
    const page=node.closest('PAGE');
    return holds(page)||!inCoveredPage(node)&&(!own(page)||![...r.querySelectorAll('COVERED')].some(holds));
  });
}

/*}else{*//*}covered*/function focusById(id,key/*control.target-arg*/){
  refreshFocusRecords(focusObserver.takeRecords());
  const group=focusTargets.get(id);
  if(!group||!r.isConnected){/*control.focus-missing*/}
  const nodes=/*control.targets*/;
  if(nodes.size!==1){/*control.focus-ambiguous*/}
  const node=nodes.values().next().value;
  for(let parent=node;;parent=parent.parentElement){
    if(parent.hasAttribute('inert')){/*control.focus-inert*/}
    if(/*control.check-aria*/parent.getAttribute('aria-hidden')==='true'){/*control.focus-hidden*/}
    if(parent===r)break;
  }
  /*control.target-action*/node.focus?.();
}
