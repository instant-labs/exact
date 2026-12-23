import {test,expect} from 'bun:test';
import {countDoors} from '../route-loading/literal-browser.mjs';
import {fixtureReady,frozenDocument} from './browser.mjs';

export function blurRedirectTests(page,once){
 function watchEdit(kind){
  if(kind==='back')click('push');
  const field=get('modal-blur'),events=[],posts=[],writes=[];
  for(const type of ['input','change','blur'])field.addEventListener(type,e=>events.push([type,e.isTrusted]),true);
  if(kind==='reenter')field.addEventListener('blur',()=>{
   field.value='later';
   field.dispatchEvent(new Event('change',{bubbles:true}));
  },{capture:true,once:true});
  window.fetch=(_,init)=>{posts.push([location.pathname,JSON.parse(init.body).value]);return new Promise(()=>{})};
  for(const method of ['pushState','replaceState']){
   const write=history[method];
   history[method]=function(...args){
    writes.push([method,args[2],get('saved').textContent,get('notice').open]);
    if(kind==='refuse')throw new DOMException('refused','SecurityError');
    return write.apply(this,args);
   };
  }
  window.editState=()=>[events,location.pathname,get('route').textContent,get('saved').textContent,
   get('modal-blur').value,get('notice').open,writes,posts,pageErrors];
  field.focus();
  field.select();
 }
 async function sendEdit(name,kind,mutate,text='fresh',init='',read='editState()'){
  return page(name,async(evaluate,send)=>{
   await evaluate(`(${watchEdit})(${JSON.stringify(kind)})`);
   if(init)await evaluate(init);
   await send('Input.insertText',{text});
   expect(await evaluate("[get('modal-blur').value,get('saved').textContent]")).toEqual([text,'initial']);
   if(kind==='back')await evaluate("navigation.back().finished.catch(e=>{if(e.name!=='AbortError')throw e})");
   else await evaluate("click('push')");
   if(kind==='cold')await fixtureReady({evaluate},name,"__exactLoaded.has('redirected')");
   return evaluate(read);
  },mutate,"!!navigation.currentEntry?.getState()?.router");
 }
 const nativeEdit=[['input',true],['change',true],['blur',true]];
 function refuseStamp(limit,path='/other'){
  const write=navigation.updateCurrentEntry.bind(navigation),log=console.error;
  const failure=new DOMException('stamp refused','InvalidStateError');
  const attempts=[];
  let reports=0;
  console.error=error=>{if(error===failure)reports++;else log(error)};
  navigation.updateCurrentEntry=options=>{
   if(location.pathname===path){
    attempts.push(get('notice').open);
    if(attempts.length<=limit)throw failure;
   }
   write(options);
  };
  window.readStamp=()=>[attempts,reports,navigation.currentEntry.getState()?.router?.stack.at(-1)[2]??null,
   navigation.canGoForward];
 }
 const frame=e=>e('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))))');
 for(const name of ['blur-scroll','blur-scroll-release']){
  test(name+' restores the draft, focus and scroll after a refused authored Back stamp',async()=>{
   const run=mutate=>page(name,async(e,send)=>{
    await e("get('draft-0').focus();get('shared').scrollTop=230");
    await send('Input.insertText',{text:'kept'});
    await frame(e);
    await e("click('push')");
    await frame(e);
    expect(await e("[location.pathname,get('shared').scrollTop]")).toEqual(['/detail',0]);
    await e(`(${refuseStamp})(1,'/');click('back')`);
    await fixtureReady({evaluate:e},name,"location.pathname==='/'");
    await frame(e);
    return e(`[location.pathname,get('route').textContent,get('draft-0').value,
     document.activeElement.dataset.testid??null,get('shared').scrollTop,readStamp(),pageErrors]`);
   },mutate,"!!navigation.currentEntry?.getState()?.router");
   expect(await run()).toEqual(['/','/','kept','draft-0',230,[[false,false],1,'/',true],[]]);
   const lost=await run(s=>once(s,'||received)',')'));
   expect(lost).toEqual(['/','/','kept',null,0,[[false],0,'/',true],['Uncaught InvalidStateError: stamp refused']]);
  });
 }
 test('embedded links navigate only the current frame for same-tab targets',async()=>{
  await page('blur-embed-change',async e=>{
   const result=await e(`(()=>{
    const app=mountEmbed(host,{shadow:true});
    const link=host.shadowRoot.querySelector('a');
    const follow=target=>{
     link.target=target;
     let handled;
     document.addEventListener('click',event=>{
      handled=event.defaultPrevented;
      event.preventDefault();
     },{once:true});
     link.click();
     return [handled,app.url];
    };
    const results=['_blank','other','_top','_SeLf'].map(follow);
    app.destroy();
    return results;
   })()`);
   expect(result).toEqual([[false,'/'],[false,'/'],[false,'/'],[true,'/detail']]);
  },undefined,'typeof window.mountEmbed==="function"');
 });
 for(const kind of ['change','blur']){
  const name='blur-embed-'+kind;
  test(name+' delivers only the mounted field on public navigation',async()=>{
   const run=(shadow,inside,mutate)=>page(name,async(e,send)=>{
    await e(`window.app=mountEmbed(host,{shadow:${shadow}});
     const root=host.shadowRoot||host;
     window.field=id=>root.querySelector('[data-testid="'+id+'"]');
     ${inside?"field('field').focus();field('field').select()":"outside.focus()"}`);
    if(inside)await send('Input.insertText',{text:'fresh'});
    return e(`(()=>{app.navigate('/detail');
     const result=[app.url,field('route').textContent,field('saved').textContent,
      document.activeElement===outside,location.pathname,pageErrors];
     app.destroy();return result})()`);
   },mutate,'typeof window.mountEmbed==="function"');
   for(const shadow of [false,true]){
    expect(await run(shadow,false)).toEqual(['/detail','/detail','initial',true,'/',[]]);
    expect(await run(shadow,true)).toEqual(['/detail','/detail',kind==='change'?'fresh':'blurred',false,'/',[]]);
   }
   const probe=kind==='change'?'_control':'_retireBlur';
   const lost=await run(false,false,s=>once(s,'__activeEl()?.'+probe,'__activeEl().'+probe));
   expect(lost).toEqual(['/','/','initial',true,'/',[]]);
  });
 }
 const pendingEdit='document.activeElement._control===2&&document.activeElement._offer';
 const changedVisit='published.stack.at(-1)[0]!==routeTop()[0]';
 async function beginQuery(e,send){
  await e(`(${watchEdit})('query');
   window.field=get('modal-blur');
   window.topRow=()=>navigation.currentEntry.getState().router.stack.at(-1);
   window.visit=topRow()[0]`);
  await send('Input.insertText',{text:'fresh'});
 }
 async function enterQuery(send){
  const enter={key:'Enter',code:'Enter',windowsVirtualKeyCode:13};
  await send('Input.dispatchKeyEvent',{...enter,type:'keyDown',text:'\r'});
  await send('Input.dispatchKeyEvent',{...enter,type:'keyUp'});
 }
 async function queryState(e){
  await frame(e);
  return e(`[editState(),location.pathname+location.search,get('query').textContent,
   topRow()[2],visit===topRow()[0],field===get('modal-blur'),field===document.activeElement,
   field.selectionStart,field.selectionEnd,get('focused').textContent]`);
 }
 for(const kind of ['blur-query','blur-query-input','blur-query-listens','blur-query-input-listens']){
  const live=kind.includes('-input'),listens=kind.endsWith('-listens');
  for(const name of [kind,kind+'-release']){
   test(name+' keeps the caret when the field replaces the query on the same visit',async()=>{
    const run=mutate=>page(name,async(e,send)=>{
     await beginQuery(e,send);
     if(!live)await enterQuery(send);
     return queryState(e);
    },mutate,"!!navigation.currentEntry?.getState()?.router");
    const url='/?q=fresh';
    const result=(events,focused,blurs)=>[[events,'/',url,'fresh','fresh',false,
     [['replaceState',url,'fresh',false]],[],[]],url,'fresh',url,true,true,focused,5,5,blurs];
    expect(await run()).toEqual(result(nativeEdit.slice(0,live?1:2),true,'0'));
    const lost=await run(s=>{
     const always=once(s,changedVisit,'true');
     return listens||live?always:once(always,pendingEdit,'document.activeElement._control===2&&document.activeElement._change');
    });
    expect(lost).toEqual(result(nativeEdit,false,listens?'1':'0'));
   });
  }
 }
 for(const name of ['blur-query-external','blur-query-external-release']){
  test(name+' keeps a pending edit through a query change from another control',async()=>{
   const run=mutate=>page(name,async(e,send)=>{
    await beginQuery(e,send);
    await e("click('push')");
    const before=await queryState(e);
    await enterQuery(send);
    return [before,await queryState(e)];
   },mutate,"!!navigation.currentEntry?.getState()?.router");
   const external='/?q=external',saved='/?q=fresh';
   const first=['replaceState',external,'initial',false];
   expect(await run()).toEqual([
    [[nativeEdit.slice(0,1),'/',external,'initial','fresh',false,[first],[],[]],
     external,'external',external,true,true,true,5,5,'0'],
    [[nativeEdit.slice(0,2),'/',saved,'fresh','fresh',false,[first,['replaceState',saved,'fresh',false]],[],[]],
     saved,'fresh',saved,true,true,true,5,5,'0'],
   ]);
   const [lost]=await run(s=>once(s,changedVisit,'true'));
   expect(lost).toEqual([[nativeEdit,'/',saved,'fresh','fresh',false,[['replaceState',saved,'fresh',false]],[],[]],
    saved,'fresh',saved,true,true,false,5,5,'0']);
  });
 }
 for(const name of ['blur-change-only','blur-change-only-release']){
  test(name+' commits a departing edit before history without a blur handler',async()=>{
   const accepted=[nativeEdit,'/detail','/detail','fresh','fresh',true,
    [['pushState','/detail','fresh',false]],[['/detail','fresh']],[]];
   expect(await sendEdit(name,'push')).toEqual(accepted);
   expect(await sendEdit(name,'refuse')).toEqual([nativeEdit,'/','/','initial','initial',false,
    [['pushState','/detail','fresh',false]],[],[]]);
   const lost=await sendEdit(name,'push',s=>once(s,pendingEdit,'false'));
   expect([lost[3],lost[5],lost[7],lost[8]]).toEqual(['initial',false,[],[]]);
  });
 }
 for(const name of ['blur-retired','blur-retired-release']){
  test(name+' keeps the departing field mounted until change and blur have run',async()=>{
   const run=(kind,mutate)=>sendEdit(name,kind,mutate,'fresh',
    "window.originalField=get('modal-blur')",
    "[editState(),originalField.isConnected]");
   for(const [kind,method] of [['push','pushState'],['back','replaceState']]){
    const saved=[nativeEdit,'/other','/other','fresh','fresh',true,
     [[method,'/other','fresh',false]],[['/other','fresh']],[]];
    expect(await run(kind)).toEqual([saved,false]);
   }
   expect(await sendEdit(name,'refuse')).toEqual([nativeEdit,'/','/','initial','initial',false,
    [['pushState','/other','fresh',false]],[],[]]);
   const refused=await sendEdit(name,'push',undefined,'fresh',"get('notice').showModal=undefined");
   expect(refused).toEqual([nativeEdit,'/other','/other','initial','initial',false,
    [['pushState','/other','initial',false]],[['/other','initial']],[]]);
   const [lost]=await run('push',s=>once(
    once(s,'routePaint();const old=published','const old=published'),
    'function commitView(){routeCommit();','function commitView(){routePaint();routeCommit();'));
   expect([lost[1],lost[3],lost[7],lost[8]]).toEqual(['/detail','initial',[],[]]);
  });
 }
 for(const name of ['blur-edit','blur-edit-release','blur-plain-edit','blur-plain-edit-release']){
  const accepted=method=>[nativeEdit,'/other','/other','fresh','fresh',true,[[method,'/other','fresh',false]],[['/other','fresh']],[]];
  test(name+' delivers the native change before the departing field saves its edit',async()=>{
   expect(await sendEdit(name,'push')).toEqual(accepted('pushState'));
   expect(await sendEdit(name,'back')).toEqual(accepted('replaceState'));
   expect(await sendEdit(name,'refuse')).toEqual([nativeEdit,'/','/','initial','initial',false,[['pushState','/other','fresh',false]],[],[]]);
   const stale=await sendEdit(name,'push',s=>once(s,'e.isTrusted?routeFieldEvent(e,run):run()','run()'));
   expect(stale[7]).toEqual([['/other','initial']]);
   const early=await sendEdit(name,'push',s=>once(s,'if(routeBlur.field){for(const id of dialogCommands)','if(false){for(const id of dialogCommands)'));
   expect(early[6]).toEqual([['pushState','/other','fresh',true]]);
  });
  test(name+' keeps the accepted edit when dispatch throws after a redirect',async()=>{
   const run=(kind,mutate)=>sendEdit(name,kind,mutate,'fresh',`
    const send=fetch;
    window.fetch=(...args)=>{send(...args);throw new TypeError('draft offline')};
   `,"[editState(),get('failure')?.textContent,navigation.canGoForward]");
   expect(await run('back')).toEqual([accepted('replaceState'),'offline',true]);
   expect(await run('push')).toEqual([accepted('pushState'),'offline',false]);
   const lost=await run('back',s=>once(s,'catch(error){queueMicrotask(','catch(error){throw error;queueMicrotask('));
   expect(lost).toEqual([[nativeEdit,'/other','/detail','initial','initial',false,
    [['replaceState','/other','fresh',false]],[['/other','fresh']],[]],'none',true]);
  });
  test(name+' retries only the entry stamp once the browser has moved',async()=>{
   const run=(kind,limit,mutate)=>sendEdit(name,kind,mutate,'fresh',`(${refuseStamp})(${limit})`,'[editState(),readStamp()]');
   expect(await run('push',1)).toEqual([accepted('pushState'),[[false,false],1,'/other',false]]);
   expect(await run('back',1)).toEqual([accepted('replaceState'),[[false,false],1,'/other',true]]);
   // After both attempts fail, the dialog's turn can repair the missing record.
   expect(await run('push',2)).toEqual([accepted('pushState'),[[false,false,true],2,'/other',false]]);
   expect(await run('push',Infinity)).toEqual([accepted('pushState'),[[false,false,true],2,null,false]]);
   const lost=await run('push',1,s=>once(s,'if(!arrived)throw error;','throw error;'));
   expect(lost).toEqual([[nativeEdit,'/other','/','initial','initial',false,
    [['pushState','/other','fresh',false]],[],[]],[[false],0,null,false]]);
  });
  test(name+' defers a synthetic change on the same field until after the redirect',async()=>{
   const final=value=>[[...nativeEdit,['change',false]],'/other','/other','later','later',true,
    [['pushState','/other',value,false]],[['/other',value]],[]];
   expect(await sendEdit(name,'reenter')).toEqual(final('fresh'));
   const mixed=await sendEdit(name,'reenter',s=>once(s,'e.isTrusted?routeFieldEvent(e,run):run()','routeFieldEvent(e,run)'));
   expect(mixed).toEqual(final('later'));
  });
 }
 test('a deferred redirect drops the fragment from the arrived entry',async()=>{
  const name='blur-continuation';
  const run=keep=>page(name,async e=>{
   const ready=signal=>fixtureReady({evaluate:e},name,signal);
   await e("click('detail')");
   await ready("!navigation.transition&&location.pathname==='/detail'&&!!get('other')");
   await e("history.replaceState(history.state,'','/detail#anchor');click('other')");
   await ready("!navigation.transition&&location.pathname==='/other'&&!!get('draft')");
   await e(`window.writes=[];
    const replace=history.replaceState;
    history.replaceState=function(state,title,url){
     const target=url+${keep?"location.hash":"''"};
     writes.push(target);
     return replace.call(this,state,title,target);
    };
    get('draft').focus();
    navigation.back().finished.catch(e=>{if(e.name!=='AbortError')throw e})`);
   return e(`[location.pathname+location.hash,get('live').textContent,
    navigation.currentEntry.getState()?.router?.stack.at(-1)[2],navigation.canGoForward,writes,pageErrors]`);
  },undefined,"doors>0&&document.readyState==='complete'",`(${countDoors})();`);
  const arrived=url=>[url,'other','/other',true,[url],[]];
  expect(await run(false)).toEqual(arrived('/other'));
  expect(await run(true)).toEqual(arrived('/other#anchor'));
 });
 function trackWindows(){
  const effects=[];
  window.open=url=>{
   effects.push(['open',url,location.pathname]);
   return {closed:false,location:new URL(url,location.href),focus(){effects.push(['focus',location.pathname])}};
  };
  return effects;
 }
 const windowProbe=`window.effects=(${trackWindows})();
  window.BroadcastChannel=class {postMessage({type}){effects.push(['message',type,location.pathname])}close(){}}`;
 function refusedLink(name,focus,mutate){
  return page(name,async e=>{
   await e(`window.initial=navigation.currentEntry.key;
    const refusal=new DOMException('refused','SecurityError'),log=console.error;
    console.error=error=>{if(error===refusal)effects.push(['reported']);else log(error)};
    history.replaceState=(_state,_title,url)=>{effects.push(['replace',url]);throw refusal};
    window.fetch=()=>{effects.push(['fetch']);return new Promise(()=>{})};
    if(${focus})get('modal-blur').focus();
    click('link')`);
   await fixtureReady({evaluate:e},name,"navigation.currentEntry.key!==initial&&!navigation.transition");
   return e(`[location.pathname,get('route').textContent,navigation.currentEntry.getState()?.router?.stack.at(-1)[2]??null,
    get('blurred').textContent,get('notice').open,effects,pageErrors]`);
  },mutate,"!!navigation.currentEntry?.getState()?.router",windowProbe);
 }
 for(const [variant,focus] of [
  ['blur-follow-home',false],['blur-plain-home',false],
  ['blur-follow-home',true],['blur-follow-replace',true],
 ]){
  for(const name of [variant,variant+'-release']){
   const label=focus?' with a focused field':'';
   test(name+' commits the arrived link when its authored replacement is refused'+label,async()=>{
    const effects=[['replace','/'],['reported']];
    if(focus)effects.unshift(['replace','/other'],['reported']);
    expect(await refusedLink(name,focus)).toEqual(['/detail','/detail','/detail','0',false,effects,[]]);
    if(focus&&variant==='blur-follow-home'){
     const late=await refusedLink(name,true,s=>once(s,"traversing==='link'&&routeTop()[2]!==","false&&routeTop()[2]!=="));
     expect(late).toEqual(['/detail','/',null,'0',false,
      [['replace','/'],['reported'],['replace','/other'],['reported'],['replace','/']],[]]);
     return;
    }
    const lost=await refusedLink(name,focus,s=>focus
     ?once(s,'routeBlur.arrival={retry:true};','')
     :once(s,"traversing='arrived';console.error(error);","traversing='arrived';console.error(error);return 'CommitRefused';"));
    expect(lost).toEqual(['/detail','/',null,'0',false,focus?effects.slice(0,-1):effects,[]]);
   });
  }
 }
 for(const variant of ['blur-follow-home','blur-plain-home']){
  for(const name of [variant,variant+'-release']){
   test(name+' replaces an intercepted address when navigate stays on the current visit',async()=>{
    const run=mutate=>page(name,async e=>{
     await e(`window.initial=navigation.currentEntry.key;
      const replace=history.replaceState;
      history.replaceState=function(...args){effects.push(['replace',args[2]]);return replace.apply(this,args)};
      click('link')`);
     await fixtureReady({evaluate:e},name,"navigation.currentEntry.key!==initial&&!navigation.transition");
     return e("[location.pathname,get('route').textContent,navigation.currentEntry.getState()?.router?.stack.at(-1)[2]??null,get('blurred').textContent,effects,pageErrors]");
    },mutate,"!!navigation.currentEntry?.getState()?.router",windowProbe);
    const opened=path=>[['open','/other',path],['focus',path],['message','focus',path]];
    expect(await run()).toEqual(['/','/','/','0',[['replace','/'],...opened('/')],[]]);
    const lost=await run(s=>once(s,variant==='blur-follow-home'?'||routeBlur.arrival)&&':'||traversing)&&',')&&'));
    expect(lost).toEqual(['/detail','/',null,'0',opened('/detail'),[]]);
   });
  }
 }
 for(const name of ['blur-follow','blur-follow-release']){
  test(name+' delivers the navigate window once when a refused blur retries the link',async()=>{
   const run=mutate=>page(name,async e=>{
    await e(`const replace=history.replaceState,log=console.error;
     const refusal=new DOMException('refused','SecurityError');
     console.error=error=>{if(error===refusal)effects.push(['reported']);else log(error)};
     history.replaceState=function(...args){
      effects.push(['replace',args[2]]);
      if(args[2]==='/other')throw refusal;
      return replace.apply(this,args);
     };
     get('modal-blur').focus();click('link');`);
    await fixtureReady({evaluate:e},name,"location.pathname==='/detail'");
    await frame(e);
    return e("[get('route').textContent,get('notice').open,get('blurred').textContent,effects,pageErrors]");
   },mutate,"!!navigation.currentEntry?.getState()?.router",windowProbe);
   const opened=[['open','/other','/detail'],['focus','/detail'],['message','focus','/detail']];
   const refused=['replace','/other'];
   const visit=effects=>['/detail',false,'0',effects,[]];
   const reported=['reported'];
   expect(await run()).toEqual(visit([refused,reported,...opened]));
   const silent=await run(s=>once(s,'console.error(turn.error);',''));
   expect(silent).toEqual(visit([refused,...opened]));
   const early=await run(s=>once(s,'if(browserCommands)browserCommands.push([deliverWindow])','if(false)browserCommands.push([deliverWindow])'));
   expect(early).toEqual(visit([...opened,refused,reported,['focus','/detail'],['message','nav','/detail']]));
  });
 }
 for(const [name,kind,path] of [['blur-window','push','/other'],['blur-window-release','cold','/redirect']]){
  test(name+' opens a reusable window once under the accepted address',async()=>{
   const send=(how,mutate,text='/detail')=>sendEdit(name,how,mutate,text,`window.effects=(${trackWindows})()`,'[editState(),effects]');
   const settled=(value,posts)=>[nativeEdit,path,path,value,value,false,[['pushState',path,value,false]],posts,[]];
   const opened=address=>[['open','/detail',address],['focus',address]];
   const accepted=settled('/detail',[[path,'/detail']]);
   expect(await send(kind)).toEqual([accepted,opened(path)]);
   if(kind==='push'){
    const refused=[nativeEdit,'/','/','initial','initial',false,[['pushState',path,'/detail',false]],[],[]];
    expect(await send('refuse')).toEqual([refused,[]]);
    expect(await send(kind,undefined,'invalid')).toEqual([settled('initial',[[path,'initial']]),[]]);
   }
   const early=await send(kind,s=>once(s,'if(browserCommands)browserCommands.push([deliverWindow])','if(false)browserCommands.push([deliverWindow])'));
   expect(early).toEqual([accepted,kind==='cold'?[...opened('/'),['focus','/']]:opened('/')]);
  });
 }

 for(const [name,kind,path,method] of [
  ['blur-window-reset','push','/other','pushState'],
  ['blur-window-reset-release','cold','/redirect','replaceState'],
 ]){
  test(name+' discards the queued window when blur resets the guarded session',async()=>{
   const init=`window.effects=(${trackWindows})();
    BroadcastChannel.prototype.postMessage=({type})=>{if(type)effects.push(['message',type])}`;
   const run=mutate=>sendEdit(name,kind,mutate,'/detail',init,
    '[editState(),Number(navigation.currentEntry.getState().authGen)>0,effects]');
   const edit=[nativeEdit,path,path,'/detail','/detail',false,[[method,path,'/detail',false]],[[path,'/detail']],[]];
   expect(await run()).toEqual([edit,true,[]]);
   const stale=await run(s=>once(s,'if(issued!==','if(false&&issued!=='));
   expect(stale).toEqual([edit,true,[['open','/detail',path],['focus',path],['message','focus']]]);
  });
 }

 test('a cold redirect replays the edit captured before blur',async()=>{
  const read=await sendEdit('blur-cold-edit-release','cold');
  expect(read).toEqual([nativeEdit,'/redirect','/redirect','fresh','fresh',true,
   [['pushState','/redirect','fresh',false]],[['/redirect','fresh']],[]]);
 });
 for(const name of ['blur-change-flat-release','blur-change-view-release']){
  test(name+' evaluates blur only after the suspended change has supplied its value',async()=>{
   const settled=(text,posts)=>[nativeEdit,'/redirect','/redirect',text,text,true,
    [['pushState','/redirect',text,false]],posts,[]];
   expect(await sendEdit(name,'cold')).toEqual(settled('fresh',[['/redirect','fresh']]));
   expect(await sendEdit(name,'cold',undefined,'refuse')).toEqual(settled('refuse',[]));
   const lost=await sendEdit(name,'cold',s=>once(s,'if(routeBlur.pending){routeBlur.steps.push','if(false){routeBlur.steps.push'));
   expect(lost).toEqual(settled('fresh',[]));
  });
 }

 function coldPush(outcome){
  const writes=[],posts=[];
  const read=()=>[location.pathname,get('route').textContent,
   navigation.currentEntry.getState().router.stack.at(-1)[2],get('blurred').textContent,
   get('notice').open,[...writes],[...posts],get('item-8')?.textContent??null,pageErrors];
  window.fetch=()=>{posts.push(location.pathname);return new Promise(()=>{})};
  const push=history.pushState;
  history.pushState=function(...args){
   writes.push(args[2]);
   if(outcome==='refuse'&&writes.length===1)throw new DOMException('refused','SecurityError');
   return push.apply(this,args);
  };
  get('modal-blur').focus();
  click('push');
  const before=read();
  // Both actions happen in the same task, before the module promise can settle.
  if(outcome==='supersede')click('other');
  window.afterLoad=read;
  return before;
 }
 test('the retry owns the captured field actions as soon as the import starts',async()=>{
  const name='blur-cold-edit-release';
  const retained=mutate=>page(name,async e=>{
   expect(await e("get('modal-blur').getAttribute('aria-label')"))
    .toBe('))routeFocus(); return routeReceive(arguments); try{a?.blur()}finally{routeBlur.field=null}');
   const pending=await e("get('modal-blur').focus();click('push');Object.hasOwn(window.suspension,'again')");
   await fixtureReady({evaluate:e},name,"__exactLoaded.has('redirected')");
   return [pending,await e("Object.hasOwn(window.suspension,'again')")];
  },s=>once(mutate(s),'regionWait(p,slot,token);','window.suspension=turn.error;regionWait(p,slot,token);'),
  "!!navigation.currentEntry?.getState()?.router","window.fetch=()=>new Promise(()=>{})");
  expect(await retained(s=>s)).toEqual([false,false]);
  expect(await retained(s=>once(s,'delete turn.error.again;',''))).toEqual([true,true]);
 });
 async function coldBlur(name,outcome,mutate){
  return page(name,async evaluate=>{
   expect(await evaluate("!__exactLoaded.has('redirected')")).toBe(true);
   const before=await evaluate(`(${coldPush})(${JSON.stringify(outcome)})`);
   await fixtureReady({evaluate},name,"__exactLoaded.has('redirected')");
   return [before,await evaluate('afterLoad()')];
  },mutate,"!!navigation.currentEntry?.getState()?.router");
 }
 for(const name of ['blur-coldview-release','blur-coldflat-release']){
  test(name+' waits for a cold redirect before publishing the push and blur together',async()=>{
   const home=['/','/','/','0',false,[],[],null,[]];
   const redirected=['/redirect','/redirect','/redirect','1',true,['/redirect'],['/redirect'],'Item 8 1',[]];
   expect(await coldBlur(name,'accept')).toEqual([home,redirected]);
   expect(await coldBlur(name,'refuse')).toEqual([home,['/','/','/','0',false,['/redirect'],[],null,[]]]);
   expect(await coldBlur(name,'supersede')).toEqual([home,['/other','/other','/other','0',false,['/other'],[],null,[]]]);
   const escaped=await coldBlur(name,'refuse',s=>once(s,'if(routeBlur.field){routeBlur.pending=','if(false){routeBlur.pending='));
   expect(escaped[1][5]).toEqual(['/detail','/redirect']);
  });
 }

 for(const kind of ['link','Back after session expiry']){
  test(kind+' keeps the requested focus when a redirect resumes',async()=>{
   const name='blur-link-focus-release';
   const run=mutate=>page(name,async e=>{
    await e(`(${watchNavigation})();window.targets=[];
     document.addEventListener('focusin',e=>targets.push(e.target.dataset.testid));`);
    if(kind==='link')await e("get('modal-blur').focus();click('link')");
    else await e(`get('push').focus();click('push');get('modal-blur').focus();
     addEventListener('popstate',()=>navigation.updateCurrentEntry({
      state:{...navigation.currentEntry.getState(),authGen:'expired'}
     }),{capture:true,once:true});
     navigation.back().finished`);
    await fixtureReady({evaluate:e},name,"__exactLoaded.has('redirected')");
    return e(`[location.pathname,get('route').textContent,document.activeElement.dataset.testid,
     targets.slice(targets.indexOf('modal-blur')),pageErrors]`);
   },mutate,"!!navigation.currentEntry?.getState()?.router");
   const outcome=(...targets)=>['/redirect','/redirect',targets.at(-1),['modal-blur',...targets],[]];
   expect(await run(s=>{
    expect(s).toContain('routeFenceSync');
    expect(s.match(/routeFence(?:Next|Bump|Commit)/)?.[0]).toBeUndefined();
    return s;
   })).toEqual(outcome('next'));
   const stale=await run(s=>once(s,'if(tr===true&&historyEntry().key===routeBlur.restore)routeRestore();','if(tr)routeRestore();'));
   expect(stale).toEqual(outcome('next',kind==='link'?'head-redirected':'push'));
  });
 }
 function autofocusAfterBack(name,fallback,mutate){
  const ready=fallback?"!!history.state?.router":"!!navigation.currentEntry?.getState()?.router";
  const init="window.savedApi=navigation;"+(fallback?"Object.defineProperty(window,'navigation',{value:undefined})":"");
  return page(name,async e=>{
   await e(`(${watchNavigation})();
    get('dialog-field').addEventListener('focus',()=>{
     const heading=document.createElement('h2');
     heading.dataset.testid='caption';
     heading.textContent='Caption';
     get('notice').appendChild(heading);
    },{once:true});
    click('push');get('modal-blur').focus();
    new Promise(resolve=>{addEventListener('popstate',()=>resolve(true),{once:true});history.back()})`);
   if(name.endsWith('-release'))await fixtureReady({evaluate:e},name,"__exactLoaded.has('redirected')");
   return e(`[readState(),document.activeElement?.dataset.testid,
    savedApi.entries().map(entry=>new URL(entry.url).pathname),savedApi.currentEntry.index]`);
  },mutate,ready,init);
 }
 for(const layout of ['flat','view']){
  const name='blur-focus-'+layout+'-release';
  test(name+' opens the dialog once when its autofocus handler navigates',async()=>{
   const run=async mutate=>(await coldBlur(name,'accept',mutate))[1];
   const redirect='/redirect',detail='/detail';
   expect(await run()).toEqual([detail,detail,detail,'1',true,[redirect,detail],[redirect],layout==='flat'?null:'Item 8 1',[]]);
   const duplicate=await run(s=>once(s,'routeBlur.steps=[];','routeBlur.retry=retry;routeBlur.steps=[];'));
   expect(duplicate).toEqual([redirect,redirect,redirect,'2',true,[redirect,redirect],[redirect,redirect],
    layout==='flat'?'Item 8 2':'Item 8 1',[]]);
  });
 }
 for(const name of ['blur-focus-flat-release','blur-focus-view-release','blur-replace-flat-release',
  'blur-replace-view-release','blur-replace']){
  const replace=name.startsWith('blur-replace');
  for(const fallback of [false,true]){
   test(name+' gives dialog autofocus its own navigation after Back redirects'+(fallback?' without the Navigation API':''),async()=>{
    const run=mutate=>autofocusAfterBack(name,fallback,mutate);
    const writes=fallback?['/detail',null,'/redirect',null,null,'/detail',null]:['/detail','/redirect','/detail'];
    const visit=['/detail','/detail','1',writes,[['/redirect','redirect']],['modal-blur'],[]];
    const outcome=id=>[visit,id,[replace?'/detail':'/redirect','/detail'],replace?0:1];
    expect(await run()).toEqual(outcome('dialog-field'));
    if(replace||fallback){
     const stale=await run(s=>once(s,'else if(changed)routeBlur.restore=null;',''));
     expect(stale).toEqual(outcome('caption'));
    }else{
     const inherited=await run(s=>once(s,'routeBlur.arrival=null;traversing=false;',''));
     expect(inherited).toEqual([visit,'caption',['/detail','/detail'],0]);
     const stale=await run(s=>once(s,'if(tr===true&&historyEntry().key===routeBlur.restore)routeRestore();','if(tr)routeRestore();'));
     expect(stale).toEqual(outcome('caption'));
    }
   });
  }
 }

 async function failedImport(kind){
  const hold=Promise.withResolvers(),reported=Promise.withResolvers(),writes=[],requests=[];
  window.redirectLoad=hold.promise;
  const read=()=>[location.pathname,get('route').textContent,navigation.currentEntry.getState()?.router?.stack.at(-1)[2],
   get('blurred').textContent,get('notice').open];
  if(kind!=='push')click('push');
  const input=get('modal-blur');
  let blurs=0;
  input.addEventListener('blur',()=>blurs++);
  const failed=Error('redirect failed'),log=console.error;
  console.error=e=>{if(e===failed)reported.resolve();else log(e)};
  window.fetch=()=>{requests.push(location.pathname);return new Promise(()=>{})};
  for(const method of ['pushState','replaceState']){
   const write=history[method];
   history[method]=function(...args){
    writes.push(args[2]);
    return write.apply(this,args);
   };
  }
  input.focus();
  if(kind==='push')click('push');else await navigation.back().finished;
  const pending=read();
  if(kind==='supersede')click('other');
  hold.reject(failed);
  await reported.promise;
  const settled=read();
  if(kind==='back')await navigation.forward().finished;
  return [pending,settled,read(),writes,requests,blurs,pageErrors];
 }
 for(const name of ['blur-coldview-release','blur-coldflat-release']){
  test(name+' settles a browser arrival when the blur destination fails to load',async()=>{
   const run=(kind,mutate=s=>s)=>page(name,e=>e(`(${failedImport})(${JSON.stringify(kind)})`),
    s=>once(mutate(s),'import(regionPaths[name])',"(name==='redirected'?window.redirectLoad:import(regionPaths[name]))"),
    "!!navigation.currentEntry?.getState()?.router");
   const view=path=>[path,path,path,'0',false];
   const home=view('/'),detail=view('/detail'),other=view('/other');
   const waiting=['/','/detail','/','0',false];
   expect(await run('push')).toEqual([home,home,home,[],[],1,[]]);
   expect(await run('back')).toEqual([waiting,home,detail,[],[],1,[]]);
   expect(await run('supersede')).toEqual([waiting,other,other,['/other'],[],1,[]]);
   const stale=await run('back',s=>once(s,'!loaded&&!(tr&&again)','!loaded'));
   expect(stale).toEqual([waiting,waiting,detail,[],[],1,[]]);
  });
 }

 function watchNavigation(){
  const writes=[],posts=[],blurs=[];
  window.fetch=(_,options)=>{posts.push([location.pathname,JSON.parse(options.body).value]);return new Promise(()=>{})};
  for(const method of ['pushState','replaceState']){
   const write=history[method];
   history[method]=function(...args){writes.push(args[2]);return write.apply(this,args)};
  }
  window.readState=()=>[location.pathname,get('route').textContent,get('blurred').textContent,writes,posts,blurs,pageErrors];
  for(const id of ['modal-blur','refuse-blur'])get(id).addEventListener('blur',()=>blurs.push(id));
 }
 test('a redirected Back restores private focus without putting the row key in history',async()=>{
  const run=mutate=>page('blur-private-release',async e=>{
   await e(`window.fetch=()=>new Promise(()=>{});
    get('inside').focus();click('inside');get('modal-blur').focus();navigation.back().committed`);
   return e(`[location.pathname,get('route').textContent,document.activeElement?.dataset.testid??null,
    navigation.currentEntry.getState().focus,navigation.canGoForward,
    JSON.stringify(navigation.entries().map(entry=>entry.getState())).includes('private-key'),pageErrors]`);
  },mutate,"!!navigation.currentEntry?.getState()?.router");
  const restored=id=>['/other','/other',id,[],true,false,[]];
  expect(await run()).toEqual(restored('inside'));
  expect(await run(s=>once(s,'if(paths)captures.set(key,paths);',''))).toEqual(restored(null));
 });
 function heldRoutes(name,check,mutate=s=>s,init,options){
  return page(name,async(e,send)=>{
   await e(`window.holds={redirected:Promise.withResolvers(),second:Promise.withResolvers()};
    (${watchNavigation})()`);
   return check(e,async route=>{
    await e(`holds.${route}.resolve()`);
    await fixtureReady({evaluate:e},name,`__exactLoaded.has('${route}')`);
   },send);
  },s=>once(mutate(s),'import(regionPaths[name])',
   "(window.holds?.[name]?(window.waiting=name,holds[name].promise):Promise.resolve()).then(()=>import(regionPaths[name]))"),
  "globalThis.navigation ? !!navigation.currentEntry?.getState()?.router : !!history.state?.router",init,options);
 }
 for(const kind of ['back','link','link-replace','fallback']){
  const link=kind.startsWith('link'),api=kind!=='fallback',classic=kind!=='link';
  const name=link?'blur-scroll-release':'blur-two-view-release';
  test(kind+' preserves the host record while a field redirect loads',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    if(link)await e("get('modal-blur').focus();click('link')");
    else await e("click('push');get('modal-blur').focus();"+(api?'navigation.back().finished':'history.back()'));
    await fixtureReady({evaluate:e},name,"window.waiting==='redirected'");
    const arrived=link?'/detail':'/';
    expect(await e("location.pathname")).toBe(arrived);
    await e(classic?"history.replaceState({...history.state,host:'keep'},'',location.href)"
     :"navigation.updateCurrentEntry({state:{...navigation.currentEntry.getState(),host:'keep'}})");
    await fixtureReady({evaluate:e},name,"!globalThis.navigation?.transition");
    await release('redirected');
    return e(`(()=>{
     const [path,view,count,,posts,blurs,errors]=readState();
     const record=globalThis.navigation?navigation.currentEntry.getState():history.state;
     return [path,view,count,posts,blurs,errors,record?.router?.stack.at(-1)[2]??null,
      record?.host??null,history.state?.host??null,globalThis.navigation?.canGoForward??null];
    })()`);
   },mutate,api?'':"Object.defineProperty(window,'navigation',{value:undefined})");
   const moved=['/redirect','/redirect','1',[['/redirect','redirect']],['modal-blur'],[],'/redirect'];
   const expected=[...moved,classic&&api?null:'keep',classic?'keep':null,api?!link:null];
   expect(await run()).toEqual(expected);
   if(kind==='back'){
    const lost=await run(s=>once(s,"e.navigationType==='replace'&&e.from?.key","false&&e.from?.key"));
    expect(lost).toEqual(['/','/detail','0',[],['modal-blur'],[],null,null,'keep',true]);
    const removed=await run(s=>once(s,'arrival&&globalThis.navigation?history.state:null','null'));
    expect(removed).toEqual([...moved,null,null,true]);
   }else if(kind==='link-replace'){
    const stolen=await run(s=>once(s,"if(traversing==='link'&&turn.waits?.arrival)return 'Deferred';",""));
    expect(stolen.slice(0,6)).toEqual(['/detail','/detail','0',[],['modal-blur'],[]]);
   }else{
    const stale=await run(s=>once(s,"url&&(traversing===true||traversing==='link')?readRecord()",
     "traversing===true&&url?current()"));
    expect(stale).toEqual([...moved,null,null,api?false:null]);
   }
  });
 }
 function observeFence(){
  const read=Storage.prototype.getItem;
  Storage.prototype.getItem=function(key){
   if(key.startsWith('exact:af:'))window.fenceKey=key;
   return read.apply(this,arguments);
  };
  window.notify=g=>dispatchEvent(new StorageEvent('storage',{key:fenceKey,newValue:JSON.stringify({g,n:'peer',u:'/'})}));
 }
 test('a public visit drops a suspended keypress when another tab signs out',async()=>{
  const run=(generation,mutate)=>heldRoutes('blur-guard-key-release',async(e,release,send)=>{
   await e("get('modal-blur').focus()");
   for(const type of ['rawKeyDown','keyUp'])await send('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA'});
   expect(await e('[waiting,location.pathname,effects]')).toEqual(['redirected','/',[]]);
   await e(`notify('${generation}')`);
   await release('redirected');
   const settled=await e('[readState(),effects]');
   await e("click('push')");
   return [settled,await e("[location.pathname,get('route').textContent,navigation.currentEntry.getState().authGen,pageErrors]")];
  },mutate,windowProbe+`;(${observeFence})()`);
  const opened=[['open','/detail','/redirect'],['focus','/redirect'],['message','focus','/redirect']];
  const replay=[['/redirect','/redirect','0',['/redirect'],[],[],[]],opened];
  const detail=gen=>['/detail','/detail',gen,[]];
  expect(await run('0')).toEqual([replay,detail('0')]);
  expect(await run('1')).toEqual([[['/','/','0',[],[],[],[]],[]],detail('1')]);
  expect(await run('1',s=>once(s,'if(turn.waits){','if(false){'))).toEqual([replay,detail('1')]);
 });
 for(const back of [false,true]){
  test((back?'Back':'Push')+' drops a pending draft when a sibling advances the session',async()=>{
   const run=(generation,mutate)=>heldRoutes('blur-guard-cold-release',async(e,release)=>{
    if(back)await e("click('push')");
    await e("get('modal-blur').focus()");
    await e(back?"navigation.back().finished":"click('push')");
    expect(await e('waiting')).toBe('redirected');
    const held=await e(`notify('${generation}');readState()`);
    await release('redirected');
    const final=await e('[readState(),navigation.canGoForward,localStorage.getItem(fenceKey)!==null]');
    await e(back?'navigation.forward().finished':"click('push')");
    return [held,final,await e("[location.pathname,get('route').textContent,navigation.currentEntry.getState().authGen==='1',pageErrors]")];
   },mutate,`(${observeFence})()`);
   const writes=back?['/detail']:[],field=['modal-blur'];
   const home=['/','/','0',writes,[],field,[]];
   const waiting=['/',back?'/detail':'/','0',writes,[],field,[]];
   const saved=['/redirect','/redirect','1',[...writes,'/redirect'],[['/redirect','redirect']],field,[]];
   const replay=[waiting,[saved,back,true],['/detail','/detail',false,[]]];
   expect(await run('0')).toEqual(replay);
   expect(await run('1')).toEqual([home,[home,back,false],['/detail','/detail',true,[]]]);
   const expired=await run('1',s=>once(s,'if(turn.waits){','if(false){'));
   expect(expired).toEqual(replay);
   if(back){
    const lost=await run('1',s=>once(s,"if(arrived)turn.receive({navigationType:'traverse'});",''));
    expect(lost).toEqual([waiting,[waiting,true,false],['/detail','/detail',true,[]]]);
   }
  });
 }

 test('a settled guard replaces the held visit in release',async()=>{
  const name='blur-guard-reader-release';
  const entries=await page(name,async evaluate=>{
   await evaluate("document.body.style.minHeight='2400px';click('visit')");
   await fixtureReady({evaluate},name,"!!get('waiting')");
   await frame(evaluate);
   const read=()=>evaluate("[scrollY,navigation.currentEntry.getState().router.stack.map(e=>e[1]),pageErrors]");
   await evaluate('scrollTo(0,600)');
   const held=await read();
   await evaluate('reply.resolve(Response.json({ok:false}))');
   await fixtureReady({evaluate},name,"!!get('login')");
   await frame(evaluate);
   return [held,await read()];
  },undefined,"!!document.querySelector('[data-testid=home]')",
   "window.reply=Promise.withResolvers();window.fetch=()=>reply.promise");
  expect(entries).toEqual([[600,['home','detail'],[]],[0,['home','login'],[]]]);
 });

 test('an intercepted link places the scroller only after a held redirect commits',async()=>{
  const name='blur-scroll-release';
  const run=mutate=>heldRoutes(name,async(e,release)=>{
   await e(`get('modal-blur').focus();
    get('shared').scrollTop=230;
    const request=fetch;
    window.fetch=(...args)=>{get('shared').scrollTop=180;return request(...args)};
    window.placement=()=>[...readState(),get('shared').scrollTop];`);
   await frame(e);
   await e("click('link')");
   await fixtureReady({evaluate:e},name,"window.waiting==='redirected'");
   await frame(e);
   const pending=await e('placement()');
   await release('redirected');
   await frame(e);
   return [pending,await e('placement()')];
  },mutate);
  const before=top=>['/detail','/','0',[],[],['modal-blur'],[],top];
  const after=top=>['/redirect','/redirect','1',['/redirect'],[['/redirect','redirect']],['modal-blur'],[],top];
  expect(await run()).toEqual([before(230),after(0)]);
  const early=await run(s=>once(s,"regionWait(p,slot,token);","regionWait(p,slot,token);routeScrollRestore(false);"));
  expect(early).toEqual([before(0),after(0)]);
  const stale=await run(s=>once(s,"routeScrollRestore(!published&&!foreign);","if(traversing!=='link')routeScrollRestore(!published&&!foreign);"));
  expect(stale).toEqual([before(230),after(180)]);
 });
 test('a stalled import releases each superseded field edit and its outer action',async()=>{
  const watch='delete turn.error.again;';
  const run=mutate=>heldRoutes('blur-cold-edit-release',async(e,release,send)=>{
   const retained=async()=>{
    await send('HeapProfiler.collectGarbage');
    return e('references.map(pair=>pair.map(ref=>!!ref.deref()))');
   };
   await e('window.references=[]');
   for(const text of ['first','second','last']){
    await e("get('modal-blur').focus();get('modal-blur').select()");
    await send('Input.insertText',{text});
    await e("click('push')");
   }
   expect(await e('waiting')).toBe('redirected');
   const pending=await retained();
   await e("click('other')");
   const superseded=await retained();
   await release('redirected');
   expect(await e('[location.pathname,readState()[4],pageErrors]')).toEqual(['/other',[],[]]);
   return [pending,superseded];
  },s=>once(mutate(s),watch,'references.push([new WeakRef(turn.error.again),new WeakRef(a)]);'+watch));
  const live=[true,true],gone=[false,false];
  expect(await run(s=>s)).toEqual([[gone,gone,live],[gone,gone,gone]]);
  const retained=await run(s=>once(s,'p.then(()=>resume(true)',
   'const held=turn.waits;p.then(()=>held&&resume(true)'));
  expect(retained).toEqual([[live,live,live],[live,live,live]]);
 });
 for(const [name,title,posts] of [
  ['blur-key-window-release','a keyup window command waits for the redirect and runs only once',[['/redirect','redirect']]],
  ['blur-key-plain-release','a keyup window command waits for a cold view without a blur handler',[]],
 ]){
  test(title,async()=>{
   const run=(refuse,mutate)=>heldRoutes(name,async(e,release,send)=>{
    await e("get('modal-blur').focus()");
    if(refuse==='stamp')await e(`(${refuseStamp})(1,'/redirect')`);
    else if(refuse)await e("history.pushState=()=>{throw new DOMException('refused','SecurityError')}");
    for(const type of ['rawKeyDown','keyUp'])await send('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA'});
    const pending=await e('[waiting,location.pathname,effects]');
    await release('redirected');
    if(refuse==='stamp')expect(await e('readStamp()')).toEqual([[false,false],1,'/redirect',false]);
    return [pending,await e('[location.pathname,get("route").textContent,effects,readState()[4],pageErrors]')];
   },s=>{
    if(!posts.length)expect(s).not.toContain('routeBlur');
    return mutate?mutate(s):s;
   },windowProbe);
   const pending=['redirected','/',[]];
   const opened=path=>[['open','/detail',path],['focus',path],['message','focus',path]];
   const accepted=effects=>['/redirect','/redirect',effects,posts,[]];
   expect(await run(false)).toEqual([pending,accepted(opened('/redirect'))]);
   expect(await run('stamp')).toEqual([pending,accepted(opened('/redirect'))]);
   expect(await run(true)).toEqual([pending,['/','/',[],[],[]]]);
   if(!posts.length){
    const stale=await run(true,s=>once(s,'if(saved?.rows&&prepared!==saved.rows)','if(false)'));
    expect(stale).toEqual([pending,['/','/redirect',[],[],[]]]);
   }
   const early=await run(false,s=>once(s,'if(browserCommands)browserCommands.push([deliverWindow])',
    'if(false)browserCommands.push([deliverWindow])'));
   expect(early).toEqual([['redirected','/',opened('/')],
    accepted([...opened('/'),['focus','/'],['message','nav','/']])]);
  });
 }
 for(const name of ['blur-two-flat-release','blur-two-view-release']){
  test(name+' delivers a captured save when the retried action stays on the current visit',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release,send)=>{
    await e("get('modal-blur').focus();click('follow-home')");
    expect(await e('waiting')).toBe('redirected');
    await e("get('destination').focus()");
    await send('Input.insertText',{text:'stay'});
    await release('redirected');
    return e('readState()');
   },mutate);
   const field=['modal-blur'];
   expect(await run()).toEqual(['/redirect','/redirect','1',['/redirect'],[['/redirect','redirect']],field,[]]);
   const lost=await run(s=>once(s,'||routeBlur.retry)routeFocus();',')routeFocus();'));
   expect(lost).toEqual(['/','/','0',[],[],field,[]]);
  });
  test(name+' carries the field save through a second wait before replay reaches blur',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release,send)=>{
    await e("get('modal-blur').focus();click('follow')");
    expect(await e('waiting')).toBe('redirected');
    await e("get('destination').focus()");
    await send('Input.insertText',{text:'next'});
    await release('redirected');
    expect(await e('waiting')).toBe('second');
    const pending=await e('readState()');
    await release('second');
    return [pending,await e('readState()')];
   },mutate);
   const field=['modal-blur'],pending=['/','/','0',[],[],field,[]];
   const settled=['/redirect','/redirect','1',['/redirect'],[['/redirect','redirect']],field,[]];
   expect(await run()).toEqual([pending,settled]);
   const lost=await run(s=>once(s,'again:turn.error.again??routeBlur.retry','again:turn.error.again'));
   expect(lost).toEqual([pending,['/second','/second','0',['/second'],[],field,[]]]);
  });
  test(name+' leaves the arrived record alone while another visit at the same address is visible',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release,send)=>{
    await e(`click('push');get('push').focus();
     window.earlier=navigation.currentEntry;
     click('middle');click('push');get('modal-blur').focus();
     window.lastVisit=get('visit').textContent;window.lastEntry=navigation.currentEntry;
     navigation.traverseTo(earlier.key).finished`);
    expect(await e('waiting')).toBe('redirected');
    const arrived=await e('earlier.getState()');
    expect(String(arrived.router.stack.at(-1)[0])).not.toBe(await e('lastVisit'));
    await e("get('destination').focus()");
    await send('Input.insertText',{text:'next'});
    const held=await e("click('same');earlier.getState()");
    await release('redirected');
    const settled=await e(`[readState(),navigation.currentEntry.getState().router.stack.map(v=>v[2]),
     document.activeElement.dataset.testid,navigation.canGoForward]`);
    await e('navigation.forward().finished');
    const middle=await e("[location.pathname,get('route').textContent]");
    await e('navigation.forward().finished');
    const final=await e(`[location.pathname,get('route').textContent,navigation.currentEntry.key===lastEntry.key,
     get('visit').textContent===String(navigation.currentEntry.getState().router.stack.at(-1)[0]),readState()[4],pageErrors]`);
    return [Bun.deepEquals(arrived,held),settled,middle,final];
   },mutate);
   const posts=[['/redirect','redirect']];
   const settled=['/redirect','/redirect','1',['/detail','/','/detail','/redirect'],posts,['modal-blur'],[]];
   const expected=focus=>[settled,['/','/detail','/redirect'],focus,true];
   const forward=[['/','/'],['/detail','/detail',true,true,posts,[]]];
   expect(await run()).toEqual([true,expected('push'),...forward]);
   const stolen=await run(s=>once(s,'||turn.waits?.arrival',''));
   expect(stolen).toEqual([false,expected('destination'),...forward]);
   const overwritten=await run(s=>once(s,'turn.waits?.arrival||routeTop()', 'routeTop()'));
   const wrongStack=['/','/detail','/','/detail','/redirect'];
   expect(overwritten).toEqual([false,[settled,wrongStack,'push',true],...forward]);
  });
  test(name+' keeps Back pending across a replacement of the same visit',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e("click('push');get('modal-blur').focus();navigation.back().finished");
    expect(await e('waiting')).toBe('redirected');
    await e("click('same')");
    const held=await e('readState()');
    await release('redirected');
    return [held,await e('[readState(),navigation.canGoForward]')];
   },mutate);
   const field=['modal-blur'],held=['/','/detail','0',['/detail'],[],field,[]];
   const settled=['/redirect','/redirect','1',['/detail','/redirect'],[['/redirect','redirect']],field,[]];
   expect(await run()).toEqual([held,[settled,true]]);
   const lost=await run(s=>once(s,'if(prev?.[0]!==top[0])turn.moved(prev?.[2],top[2]);', 'if(prev!==top)turn.waits=null;'));
   expect(lost).toEqual([held,[held,true]]);
  });
  test(name+' keeps the arrived Back until one of two suspended redirects commits',async()=>{
   const run=(order,mutate)=>heldRoutes(name,async(e,release)=>{
    await e("click('push');get('modal-blur').focus();navigation.back().finished");
    expect(await e('waiting')).toBe('redirected');
    await e("get('refuse-blur').focus();click('back')");
    expect(await e('waiting')).toBe('second');
    if(order==='refuse')await e(`for(const method of ['pushState','replaceState']){
     const write=history[method];
     history[method]=function(...args){
      if(args[2]==='/second')throw new DOMException('refused','SecurityError');
      return write.apply(this,args);
     };
    }`);
    if(order==='reject')await e(`new Promise(done=>{
     const failed=Error('second import failed'),log=console.error;
     console.error=e=>{if(e===failed){console.error=log;done()}else log(e)};
     holds.second.reject(failed);
    })`);
    else await release(order==='first'?'redirected':'second');
    await release(order==='first'?'second':'redirected');
    return e('[readState(),navigation.currentEntry.getState().router.stack.at(-1)[2],navigation.canGoForward]');
   },mutate);
   const fields=['modal-blur','refuse-blur'];
   const settled=(path,count,value)=>[[path,path,count,['/detail',path],[[path,value]],fields,[]],path,true];
   for(const order of ['reject','refuse','first']){
    expect(await run(order)).toEqual(settled('/redirect','1','redirect'));
   }
   expect(await run('second')).toEqual(settled('/second','10','again'));
   const lost=await run('reject',s=>once(s,'turn.waits={...turn.waits,[slot]:','turn.waits={[slot]:'));
   expect(lost).toEqual([['/','/detail','0',['/detail'],[],fields,[]],'/',true]);
  });
  test(name+' keeps a pending Back when a competing redirect is refused',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e("click('push');get('modal-blur').focus();navigation.back().finished");
    expect(await e('waiting')).toBe('redirected');
    const refused=await e(`(()=>{
     get('compete').focus();
     const push=history.pushState;
     let url;
     history.pushState=(_,__,path)=>{url=path;throw new DOMException('refused','SecurityError')};
     try{click('back')}finally{history.pushState=push}
     return [url,readState()];
    })()`);
    await release('redirected');
    const settled=await e('[readState(),navigation.canGoForward]');
    await e('navigation.forward().finished');
    return [refused,settled,await e('readState()')];
   },mutate);
   const state=(url,route,saved)=>[url,route,saved?'1':'0',saved?['/detail','/redirect']:['/detail'],
    saved?[['/redirect','redirect']]:[],['modal-blur'],[]];
   const pending=state('/','/detail',false),refused=['/other',pending];
   expect(await run()).toEqual([refused,[state('/redirect','/redirect',true),true],state('/detail','/detail',true)]);
   const canceled=await run(s=>once(s,"if(routeBlur.field&&(p||v==='Accepted'))",
    "if(routeBlur.field&&v==='Accepted')turn.waits=null;$&"));
   expect(canceled).toEqual([refused,[pending,true],state('/detail','/detail',false)]);
  });
  test(name+' keeps both field edits when each redirect loads a different module',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e("get('modal-blur').focus();click('push');get('refuse-blur').focus()");
    const first=await e('readState()');
    await release('redirected');
    expect(await e('waiting')).toBe('second');
    const second=await e('readState()');
    await release('second');
    return [first,second,await e('readState()')];
   },mutate);
   const first=['modal-blur'],both=[...first,'refuse-blur'];
   const pending=events=>['/','/','0',[],[],events,[]];
   const settled=(count,...posts)=>['/second','/second',count,['/second'],posts.map(value=>['/second',value]),both,[]];
   const waiting=[pending(first),pending(both)];
   expect(await run(s=>s)).toEqual([...waiting,settled('11','redirect','again')]);
   const lost=await run(s=>once(s,"(p||v==='Accepted')","p"));
   expect(lost).toEqual([...waiting,settled('10','again')]);
  });
  test(name+' does not focus the saved field while Back waits for a module',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e("get('modal-blur').focus();click('push')");
    await release('redirected');
    await e("get('refuse-blur').focus();navigation.back().finished");
    const focused=await e("document.activeElement?.dataset.testid??null");
    await release('second');
    return [focused,await e('readState()')];
   },mutate);
   const first=['/redirect','redirect'],both=['modal-blur','refuse-blur'];
   expect(await run()).toEqual([null,['/second','/second','11',['/redirect','/second'],[first,['/second','again']],both,[]]]);
   const early=await run(s=>once(s,"regionWait(p,slot,token);\n  return 'Deferred';","regionWait(p,slot,token);"));
   expect(early).toEqual(['modal-blur',['/redirect','/redirect','12',['/redirect','/redirect'],
    [first,['/redirect','again'],first],[...both,'modal-blur'],[]]]);
  });
  test(name+' defers focus restoration through a second module load on Back',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e(`navigation.updateCurrentEntry({state:{...navigation.currentEntry.getState(),tag:'old',retained:'keep'}});
     get('push').focus();click('push');get('modal-blur').focus();navigation.back().finished`);
    await e(`get('refuse-blur').focus();
     navigation.addEventListener('currententrychange',event=>{
      if(event.navigationType==='replace')navigation.updateCurrentEntry({state:{...navigation.currentEntry.getState(),tag:'new'}});
     })`);
    await release('redirected');
    const focused=await e("document.activeElement?.dataset.testid??null");
    await release('second');
    const restored=await e(`[document.activeElement?.dataset.testid??null,
     navigation.currentEntry.getState().tag??null,navigation.currentEntry.getState().retained??null,navigation.canGoForward]`);
    return [focused,await e('readState()'),restored];
   },mutate);
   const settled=['/second','/second','11',['/detail','/second'],
    [['/second','redirect'],['/second','again']],['modal-blur','refuse-blur'],[]];
   const restored=['push','new','keep',true];
   expect(await run()).toEqual([null,settled,restored]);
   const early=await run(s=>once(s,"if(turn(...a)==='Deferred')return","turn(...a)"));
   expect(early).toEqual(['push',settled,restored]);
   const dropped=await run(s=>once(s,'...arrival,',''));
   expect(dropped).toEqual([null,settled,[null,'new',null,true]]);
   const stale=await run(s=>once(s,'...arrival,...old,','...old,...arrival,'));
   expect(stale).toEqual([null,settled,['push','old','keep',true]]);
  });
  test(name+' keeps Forward when another field redirects after an import fails on Back',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release)=>{
    await e("get('push').focus();click('push');get('modal-blur').focus();navigation.back().finished");
    await e(`new Promise(done=>{
     get('refuse-blur').focus();
     const failed=Error('redirect failed'),log=console.error;
     console.error=e=>{if(e===failed){console.error=log;done()}else log(e)};
     holds.redirected.reject(failed);
    })`);
    const waiting=await e("[get('route').textContent,document.activeElement?.dataset.testid??null]");
    await release('second');
    return [waiting,await e('readState()'),await e('navigation.canGoForward')];
   },mutate);
   const second=['/second','/second','10',['/detail','/second'],[['/second','again']],
    ['modal-blur','refuse-blur'],[]];
   expect(await run()).toEqual([['/detail',null],second,true]);
   const skipped=await run(s=>once(s,'if(!routeBlur.pending)a?.blur()',
    'if(!routeBlur.pending&&retry?.length!==0)a?.blur()'));
   expect(skipped).toEqual([['/','push'],second,false]);
  });
 }

 function focusWhileLoading(){
  const held=Promise.withResolvers();
  window.allow=held.promise;
  const posts=[],writes=[],blurs=[];
  window.fetch=()=>{posts.push(location.pathname);return new Promise(()=>{})};
  const field=get('refuse-blur');
  field.addEventListener('blur',()=>blurs.push(location.pathname));
  const push=history.pushState;
  history.pushState=function(...args){
   writes.push([args[2],document.activeElement===field,blurs.length]);
   return push.apply(this,args);
  };
  get('modal-blur').focus();
  click('push');
  field.focus();
  const pending=[document.activeElement===field,location.pathname];
  held.resolve();
  window.afterLoad=()=>[pending,location.pathname,get('blurred').textContent,get('notice').open,writes,blurs,posts,pageErrors];
 }
 for(const name of ['blur-coldview-release','blur-coldflat-release']){
  test(name+' follows the current entry after a frozen Back without replaying the abandoned save',async()=>{
   const run=mutate=>heldRoutes(name,async(e,release,send)=>{
    const wait=signal=>fixtureReady({evaluate:e},name,signal);
    await wait("document.readyState==='complete'");
    await frame(e);
    await e(`window.frozen=[];
     addEventListener('pagehide',event=>frozen.push(event.persisted));
     addEventListener('pageshow',event=>frozen.push(event.persisted));
     click('push');get('modal-blur').focus();navigation.back().finished.then(()=>true)`);
    await wait("window.waiting==='redirected'");
    await frame(e);
    const read=()=>e("[...readState(),get('notice').open,navigation.currentEntry.getState().router.stack.at(-1)[2]]");
    const pending=await read();
    await send('Page.navigate',{url:await e("location.origin+'/__outside'")});
    await wait("location.pathname==='/__outside'&&document.readyState==='complete'");
    const {entries,currentIndex}=await send('Page.getNavigationHistory');
    await send('Page.navigateToHistoryEntry',{entryId:entries[currentIndex-1].id});
    await wait("location.pathname==='/'&&document.readyState==='complete'&&(!window.frozen||frozen.length===2)");
    const frozen=await e("window.frozen??performance.getEntriesByType('navigation')[0]?.notRestoredReasons?.toJSON()");
    expect(frozen).toEqual([true,true]);
    await frame(e);
    const resumed=await read();
    await release('redirected');
    await frame(e);
    return [pending,resumed,await read()];
   },mutate,undefined,frozenDocument);
   const state=route=>['/',route,'0',['/detail'],[],['modal-blur'],[],false,'/'];
   const pending=state('/detail'),home=state('/');
   expect(await run()).toEqual([pending,home,home]);
   const stale=await run(s=>once(s,'persisted&&!!turn.waits?.arrival','false'));
   expect(stale).toEqual([pending,pending,pending]);
  });
  test(name+' blurs a field focused while a redirect loads',async()=>{
   const run=mutate=>page(name,async e=>{
    await e(`(${focusWhileLoading})()`);
    await fixtureReady({evaluate:e},name,"__exactLoaded.has('redirected')");
    return e('afterLoad()');
   },s=>once(mutate(s),'import(regionPaths[name])',"(name==='redirected'?window.allow:Promise.resolve()).then(()=>import(regionPaths[name]))"),
   "!!navigation.currentEntry?.getState()?.router");
   const expected=[[true,'/'],'/redirect','1',true,[['/redirect',false,1]],['/'],['/redirect'],[]];
   expect(await run(s=>s)).toEqual(expected);
   const late=await run(s=>once(s,'if(!routeBlur.pending)a?.blur()','if(!retry)a?.blur()'));
   expect(late).toEqual([[true,'/'],'/redirect','1',true,[['/redirect',true,0]],['/redirect'],['/redirect'],[]]);
  });
 }
}
