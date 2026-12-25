let answers=null;
function holdAnswers(){
  answers=[];
  const release=()=>{takeAnswers();answers=null;};
  if(globalThis.scheduler?.postTask)scheduler.postTask(release,{priority:'user-visible'});
  else{
    const {port1,port2}=new MessageChannel();
    port1.onmessage=()=>{port1.close();port2.close();release();};
    port2.postMessage(0);
  }
}
function takeAnswers(){
  if(answers?.length){turn(()=>{});return true;}
}
// The answers in the order they came. The gates run after each, since a source can wait for any of them.
function afterAnswers(held,body){
  if(!held?.length)return body;
  return ()=>{held[0].take();return afterAnswers(held.slice(1),body);};
}
function answersAlone(held){
  if(held?.length)queueMicrotask(()=>{for(const answer of held)answer.alone();});
}
