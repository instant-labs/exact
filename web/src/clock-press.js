r.addEventListener('click',()=>{
  /*clock.show*/
  const now=c.now();
  for(const t of T)if(t.d<=1&&t.at<Infinity)t.at=Math.min(t.at,now);
  if(hidden||!r.isConnected)return;
  let left=T.length,ran=false,t;
  while((t=T.reduce((a,b)=>b.at<a.at?b:a)).at<=now&&left--){fire(t);ran=true;}
  if(ran)tick();
},true);
