//! Single-pass settled cold activation (`coldPatch`) and in-place single-loop fresh
//! specialization for `patch()`.
//!
//! Keeps one `document.createElement(row.tag)` site and every existing `control.rs` / `nodes.rs`
//! hook intact while skipping empty-parent `Map` allocations, `Object.entries()` array allocations,
//! and fresh `getAttribute` / `firstChild` / `textContent` reads, and preserving `node.dataset.k`.
use crate::active::events;

/// Wire single-pass settled cold activation (`coldPatch`), lazy `_door` allocation,
/// dead-before-place keyed reconciliation, and in-place single-loop fresh specialization
/// into `patch()`.
pub(crate) fn wire_cold_patch(
    dom: String,
    has_head: bool,
    routed_rows: bool,
    mount: &str,
    placement: &str,
    remove: &str,
    after_patch: &str,
) -> Result<String, String> {
    let head_filter = if has_head {
        "const live=[];for(const row of rows)if(row.attrs?.['data-head']!==undefined)(coldHeads??=[]).push([live.length,row]);else live.push(row);"
    } else {
        "const live=rows;"
    };
    // Use `createElement('template')` for head markers so `nodes.rs`'s single-site
    // `document.createElement(row.tag)` SVG rewrite targets exclusively the main row creator.
    let head_append = if has_head {
        "if(coldHeads){const anchors=coldHeads.map(([i])=>coldKids[i]||null);for(let i=0;i<coldHeads.length;i++){const row=coldHeads[i][1],node=document.createElement('template');node._k=row.key;node.dataset.k=row.key;for(const name in row.attrs)node.setAttribute(name,row.attrs[name]);node._row=row;parent.insertBefore(node,anchors[i]);}}"
    } else {
        ""
    };
    let remove_body = remove
        .strip_prefix("for(const node of old.values())")
        .map(|s| s.trim_start_matches('{').trim_end_matches('}'))
        .unwrap_or("node.remove();");
    let dead_before_place = format!(
        "if(old.size){{if(rows.length===1){{const rk=rows[0].key;for(const [k,node]of old)if(k!==rk){{old.delete(k);{remove_body}}}}}else{{const keep=new Set();for(const row of rows)keep.add(row.key);for(const [k,node]of old)if(!keep.has(k)){{old.delete(k);{remove_body}}}}}}}cursor=parent.firstElementChild;"
    );
    // The cold preamble replaces the cursor declaration. Keep the focused
    // element local to this patch so placement can still skip its subtree.
    let mut out = if dom.contains(crate::viewport_list::STABLE_CURSOR) {
        events::replace_once(
            &dom,
            crate::viewport_list::STABLE_CURSOR,
            "let cursor=parent.firstElementChild;let focus;",
        )?
    } else {
        dom
    };

    // 1. Add `coldPatch` flag, fast positional cold-adoption preamble, and empty-parent check
    // (skipping `new Map()` and `new Set()` whenever `!coldKids && !parent.firstElementChild`).
    let graph_preamble = "function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);let cursor=parent.firstElementChild;";
    let plain_preamble = "function patch(parent,rows){const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));let cursor=parent.firstElementChild;";
    let is_graph = out.contains(graph_preamble);
    if is_graph {
        let preamble_to = format!(
            "let coldPatch=false;function patch(parent,rows){{if(parent._rows===rows)return;parent._rows=rows;let coldKids=null,coldHeads=null,coldIdx=0;if(coldPatch){{const k=parent===r?Array.from(parent.children).filter(n=>n.localName!=='script'):parent.children;{head_filter}if(k.length===live.length){{coldKids=k;rows=live;}}}}let old,cursor,empty=false;if(!coldKids){{empty=!parent.firstElementChild;if(!empty){{old=new Map();for(const n of parent.children){{const k=n._k??n.dataset.k;old.set(old.has(k)?Symbol():k,n);}}{dead_before_place}}}}}"
        );
        out = events::replace_once(&out, graph_preamble, &preamble_to)?;
    } else {
        let preamble_to = format!(
            "let coldPatch=false;function patch(parent,rows){{let coldKids=null,coldHeads=null,coldIdx=0;if(coldPatch){{const k=parent===r?Array.from(parent.children).filter(n=>n.localName!=='script'):parent.children;{head_filter}if(k.length===live.length){{coldKids=k;rows=live;}}}}let old,cursor,empty=false;if(!coldKids){{empty=!parent.firstElementChild;if(!empty){{old=new Map(Array.from(parent.children,n=>[n._k??n.dataset.k,n]));{dead_before_place}}}}}"
        );
        out = events::replace_once(&out, plain_preamble, &preamble_to)?;
    }

    // 2. Single row loop: positional cold path vs empty-parent / keyed live path, keeping ONE
    // `document.createElement(row.tag)` site and writing both `node._k` and `node.dataset.k`.
    let loop_head_from = if is_graph {
        format!(
            "for(const row of rows){{let node=old.get(row.key);const fresh=!node;old.delete(row.key);if(node&&node._row===row){{{placement}continue;}}if(!node){{node=document.createElement(row.tag);node.dataset.k=row.key;}}if(!node._door){{"
        )
    } else {
        "for(const row of rows){let node=old.get(row.key);const fresh=!node;old.delete(row.key);if(!node){node=document.createElement(row.tag);node.dataset.k=row.key;}if(!node._door){".to_owned()
    };
    let identity_check = if is_graph {
        format!("if(node&&node._row===row){{{placement}continue;}}")
    } else {
        String::new()
    };
    // A retained scroller can have no input handlers. Mount it on adoption or
    // creation and record its enclosing frame before skipping passive rows.
    let frame = if mount.is_empty() {
        ""
    } else {
        "&&row.scrollFrame===undefined"
    };
    // Cold markup carries the static key. Focus and scroll paths also need
    // the repetition keys and the frame that owns the visit.
    let route_keys = if routed_rows {
        "if(row.key.includes('['))node.dataset.k=row.key;\
         if(row.attrs?.['data-route-frame']!==undefined)node.setAttribute('data-route-frame',row.attrs['data-route-frame']);"
    } else {
        ""
    };
    let loop_head_to = format!(
        "for(const row of rows){{let node,fresh;if(coldKids){{node=coldKids[coldIdx++];fresh=false;node._k=row.key;{route_keys}{mount}if(row.keep){{node._row=row;continue;}}if(row.text===undefined)patch(node,row.children);if(!row.press&&!row.events&&!row.event&&!row.control{frame}){{node._row=row;continue;}}}}else{{if(empty){{node=null;fresh=true;}}else{{node=old.get(row.key);fresh=!node;old.delete(row.key);if(row.keep&&node){{{placement}continue;}}{identity_check}}}if(!node){{node=document.createElement(row.tag);node._k=row.key;node.dataset.k=row.key;{mount}}}}}if((row.press||row.events||row.event||row.control)&&!node._door){{"
    );
    out = events::replace_once(&out, &format!("{loop_head_from}{mount}"), &loop_head_to)?;

    // 3. Guard attr/text/children diffing with `if(!coldKids){...}`, replace `Object.entries`
    // with zero-alloc `for..in`, skip `getAttribute` on fresh nodes, and skip `firstChild` /
    // `textContent` reads on fresh text nodes.
    let attrs_anchor = "for(const [name,value]of Object.entries(row.attrs)){";
    let children_end = "else patch(node,row.children);";
    let attrs_pos = out
        .find(attrs_anchor)
        .ok_or("coldPatch: missing attrs loop")?;
    let children_pos = out[attrs_pos..]
        .find(children_end)
        .map(|off| attrs_pos + off + children_end.len())
        .ok_or("coldPatch: missing children patch")?;
    out.insert(children_pos, '}');
    out.insert_str(attrs_pos, "if(!coldKids){");
    out = events::replace_once(
        &out,
        attrs_anchor,
        "for(const name in row.attrs){const value=row.attrs[name];",
    )?;
    out = events::replace_once(
        &out,
        "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
        "if(fresh||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
    )?;
    // Specialize fresh text node write when `bindings::dom` installed `node._text` fast path.
    let text_graph = "if(row.text!==undefined){const value=String(row.text);node._text??=node.firstChild;if(node._text){if(node._text.data!==value)node._text.data=value;}else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}}";
    if out.contains(text_graph) {
        out = events::replace_once(
            &out,
            text_graph,
            "if(row.text!==undefined){const value=String(row.text);if(fresh){node.textContent=value;node._text=node.firstChild;}else{node._text??=node.firstChild;if(node._text){if(node._text.data!==value)node._text.data=value;}else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}}}",
        )?;
    }

    // 4. Pass `coldPatch` as the `adopting` flag to admitted `controlRow(node,row,fresh)`.
    out = out.replace(
        "if(row.control)controlRow(node,row,fresh);",
        "if(row.control)controlRow(node,row,fresh,coldPatch);",
    );

    // 5. On `empty`, append directly (`parent.appendChild(node)`) instead of `insertBefore` /
    // cursor tracking; skip `old.values()` removal when `empty` is true.
    let tail_end = format!("}}{remove}{after_patch}}}");
    let end_pos = out
        .rfind(&tail_end)
        .ok_or("coldPatch: missing patch tail end")?;
    let place_pos = out[..end_pos]
        .rfind(placement)
        .ok_or("coldPatch: missing patch placement")?;
    let after_place = &out[place_pos + placement.len()..end_pos];
    let guard_remove = if remove.is_empty() {
        String::new()
    } else {
        format!("if(!empty){{{remove}}}")
    };
    let replacement = format!(
        "if(!coldKids){{if(empty)parent.appendChild(node);else{{{placement}}}{after_place}}}}}if(coldKids){{{head_append}}}else{{{guard_remove}{after_patch}}}}}"
    );
    out.replace_range(place_pos..end_pos + tail_end.len(), &replacement);

    Ok(out)
}

/// Optimize release `patch()` loops that do not use `wire_cold_patch`:
/// - Lazy `_door` closure allocation (only on rows carrying handlers or controls).
/// - Zero-allocation `for..in` attribute iteration in place of `Object.entries(row.attrs)`.
/// - When `cold_adopt` is enabled (viewport-list platform apps without platform initializers),
///   wires single-pass positional cold adoption (`coldAdopt`) before `platformFirst()`:
///   matches SSR DOM elements positionally without `Map` allocations, `viewportRange` comment
///   insertions, or attribute/text diffing, attaches interactive hooks, and stamps `node._row`
///   so `platformFirst()`'s subsequent `patch(r, view())` skips every unchanged subtree in O(1)
///   while still patching any nodes that genuinely changed due to browser platform facts
///   (`exactViewport()`, `exactTime()`, `exactPage()`).
///
/// Returns `(patched_dom, cold_adopt_wired)`.
pub(crate) fn wire_fast_patch(
    mut dom: String,
    cold_adopt: bool,
    has_head: bool,
    routed_rows: bool,
    mount: &str,
    placement: &str,
) -> (String, bool) {
    // 1. Lazy `_door` closure allocation and zero-alloc `for..in` over `row.attrs`.
    if dom.matches("if(!node._door){").count() == 1 {
        dom = dom.replacen(
            "if(!node._door){",
            "if((row.press||row.events||row.event||row.control)&&!node._door){",
            1,
        );
    }
    if dom
        .matches("for(const [name,value]of Object.entries(row.attrs)){")
        .count()
        == 1
    {
        dom = dom.replacen(
            "for(const [name,value]of Object.entries(row.attrs)){",
            "for(const name in row.attrs){const value=row.attrs[name];",
            1,
        );
    }
    if !cold_adopt {
        return (dom, false);
    }
    // 2. Single-pass positional cold adoption (`coldAdopt`) on viewport-list `patch()`.
    let preamble_from = "function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;const old=viewportOld(parent),next=new Map();parent._slots=next;";
    let loop_from = "let cursor=viewportCursor(parent,parent.firstChild);for(const row of rows){";
    let attrs_from = "for(const name in row.attrs){const value=row.attrs[name];";
    let children_end = "else patch(node,row.children);";
    let node_decl = "let node=old.get(row.key);";
    let fresh_decl = "const fresh=!node;";
    let next_set_after_create = "}next.set(row.key,node);";
    let old_values = "for(const node of old.values())";
    let vp_placement = placement.replace(
        "cursor=cursor.nextElementSibling",
        "cursor=viewportCursor(parent,cursor.nextSibling)",
    );
    if dom.matches(preamble_from).count() != 1
        || dom.matches(loop_from).count() != 1
        || dom.matches(attrs_from).count() != 1
        || dom.matches(children_end).count() != 1
        || dom.matches(node_decl).count() != 1
        || dom.matches(fresh_decl).count() != 1
        || dom.matches(old_values).count() != 1
        || !mount.is_empty()
    {
        return (dom, false);
    }
    let Some(loop_pos) = dom.find(loop_from) else {
        return (dom, false);
    };
    let Some(next_set_off) = dom[loop_pos..].find(next_set_after_create) else {
        return (dom, false);
    };
    let next_set_end = loop_pos + next_set_off + next_set_after_create.len();
    let Some(attrs_pos) = dom[next_set_end..].find(attrs_from).map(|o| next_set_end + o) else {
        return (dom, false);
    };
    let Some(children_pos) = dom[attrs_pos..]
        .find(children_end)
        .map(|o| attrs_pos + o + children_end.len())
    else {
        return (dom, false);
    };
    let Some(old_vals_pos) = dom.rfind(old_values) else {
        return (dom, false);
    };
    let Some(place_pos) = dom[children_pos..old_vals_pos]
        .rfind(&vp_placement)
        .map(|o| children_pos + o)
    else {
        return (dom, false);
    };
    let Some(loop_close_pos) = dom[place_pos..old_vals_pos].rfind('}') else {
        return (dom, false);
    };
    let loop_close_abs = place_pos + loop_close_pos;

    let head_filter = if has_head {
        "const flat=[];for(const item of viewportFlatten(rows))if(item.attrs?.['data-head']!==undefined)(coldHeads??=[]).push([flat.length,item]);else flat.push(item);"
    } else {
        "const flat=viewportFlatten(rows);"
    };
    // Insert `<template data-head ...>` markers during positional cold adoption so `documentHead()`
    // sees the route's head metadata even when `platformFirst()` skips unchanged parent subtrees.
    let head_append = if has_head {
        "if(coldHeads){const anchors=coldHeads.map(([i])=>coldKids[i]||null);for(let i=0;i<coldHeads.length;i++){const row=coldHeads[i][1],node=document.createElement('template');node.dataset.k=row.key;for(const name in row.attrs)node.setAttribute(name,row.attrs[name]);node._row=row;parent.insertBefore(node,anchors[i]);}}"
    } else {
        ""
    };
    let route_keys = if routed_rows {
        "if(row.key.includes('['))node.dataset.k=row.key;\
         if(row.attrs?.['data-route-frame']!==undefined)node.setAttribute('data-route-frame',row.attrs['data-route-frame']);"
    } else {
        "if(row.key.includes('['))node.dataset.k=row.key;"
    };

    // Apply edits from back to front so byte indices remain valid.
    // a) End of patch: return match status when coldKids, else run old.values() removal.
    let old_vals_end = {
        let bytes = dom.as_bytes();
        let start = old_vals_pos + old_values.len();
        if bytes.get(start) == Some(&b'{') {
            let mut depth = 0i32;
            let mut i = start;
            let mut end = None;
            while i < bytes.len() {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(i + 1);
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let Some(end) = end else {
                return (dom, false);
            };
            end
        } else {
            let Some(semi) = dom[start..].find(';') else {
                return (dom, false);
            };
            start + semi + 1
        }
    };
    let old_vals_block = dom[old_vals_pos..old_vals_end].to_owned();
    dom.replace_range(
        old_vals_pos..old_vals_end,
        &format!("if(coldKids){{{head_append}return coldOk;}}else{{{old_vals_block}}}"),
    );

    // b) Guard placement with `if(!coldKids){...}` (keeping trailing fresh-only hooks untouched).
    let after_place = dom[place_pos + vp_placement.len()..loop_close_abs].to_owned();
    dom.replace_range(
        place_pos..loop_close_abs,
        &format!("if(!coldKids){{{vp_placement}}}{after_place}"),
    );

    // c) Guard attrs + text/children diff with `if(!coldKids){...}`.
    dom.insert(children_pos, '}');
    dom.insert_str(attrs_pos, "if(!coldKids){");

    // d) Wrap normal row lookup/creation in `else{...}` after `if(coldKids){...}`.
    let lookup_body = dom[loop_pos + loop_from.len()..next_set_end]
        .replacen(node_decl, "node=old.get(row.key);", 1)
        .replacen(fresh_decl, "fresh=!node;", 1);
    let cold_row = format!(
        "cursor=viewportCursor(parent,parent.firstChild);}}for(const row of rows){{let node,fresh;if(coldKids){{node=coldKids[coldIdx++];fresh=false;{route_keys}const ok=row.text===undefined?patch(node,row.children)!==false:true;if(!ok){{coldOk=false;continue;}}if(!row.press&&!row.events&&!row.event&&!row.control&&!row.focus&&row.inert===undefined){{node._row=row;continue;}}}}else{{{lookup_body}}}"
    );
    dom.replace_range(loop_pos..next_set_end, &cold_row);

    // e) Pass `coldAdopt` as `adopting` to non-ordinary controlRow, and deduplicate
    // `controlEarly` entries in case an ordinary controlled input adopted in coldAdopt
    // also updates during platformFirst().
    dom = dom.replace(
        "if(row.control)controlRow(node,row,fresh);",
        "if(row.control)controlRow(node,row,fresh,coldAdopt);",
    );
    if dom
        .matches("controlEarly.push([node,value,node._bounds]);")
        .count()
        == 1
    {
        dom = dom.replacen(
            "controlEarly.push([node,value,node._bounds]);",
            "{const _ce=controlEarly.find(x=>x[0]===node);if(_ce){_ce[1]=value;_ce[2]||=node._bounds;}else controlEarly.push([node,value,node._bounds]);}",
            1,
        );
    }

    // f) Replace preamble with coldAdopt positional detection + fallback to adopt().
    let preamble_to = format!(
        "let coldAdopt=false;function patch(parent,rows){{if(!coldAdopt&&parent._rows===rows)return;if(!coldAdopt)parent._rows=rows;let coldKids=null,coldHeads=null,coldIdx=0,coldOk=true,old,next,cursor;if(coldAdopt){{const k=parent===r?Array.from(parent.children).filter(n=>n.dataset?.k!==undefined):parent.children;{head_filter}if(k.length===flat.length&&flat.every((row,i)=>k[i].localName===row.tag)){{coldKids=k;rows=flat;if(!flat.length){{{head_append}return true;}}}}else{{adopt(parent,rows);return false;}}}}if(!coldKids){{old=viewportOld(parent);next=new Map();parent._slots=next;"
    );
    dom = dom.replacen(preamble_from, &preamble_to, 1);

    (dom, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_tx_in_place_fresh_patch_preserves_hooks_and_dataset_k() {
        let pad: String = (0..45).map(|i| format!("      text \"P{i}\"\n")).collect();
        let src = format!(
            concat!(
                "type Row = {{\n",
                "  id: string,\n",
                "  label: string,\n",
                "  locked: bool,\n}}\n\n",
                "component App\n",
                "  state q: string = \"\"\n",
                "  state rows: Row[] = [Row(id=\"r1\", label=\"One\", locked=false)]\n",
                "  action setQ(v: string)\n",
                "    q = v\n",
                "  action addRow\n",
                "    rows = rows.concat([Row(id=\"r2\", label=\"Two\", locked=true)])\n",
                "  view\n",
                "    column\n",
                "{pad}",
                "      input type=\"text\" value=q input=setQ aria-label=\"Query\"\n",
                "      button press=addRow\n",
                "        text \"Add\"\n",
                "      for r in rows key=r.id\n",
                "        row\n",
                "          svg viewBox=\"0 0 10 10\" width=10 height=10\n",
                "            circle cx=5 cy=5 r=4\n",
                "          button press=addRow disabled=r.locked\n",
                "            text r.label\n",
            ),
            pad = pad,
        );
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Patch","app":{"id":"test.patch","name":"Patch"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app.contract"), &src).unwrap();
        let built = crate::build(&crate::Build {
            app: dir.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(
            html.contains("empty=!parent.firstElementChild;"),
            "fresh mount specialization must detect empty parent"
        );
        assert!(
            html.contains("for(const name in row.attrs){const value=row.attrs[name];"),
            "attribute loop must use zero-allocation `for..in` instead of `Object.entries`"
        );
        assert!(
            !html.contains("Object.entries(row.attrs)"),
            "Object.entries(row.attrs) must not remain in specialized patch()"
        );
        assert!(
            html.contains("node.dataset.k=row.key"),
            "node.dataset.k assignment must be preserved on every created element"
        );
        assert!(
            html.contains("document.createElementNS(row.ns,row.tag)"),
            "single-loop patch() must preserve SVG namespace hook"
        );
        assert!(
            html.contains("if(value===null)node.removeAttribute(name);else if(fresh||node.getAttribute(name)!==String(value))node.setAttribute(name,value);"),
            "boolean presence-attribute hook must handle null on fresh and update paths"
        );
        // Seeded refusal: corrupting the patch() anchor causes wire_cold_patch to return Err.
        let invalid = "function patch(parent,rows){}".to_owned();
        assert!(
            wire_cold_patch(invalid, false, false, "", "", "", "").is_err(),
            "wire_cold_patch must fail closed on missing patch() anchor"
        );
    }

    #[test]
    fn fast_cold_adopt_wires_platform_viewport_list_apps_without_painted_wall_time() {
        let src = concat!(
            "type Device = { width: number, pointer: string }\n",
            "component App:\n",
            "  resource device = exactViewport() as shape Device\n",
            "  state items: string[] = [\"alpha\", \"beta\"]\n",
            "  state note: string = \"\"\n",
            "  action pick:\n",
            "    if device.width < 640:\n",
            "      note = \"phone\"\n",
            "    else:\n",
            "      note = \"desktop\"\n",
            "  view:\n",
            "    column:\n",
            "      button \"Pick\" press=pick\n",
            "      text note\n",
            "      for item in items key=item:\n",
            "        text item\n",
        );
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Adopt","app":{"id":"test.adopt","name":"Adopt"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app.contract"), src).unwrap();
        let built = crate::build(&crate::Build {
            app: dir.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(
            html.contains("let coldAdopt=false;"),
            "release platform viewport-list app must wire single-pass coldAdopt"
        );
        assert!(
            html.contains("if(!location.search&&!location.hash){const _cv=view();coldAdopt=true;try{patch(r,_cv);}finally{coldAdopt=false;}}else adopt(r,view());platformFirst();"),
            "boot must run positional coldAdopt before platformFirst() so platform deltas still patch"
        );
        assert!(
            !html.contains("Object.entries(row.attrs)"),
            "fast patch must eliminate Object.entries(row.attrs)"
        );
        assert!(
            html.contains("if((row.press||row.events||row.event||row.control)&&!node._door){"),
            "fast patch must allocate _door lazily"
        );
        assert_eq!(
            html.matches("platformFirst();").count(),
            1,
            "platformFirst() must remain a single anchor"
        );
    }

    #[test]
    fn fast_cold_adopt_preserves_head_markers_for_document_head() {
        let src = concat!(
            "type Device = { width: number, pointer: string }\n",
            "component App:\n",
            "  resource device = exactViewport() as shape Device\n",
            "  state items: string[] = [\"alpha\", \"beta\"]\n",
            "  state note: string = \"\"\n",
            "  action pick:\n",
            "    note = device.width < 640 ? \"phone\" : \"desktop\"\n",
            "  view:\n",
            "    column:\n",
            "      head title=\"Guides\" description=\"Read the guides\"\n",
            "      button \"Pick\" press=pick\n",
            "      text note\n",
            "      for item in items key=item:\n",
            "        text item\n",
        );
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"HeadAdopt","app":{"id":"test.headadopt","name":"HeadAdopt"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app.contract"), src).unwrap();
        let built = crate::build(&crate::Build {
            app: dir.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(
            html.contains("coldHeads") && html.contains("document.createElement('template')"),
            "coldAdopt must insert <template data-head> markers so documentHead() keeps SSR title and meta"
        );
    }
}
