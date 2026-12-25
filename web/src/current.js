const $asked={/*asked*/};
function $current(id,ended){
  const row=resources[id];
  if(row.pass===steady&&!ended)return row.stands;
  return steadily(()=>{
    const read=row.members?resources[row.members[0]]:row,key=JSON.stringify($asked[id]());
    if(ended||row.appEsm&&row.lastKey===JSON.stringify(row.args()))row.asked=key;
    if(!read.enabled)row.answered=null;
    else if(!read.pending&&!read.failed)row.answered=row.asked;
    row.pass=steady;
    return row.stands=row.answered===key;
  });
}
function $settled(){for(const id in $asked)$current(id,true);}
