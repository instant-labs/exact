function routeInput(raw,owner){/*action*/turn(()=>{nav=routeMove('go',nav,raw)});}
/*listener*/
  if(/*startup*/publishing||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const anchor=event.sourceElement?.closest('a');
/*fragment*/
  if(anchor&&(anchor.target&&anchor.target!=='_self'||anchor.hasAttribute('download')))return;
  /*owner*/
  const url=new URL(event.destination.url);if(url.origin!==location.origin)return;
  let destination;try{destination=routeURL(url.pathname+url.search/*hash1*/).url;}catch(error){event.preventDefault();routeInput(url.pathname+url.search/*hash2*/,owner);return;}
