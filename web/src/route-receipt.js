if(published&&moved&&/*tabs{*//*tab-focus{*/!tabChanged&&traversing!==true&&/*}else{*/traversing!==true&&(tabChanged||/*}tab-focus*//*}else{*/traversing!==true&&/*}tabs*/now.length>=old.length/*tabs{*//*tab-focus{*//*}else{*/)/*}tab-focus*//*}else{*//*}tabs*/)routeArrive(top);
/*stack-hash{*/routeJump(changed,(moved||prev[5]!==top[5])&&(!published||traversing!==true&&now.length>=old.length)&&top[5]);/*}else{*//*}stack-hash*/
/*shell-travel{*/routeKeepControl(moved||prev[5]!==top[5]);/*}else{*//*}shell-travel*/
/*timed-commit{*/if(published&&(changed||traversing))routeRevision++;
/*}else{*//*}timed-commit*//*split-blur{*/if(prev?.[0]!==top[0])turn.moved(prev?.[2],top[2]);
/*}else{*//*}split-blur*//*commit-blur{*/if(routeBlur.arrival){routeBlur.arrival=null;traversing=false;}
else if(changed)routeBlur.restore=null;
/*}else{*//*}commit-blur*/published=nav;}finally{publishing--;}
}
/*route-delivery{*//*route-gates{*/function routeGates(){
  /*esm-sweep{*/$appPending=[];/*}else{*//*}esm-sweep*/
  /*platform-gates{*/platformReplay();/*}else{*//*}platform-gates*/
  /*gate-sweep{*/let passes=0,changed;do{changed=false;/*}else{*//*}gate-sweep*/
  for(const [index,row]of resources.entries()){
    /*esm-batch{*/if(row.appEsm)continue;/*}else{*//*}esm-batch*/
    /*esm-sweep{*/if(row.appEsm){
      if(appEsmSync(false,index))changed=true;
      forced.delete(index);
      continue;
    }/*}else{*//*}esm-sweep*/
    /*world-gates{*/if(row.world)continue;/*}else{*//*}world-gates*/
    /*platform-gates{*/if(row.platform){
      /*gate-sweep{*/const before=row.enabled;/*}else{*//*}gate-sweep*/
      platformGate(row,forced.has(index));
      /*gate-sweep{*/if(before!==row.enabled||forced.has(index))changed=true;/*}else{*//*}gate-sweep*/
      continue;
    }/*}else{*//*}platform-gates*/
    /*input-gates{*/if(/*page-gates{*/row.pageLimit||/*}else{*//*}page-gates*/row.inputs){
      const moved=/*page-gates{*/row.pageLimit?pageGate(row,index):/*}else{*//*}page-gates*/pageScalarGate(row,index,/*refresh{*/forced.delete(index)/*}else{*/false/*}refresh*/);
      /*gate-sweep{*/if(moved)changed=true;/*}else{*//*}gate-sweep*/
      continue;
    }/*}else{*//*}input-gates*/
    /*refresh{*/if(forced.has(index))row.force=true;/*}else{*//*}refresh*/
    const enabled=row.gate(),identity=enabled?JSON.stringify(row.request()):null;
    /*gate-sweep{*/if(enabled!==row.enabled||enabled&&(identity!==row.identity/*refresh{*/||row.force/*}else{*//*}refresh*/))changed=true;/*}else{*//*}gate-sweep*/
    if(!enabled){row.pending=false;row.failed=false;row.failure=null;row.active=null;}
    else if(identity!==row.identity/*refresh{*/||row.force/*}else{*//*}refresh*/){
      row.pending=true;row.failed=false;row.failure=null;
      /*hydrate{*/const req=row.request();
      row.active={resource:index,request:req,forced:!!row.force||row.enabled===false};
      keptHydrate(index,row,req);
      /*}else{*/row.active={resource:index,request:row.request(),forced:/*refresh{*/!!row.force||/*}else{*//*}refresh*/row.enabled===false};/*}hydrate*/
      /*refresh{*/row.force=false;/*}else{*//*}refresh*/
    }
    row.identity=identity;row.enabled=enabled;
  }
  /*esm-batch{*/appEsmSync();/*}else{*//*}esm-batch*/
  /*refresh{*/forced.clear();/*}else{*//*}refresh*/
  /*gate-sweep{*/if(changed&&++passes>resources.length)throw Error('resource gate cycle');}while(changed);/*}else{*//*}gate-sweep*/
}/*}else{*/function routeGates(){forced.clear();}/*}route-gates*//*}else{*//*}route-delivery*/
/*native-pop{*/function routePop({key}){
  const request=pending={key,visit:routeTop()};requests.set(key,request);
  const release=()=>{if(pending===request)pending=null;if(requests.get(key)===request)requests.delete(key);};
  try{
    const result=navigation.traverseTo(key);
    if(result?.committed)result.committed.catch(release);else release();
    (result?.finished??result)?.catch?.(()=>{});
  }catch{release();}
}/*}else{*//*}native-pop*/
/*continuation{*/regionListen(navigation,'currententrychange',/*}else{*/navigation.addEventListener('currententrychange',/*}continuation*//*split-blur{*/turn.receive=/*}else{*//*}split-blur*/({navigationType/*native-pop{*/,from/*}else{*//*private-rows{*/,from/*}else{*//*}private-rows*//*}native-pop*/})=>{
  if(writing){writing=false;return;}
  /*private-rows{*/const prior=record;/*}else{*//*}private-rows*/
/*native-pop{*//*owner-kept{*//*}else{*//*recent-push{*/  recentPush=navigationType==='push'&&publishing&&from&&record?.scope===routeScope&&Array.isArray(record.router?.stack)
    ?{entry:from,visit:record.router.stack.at(-1)?.[0]}:null;
/*}else{*//*}recent-push*//*}owner-kept*//*}else{*//*}native-pop*/  record=null;
  /*startup{*/if(adoption)return;/*}else{*//*}startup*/
/*private-rows{*/if(!navigationType||navigationType==='replace'){
    const owner=historyEntry(),key=owner.key;
    if(captures.has(key)){
      if(navigationType&&from?.key===key){
        from.removeEventListener?.('dispose',disposePaths);
        watchPaths(owner);
      }
      if(!navigationType||!prior||
        pathFields.some(k=>JSON.stringify(prior[k])!==JSON.stringify(current()[k])))captures.delete(key);
    }
  }
/*}else{*//*}private-rows*/  if(navigationType!=='traverse'){
    /*stack-hash{*/if(navigationType&&!publishing&&routeTop()[2]===routeAddress()&&routeTop()[5]!==location.hash.slice(1))turn(routeReadHash);/*}else{*//*}stack-hash*/
    /*native-pop{*/if(!publishing&&navigationType)pending=null;/*}else{*//*}native-pop*/
    return;
  }
/*continuation{*/  /*route-scroll{*/let previous;/*}else{*//*}route-scroll*/
/*}else{*//*}continuation*/  /*native-pop{*/const key=historyEntry().key,request=requests.get(key),active=request===pending;
  if(request){
    requests.delete(key);if(active)pending=null;
    const top=routeTop(),target=active&&top!==request.visit&&routeTarget(top);
    if(target){routePop(target);return;}
    const url=top[2]!==routeAddress()&&top[2];
    if(url&&!active){
      publishing++;
      try{stamp(url,/*tabs{*/nav.tabs.some(([,stack])=>stack.some(e=>e===request.visit))/*}else{*/nav.stack.some(e=>e===request.visit)/*}tabs*/);}
      finally{publishing--;}
      if(from===entry)entry=historyEntry();
      return;
    }
    /*shell-travel{*//* Back may refine a query on the original visit. Preserve its opener
    and scroll across replaceState, keeping private row paths out of history. */
    if(url&&top[0]===request.visit[0]){
      const {focus,focusVisit,focusFrame,scroll}=/*private-rows{*/entryPaths/*}else{*/current/*}private-rows*/();
      stamp(url);
      /*private-rows{*/savePaths/*}else{*/writeRecord/*}private-rows*/({focus,focusVisit,focusFrame,scroll});
    }else /*}else{*//*}shell-travel*/stamp(url/*retry-receipt{*/,false,true/*}else{*//*}retry-receipt*/);
  }else/*}else{*//*}native-pop*/{/*native-pop{*/requests.clear();pending=null;/*}else{*//*}native-pop*/
/*continuation{*/    /*route-scroll{*/previous=routeTop();/*}else{*//*}route-scroll*/
/*}else{*//*}continuation*/    /*slide{*/return routeSlide(()=>{
    /*}else{*//*}slide*//*tx-split{*/const txRaw=routeAddress(),txFrom=current().router,txTop=txFrom?.stack?.at(-1);let txAt;try{txAt=routeURL(txRaw,true);}catch(e){if(txTop?.[2]!==txRaw)throw e;}const txTarget=txAt?txAt.row.name:txTop[1];
    const txCommit=()=>{traversing=true;try{turn(()=>{nav=routeMove('go',nav,txRaw,txAt,txFrom);/*stack-hash{*/routeReadHash();/*}else{*//*}stack-hash*/});}finally{traversing=false;}routeRestore();};
    const txSeq=++regionNavSeq;if(regionViews.has(txTarget))txCommit();else regionLoad(txTarget).then(()=>{if(txSeq===regionNavSeq&&!hidden)txCommit();},()=>{if(txSeq===regionNavSeq&&!hidden)location.reload();});return;/*}else{*/traversing=true;/*auth-fence{*/let fenced=false;/*}else{*//*}auth-fence*/
    try{/*shell-travel{*/const owner=r.querySelector('[data-route-navigate]');
      if(owner?._navigateRun&&!owner._retired){
        const visit=current().router?.stack?.at(-1)?.[0];
        if(Number.isSafeInteger(visit))owner.dataset.routeTraverse=visit;
        try{routeInput(routeAddress()+location.hash,owner);}
        finally{delete owner.dataset.routeTraverse;}
      }else /*}else{*//*}shell-travel*//*split-blur{*/if(/*}else{*//*}split-blur*/turn(()=>{
      /*auth-fence{*/const curRec=current();fenced=typeof curRec.authGen!=='string'||curRec.authGen!==routeAuthGen;if(fenced){/*commit-blur{*/routeBlur.restore=null;/*}else{*//*}commit-blur*/nav=routeMove('open',typeof routeShape==='function'?routeShape({tabs:[],tab:'',next:nav.next}):{stack:[],next:nav.next},routeAddress());return;}/*}else{*//*}auth-fence*//*continuation{*/const raw=routeAddress(),arrival=current().router,d=arrival?.stack?.at(-1)?.[2]===raw?undefined:routeURL(raw,true);
      nav=routeMove('go',nav,d?.url??raw,d,d?.redirected?undefined:arrival);
      /*}else{*/nav=routeMove('go',nav,routeAddress(),undefined,current().router);/*}continuation*//*stack-hash{*/routeReadHash();/*}else{*//*}stack-hash*/
    })/*split-blur{*/==='Deferred')return/*}else{*//*}split-blur*/;}finally{traversing=false;}
    /*commit-blur{*/if(historyEntry().key!==routeBlur.restore)return;
    /*}else{*//*}commit-blur*//*auth-fence{*/if(fenced)return;/*}else{*//*}auth-fence*//*}tx-split*//*slide{*/
    routeRestore();
    },true);/*}else{*//*}slide*/
  }
  routeRestore(/*continuation{*//*route-scroll{*/undefined,previous===routeTop()/*}else{*//*}route-scroll*//*}else{*//*}continuation*/);
});
addEventListener('pageshow',({persisted})=>{
  if(persisted){record=null;/*startup{*/if(adoption)return;/*}else{*//*}startup*//*native-pop{*/pending=null;requests.clear();/*owner-kept{*//*}else{*//*recent-push{*/recentPush=null;/*}else{*//*}recent-push*//*}owner-kept*//*}else{*//*}native-pop*//*auth-fence{*/routeFencePoll();/*}else{*//*}auth-fence*//*route-scroll{*/routeScrollRestore(true);/*}else{*//*}route-scroll*/}
});
