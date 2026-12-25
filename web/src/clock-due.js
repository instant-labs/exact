function runDue(){
  const now=c.now(),all=T.filter(t=>t.at<=now/*clock.painted*/).sort((a,b)=>a.at-b.at),end=all.findIndex(t=>t.own);
  const due=end<0?all:all.slice(0,end),was=due.map(t=>[t.at,t.k])/*clock.route*/;
  if(due.length<2)return false;
  let ran=0,alone=false;
  const from=i=>()=>{
    if(i){
      if(alone/*clock.moved*/)return;
      for(const keys=clockKeys();due[i]&&keys[T.indexOf(due[i])]!==due[i].k;i++)due[i].k=undefined;
    }
    ran=i+1;
    due[i]?.f();
    if(ran<due.length)return from(ran);
  };
  for(const t of due)t.at=Infinity;
  const result=turn(from(0));
  alone=result!=='Accepted';
  due.forEach((t,i)=>{
    const waits=alone?i>0:i>=ran&&t.k===was[i][1]&&t.at===Infinity;
    if(waits)[t.at,t.k]=was[i];
  });
  if(result==='CommitRefused')turn(due[0].f);
  return true;
}
