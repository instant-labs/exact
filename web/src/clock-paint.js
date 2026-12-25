function holdDue(n){
  for(const t of T){
    if(t.paint!==1||t.at>n+1)continue;
    if(document.hidden){t.paint=2;continue;}
    const held=t.held={at:t.at};
    t.at=Infinity;
    requestAnimationFrame(()=>{
      const {port1,port2}=new MessageChannel();
      port1.onmessage=()=>{
        port1.close();
        if(t.held!==held)return;
        showHeld(t);
        if(hidden||!r.isConnected)return;
        if(T.reduce((a,b)=>b.at<a.at?b:a)!==t)return tick();
        fire(t);
        tick();
      };
      port2.postMessage(0);
    });
  }
}
function showHeld(t){
  if(!t.held)return;
  t.at=Math.min(c.now(),t.held.at);
  t.held=null;
  t.paint=2;
}
