let steady=0,steadyPasses=0;
function steadily(read){if(steady)return read();steady=++steadyPasses;try{return read();}finally{steady=0;}}
function newPass(){if(steady)steady=++steadyPasses;return true;}
