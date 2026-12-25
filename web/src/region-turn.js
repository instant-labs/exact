/*finite*/let hidden=false,verdict='Accepted',prepared,edits=[];
function write(i,v){edits.push([i,v]);}function turn(body){/*clock.entry*//*cache.entry*/if(hidden)return 'OwnerGone';const saved=read();/*events.begin*//*scheme.begin*/edits=[];try{/*cache.begin*//*clock.begin*/body();for(const[i,v]of edits)applyWrite(i,v);/*clock.prepare*//*turn.validate*/prepared=view();patch(r,prepared);/*cache.accept*//*clock.release*//*events.commit*//*scheme.release*//*events.after-dialog*/return verdict='Accepted';}catch(error){restore(saved);turn.error=error;/*events.refuse*//*scheme.abort*/return verdict='CommitRefused';}}
addEventListener('pagehide',event=>{if(!event.persisted){hidden=true;/*clock.retire*/}});
/*control.adoption*/
