//! The answers of app modules that settle in the task of a start's first turn. They wait for a task of their own and
//! share one turn there, so the browser can paint and take input before it. They come in their order, with the gates
//! after each. Any turn that comes first begins with them, so a press or a timer finds what it found when each answer
//! had a turn right after the first one.
use crate::admission::clock::BODIES;
use crate::events::Template;

/// Lets a start hold the answers of `calls`, the runtime of the app modules, where a turn can run one body after
/// another.
pub(crate) fn wire(runtime: &mut String, calls: &mut String) -> Result<bool, String> {
    if !runtime.contains(BODIES) {
        return Ok(false);
    }
    runtime.before(
        "const saved=snapshot();",
        "const held=answers;answers&&=[];",
    )?;
    runtime.patch(BODIES, "for(let next=afterAnswers(held,body),")?;
    // The refused turn put the answers back too.
    runtime.before("turn.error=error;", "answersAlone(held);")?;
    // The answers can change which tasks are due.
    runtime.after(
        "if(s!==z||hidden||!r.isConnected)return;",
        "if(takeAnswers())return tick();",
    )?;
    // The gates of an earlier answer can ask again for what this one answers, or drop its row. So an answer checks for its
    // own request when it is taken too, with the check that `settle` starts with.
    const SETTLE: &str = "const settle=(ok,val)=>{";
    const ANSWER: &str = "const verdict=turn(()=>{";
    let current = calls
        .split_once(SETTLE)
        .and_then(|(_, body)| body.split_once(ANSWER))
        .map(|(current, _)| format!("const take=()=>{{{current}"))
        .ok_or("a reply without its check")?;
    calls.patch(ANSWER, &current)?;
    calls.patch(
        "}});const row=resources[i];if(verdict===",
        concat!(
            "}};if(answers){answers.push({take,alone:()=>settle(ok,val)});return;}",
            "const verdict=turn(take);const row=resources[i];if(verdict==="
        ),
    )?;
    calls.push_str(include_str!("start-answers.js"));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use crate::viewport_list::tests::check_edits;

    const TURN: &str = r#"
function turn(body){
  let verdict;const saved=snapshot();
  try{
    for(let next=body,more;;next=more){more=next();gated.push(shown());gate();if(typeof more!=='function')break;}
    if(refuse){refuse--;throw Error('refused');}
    verdict='Accepted';
  }catch(error){saved.forEach((row,i)=>resources[i]=row);verdict='CommitRefused';turn.error=error;}
  log.push(shown());return verdict;
}
function due(){if(s!==z||hidden||!r.isConnected)return;log.push('due');}
"#;
    const CALLS: &str = concat!(
        "const settle=(ok,val)=>{const cur=resources[i];if(!cur||cur.seq!==seq)return;",
        "const verdict=turn(()=>{cur.pending=false;if(ok){cur.value=val;}});",
        "const row=resources[i];if(verdict==='CommitRefused')log.push('lost');};settle(true,val);}"
    );

    #[test]
    fn held_answers_share_one_turn_that_no_other_turn_passes() {
        let page = r#"
const posted=[],micro=[],log=[],gated=[],s=0,z=0,hidden=false,r={isConnected:true};
let resources,refuse=0,gate=()=>{};
globalThis.scheduler={postTask:run=>posted.push(run)};
const queueMicrotask=run=>micro.push(run),snapshot=()=>resources.map(row=>({...row}));
const shown=()=>resources.map(row=>row.value).join(''),tick=()=>log.push('tick');
function start(arrive=()=>{answer(0,1,'a');answer(1,2,'b');answer(1,3,'late');}){
  resources=[1,2].map(seq=>({seq,value:'-'}));
  holdAnswers();turn(()=>{});arrive();
}
function same(what,want){
  while(micro.length||posted.length)(micro.shift()??posted.shift())();
  const got=log.splice(0).join();if(got!==want)throw Error(what+': '+got);
}
"#;
        let check = r#"
start();same('alone','--,ab');
start();turn(()=>{log.push('press '+shown());});same('press','--,press ab,ab');
start();due();same('due','--,ab,tick');
start();refuse=1;turn(()=>{});same('refused','--,--,ab');
start();refuse=2;turn(()=>{});same('refused again','--,--,--,a-,ab');
answer(0,1,'c');same('after','cb');
holdAnswers();due();same('none','due');
gated.length=0;
start(()=>{answer(0,1,'x');answer(0,1,'y');answer(1,2,'b');answer(0,1,'z');});same('gates','--,zb');
if(gated.join()!=='--,x-,y-,yb,zb,zb')throw Error('gates: '+gated);
gate=()=>{if(resources[0].value==='a')resources[1].seq=4;};
start();same('asked again','--,a-');
gate=()=>{if(resources[0].value==='a')resources.length=1;};
start();same('dropped','--,a');
"#;
        let mut turn = TURN.to_owned();
        let mut calls = format!("function answer(i,seq,val){{{CALLS}\n");
        assert_eq!(super::wire(&mut turn, &mut calls), Ok(true));
        check_edits(
            &format!("{turn}{calls}"),
            |source| format!("{page}{source}{check}"),
            &[
                ("alone", "answers.push({take", "[].push({take"),
                ("alone", "if(answers){", "if(false){"),
                ("press", "answers&&=[];const saved", "const saved"),
                (
                    "alone",
                    "answers&&=[];const saved",
                    "answers=null;const saved",
                ),
                (
                    "press",
                    "if(!held?.length)return body;",
                    "if(!held?.length)return;",
                ),
                (
                    "gates",
                    "return afterAnswers(held.slice(1),body);",
                    "for(const answer of held.slice(1))answer.take();return body;",
                ),
                (
                    "asked again",
                    "const take=()=>{const cur=resources[i];if(!cur||cur.seq!==seq)return;",
                    "const take=()=>{",
                ),
                ("due", "if(takeAnswers())return tick();", ""),
                ("refused", "answersAlone(held);", ""),
                (
                    "refused again",
                    "takeAnswers();answers=null;",
                    "takeAnswers();",
                ),
            ],
        );
        let plain = TURN.replace("next=body,", "next=(body),");
        assert_eq!(
            super::wire(&mut plain.clone(), &mut CALLS.into()),
            Ok(false)
        );
        for anchor in ["const saved=snapshot();", "turn.error=error;", "if(s!==z"] {
            let missing = TURN.replacen(anchor, "", 1);
            assert!(
                super::wire(&mut missing.clone(), &mut CALLS.into()).is_err(),
                "{anchor}"
            );
        }
    }
}
