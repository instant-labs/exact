//! A start that draws its first view in slices, so that the browser can paint and take input
//! between them.
//!
//! The view is one expression, which cannot stop and go on later. Its finished parts are in the
//! binding cache, though. A slice whose time is up throws away the rest of its walk, and the next
//! one walks the view again and takes the finished parts from the cache. The route loader owns the
//! pauses (`regions::data_split`).
use crate::events::Template;

const DRAW: &str = concat!(
    "let sliceEnd=0,sliceParts=0;const SLICE_OVER={};",
    "function drawSlice(view,ms){sliceEnd=performance.now()+ms;sliceParts=0;",
    "try{return view();}catch(e){if(e!==SLICE_OVER)throw e;}finally{sliceEnd=0;}}"
);

/// Let a draw stop where a part has to be made. A slice makes at least one part that the cache did
/// not have, so the walks end also when the inputs of a part never compare equal.
pub(crate) fn wire(bindings: &str) -> Result<String, String> {
    let end = "return value;}";
    let parted = bindings
        .split_once("function kept(")
        .and_then(|(before, rest)| Some((before, rest.split_once(end)?)));
    let Some((before, (kept, after))) = parted else {
        return Err("A start in slices needs the binding cache".into());
    };
    let mut kept = kept.to_owned();
    let make = match kept.contains("const captured=") {
        true => "const captured=",
        false => "const value=compute",
    };
    kept.before(
        make,
        "if(sliceEnd&&sliceParts&&performance.now()>=sliceEnd)throw SLICE_OVER;",
    )?;
    Ok(format!(
        "{before}{DRAW}function kept({kept}if(!old)sliceParts++;{end}{after}"
    ))
}

#[cfg(test)]
mod tests {
    use crate::viewport_list::tests::check_edits;

    const VIEW: &str = r#"
const cacheEqual=Object.is;
let clock=0;
const performance={now:()=>clock};
const made=[];
function part(name,inputs,cost=30){
  return kept(name,'',inputs,()=>{made.push(name);clock+=cost;return name;});
}
const view=()=>[part('a',[1]),part('b',[2]),part('new',[{}]),part('c',[3]),part('d',[4],1)];
let slices=0,rows;
while(!(rows=drawSlice(view,24)))if(++slices>9)throw Error('never ends');
if(rows.join()!=='a,b,new,c,d')throw Error('drew '+rows);
if(made.join()!=='a,b,new,new,c,new,d')throw Error('made '+made);
clock=1e6;
if(part('late',[5],500)+part('later',[6])!=='latelater')throw Error('stopped');
let fault;
try{drawSlice(()=>{throw Error('fault')},24)}catch(e){fault=e.message}
if(fault!=='fault')throw Error('lost a fault');
"#;

    /// Nothing outside a slice stops a view, and a fault in it is not taken for a pause.
    #[test]
    fn a_slice_keeps_its_parts_and_ends_also_when_a_part_is_never_found_again() {
        let runtime = crate::bindings::runtime(false).unwrap();
        check_edits(
            &super::wire(&runtime).unwrap(),
            |runtime| format!("{runtime}{VIEW}"),
            &[
                (
                    "made ",
                    "sliceEnd&&sliceParts&&performance.now()>=sliceEnd",
                    "false",
                ),
                ("never ends", "sliceEnd&&sliceParts&&", "sliceEnd&&"),
                ("never ends", "if(!old)sliceParts++", "sliceParts++"),
                ("lost a fault", "if(e!==SLICE_OVER)throw e;", ""),
            ],
        );
        assert!(super::wire("const none=0;").is_err());
    }
}
