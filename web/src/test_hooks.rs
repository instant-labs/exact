//! Browser access to a development publication's held root values and app calls.
use crate::{app_data::esm::encode_arg, control_emission::pick, plan::Plan, resource::quote};
use std::borrow::Cow;

pub(crate) fn source_call<'a>(plan: &Plan, name: &str, args: &str, call: &'a str) -> Cow<'a, str> {
    if plan.facts.test_hooks {
        format!("$testCall({name},{args},()=>{call})").into()
    } else {
        call.into()
    }
}

pub(crate) fn runtime(plan: &Plan, reached: &[u32], root_only: bool) -> Result<String, String> {
    let mut values = Vec::new();
    let mut expose = |name, ty, expr: String| -> Result<(), String> {
        let key = quote(plan.str(name));
        let value = encode_arg(plan, ty, "v", 0)?;
        let getter = if value == "v" {
            expr
        } else {
            format!("(v=>v==null?v:{value})({expr})")
        };
        values.push(format!("[{key}]:()=>{getter}"));
        Ok(())
    };
    for (i, id) in reached.iter().enumerate() {
        let s = &plan.slots[*id as usize];
        if s.owner.is_none() {
            expose(s.name, s.ty, format!("s{i}"))?;
        }
    }
    // A derive that nothing on the page reads now is worked out for the read alone (`$testValue`).
    let derives = plan.facts.derive_functions.borrow();
    for (id, d) in plan.derives.iter().enumerate() {
        if d.owner.is_none() && !d.unsettled && derives.contains_key(&(id as u32)) {
            let call = if root_only { "" } else { "''" };
            expose(d.name, d.ty, format!("$testValue(()=>d{id}({call}))"))?;
        }
    }
    for (i, r) in plan.resources.iter().enumerate() {
        expose(r.name, r.ty, format!("resources[{i}]?.value"))?;
    }
    let scoped = crate::bindings::scoped(plan);
    Ok(include_str!("test-hooks.js")
        .replace("/*values*/", &values.join(","))
        .replace(
            "/*scope.open*/",
            pick(scoped, "const seen=routeSeen;routeSeen=scopeNew();"),
        )
        .replace("/*scope.close*/", pick(scoped, "routeSeen=seen;")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_test_read_works_out_a_derive_that_the_page_dropped() {
        const APP: &str = "component App\n  state count = 0\n  derive caption = count == 0 ? \"before\" : \"after\"\n  view\n    text caption\n";
        let plan = contract::compile(APP).unwrap();
        let mut plan = crate::plan::Plan::new(&plan);
        plan.facts.test_hooks = true;
        plan.facts
            .derive_functions
            .borrow_mut()
            .insert(0, "function d0(k){}".into());
        let hooks = super::runtime(&plan, &[], false).unwrap();
        assert!(hooks.contains("[\"caption\"]:()=>$testValue(()=>d0(''))"));
        let out = crate::tests::bun::run(&format!(
            r#"const deriveCache=new Map([['1|','held']]);const d0=()=>{{deriveCache.delete('1|');deriveCache.set('0|','new');return deriveCache.get('0|');}};
{hooks}
if(__exactTest.read('caption')!=='new')throw Error('not worked out');
if([...deriveCache].join()!=='1|,held')throw Error('the page caches changed');
if($testValue(()=>{{throw Error('refused')}})!==undefined)throw Error('a refusal is no value');"#
        ));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
