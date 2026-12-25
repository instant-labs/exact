function routePath(node){const path=[];for(;node&&node!==r;node=node.parentElement){const key=node._k??node.dataset?.k;if(!key)return [];path.unshift(key);}return path;}
