//! Retain list regions as DOM ranges without wrapping their rows.
use crate::active::{placement, reads_resource, view_inputs};
use crate::control_emission::{choose, optional, pick};
use crate::events::Template;
use crate::{expr::Scope, plan::Plan};
use exact_plan::{Opcode, RegionKind};
use std::collections::BTreeSet;

type Checked<T> = Result<T, String>;

#[derive(Clone, Default)]
pub(crate) struct Adoption {
    pub structural: bool,
    pub window: bool,
    pub restore_window: bool,
    pub defaults: BTreeSet<u32>,
    pub current: BTreeSet<u32>,
    pub pending: BTreeSet<u32>,
    pub initialize: bool,
    pub locals: bool,
}

/// Keep the local writes of early actions so a refused paint can undo them.
pub(crate) fn undo_early(runtime: &mut String) -> Result<(), String> {
    runtime.patch(
        "/*mode.body*/",
        "if(replaying)undoLocal=saved.early=[];try{/*mode.body*/}finally{undoLocal=null;}",
    )?;
    runtime.after(
        "function putBack(saved){",
        "if(saved.early)for(const undo of saved.early)undo();",
    )
}

/// Only inputs to site selection, key order or local state need a cold projection.
pub(crate) fn select<'a>(plan: &'a Plan, persisted: bool, baked: bool) -> &'a Adoption {
    plan.facts.adoption.get_or_init(|| {
        let mut a = Adoption::default();
        // Account settings first load when a login confirms their owner.
        let persisted = persisted && !crate::admission::auth::declared(plan);
        let platforms = crate::resource::sources::platforms(plan);
        if !platforms && !persisted {
            return a;
        }
        let mut init = Vec::new();
        for slot in &plan.slots {
            if crate::resource::sources::delayed(plan, slot) {
                init.push(slot.init);
                a.locals |= slot.owner.is_some();
            }
        }
        let sampled =
            |id: u32| crate::resource::sources::platform(plan, &plan.resources[id as usize]);
        // A local can read a client fact through a prop, or through the
        // item or index of a loop whose subject reads that fact.
        for (local, inputs) in [(false, placement(plan).collect()), (true, init)] {
            view_inputs(plan, inputs, true, |op, id| {
                match op {
                    Opcode::LoadSlot if persisted && plan.slots[id as usize].persist => {
                        a.defaults.insert(id);
                    }
                    Opcode::LoadItem | Opcode::LoadBound | Opcode::LoadIndex
                        if local && a.structural => {}
                    op if reads_resource(op) && sampled(id) => {
                        if op == Opcode::CurrentResource {
                            a.current.insert(id);
                        } else if op == Opcode::PendingResource {
                            a.pending.insert(id);
                        }
                    }
                    _ => return,
                }
                if local {
                    a.initialize = true;
                } else {
                    a.structural = true;
                }
            });
        }
        // Root initializers read earlier slots. Recompute only those that
        // would otherwise retain a value restored from storage.
        if !a.defaults.is_empty() {
            for &id in crate::resource::slots(plan) {
                let slot = &plan.slots[id as usize];
                if slot.owner.is_none()
                    && !crate::resource::sources::delayed(plan, slot)
                    && !crate::derive::dependencies(plan, slot.init).is_disjoint(&a.defaults)
                {
                    a.defaults.insert(id);
                }
            }
        }
        a.locals &= a.initialize;
        a.window = baked && a.structural;
        a.restore_window = a.window && platforms;
        a
    })
}

impl Adoption {
    /// Whether the served rows were drawn from other inputs than a live turn has.
    pub(crate) fn projects(&self, plan: &Plan) -> bool {
        let slots = crate::resource::slots(plan);
        self.defaults.iter().any(|id| slots.contains(id))
            || !self.projection(plan, String::new()).is_empty()
    }

    pub(crate) fn projection(&self, plan: &Plan, mut init: String) -> String {
        use std::fmt::Write;
        for (i, row) in plan.resources.iter().enumerate() {
            let Some((_, current)) = plan.facts.viewport_bake.get(&row.name.0) else {
                continue;
            };
            if *current && self.current.contains(&(i as u32)) {
                write!(init, "resources[{i}].platform.sequence=1;").unwrap();
            }
            if !*current && self.pending.contains(&(i as u32)) {
                write!(init, "resources[{i}].pending=true;").unwrap();
            }
        }
        init
    }

    /// Build the descriptors for the published tree in a separate transaction.
    /// Only the first live turn may retain component state and cached rows.
    pub(crate) fn wire(
        &self,
        plan: &Plan,
        (head, js): (&mut String, &mut String),
        init: &str,
        defer: bool,
        capture: Option<&crate::routes::InstanceSlots>,
    ) -> Checked<()> {
        if defer {
            js.push_str("let adopted=false;function adoptOnce(rows){if(!adopted){adopt(r,rows);adopted=true;}}");
            js.after("function commitView(){", "adoptOnce(prepared);")?;
        }
        // Only a committed early write supersedes its published argument.
        js.push_if(
            capture.is_some(),
            "let publishedLocals,replaying,undoLocal;",
        );
        if capture.is_some_and(|slots| slots.ordinary) {
            head.patch("routeLocal(slot,key)", "routeLocal(slot,key,false)")?;
            head.before(
                "if(!routeLocals.has(identity))routeLocals.set(identity,",
                concat!(
                    "if(undoLocal&&publishedLocals.has(identity)){const old=publishedLocals.get(identity);",
                    "if(init===undefined)return old;",
                    "if(init===false){undoLocal.push(()=>publishedLocals.set(identity,old));publishedLocals.delete(identity);}}"
                ),
            )?;
        }
        js.push_str("function publishedView(");
        js.push_if(self.window, "bind");
        js.push_str("){const saved=snapshot();");
        js.push_str(init);
        js.push_str("const rows=view();");
        // A window evaluates its visible children during adoption. Resolve
        // them before restoring live slots, just as for eager children.
        js.push_if(self.window, "bind?.(r,rows);");
        js.push_if(
            capture.is_some(),
            "if(publishedLocals===undefined){publishedLocals=routeLocals;",
        );
        if capture.is_some_and(|slots| slots.keeps()) {
            // Visit ids are numbers. Ordinary local keys are strings.
            js.push_str("for(const id in keptRows)publishedLocals.set(+id,keptRows[id].slice());");
            head.before(
                "if(!writing){",
                concat!(
                    "if(undoLocal&&publishedLocals.has(id)){const old=publishedLocals.get(id);",
                    "if(position in old){const prior=old[position];",
                    "if(writing){undoLocal.push(()=>old[position]=prior);delete old[position];}",
                    "else if(init===undefined)return prior;}}"
                ),
            )?;
        }
        js.push_if(capture.is_some(), "}");
        js.push_str("putBack(saved);");
        js.push_if(enabled(plan), "viewportRegions.clear();");
        js.push_if(plan.facts.cache_journal.get(),"bindingCache.clear();regionCache.clear();if(typeof deriveCache!=='undefined')deriveCache.clear();");
        js.push_if(defer, "adoptOnce(rows);");
        js.push_str("return rows;}");
        Ok(())
    }
}

pub(crate) fn ranges(plan: &Plan) -> bool {
    crate::resource::sources::platforms(plan) || crate::resource::range_rows::indexed_lists(plan)
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    ranges(plan)
        && plan
            .regions
            .iter()
            .enumerate()
            .any(|(id, _)| retained_region(plan, id))
}
fn retained_region(plan: &Plan, id: usize) -> bool {
    plan.regions[id].kind == RegionKind::Each
        && !crate::list_window::contains_region(plan, id)
        && !crate::resource::range_rows::viewport_text(plan, id)
}
/// The two loops put their rows under the same DOM parent. A loop at the top of a call's children
/// counts when the component shows them in a row. A loop at the top of a shared body always does: its
/// rows stand beside those of the other calls.
pub(crate) fn nested_each(plan: &Plan, id: usize) -> bool {
    let mut region = &plan.regions[id];
    while let (None, Some(arm)) = (region.parent, region.arm) {
        region = plan.region(plan.arm(arm).region);
        let filled = || {
            plan.fill_call(arm)
                .is_some_and(|call| plan.keyed_fills().contains(&call.def))
        };
        let shared = || plan.component_defs.iter().any(|def| def.arm == arm);
        if region.kind == RegionKind::Each || shared() || filled() {
            return plan.regions[id].kind == RegionKind::Each;
        }
    }
    false
}
pub(crate) fn retained(plan: &Plan, id: usize) -> bool {
    ranges(plan) && retained_region(plan, id)
}
// These rows retain the element and its dispatch function. The patch
// can update the current action without reinstalling that function.
pub(crate) fn retain_events(plan: &Plan) -> bool {
    plan.facts.visit_resource_inputs.get() || !plan.facts.compared_rows.borrow().is_empty()
}

pub(crate) const TOP: &str = "row.group?row.top:row.attrs['data-route-top']===true";

pub(crate) fn region(
    plan: &Plan,
    id: usize,
    scope: &Scope,
    value: String,
    census: &mut crate::census::Census,
) -> Checked<String> {
    if !retained(plan, id) {
        return Ok(value);
    }
    let r = &plan.regions[id];
    let mut codes = vec![r.subject, r.key];
    let mut navigation = false;
    for arm in r.arms.iter() {
        let (child, pane) = crate::bindings::codes(plan, None, Some(arm));
        codes.extend(child);
        navigation |= pane;
    }
    // A tab stack can change the pane even when the captured visit stays equal.
    let deps = crate::bindings::subtree_inputs(plan, codes, scope, navigation)?;
    let inputs = crate::shapes::inputs(plan, scope, deps);
    let rows = value
        .strip_prefix("...")
        .ok_or("viewport list needs its declared spread")?;
    let inert = if plan.facts.development {
        "($work.patchRows++,row.inert===true)"
    } else {
        "row.inert===true"
    };
    let top = optional(crate::routes::split::active(plan, census), || {
        format!(",top:children.some(row=>{TOP})")
    });
    let (children, metadata) = if plan.facts.compared_rows.borrow().contains_key(&id) {
        (
            format!("compared={rows},children=compared.children"),
            ",compared",
        )
    } else if plan.facts.display_rows.borrow().contains(&id) {
        (format!("children={rows}"), ",display:true")
    } else {
        (format!("children={rows}"), "")
    };
    let compute = format!("const {children};return {{group:true,key:'viewport-list:{id}'+k,inert:children.every(row=>{inert}){top}{metadata},children}};");
    if scope.flat {
        let name = census.view_functions.compute(plan, scope, &compute);
        Ok(format!("viewportList({id},k,{inputs},{name})"))
    } else {
        Ok(format!("viewportList({id},k,{inputs},()=>{{{compute}}})"))
    }
}
// A full patch installs the new slot map before removing anything
// from the old one. The ordered path keeps its map and skips removal.
const DOM_HOOKS:&[(&str,&str)]=&[
        ("const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);", "const old=viewportOld(parent),next=new Map();parent._slots=next;"),
        ("let cursor=parent.firstElementChild", "let cursor=viewportCursor(parent,parent.firstChild)"),
        ("for(const row of rows){", "for(const row of rows){if(row.group){let unit=old.get(row.key);const fresh=!unit;old.delete(row.key);if(!unit)unit=viewportRange(parent,row,old,cursor);next.set(row.key,unit);patch(unit,row.children);if(!fresh&&unit.start!==cursor)viewportMove(parent,unit,cursor);cursor=viewportCursor(parent,unit.end.nextSibling);continue;}"),
        ("let node=old.get(row.key);", "let node=old.get(row.key);if(node)next.set(row.key,node);"),
        ("node.dataset.k=row.key;}", "node.dataset.k=row.key;}next.set(row.key,node);"),
    ];
pub(crate) fn dom(plan: &Plan, mut source: String, retire: &str) -> Checked<String> {
    if !enabled(plan) {
        return Ok(source);
    }
    let hook = crate::active::events::replace_once;
    source.patch_all(DOM_HOOKS)?;
    let focused = source.contains("parent.firstChild),focus;");
    let placed = choose(focused, "node", "cursor");
    let anchor = format!("cursor={placed}.nextElementSibling");
    if source.matches(&anchor).count() != 2 {
        return Err("viewport list needs both DOM cursor advances".into());
    }
    source = source.replace(
        &anchor,
        &format!("cursor=viewportCursor(parent,{placed}.nextSibling)"),
    );
    // Only a range directly inside a repeated row can change places with another.
    let nested =
        (0..plan.regions.len()).any(|id| nested_each(plan, id) && retained_region(plan, id));
    let moved = focused && nested;
    if moved {
        source.patch(
            "unit.start!==cursor)",
            "unit.start!==cursor&&!viewportHolds(unit,focus===undefined?focus=document.activeElement:focus))",
        )?;
    }
    let mut runtime = if plan.facts.flat_view.get() {
        hook(RUNTIME, "inputs.length===old.inputs.length&&inputs.every((value,i)=>cacheEqual(value,old.inputs[i]))", "shapeSameInputs(inputs,old.inputs)")?
    } else {
        RUNTIME.to_owned()
    };
    if plan.facts.adoption.get().is_some_and(|a| a.structural) {
        // A newly marked range can already have siblings on both sides.
        // Find its physical ends before placing the rows in live key order.
        runtime.patch("const first=slots.values().next().value,last=Array.from(slots.values()).at(-1);",concat!(
            "let first=slots.values().next().value,last=first;",
            "while(first&&slots.has(viewportKey(first.previousElementSibling)))first=first.previousElementSibling;",
            "while(last&&slots.has(viewportKey(last.nextElementSibling)))last=last.nextElementSibling;"
        ))?;
        if nested {
            source.before("next.set(row.key,unit);","if(fresh&&(unit.start.nextSibling===cursor||unit.start.nextSibling===unit.end))cursor=unit.start;")?;
            source.patch("if(!fresh&&unit.start!==cursor", "if(unit.start!==cursor")?;
        }
    }
    runtime.push_if(moved, "function viewportHolds(unit,node){return node&&unit.start.compareDocumentPosition(node)&4&&unit.end.compareDocumentPosition(node)&2;}\n");
    if !plan.facts.compared_rows.borrow().is_empty() {
        use crate::resource::range_rows::{ATTRIBUTE_KEYS, PRESS, WRITE_KEY};
        source.patch_all(&[
            (
                ATTRIBUTE_KEYS.0,
                crate::resource::range_rows::OWN_ATTRIBUTES,
            ),
            WRITE_KEY,
            (
                "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
                "if((fresh&&!row.control)||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
            ),
            (
                "patch(unit,row.children);",
                "viewportGroup(unit,row);",
            ),
        ])?;
        // A different event door can carry control, lifecycle or component work.
        let mut compared = compared_rows(plan.facts.filtered_rows.get())?;
        if source.contains(&format!("if(!node._door){{{PRESS}}}")) {
            source.patch(
                "function patch(parent,rows){",
                "function patch(parent,rows,batch){",
            )?;
            source.patch("let node=old.get(row.key);",
                concat!(
                    "let node=old.get(row.key);",
                    "if(batch)position++;",
                    "if(!node&&batch?.tree){",
                    "const copy=batch.tree.cloneNode(true);",
                    "if(viewportFill(copy,row,batch.row,rows[position],batch)){",
                    "if(batch.refresh){batch.tree=copy.cloneNode(true);batch.row=row;batch.refresh=false;}",
                    "next.set(row.key,copy);parent.insertBefore(copy,cursor);continue;}}"
                ),
            )?;
            source.before(
                "node._row=row;",
                "if(fresh&&batch&&!batch.tree){batch.tree=node.cloneNode(true);batch.row=row;}",
            )?;
            let fresh = if plan.facts.display_rows.borrow().is_empty() {
                ""
            } else {
                "row.display&&!unit._rows&&row.children.length>1||"
            };
            compared.patch("patch(unit,row.children);",
                &format!(
                    "const batch={fresh}row.compared&&unit._rows&&row.children.length>unit._rows.length+1?{{}}:null;\
                     if(row.compared&&viewportEdges(unit,row.children,batch))return;\
                     patch(unit,row.children,null,batch);"
                ),
            )?;
            runtime.extend(EDGES.lines().map(str::trim_start));
            let fill = hook(FILL, "/*press*/", PRESS)?;
            runtime.extend(fill.lines().map(str::trim_start));
        }
        runtime.extend(compared.lines().map(str::trim_start));
    }
    let remove = if retire.is_empty() {
        "node=>node.remove()"
    } else {
        runtime.push_str(&format!(
            "function viewportRetire(node){{if(node.nodeType===1){{{retire}}}}}"
        ));
        "node=>{viewportRetire(node);node.remove();}"
    };
    runtime.patch("/*viewport.remove*/", remove)?;
    for (from, to) in [
        ("/*viewport.foreign*/", "$work.domScans++;"),
        ("/*viewport.scan*/", "$work.domScans++;"),
        ("/*viewport.range*/", "$work.domScans++;"),
        ("/*viewport.transfer*/", "$work.domScans++;"),
        ("/*viewport.flatten*/", "$work.patchRows+=rows.length;"),
    ] {
        runtime.patch(from, if plan.facts.development { to } else { "" })?;
    }
    source.push_str(&runtime);
    if crate::list_window::containment(plan) {
        source.push_str(&hook(
            STYLE_RUNTIME,
            "/*viewport.style*/",
            pick(plan.facts.development, "$work.patchRows+=rows.length;"),
        )?);
    }
    Ok(source)
}
pub(crate) fn rollback(bindings: &str) -> Checked<String> {
    crate::active::events::replace_once(
        bindings,
        "function cacheRefuse(){",
        "function cacheRefuse(){viewportRollback();",
    )
}

pub(crate) fn journal(plan: &Plan, runtime: &mut String) -> Checked<()> {
    runtime.after("const saved=snapshot();", "viewportBegin();")?;
    // A drawing turn closes the journal in its finally block.
    if !plan.facts.drawings.enabled() {
        runtime.patch("}return verdict;", "}viewportEnd();return verdict;")?;
    }
    Ok(())
}

pub(crate) fn preserve(plan: &Plan, source: String, retire: &str, window: bool) -> Checked<String> {
    let platforms = crate::resource::sources::platforms(plan);
    // Retire the old branch before placing its siblings. Otherwise the cursor
    // still points at it and every editor before the focused one moves.
    let reuse = !plan.facts.compared_rows.borrow().is_empty();
    let prune = platforms
        || reuse
        || plan.facts.adoption.get().is_some_and(|a| a.structural)
            && source.contains(crate::control_emission::FOCUSED_CURSOR);
    if !prune && !window {
        return Ok(source);
    }
    // A patcher that leaves a focused row in place declares its focus after this.
    let anchor = if enabled(plan) {
        "let cursor=viewportCursor(parent,parent.firstChild)"
    } else {
        "let cursor=parent.firstElementChild"
    };
    let wanted = if enabled(plan) {
        concat!(
            "const wanted=new Set();",
            "for(const item of rows){",
            "wanted.add(item.key);",
            "if(item.group&&!old.has(item.key))",
            "for(const child of viewportFlatten(item.children))wanted.add(child.key);",
            "}"
        )
    } else {
        "const wanted=new Set(rows.map(row=>row.key));"
    };
    let count = pick(
        plan.facts.development && platforms,
        "$work.patchRows+=rows.length;$work.domScans+=old.size;",
    );
    let (open, close) = if reuse {
        ("if(!ordered&&old.size){", "}")
    } else if prune {
        ("", "")
    } else {
        ("if(parent._windowRail){", "}")
    };
    let source = crate::active::events::replace_once(
        &source,
        anchor,
        &format!(
            "{open}{count}{wanted}for(const [key,node]of old)if(!wanted.has(key)){{{retire}node.remove();old.delete(key);}}{close}{anchor}"
        ),
    )?;
    if reuse {
        ordered(source)
    } else {
        Ok(source)
    }
}

// The accepted slot map already names each element and group. Reuse it
// only when every child key stays in place. Both paths share one writer
// for text, controls, events and attributes.
const ORDERED_HOOKS: &[(&str, &str)] = &[
    (
        "function patch(parent,rows",
        "function patch(parent,rows,changes",
    ),
    (
        "parent._rows=rows;const old=viewportOld(parent),next=new Map();parent._slots=next;",
        concat!(
            "const before=parent._rows,ordered=changes||viewportOrdered(parent,before,rows);",
            "parent._rows=rows;let position=0;",
            "const old=ordered?parent._slots:viewportOld(parent),next=ordered?old:new Map();",
            "parent._slots=next;"
        ),
    ),
    (
        "let cursor=viewportCursor(parent,parent.firstChild)",
        "let cursor=ordered?null:viewportCursor(parent,parent.firstChild)",
    ),
    (
        "for(const row of rows){if(row.group){",
        concat!(
            "for(const row of changes||rows){if(ordered&&!changes&&before[position++]===row)continue;",
            "if(row.group){if(ordered){viewportGroup(old.get(row.key),row);continue;}"
        ),
    ),
    (
        "if(node)next.set(row.key,node);const fresh=!node;old.delete(row.key);",
        "const fresh=!node;if(!ordered&&node){old.delete(row.key);next.set(row.key,node);}",
    ),
    ("}next.set(row.key,node);", "next.set(row.key,node);}"),
    (
        "for(const node of old.values())",
        "if(!ordered)for(const node of old.values())",
    ),
];
fn ordered(mut source: String) -> Checked<String> {
    source.patch_all(ORDERED_HOOKS)?;
    let place = ["if(node!==cursor)", "if(node===cursor||"]
        .into_iter()
        .find(|place| source.contains(place))
        .unwrap_or_default();
    if source.matches(place).count() != 2 {
        return Err("ordered viewport rows need both placement hooks".into());
    }
    Ok(source.replace(place, &format!("if(ordered)continue;{place}")))
}

// The document prints the site of a row. The row's key adds the calls and the loops around it.
// An element of another site belongs to another view, and so do its attributes. This view's row
// leaves it alone and gets an element of its own from the keyed patcher.
//
// A page can also take over the document of another page of its site, whose rows have their full
// keys. The scripts of the two pages can write one path in two ways: `r0:"a":0` and
// `[[0,"\"a\":0"]]`.
pub(crate) const DRAWN_FOR: &str = r#"
function drawnFor(node,row){
  const drawn=node.dataset.k,key=row.key;
  if(drawn===key||key[drawn?.length]==='['&&key.startsWith(drawn))return true;
  const parts=key=>/^(?:svg:)?([^[r]*)(.*)$/s.exec(key);
  let [,site,a]=parts(drawn),[,own,b]=parts(key);
  if(site!==own)return false;
  if(!a||!b||a===b)return true;
  if(a[0]===b[0])return false;
  if(a[0]==='[')[a,b]=[b,a];
  // The short form names the last list that is not in another list of its view, and goes on from there (`row_suffix`).
  const steps=JSON.parse(b),[,list,path]=/^r(\d+):(.*)$/s.exec(a);
  const from=steps.map(([id])=>id).lastIndexOf(+list);
  return from>=0&&steps.slice(from).map(([id,step])=>typeof id==='string'?id+step:step).join(':')===path;
}
"#;

// A passive row that the document already shows as it is needs no patch. An earlier slice of a start
// can have taken some. Controls, actions and metadata are the keyed patcher's: it gets each such row
// by itself, at the end of the first patch that did not come to it from above. It marks the range of
// a list at the first change around it.
pub(crate) const COLD: &str = r#"
const passive=new Set(['tag','key','ns','attrs','children','text']);
function drawnAs(node,row){
  if(/^(?:input|select|textarea|dialog|details|iframe)$/.test(row.tag))return false;
  for(const name in row)if(!passive.has(name)&&row[name]!=null)return false;
  for(const name in row.attrs){
    const value=row.attrs[name],drawn=node.getAttribute(name);
    if(value===null?drawn===null:drawn===String(value))continue;
    if(name!=='style'||!coldMatch)return false;
    // The document's class can hold what the row writes as a style.
    node.setAttribute(name,value);
  }
  return true;
}
const owing=new Map();
function patchOwing(){
  for(const [node,row] of owing)
    if(!node._row&&r.contains(node))patch({firstChild:node,_slots:new Map([[row.key,node]])},[row]);
  owing.clear();
}
function adopt(parent,rows){
  let cursor=parent.firstElementChild;
  function visit(rows){
    let same=true;
    for(const row of rows){
      if(row.group){same=visit(row.children)&&same;continue;}
      if(row.attrs?.['data-head']!==undefined){same=false;continue;}
      let node=cursor;
      while(node&&!(node.localName===row.tag&&drawnFor(node,row))){
        if(node.dataset.k)same=false;
        node=node.nextElementSibling;
      }
      if(!node){same=false;continue;}
      cursor=node.nextElementSibling;
      if(node._row===row||owing.get(node)===row)continue;
      /*control.slice*/
      if(node._k===undefined){
        node._k=row.key;
        /*control.adopt-site*/
      }
      const matches=row.children?adopt(node,row.children):node.textContent===String(row.text);
      if(matches&&drawnAs(node,row))node._row=row;
      else owing.set(node,row);
      /*control.taken*/
    }
    return same;
  }
  return visit(rows)&&!cursor;
}
"#;

/// The first view of a routed page follows its address, which its document may not have. Another
/// page adopts the view that its document holds, by position.
pub(crate) fn by_site(plan: &Plan) -> bool {
    enabled(plan) || plan.router.is_some()
}

pub(crate) fn adopt_rows(plan: &Plan, development: bool, filter_root: bool) -> String {
    let restored = plan
        .facts
        .adoption
        .get()
        .is_some_and(|a| !a.defaults.is_empty());
    let rows = if (filter_root || restored) && !enabled(plan) {
        if development {
            "const children=parent===r?Array.from(parent.children).filter(n=>n.dataset.k!==undefined):parent.children;if(children.length!==rows.length){hostAdoptionAgrees=false;return;}rows.forEach((row,i)=>{const node=children[i];"
        } else {
            "const children=parent===r?Array.from(parent.children).filter(n=>n.dataset.k!==undefined):parent.children;if(children.length!==rows.length)return;rows.forEach((row,i)=>{const node=children[i];"
        }
    } else if enabled(plan) && development {
        "rows=viewportFlatten(rows);if(parent.children.length!==rows.length)hostAdoptionAgrees=false;let cursor=parent.firstElementChild;rows.forEach(row=>{let node=cursor;while(node&&!(node.localName===row.tag&&drawnFor(node,row)))node=node.nextElementSibling;if(!node){hostAdoptionAgrees=false;return;}cursor=node.nextElementSibling;"
    } else if enabled(plan) {
        "rows=viewportFlatten(rows);let cursor=parent.firstElementChild;rows.forEach(row=>{let node=cursor;while(node&&!(node.localName===row.tag&&drawnFor(node,row)))node=node.nextElementSibling;if(!node)return;cursor=node.nextElementSibling;"
    } else if development {
        "let children=parent.children;if(parent===r&&globalThis.exactSessionCold&&children.length!==rows.length)children=Array.from(children).filter(node=>!['script','style','template'].includes(node.localName));if(children.length!==rows.length){hostAdoptionAgrees=false;return;}rows.forEach((row,i)=>{const node=children[i];"
    } else if plan.facts.tx_split {
        "let children=parent.children;if(parent===r&&children.length!==rows.length)children=Array.from(children).filter(n=>n.localName!=='script');if(children.length!==rows.length)return;rows.forEach((row,i)=>{const node=children[i];"
    } else {
        "if(parent.children.length!==rows.length)return;rows.forEach((row,i)=>{const node=parent.children[i];"
    };
    let other = "if(node.dataset.k&&!drawnFor(node,row))";
    match (by_site(plan) && !enabled(plan), development) {
        (false, _) => rows.into(),
        (true, true) => format!("{rows}{other}{{hostAdoptionAgrees=false;return;}}"),
        (true, false) => format!("{rows}{other}return;"),
    }
}

// For a change at the ends, give the ordinary patcher just the departing
// and arriving rows. Descriptor identity proves the overlap needs no writes.
// A returning key must still go through full placement to keep its node.
const EDGES: &str = r#"
function viewportEdges(unit,rows,batch){
  const before=unit._rows,slots=unit._slots;
  if(!before?.length||!rows.length||before===rows)return false;
  let skip=0,lead=0;
  if(before[0]===rows[0]){
    if(before.length===rows.length)return false;
  }else{
    skip=before.indexOf(rows[0]);
    if(skip<0){
      skip=0;
      lead=rows.indexOf(before[0]);
      if(lead<0)return false;
    }
  }
  const count=Math.min(before.length-skip,rows.length-lead);
  if(skip&&skip+count<before.length||lead&&lead+count<rows.length)return false;
  for(let i=0;i<count;i++)if(before[i+skip]!==rows[i+lead])return false;
  const added=lead?rows.slice(0,lead):rows.slice(count);
  if(added.some(row=>slots.has(row.key)))return false;
  const removed=skip?before.slice(0,skip):before.slice(count);
  const leaving=new Map();
  for(const row of removed)leaving.set(row.key,slots.get(row.key));
  const end=lead?slots.get(before[0].key):unit.end;
  const edge={_slots:leaving,firstChild:null,insertBefore(node){unit.insertBefore(node,end);}};
  patch(edge,added,null,batch);
  for(const row of removed)slots.delete(row.key);
  for(const row of added)slots.set(row.key,edge._slots.get(row.key));
  unit._rows=rows;
  return true;
}
"#;

// A repeated style can start a new run within the batch. Copy the new
// template before insertion. A unique style needs no new template.
const FILL: &str = r#"
function viewportFill(node,row,base,next,batch){
  if(row.tag!==base.tag||row.control||row.events||row.event||row.group)return false;
  node.setAttribute('data-k',row.key);
  const attrs=row.attrs,prior=base.attrs;
  for(const name in prior){
    if(!Object.hasOwn(attrs,name)&&Object.hasOwn(prior,name))node.removeAttribute(name);
  }
  for(const name in attrs){
    if(!Object.hasOwn(attrs,name))continue;
    if(Object.hasOwn(prior,name)&&attrs[name]===prior[name])continue;
    node.setAttribute(name,attrs[name]);
    if(name==='style'&&next?.attrs?.style===attrs.style)batch.refresh=true;
  }
  if(row.text!==undefined){
    if(base.text===undefined)return false;
    node._text=node.firstChild;
    if(row.text!==base.text){
      if(node._text)node._text.data=String(row.text);
      else{
        node.textContent=String(row.text);
        node._text=node.firstChild;
      }
    }
  }else{
    if(base.text!==undefined||row.children.length!==base.children.length)return false;
    let child=node.firstElementChild;
    for(let i=0;i<row.children.length;i++){
      if(!child||!viewportFill(child,row.children[i],base.children[i],next?.children?.[i],batch))return false;
      child=child.nextElementSibling;
    }
    node._rows=row.children;
  }
  node._row=row;
  node._press=row.press;
  if(row.inert!==undefined)node.inert=!!row.inert||attrs.inert==='';
  if(row.press){
    /*press*/
    node.onclick=node._door;
  }
  return true;
}
"#;

// A lookup by array identity cannot outlive the source. Keep one
// complete description index, without its predecessor or changes.
const FILTERED: &str = r#"
function viewportEach(id,selectors,values,key,render,site,source){
  const current=viewportRegions.get('viewport-list:'+id+'|'+site[0])?.value.compared;
  const full=current?.hidden?.get(source);
  const prior=full&&source===values?full:current;
  const next=viewportRows(prior,selectors,values,key,render,site,full);
  if(source&&source!==values){
    if(full)next.hidden=current.hidden;
    else if(current?.values===source){
      const {selectors,keys,positions,children}=current;
      next.hidden=new WeakMap([[source,{values:source,selectors,keys,positions,children}]]);
    }
  }
  return next;
}
function viewportRows(prior,selectors,values,key,render,site,full){
  const visible=prior;
"#;
const ORDINARY: &str = r#"
function viewportEach(id,selectors,values,key,render,site){
  const prior=viewportRegions.get('viewport-list:'+id+'|'+site[0])?.value.compared;
"#;
fn compared_rows(filtered: bool) -> Checked<String> {
    let (head, lookup) = if filtered {
        (
            FILTERED,
            concat!(
                "let prior=visible,index=viewportIndex(prior,part,ordinal);",
                "if(index===undefined&&full){prior=full;index=viewportIndex(full,part,ordinal);}"
            ),
        )
    } else {
        (ORDINARY, "const index=viewportIndex(prior,part,ordinal);")
    };
    crate::active::events::replace_once(&[head, COMPARED].concat(), "/*viewport.lookup*/", lookup)
}

// The list owns its index, so rollback and retirement cover it too.
// A matching key, duplicate ordinal and item let the row keep its description
// while the results of all comparisons agree. Each row has a single element.
// A single occurrence needs only its index. Allocate an array on the
// second occurrence. Numeric items use the number directly for lookup.
// Other items use their JSON spelling, distinct from every numeric key.
// With the same items, only occurrences of the old and new numeric
// selectors can change. Apply the subset only to its exact predecessor.
const COMPARED: &str = r#"
  if(prior&&prior.values===values){
    const {keys,positions,children:before}=prior;
    const indices=new Set();
    for(let j=0;j<selectors.length;j++){
      if(selectors[j]===prior.selectors[j])continue;
      for(const value of [prior.selectors[j],selectors[j]]){
        const found=positions.get(value);
        if(typeof found==='number')indices.add(found);
        else if(found)for(const i of found)indices.add(i);
      }
    }
    if(!indices.size)return {selectors,values,keys,positions,children:before};
    const children=before.slice(),changes=[];
    for(const i of [...indices].sort((a,b)=>a-b)){
      children[i]=render(values[i],keys[i],site)[0];
      changes.push(children[i]);
    }
    return {selectors,values,keys,positions,children,before,changes};
  }
  const keys=[],positions=new Map();
  const children=values.map((v,i)=>{
    const part=Number.isFinite(v)?v:JSON.stringify(key(v,site));
    const found=positions.get(part);
    let ordinal=0;
    if(found===undefined)positions.set(part,i);
    else if(typeof found==='number'){
      positions.set(part,[found,i]);
      ordinal=1;
    }else ordinal=found.push(i)-1;
    /*viewport.lookup*/
    keys.push(index===undefined?part+':'+ordinal:prior.keys[index]);
    if(index!==undefined&&Object.is(v,prior.values[index])){
      let same=true;
      for(let j=0;j<selectors.length;j++){
        if((v===selectors[j])!==(v===prior.selectors[j])){same=false;break;}
      }
      if(same)return prior.children[index];
    }
    return render(v,keys[i],site)[0];
  });
  return {selectors,values,keys,positions,children};
}
function viewportIndex(list,part,ordinal){
  const found=list?.positions.get(part);
  if(typeof found==='number')return ordinal===0?found:undefined;
  return found?.[ordinal];
}
function viewportGroup(unit,row){
  const compared=row.compared;
  if(compared?.changes&&unit._rows===compared.before&&unit._slots){
    patch(unit,row.children,compared.changes);
    return;
  }
  patch(unit,row.children);
}
function viewportOrdered(parent,before,rows){
  return parent._slots&&before&&before.length===rows.length&&
    rows.every((row,i)=>row.key===before[i].key);
}
"#;
const RUNTIME: &str = r#"
const viewportRegions=new Map(),viewportJournals=[];
function viewportBegin(){viewportJournals.push(new Map());}
function viewportRemember(identity){const journal=viewportJournals.at(-1);if(journal&&!journal.has(identity))journal.set(identity,viewportRegions.get(identity));}
function viewportRollback(){const journal=viewportJournals.at(-1);if(!journal)return;for(const [identity,entry]of journal)if(entry)viewportRegions.set(identity,entry);else viewportRegions.delete(identity);journal.clear();}
function viewportEnd(){const journal=viewportJournals.pop(),parent=viewportJournals.at(-1);if(parent)for(const [identity,entry]of journal)if(!parent.has(identity))parent.set(identity,entry);}
function viewportForget(identity){viewportRemember(identity);viewportRegions.delete(identity);}
function viewportList(id,key,inputs,compute){const identity='viewport-list:'+id+'|'+key,old=viewportRegions.get(identity);if(old&&inputs.length===old.inputs.length&&inputs.every((value,i)=>cacheEqual(value,old.inputs[i])))bindingCache.set(identity,old);const value=kept('viewport-list:'+id,key,inputs,compute),entry=bindingCache.get(identity);if(entry!==old){viewportRemember(identity);viewportRegions.set(identity,entry);}return value;}

function viewportFlatten(rows){/*viewport.flatten*/return rows.flatMap(row=>row.group?viewportFlatten(row.children):[row]);}
function viewportKey(node){return node?._k??node?.dataset?.k;}
function viewportCursor(parent,node){while(node&&node!==parent.end&&!node._viewportEdge&&!viewportKey(node)){/*viewport.foreign*/node=node.nextSibling;}return node===parent.end?null:node;}
function viewportOld(parent){if(parent._slots)return parent._slots;const old=new Map();for(const node of parent.children){/*viewport.scan*/const key=viewportKey(node);if(!key)continue;old.set(old.has(key)?Symbol():key,node);}return old;}
function viewportMove(parent,unit,cursor){viewportNodes(unit,node=>parent.insertBefore(node,cursor));}
function viewportNodes(unit,visit){let node=unit.start;while(node){const next=node===unit.end?null:node.nextSibling;/*viewport.range*/visit(node);node=next;}}
function viewportRange(parent,row,old,cursor){const start=document.createComment(''),end=document.createComment(''),physical=parent.physical||parent;start._viewportEdge=end._viewportEdge=true;const slots=new Map();if(old.size)for(const child of viewportFlatten(row.children)){/*viewport.transfer*/const node=old.get(child.key);if(node){slots.set(child.key,node);old.delete(child.key);}}const first=slots.values().next().value,last=Array.from(slots.values()).at(-1);parent.insertBefore(start,first||cursor);parent.insertBefore(end,last?last.nextSibling:cursor);return {start,end,physical,_slots:slots,get firstChild(){const node=start.nextSibling;return node===end?null:node;},insertBefore(node,before){physical.insertBefore(node,before||end);},remove(){viewportNodes(this,/*viewport.remove*/);}};}
"#;
const STYLE_RUNTIME: &str = r#"
const viewportStyles=new WeakMap();
function viewportStyleRows(rows,style){/*viewport.style*/return rows.map(row=>{if(!row.group)return {...row,attrs:{...row.attrs,style:(row.attrs.style||'')+style}};const old=viewportStyles.get(row);if(old?.style===style)return old.value;const value={...row,children:viewportStyleRows(row.children,style)};viewportStyles.set(row,{style,value});return value;});}
"#;
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    fn contained_plan() -> exact_plan::Plan {
        let source = crate::events::replace_once(
            include_str!("../tests/fixtures/viewport/paged.contract"),
            "text item height=40",
            "text item height=40 position=\"relative\" top=0",
        )
        .unwrap();
        contract::compile(&source).unwrap()
    }
    #[test]
    fn seeded_list_hooks_refuse_missing_or_duplicate_anchors() {
        let compiled = contract::compile(
            r#"type Window = { width: number }
component App:
  resource vp = exactViewport() as shape Window
  view:
    column:
      for item in ["a", "b"] key=item:
        for part in [item] key=part:
          input aria-label=part
      text `${vp.width}`
"#,
        )
        .unwrap();
        let plan = Plan::new(&compiled);
        for stable_focus in [false, true] {
            let hooks = crate::control_emission::RowHooks {
                stable_focus,
                ..crate::control_emission::RowHooks::plain()
            };
            let runtime = hooks.runtime("", "", "").unwrap();
            let source =
                crate::bindings::dom(&runtime, false, "", false, hooks.placement()).unwrap();
            let render = |s| dom(&plan, s, "");
            let generated = render(source.clone()).unwrap();
            assert_eq!(generated.contains("!viewportHolds("), stable_focus);
            for &(anchor, _) in DOM_HOOKS {
                check_anchor(&source, anchor, render);
            }
            let place = if stable_focus {
                "if(node===cursor||"
            } else {
                "if(node!==cursor)"
            };
            for anchor in ORDERED_HOOKS.iter().map(|h| h.0).chain([place]) {
                check_anchor(&generated, anchor, ordered);
            }
            let cursor = "let cursor=viewportCursor(parent,parent.firstChild)";
            check_anchor(&generated, cursor, |s| preserve(&plan, s, "", false));
        }
        for source in [include_str!("mutation.js"), include_str!("region-turn.js")] {
            check_anchor(source, "/*control.adoption*/", |s| {
                crate::control_emission::parts(&s, &[("adoption", COLD)])
            });
        }
    }

    fn check_anchor(source: &str, anchor: &str, render: impl Fn(String) -> Checked<String>) {
        render(source.to_owned()).unwrap();
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(
                render(source.replace(anchor, &replacement)).is_err(),
                "{anchor}"
            );
        }
    }

    pub(crate) fn check_edits(
        source: &str,
        script: impl Fn(&str) -> String,
        edits: &[(&str, &str, &str)],
    ) {
        check_script(&script(source), "");
        for &(error, from, to) in edits {
            let changed = source.replace(from, to);
            assert_ne!(changed, source, "missing seed {from}");
            check_script(&script(&changed), error);
        }
    }

    fn check_script(script: &str, expected: &str) {
        let output = std::process::Command::new("bun")
            .args(["-e", script])
            .output()
            .unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.success(),
            expected.is_empty(),
            "{expected}: {message}"
        );
        assert!(message.contains(expected), "{expected}: {message}");
    }

    #[test]
    fn viewport_copies_only_own_attributes() {
        let check = r#"
const writes=[],removed=[];
const node={firstChild:{},setAttribute:(k,v)=>writes.push([k,v]),removeAttribute:k=>removed.push(k)};
const prior=Object.assign(Object.create({absent:'skip',fresh:'new'}),{old:'remove',kept:'same',changed:'from'});
const attrs=Object.assign(Object.create({ghost:'skip'}),{kept:'same',changed:'to',fresh:'new'});
const row={tag:'div',key:'now',attrs,text:''};
if(!viewportFill(node,row,{...row,attrs:prior},null,{}))throw Error('missed copy');
if(removed.join()!=='old')throw Error('wrong removals');
if(JSON.stringify(writes)!=='[["data-k","now"],["changed","to"],["fresh","new"]]')throw Error('wrong writes');
"#;
        check_edits(
            FILL,
            |fill| format!("{fill}{check}"),
            &[
                ("wrong removals", "&&Object.hasOwn(prior,name)", ""),
                (
                    "wrong writes",
                    "if(!Object.hasOwn(attrs,name))continue;",
                    "",
                ),
                ("wrong writes", "Object.hasOwn(prior,name)&&", ""),
            ],
        );
    }
    #[test]
    fn viewport_retains_keys_without_staging_row_arrays() {
        let compiled = contained_plan();
        let cursor = "let cursor=viewportCursor(parent,parent.firstChild);";
        let prune = preserve(&Plan::new(&compiled), cursor.to_owned(), "", false).unwrap();
        let fixture = r#"
const parent={firstChild:null},removed=[];
const old=new Map(['kept','existing','nested','gone'].map(key=>[key,{remove(){removed.push(key)}}]));
const rows=[
  {key:'kept'},
  {key:'existing',group:true,get children(){throw Error('rescanned an existing group')}},
  {key:'fresh',group:true,children:[{key:'inside',group:true,children:[{key:'nested'}]}]},
];
class Set extends globalThis.Set {
  constructor(input){
    if(Array.isArray(input))throw Error('temporary key array');
    super(input);
  }
}
"#;
        let check = "if(removed.join()!=='gone'||old.size!==3)throw Error('wrong survivors');";
        check_edits(
            &prune,
            |code| format!("{RUNTIME}{fixture}{code}{check}"),
            &[
                (
                    "temporary key array",
                    "new Set()",
                    "new Set(rows.map(r=>r.key))",
                ),
                ("wrong survivors", "viewportFlatten(item.children)", "[]"),
            ],
        );
    }
    #[test]
    fn retained_list_journals_restore_reused_versions_and_nested_publications() {
        let check = r#"
const assert=Object.assign(value=>{if(!value)throw Error('cache assertion');},{equal:(actual,expected)=>{if(!Object.is(actual,expected))throw Error('cache assertion '+actual+' != '+expected);}});let version=0,value=0,calls=0;
const read=id=>viewportList(id,'k',[version],()=>({value,calls:++calls}));read(0);read(1);
viewportBegin();version=1;value=1;read(0);viewportBegin();read(1);viewportEnd();
viewportRollback();cacheRefuse();version=0;value=0;viewportEnd();
const before=calls;assert.equal(read(0).value,0);assert.equal(read(1).value,0);assert.equal(calls,before);
viewportBegin();version=1;value=2;read(0);viewportRollback();cacheRefuse();viewportEnd();
version=0;value=0;viewportBegin();version=1;value=3;assert.equal(read(0).value,3);viewportEnd();
viewportBegin();viewportForget('viewport-list:0|k');viewportRollback();viewportEnd();assert(viewportRegions.has('viewport-list:0|k'));
viewportForget('viewport-list:0|k');viewportForget('viewport-list:1|k');assert.equal(viewportRegions.size,0);
"#;
        check_edits(
            RUNTIME,
            |runtime| {
                format!(
                    "{}{}{runtime}{check}",
                    crate::bindings::EQUALITY,
                    crate::bindings::RUNTIME
                )
            },
            &[
                (
                    "cache assertion",
                    "for(const [identity,entry]of journal)if(entry)",
                    "for(const [identity,entry]of [])if(entry)",
                ),
                (
                    "cache assertion",
                    "if(parent)for(const [identity,entry]of journal)",
                    "if(false)for(const [identity,entry]of journal)",
                ),
            ],
        );
    }
    #[test]
    fn compared_rows_follow_occurrences_and_discard_a_refused_index() {
        let check = r#"
const read=(items,selected)=>viewportList(7,'',[items,selected],()=>({
  compared:viewportEach(7,[selected],items,x=>x,(x,key)=>[{key,on:x===selected}],[''])
})).compared;
const items=[2,1,2],first=read(items,9);
viewportBegin();
const moved=read([2,2,1],9);
if(moved.children[1]!==first.children[2])throw Error('occurrence');
viewportRollback();
cacheRefuse();
viewportEnd();
const restored=read(items,1);
if(restored.keys!==first.keys||restored.children[2]!==first.children[2])throw Error('rollback');
if(!restored.children[1].on)throw Error('selector');
if(first.children[1].on)throw Error('snapshot');
viewportForget('viewport-list:7|');
cacheRefuse();
if(read(items,1).keys===first.keys)throw Error('retirement');
const values=[-0,2,2,3,1];
const pair=(a,b)=>viewportList(8,'',[values,a,b],()=>({
  compared:viewportEach(8,[a,b],values,x=>x,(x,key)=>[{key,on:x===a,open:x===b}],[''])
})).compared;
const before=pair(2,0),after=pair(3,2);
if(after.changes.map(r=>r.key).join()!=='0:0,2:0,2:1,3:0')throw Error('subset');
if(!after.children[2].open||after.children[2].on||!after.children[3].on)throw Error('multiple');
if(before.children[0].open!==true||after.children[0].open)throw Error('snapshot');
if(after.children[4]!==before.children[4])throw Error('untouched');
const group={compared:after,children:after.children};
function patch(parent,rows,changes){
  if(rows!==after.children||changes!==parent.expected)throw Error('predecessor');
}
viewportGroup({_rows:before.children,_slots:new Map(),expected:after.changes},group);
viewportGroup({_rows:before.children.slice(),_slots:new Map()},group);
viewportGroup({_rows:before.children},group);
const describe=(x,key)=>[{key,x}];
const list=items=>viewportEach(9,[1],items,x=>x,describe,['']);
for(const n of [8,128]){
  viewportRegions.clear();
  const items=Array.from({length:n},(_,i)=>i);
  const saved=list(items);
  viewportRegions.set('viewport-list:9|',{value:{compared:saved}});
  const set=Map.prototype.set;
  let writes=0;
  let shifted;
  try{
    Map.prototype.set=function(k,v){writes++;return set.call(this,k,v);};
    shifted=list(items.map(i=>i-1));
  }finally{
    Map.prototype.set=set;
  }
  if(writes!==n)throw Error('index writes '+writes);
  if(shifted.keys[0]!=='-1:0'||shifted.keys[n-1]!==saved.keys[n-2])throw Error('shift');
  if(shifted.children[1]!==saved.children[0])throw Error('reuse');
  const repeated=list([0,0]);
  if(repeated.keys[1]!=='0:1'||repeated.children[1]===saved.children[0])throw Error('insert');
}
viewportRegions.clear();
const mixed=list([1,'1',-0,0,1,1,'1']);
if(mixed.keys.join()!=='1:0,"1":0,0:0,0:1,1:1,1:2,"1":1')throw Error('keys');
viewportRegions.set('viewport-list:9|',{value:{compared:mixed}});
const back=list([0,1,1,1,'1']);
if(!Object.is(back.children[0].x,0)||back.children[3]!==mixed.children[5])throw Error('signed');
"#;
        let ordinary = compared_rows(false).unwrap();
        let script = |src: &str| {
            format!(
                "{}{}{RUNTIME}{src}{check}",
                crate::bindings::EQUALITY,
                crate::bindings::RUNTIME
            )
        };
        check_edits(
            &ordinary,
            script,
            &[
                (
                    "occurrence",
                    "index=viewportIndex(prior,part,ordinal)",
                    "index=prior?i:undefined",
                ),
                ("rollback", "prior&&prior.values===values", "false"),
                (
                    "selector",
                    "[prior.selectors[j],selectors[j]]",
                    "[prior.selectors[j]]",
                ),
                (
                    "subset",
                    "for(const i of found)indices.add(i)",
                    "indices.add(found[0])",
                ),
                ("subset", ".sort((a,b)=>a-b)", ""),
                (
                    "index writes",
                    "let ordinal=0;",
                    "positions.set(part,i);let ordinal=0;",
                ),
                ("keys", "found.push(i)-1", "found.push(i)"),
                ("insert", "ordinal===0?found:undefined", "found"),
                (
                    "signed",
                    "Object.is(v,prior.values[index])",
                    "v===prior.values[index]",
                ),
                ("snapshot", "before.slice()", "before"),
                ("predecessor", "unit._rows===compared.before&&", ""),
                ("predecessor", "&&unit._slots", ""),
            ],
        );
        check_script(&script(&compared_rows(true).unwrap()), "");
    }
    #[test]
    fn filtered_indexes_follow_the_source_and_release_the_predecessor() {
        let check = r#"
const all=[2,1,2,3],other=all.slice(),identity='viewport-list:5|';
function see(items,selected,source=all){
  const compared=viewportEach(5,[selected],items,x=>x,(x,key)=>[{key,on:x===selected}],[''],source);
  viewportRemember(identity);
  viewportRegions.set(identity,{value:{compared}});
  return compared;
}
see(all,1);
const start=see(all,2);
const narrow=see([3],2);
if(!(narrow.hidden instanceof WeakMap))throw Error('weak');
const saved=narrow.hidden.get(all);
if(saved.before||saved.changes||saved.hidden)throw Error('history');
viewportBegin();
const different=see([2,2],2,other);
if(different.hidden||different.children[1]===start.children[2])throw Error('source');
viewportRollback();
viewportEnd();
const wider=see([2,2,3],2);
if(wider.children[1]!==start.children[2])throw Error('duplicate');
const reset=see(all,1);
if(reset.hidden||reset.positions!==start.positions||reset.children[3]!==start.children[3])throw Error('restore');
if(!reset.children[1].on||reset.children[2].on)throw Error('selector');
see([],1);
viewportForget(identity);
if(see(all,1).children[3]===start.children[3])throw Error('retired');
"#;
        let body = compared_rows(true).unwrap();
        assert!(!compared_rows(false).unwrap().contains("hidden"));
        check_edits(
            &body,
            |source| format!("{RUNTIME}{source}{check}"),
            &[
                ("weak", "new WeakMap(", "new Map("),
                (
                    "history",
                    "values:source,selectors",
                    "...current,values:source,selectors",
                ),
                ("source", "hidden?.get(source)", "hidden?.get(all)"),
                ("duplicate", "if(index===undefined&&full)", "if(false)"),
                (
                    "restore",
                    "source===values?full:current",
                    "false?full:current",
                ),
            ],
        );
    }

    /// Elements for a script without a browser. A write to `dataset.k` counts in `keyWrites`.
    const PAGE: &str = r#"
let keyWrites=0;
function el(localName,k,attrs={},children=[],textContent=''){
  const node={localName,children,textContent,attrs,dataset:{
    get k(){return k;},
    set k(v){keyWrites++;k=v;},
  },getAttribute:name=>attrs[name]??null,setAttribute(name,value){attrs[name]=String(value);},get firstElementChild(){return children[0]??null;}};
  children.forEach((child,i)=>child.nextElementSibling=children[i+1]??null);
  return node;
}
"#;

    #[test]
    fn a_row_leaves_an_element_that_another_view_drew() {
        // The document holds the landing page. The first view of its address with a query holds
        // the results, whose header has no name and shows its content to a screen reader.
        let check = r#"
const ground=el('div','n36',{id:'ground','aria-hidden':'true'}),field=el('input','n40');
const picture=el('svg','n41'),near=el('p','n4',{},[],'near');
const page=el('main','n1',{},[ground,near,field,picture]);
const row=(tag,key,attrs={})=>({tag,key,attrs,children:[]});
const coldMatch=false,header=row('div','n9');
adopt(page,[header,row('p','n42'),row('input','n40[["a"]]'),row('svg','svg:n41[["a"]]')]);
const keys=page.children.map(n=>n._k??n.dataset.k).join(' ');
if(keys!=='n36 n4 n40[["a"]] svg:n41[["a"]]')throw Error('took '+keys);
if(ground._row)throw Error('kept the row of another view');
"#;
        let adopt = |source: &str| {
            let compiled = contract::compile(source).unwrap();
            let rows = adopt_rows(&Plan::new(&compiled), false, false);
            format!("{RUNTIME}function adopt(parent,rows){{{rows}node.dataset.k=row.key;}});}}")
        };
        for adopt in [
            COLD.to_owned(),
            adopt("type Window = { width: number }\ncomponent App:\n  resource vp = exactViewport() as shape Window\n  view:\n    column:\n      for item in [\"a\"] key=item:\n        text `${item}${vp.width}`\n"),
            adopt("routes nav:\n  home \"/\"\ncomponent App:\n  view:\n    text \"Hi\"\n"),
        ] {
            check_edits(
                DRAWN_FOR,
                |drawn_for| format!("{PAGE}{drawn_for}{adopt}{check}"),
                &[
                    ("took ", "if(site!==own)return false;", ""),
                    ("took ", "(?:svg:)?", ""),
                ],
            );
        }
    }

    /// A person can type in a row, and then open another page of the site. The row keeps its
    /// element, also when the script of that page writes the key of the row in the other form.
    #[test]
    fn a_row_keeps_the_element_that_another_page_of_its_site_gave_it() {
        let check = r#"
const forms=[
  ['n4r0:"a":0','n4[[0,"\\"a\\":0"]]'],
  ['n4r7:"x":0','n4[[0,"\\"a\\":0"],[7,"\\"x\\":0"]]'],
  ['n4r0:"b":0:"a":0','n4[[0,"\\"b\\":0"],[1,"\\"a\\":0"]]'],
  ['n4r0:2:0:u4','n4[[0,"1:0"],["u",4],[0,"2:0"],["u",4]]'],
  ['svg:n4r0:"a":0','svg:n4[[0,"\\"a\\":0"]]'],
];
const takes=(drawn,key)=>drawnFor(el('div',drawn),{key});
for(const [short,full] of forms)
  if(!takes(short,full)||!takes(full,short)||!takes(full,full)||!takes(short.replace(/r.*/,''),full)||!takes(short,full.replace(/\[.*/,'')))throw Error('left '+full);
const [[short,full]]=forms;
for(const key of ['n4r0:"b":0','n4[[0,"\\"b\\":0"]]','n5r0:"a":0','n5[[0,"\\"a\\":0"]]'])
  if(takes(short,key)||takes(full,key))throw Error('took '+key);
for(const [drawn,...steps] of [['1:0',[0,'11:0']],['11:0',[0,'1:0']],['1:1',[0,'1:10']],['1:0',[0,'"b:1:0":0']],['1:0',[7,'1:0']],
  ['1:0',[0,'2:1'],[7,'0:0']],['1:0',[0,'1:0'],[1,'3:0']]]){
  const short='n4r0:'+drawn,full='n4'+JSON.stringify(steps);
  if(takes(short,full)||takes(full,short))throw Error('took '+drawn+' for '+full);
}
if(drawnFor(el('div'),{key:'n4'}))throw Error('took an element without a key');
"#;
        check_edits(
            DRAWN_FOR,
            |drawn_for| format!("{PAGE}{drawn_for}{check}"),
            &[
                ("SyntaxError", "!a||!b||", ""),
                ("SyntaxError", "if(a[0]==='[')[a,b]=[b,a];", ""),
                ("left ", "lastIndexOf", "indexOf"),
                ("left ", "typeof id==='string'?id+step:step", "step"),
                ("took ", "from>=0&&", ""),
                ("took ", "===path", ".startsWith(path)"),
                ("took ", "if(a[0]===b[0])return false;", "return true;"),
                ("took ", "if(site!==own)return false;", ""),
            ],
        );
    }

    /// The first patch passes over an element that holds its row. So adoption gives the row only to
    /// an element that needs no patch, and it leaves the element as the document has it.
    #[test]
    fn a_row_takes_its_element_as_it_was_drawn() {
        let page = r#"
const icon=el('svg','n3',{class:'e1'},[el('path','n4',{d:'M0 0'})]);
const name=el('span','n5',{},[],'Ada'),sized=el('div','n6',{class:'e2'}),late=el('p','n7',{},[],'Old');
const link=el('a','n8',{href:'/a'}),field=el('input','n9',{value:'x'}),key=el('button','n10',{});
const card=el('div','n2',{class:'e0'},[icon,name]),other=el('div','n11',{},[late]);
const more=[12,13,14,15].map(n=>el('button','n'+n,{}));
const list=el('div','n16',{},[]),page=el('main','n1',{},[card,sized,other,link,field,key,...more,list]);
const row=(tag,key,attrs,children=[],more)=>({tag,key,attrs,children,...more});
const text=(tag,key,text)=>({tag,key,attrs:{},text}),group=(...children)=>({group:true,key:'viewport-list:1',children});
const rows=[row('main','n1',{},[
  row('div','n2[["a"]]',{class:'e0',hidden:null},[row('svg','svg:n3[["a"]]',{class:'e1'},[row('path','n4[["a"]]',{d:'M0 0'})]),text('span','n5[["a"]]','Ada')]),
  row('div','n6',{style:'width:1px;'}),
  row('div','n11',{},[text('p','n7','New')]),
  group(row('a','n8',{href:'/a','data-exact-local':null})),
  row('input','n9',{value:'x'}),
  ...[10,12,13,14,15].map(n=>row('button','n'+n,{},[],{press(){}})),
  row('div','n16',{},[group(text('p','n17','Late'))]),
])];
const root={get firstElementChild(){return page;}};
const all=[card,icon,icon.children[0],name,sized,other,late,link,field,key,page,list];
const taken=()=>all.map(n=>+!!n._row).join('');
const again=()=>{owing.clear();for(const node of all)node._row=undefined;};
const patched=[],r={contains:node=>node!==field};
function patch(parent,rows){
  if(parent._slots.get(rows[0].key)!==parent.firstChild)throw Error('another element');
  patched.push(rows[0].key);
}
"#;
        let check = |cold: &str| {
            format!(
                r#"{PAGE}{DRAWN_FOR}let coldMatch=false,clock=0;const performance={{now:()=>clock+=10}};{}{cold}{page}
adopt(root,rows);
if(keyWrites)throw Error('wrote a key');
if(icon._k!=='svg:n3[["a"]]')throw Error('lost a key');
if('style' in sized.attrs)throw Error('changed what a person sees');
if(taken()!=='111101010010')throw Error('took '+taken());
coldMatch=true;again();
if(runSlice(()=>{{adopt(root,rows);return true;}})!==true||sized.attrs.style!=='width:1px;')throw Error('left a style');
if(taken()!=='111111010010')throw Error('styled '+taken());
again();
let slices=1,sites=noted;
while(!runSlice(()=>{{adopt(root,rows);return true;}},15))if(++slices>9)throw Error('never ends');
if(slices<3)throw Error('one slice');
if(taken()!=='111111010010')throw Error('sliced '+taken());
if(noted!==sites)throw Error('noted an element again');
sized._row=undefined;owing.set(sized,rows[0].children[1]);key._row={{key:'n10'}};
patchOwing();patchOwing();
if(patched.join()!=='n7,n12,n13,n14,n15,n16,n6')throw Error('patched '+patched);
"#,
                crate::start_slices::RUN
            )
        };
        let cold = crate::control_emission::parts(
            COLD,
            &[
                ("adopt-site", "noted++;"),
                ("slice", crate::start_slices::STOP),
                ("taken", crate::start_slices::PART),
            ],
        )
        .unwrap();
        check_edits(
            &format!("let noted=0;{cold}"),
            check,
            &[
                (
                    "wrote a key",
                    "node._k=row.key;",
                    "node._k=node.dataset.k=row.key;",
                ),
                (
                    "took ",
                    "if(!passive.has(name)&&row[name]!=null)return false;",
                    "",
                ),
                ("took ", "input|", ""),
                (
                    "took ",
                    "same=visit(row.children)&&same;",
                    "visit(row.children);",
                ),
                (
                    "took ",
                    "same=visit(row.children)&&same;",
                    "visit(row.children);same=false;",
                ),
                ("took ", "node.textContent===String(row.text)", "true"),
                ("took ", "value===null?drawn===null:", ""),
                ("changed what a person sees", "||!coldMatch", ""),
                ("never ends", "||owing.get(node)===row", ""),
                ("never ends", "node._row===row||", ""),
                ("patched ", "!node._row&&", ""),
                ("patched ", "&&r.contains(node)", ""),
                ("patched ", "owing.clear();\n}", "}"),
                ("noted an element again", "if(node._k===undefined)", ""),
            ],
        );
    }

    #[test]
    fn seeded_publication_hooks_require_every_anchor() {
        let compiled = contained_plan();
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        let source = crate::mutation::plan_transaction(&plan);
        for anchor in ["const saved=snapshot();", "}schedule();return verdict;"] {
            check_anchor(&source, anchor, |s| {
                crate::resource::sources::wire(&plan, s, &Default::default(), false, false)
            });
        }
        let bindings = crate::bindings::runtime(false).unwrap();
        check_anchor(&bindings, "function cacheRefuse(){", |s| rollback(&s));
    }
}
