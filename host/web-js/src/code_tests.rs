//! Tests for `code.rs` and `fns.rs`: shared `CallFn` translation, ternary
//! recognition, budget sharing, trap guards, and Bun-vs-runner execution parity
//! (LLP 1005 §§1, 4; expo/exact#1110).

use super::{function, Scope, TernaryScan, Uses};
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{Opcode, Stdlib, TypeKind, Value};
use exact_runner::vm::{eval, instructions, intern, Env, Trap};

fn bun_command() -> std::process::Command {
    let mut cmd =
        std::process::Command::new(std::env::var_os("BUN").unwrap_or_else(|| "bun".into()));
    // Disable Bun's runtime transpiler cache so `exact-test:` plugin rewrites never
    // poison cached bytecode read by subsequent `bun test` runs.
    cmd.env("BUN_RUNTIME_TRANSPILER_CACHE_PATH", "0");
    cmd
}

#[test]
fn translator_and_ternary_scan_share_call_fn_helpers() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let mut leaf = Asm::new();
    leaf.number(1.0);
    let f0 = b.fn_row(0, true, &leaf.finish());

    let mut direct = Asm::new();
    direct.call_fn(f0, 0).call_fn(f0, 0).simple(Opcode::Add);
    let direct_code = b.code(direct);
    b.derive("direct", num, direct_code);

    let mut branch_call = Asm::new();
    let else_lbl = branch_call.label();
    let end_lbl = branch_call.label();
    branch_call
        .bool(true)
        .jump_if_false(else_lbl)
        .call_fn(f0, 0)
        .jump(end_lbl)
        .place(else_lbl)
        .number(2.0)
        .place(end_lbl);
    let branch_call_code = b.code(branch_call);
    b.derive("branch_call", num, branch_call_code);

    let mut branch_pure = Asm::new();
    let else_lbl = branch_pure.label();
    let end_lbl = branch_pure.label();
    branch_pure
        .bool(true)
        .jump_if_false(else_lbl)
        .number(1.0)
        .jump(end_lbl)
        .place(else_lbl)
        .number(2.0)
        .place(end_lbl);
    let branch_pure_code = b.code(branch_pure);
    b.derive("branch_pure", num, branch_pure_code);
    b.node(
        exact_kernel::NodeType::View as u8,
        None,
        None,
        0,
        &[],
        &[],
        None,
    );

    let plan = b.finish().unwrap();

    // `TernaryScan` accepts a pure `CallFn` arm just like a literal arm.
    let call_bytes = plan.shared(branch_call_code);
    let call_ins: Vec<_> = instructions(call_bytes).collect::<Result<_, _>>().unwrap();
    let mut scan_call = TernaryScan::new(&plan, &call_ins, 0, call_ins.len(), call_bytes.len());
    assert!(scan_call.ternary_in(1, call_ins.len()).is_some());

    let pure_bytes = plan.shared(branch_pure_code);
    let pure_ins: Vec<_> = instructions(pure_bytes).collect::<Result<_, _>>().unwrap();
    let mut scan_pure = TernaryScan::new(&plan, &pure_ins, 0, pure_ins.len(), pure_bytes.len());
    assert!(scan_pure.ternary_in(1, pure_ins.len()).is_some());

    // `Translator` emits one shared `$fn_0` definition and calls it at every site.
    let scope = Scope::default();
    let mut uses = Uses::default();
    let direct_js = function(&plan, plan.shared(direct_code), &scope, 0, &mut uses).unwrap();
    assert_eq!(direct_js, "()=>($fn_0()+$fn_0())");

    let branch_js = function(&plan, call_bytes, &scope, 0, &mut uses).unwrap();
    assert_eq!(branch_js, "()=>(!0?$fn_0():2)");
    assert_eq!(uses.fns.len(), 1);
    assert_eq!(uses.fns[&0].js, "()=>1");
    assert!(!uses.fns[&0].needs_budget);

    // Full module emission emits `$fn_0` once, and plans with empty `fns` emit zero `$fn_`.
    let emitted = crate::emit::emit(&plan, false, false).unwrap().js;
    assert_eq!(emitted.matches("const $fn_0=").count(), 1, "{emitted}");
    assert!(emitted.contains("($fn_0()+$fn_0())"), "{emitted}");
    assert!(emitted.contains("(!0?$fn_0():2)"), "{emitted}");

    let plain_plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    let plain_js = crate::emit::emit(&plain_plan, false, false).unwrap().js;
    assert!(!plain_js.contains("$fn_"), "{plain_js}");
}

#[test]
fn cached_trapping_call_fn_wraps_every_caller_with_trap_guard() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let str_ty = b.primitive(TypeKind::String);
    let mut f_asm = Asm::new();
    f_asm.load_local(0).call(Stdlib::EncodeRouteSegment);
    let f0 = b.fn_row(1, true, &f_asm.finish());

    let seg = b.str("..");
    let mut c1 = Asm::new();
    c1.str(seg).bind_local().call_fn(f0, 0).drop_local();
    let code1 = b.code(c1);
    let mut c2 = Asm::new();
    c2.str(seg).bind_local().call_fn(f0, 0).drop_local();
    let code2 = b.code(c2);
    b.derive("first", str_ty, code1);
    b.derive("second", str_ty, code2);
    let plan = b.finish().unwrap();

    let mut uses = Uses::default();
    let s1 = super::evaluation(&Scope::default(), "first".into(), false);
    let s2 = super::evaluation(&Scope::default(), "second".into(), false);
    let js1 = function(&plan, plan.shared(code1), &s1, 0, &mut uses).unwrap();
    let js2 = function(&plan, plan.shared(code2), &s2, 0, &mut uses).unwrap();
    assert!(
        js1.contains("$E("),
        "first caller missing trap guard: {js1}"
    );
    assert!(
        js2.contains("$E("),
        "second caller reusing cached fn missing trap guard: {js2}"
    );
}

#[test]
fn call_fn_depth_past_max_is_refused_even_when_callee_is_cached() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let mut leaf = Asm::new();
    leaf.load_local(0).number(1.0).simple(Opcode::Add);
    let mut prev = b.fn_row(1, true, &leaf.finish());
    // Build a 34-level chain: index 32 has depth 33 (allowed), index 33 has depth 34 (refused).
    let mut depth33 = prev;
    for level in 1..=exact_plan::MAX_FN_DEPTH {
        let mut step = Asm::new();
        step.load_local(0)
            .number(1.0)
            .simple(Opcode::Add)
            .bind_local()
            .call_fn(prev, 1)
            .drop_local();
        prev = b.fn_row(1, true, &step.finish());
        if level + 1 == exact_plan::MAX_FN_DEPTH {
            depth33 = prev;
        }
    }
    let depth34 = prev;

    let mut c33 = Asm::new();
    c33.number(0.0)
        .bind_local()
        .call_fn(depth33, 0)
        .drop_local();
    let code33 = b.code(c33);
    let mut c34 = Asm::new();
    c34.number(0.0)
        .bind_local()
        .call_fn(depth34, 0)
        .drop_local();
    let code34 = b.code(c34);
    let plan = b.plan().clone();

    let scope = Scope::default();
    let mut uses = Uses::default();
    assert!(function(&plan, plan.shared(code33), &scope, 0, &mut uses).is_ok());
    let err = function(&plan, plan.shared(code34), &scope, 0, &mut uses).unwrap_err();
    assert!(err.contains("depth"), "expected depth error, got: {err}");
}

#[test]
fn call_fn_web_js_matches_runner_in_bun_across_nesting_derives_callbacks_and_traps() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let list_num = b.list(num);

    let s0_init = b.constant(&Value::Number(5.0));
    let slot0 = b.slot("s0", num, s0_init);

    // Settled derive d0 = s0 * 3 (= 15).
    let mut d0_asm = Asm::new();
    d0_asm.load_slot(slot0).number(3.0).simple(Opcode::Mul);
    let d0_code = b.code(d0_asm);
    let d0 = b.derive("d0", num, d0_code);

    // Unsettled derive d1 = d0 + 2 (= 17).
    let mut d1_asm = Asm::new();
    d1_asm.load_derive(d0).number(2.0).simple(Opcode::Add);
    let d1_code = b.code(d1_asm);
    let d1 = b.derive("d1", num, d1_code);
    b.set_derive_unsettled(d1, None);

    // f0(a, b): (a > b ? a - b : a + b) + d0
    let mut f0_asm = Asm::new();
    let else_lbl = f0_asm.label();
    let end_lbl = f0_asm.label();
    f0_asm
        .load_local(0)
        .load_local(1)
        .simple(Opcode::Gt)
        .jump_if_false(else_lbl)
        .load_local(0)
        .load_local(1)
        .simple(Opcode::Sub)
        .jump(end_lbl)
        .place(else_lbl)
        .load_local(0)
        .load_local(1)
        .simple(Opcode::Add)
        .place(end_lbl)
        .load_derive(d0)
        .simple(Opcode::Add);
    let f0 = b.fn_row(2, true, &f0_asm.finish());

    // f1(x): x + d1 (reads unsettled derive)
    let mut f1_asm = Asm::new();
    f1_asm.load_local(0).load_derive(d1).simple(Opcode::Add);
    let f1 = b.fn_row(1, true, &f1_asm.finish());

    // f2(xs, bonus): xs.map((item, idx) => f1(item) + idx + bonus)
    let mut f2_asm = Asm::new();
    let map_end = f2_asm.label();
    f2_asm
        .load_local(0)
        .each_item(Opcode::Map, map_end)
        .load_local(2)
        .bind_local()
        .call_fn(f1, 4)
        .drop_local()
        .load_local(3)
        .simple(Opcode::Add)
        .load_local(1)
        .simple(Opcode::Add)
        .place(map_end);
    let f2 = b.fn_row(2, true, &f2_asm.finish());

    // f3(n): range(n) (shared step budget across repeated CallFn calls)
    let mut f3_asm = Asm::new();
    f3_asm.load_local(0).call(Stdlib::Range);
    let f3 = b.fn_row(1, true, &f3_asm.finish());

    // f4(seg): encodeRouteSegment(seg) (traps PathParameter at callee pc 3)
    let mut f4_asm = Asm::new();
    f4_asm.load_local(0).call(Stdlib::EncodeRouteSegment);
    let f4 = b.fn_row(1, true, &f4_asm.finish());

    // f5(dateStr, amount): formatDate(dateStr, 0, "medium", "") + ": " + formatNumber(amount, "currency", "USD", "")
    let med = b.str("medium");
    let empty_loc = b.str("");
    let sep = b.str(": ");
    let cur = b.str("currency");
    let usd = b.str("USD");
    let mut f5_asm = Asm::new();
    f5_asm
        .load_local(0)
        .number(0.0)
        .str(med)
        .str(empty_loc)
        .call(Stdlib::FormatDate)
        .str(sep)
        .simple(Opcode::Concat)
        .load_local(1)
        .str(cur)
        .str(usd)
        .str(empty_loc)
        .call(Stdlib::FormatNumber)
        .simple(Opcode::Concat);
    let f5 = b.fn_row(2, true, &f5_asm.finish());

    // Depth-33 chain: f_chain_0(x) = x + 1 .. f_chain_32(x)
    let mut c_leaf = Asm::new();
    c_leaf.load_local(0).number(1.0).simple(Opcode::Add);
    let mut prev = b.fn_row(1, true, &c_leaf.finish());
    for _ in 1..exact_plan::MAX_FN_DEPTH {
        let mut step = Asm::new();
        step.load_local(0)
            .number(1.0)
            .simple(Opcode::Add)
            .bind_local()
            .call_fn(prev, 1)
            .drop_local();
        prev = b.fn_row(1, true, &step.finish());
    }

    // Derive 2: nonzero caller base + diamond reuse of f0
    let mut case_dag = Asm::new();
    case_dag
        .number(100.0)
        .bind_local()
        .number(10.0)
        .bind_local()
        .number(4.0)
        .bind_local()
        .call_fn(f0, 1) // f0(10, 4) = 6 + 15 = 21
        .drop_local()
        .drop_local()
        .number(2.0)
        .bind_local()
        .number(8.0)
        .bind_local()
        .call_fn(f0, 1) // f0(2, 8) = 10 + 15 = 25
        .drop_local()
        .drop_local()
        .simple(Opcode::Add)
        .load_local(0)
        .simple(Opcode::Add)
        .drop_local();
    let code_dag = b.code(case_dag);
    b.derive("case_dag", num, code_dag);

    // Derive 3: Map inside CallFn calling unsettled derive inside CallFn
    let mut case_map = Asm::new();
    case_map
        .number(1.0)
        .number(2.0)
        .number(3.0)
        .list(3)
        .bind_local()
        .number(100.0)
        .bind_local()
        .call_fn(f2, 0)
        .drop_local()
        .drop_local();
    let code_map = b.code(case_map);
    b.derive("case_map", list_num, code_map);

    // Derive 4: Depth 33 chain
    let mut case_d33 = Asm::new();
    case_d33
        .number(7.0)
        .bind_local()
        .call_fn(prev, 0)
        .drop_local();
    let code_d33 = b.code(case_d33);
    b.derive("case_d33", num, code_d33);

    // Derive 5: Shared IterationLimit trap across two CallFn(f3) calls
    let mut case_gas = Asm::new();
    case_gas
        .number(40_000.0)
        .bind_local()
        .call_fn(f3, 0)
        .simple(Opcode::Pop)
        .call_fn(f3, 0)
        .drop_local();
    let code_gas = b.code(case_gas);
    b.derive("case_gas", list_num, code_gas);

    // Derive 6: PathParameter trap at exact callee pc 3
    let bad = b.str("..");
    let mut case_route = Asm::new();
    case_route.str(bad).bind_local().call_fn(f4, 0).drop_local();
    let code_route = b.code(case_route);
    b.derive("case_route", str_ty, code_route);

    // Derive 7: formatDate + formatNumber stdlib calls inside CallFn
    let iso_day = b.str("2026-12-09");
    let mut case_fmt = Asm::new();
    case_fmt
        .str(iso_day)
        .bind_local()
        .number(1481.47)
        .bind_local()
        .call_fn(f5, 0)
        .drop_local()
        .drop_local();
    let code_fmt = b.code(case_fmt);
    b.derive("case_fmt", str_ty, code_fmt);

    let plan = b.finish().unwrap();

    // 1. Evaluate all six cases on exact-runner.
    let strings = intern(&plan);
    let slots = [Value::Number(5.0)];
    let derives = [
        Some(Value::Number(15.0)),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ];
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: Some(exact_runner::formatting),
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &slots,
        derives: &derives,
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let r_dag = eval(plan.shared(code_dag), &env, &[]).unwrap().value;
    let r_map = eval(plan.shared(code_map), &env, &[]).unwrap().value;
    let r_d33 = eval(plan.shared(code_d33), &env, &[]).unwrap().value;
    let r_gas = eval(plan.shared(code_gas), &env, &[]).unwrap_err();
    let r_route = eval(plan.shared(code_route), &env, &[]).unwrap_err();
    let r_fmt = eval(plan.shared(code_fmt), &env, &[]).unwrap().value;
    assert_eq!(r_dag, Value::Number(146.0));
    assert_eq!(
        r_map,
        Value::list(vec![
            Value::Number(118.0),
            Value::Number(120.0),
            Value::Number(122.0),
        ])
    );
    assert_eq!(r_d33, Value::Number(40.0));
    assert_eq!(r_gas, Trap::IterationLimit { pc: 3 });
    assert_eq!(r_route, Trap::PathParameter { pc: 3 });
    assert_eq!(r_fmt, Value::str("Dec 9, 2026: $1,481.47"));

    // 2. Translate all derives + shared $fn_* helpers via exact-web-js and execute in Bun.
    let mut uses = Uses::default();
    let scope = Scope::default();
    let d1_scope = Scope {
        unsettled: true,
        ..Scope::default()
    };
    let d1_js = function(&plan, plan.shared(d1_code), &d1_scope, 0, &mut uses).unwrap();
    let dag_js = function(&plan, plan.shared(code_dag), &scope, 0, &mut uses).unwrap();
    let map_js = function(&plan, plan.shared(code_map), &scope, 0, &mut uses).unwrap();
    let d33_js = function(&plan, plan.shared(code_d33), &scope, 0, &mut uses).unwrap();
    let gas_js = function(&plan, plan.shared(code_gas), &scope, 0, &mut uses).unwrap();
    let route_js = function(&plan, plan.shared(code_route), &scope, 0, &mut uses).unwrap();
    let fmt_js = function(&plan, plan.shared(code_fmt), &scope, 0, &mut uses).unwrap();
    let fns_js = crate::fns::declarations(&uses);

    // Every referenced fn row is declared once.
    assert_eq!(uses.fns.len(), 6 + exact_plan::MAX_FN_DEPTH as usize);
    assert_eq!(fns_js.matches("const $fn_0=").count(), 1);

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let rt_path = root.join("host/web-js/rt.js");
    let budget_path = root.join("host/web-js/budget.js");

    // Emit a static ES module so live bindings like `ST` and `EB` from `budget.js`
    // behave identically to `emit::emit`.
    let rt_imports: Vec<String> = uses.names.iter().cloned().collect();
    let budget_imports: Vec<String> = uses.budget.iter().cloned().collect();
    let mut module_src = String::new();
    if !rt_imports.is_empty() {
        module_src.push_str(&format!(
            "import {{{}}} from {};\n",
            rt_imports.join(","),
            serde_json::to_string(rt_path.to_str().unwrap()).unwrap()
        ));
    }
    if !budget_imports.is_empty() {
        module_src.push_str(&format!(
            "import {{{}}} from {};\n",
            budget_imports.join(","),
            serde_json::to_string(budget_path.to_str().unwrap()).unwrap()
        ));
    }
    module_src.push_str("const s_0 = () => 5;\n");
    module_src.push_str("const d_0 = () => 15;\n");
    module_src.push_str(&format!("const d_1 = $atRead({d1_js});\n"));
    for (name, value) in &uses.consts {
        module_src.push_str(&format!("const {name}={value};\n"));
    }
    module_src.push_str(&fns_js);
    module_src.push_str(&format!(
        "const run = f => {{ try {{ return {{ ok: f() }}; }} catch (e) {{ return {{ trap: e.kind, pc: e.pc }}; }} }};\n\
         const out = {{\n\
           dag: run({dag_js}),\n\
           map: run({map_js}),\n\
           d33: run({d33_js}),\n\
           gas: run({gas_js}),\n\
           route: run({route_js}),\n\
           fmt: run({fmt_js}),\n\
         }};\n\
         console.log(JSON.stringify(out));\n"
    ));

    let module_file =
        std::env::temp_dir().join(format!("exact-callfn-bun-{}.mjs", std::process::id()));
    std::fs::write(&module_file, &module_src).unwrap();
    let runner_script = format!(
        "import {{mock}} from 'bun:test';\n\
         mock.module('./host/web-js/navigation.js', () => import('./host/web/navigation.js'));\n\
         mock.module('./host/web-js/names.js', () => ({{sourceTypes: {{}}}}));\n\
         await import({});\n",
        serde_json::to_string(module_file.to_str().unwrap()).unwrap()
    );
    let output = bun_command()
        .args(["-e", &runner_script])
        .current_dir(&root)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&module_file);
    assert!(
        output.status.success(),
        "bun failed:\nstdout: {}\nstderr: {}\nmodule:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        module_src
    );
    let actual: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid JSON from bun");
    assert_eq!(
        actual,
        serde_json::json!({
            "dag": { "ok": 146 },
            "map": { "ok": [118, 120, 122] },
            "d33": { "ok": 40 },
            "gas": { "trap": "IterationLimit", "pc": 3 },
            "route": { "trap": "PathParameter", "pc": 3 },
            "fmt": { "ok": "Dec 9, 2026: $1,481.47" },
        })
    );
}

/// Every roster entry an `Opcode::Call` can name has its `x_` export in
/// rt.js (or a runtime file it re-exports: clock.js, pieces.js, roster.js
/// and router.js; or budget.js, the checked string builders); `at`,
/// `formatDate` and `formatNumber` compiled and then failed
/// the bundle for want of one (an app's diary, 2026-10-04). `map` and
/// `filter` are opcodes with a callback body, never a call.
#[test]
fn every_called_roster_entry_has_a_runtime_export() {
    use exact_plan::Stdlib;
    let rt = [
        include_str!("../rt.js"),
        include_str!("../clock.js"),
        include_str!("../pieces.js"),
        include_str!("../roster.js"),
        include_str!("../router.js"),
        include_str!("../format.js"),
        include_str!("../budget.js"),
    ]
    .concat();
    let exported = |name: &str| {
        rt.match_indices(name).any(|(at, _)| {
            !rt[at + name.len()..]
                .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        })
    };
    let missing: Vec<&str> = Stdlib::ALL
        .iter()
        .map(|f| f.name())
        .filter(|name| !matches!(*name, "map" | "filter"))
        .filter(|name| !exported(&format!("x_{name}")))
        .collect();
    assert!(missing.is_empty(), "rt.js lacks x_ exports for {missing:?}");
}

#[test]
fn a_conditional_with_expression_arms_is_a_conditional_expression() {
    let plan = contract::compile(
        "component App\n  state a = true\n  state b = false\n  state c = true\n  derive pick = a ? (b ? \"ab\" : \"a\") : \"none\"\n  derive chain = a and not b and c\n  derive pair = (a and b) == (b or c)\n  action step\n    if a\n      b = true\n    else\n      c = false\n  view\n    column\n      text pick\n      text `${chain}`\n      text `${pair}`\n      button press=step\n        text \"step\"\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    // Nested ternary and chained `and`/`or` emit `(c?a:b)` with no labelled blocks.
    assert!(js.contains("?(s_1()?\"ab\":\"a\"):\"none\""), "{js}");
    assert!(js.contains("l0=(l0?!s_1():l0);"), "{js}");
    assert!(js.contains("return (l0?s_2():l0);"), "{js}");
    // In `pair`, the second short-circuit binds `l0` again, flushing the first to `s0` first.
    assert!(js.contains("s0=(l0?s_1():l0);l0=s_1();"), "{js}");
    // No `l1` is leaked across chained `and`/`or` once both arms drop `l0`.
    assert!(!js.contains("let l0,l1"), "{js}");
    // Only the action's `if/else` statement uses labelled blocks (`break L`), never the derives.
    let derive_part = js.split("const a_0=").next().unwrap_or(&js);
    assert!(
        !derive_part.contains("break L"),
        "derives kept labelled blocks:\n{derive_part}"
    );
}

#[test]
fn deep_ternary_chains_emit_as_conditionals_and_degrade_cleanly_at_statement_leaves() {
    let chain = (0..50)
        .map(|i| format!("name == \"k{i}\" ? \"v{i}\""))
        .collect::<Vec<_>>()
        .join(" : ");
    let pure = format!("fn pick(name: string): string = {chain} : \"\"\ncomponent App\n  state k = \"k49\"\n  view\n    text pick(k)\n");
    let js = crate::emit::emit(&contract::compile(&pure).unwrap(), false, false)
        .unwrap()
        .js;
    assert!(js.contains("((l0===\"k49\")?\"v49\":\"\")"), "{js}");
    assert!(!js.contains("break L"), "{js}");

    let impure = format!("fn pick(name: string, xs: string[]): string = {chain} : xs.join(\",\")\ncomponent App\n  state k = \"k49\"\n  state xs = [\"a\", \"b\"]\n  view\n    text pick(k, xs)\n");
    let js = crate::emit::emit(&contract::compile(&impure).unwrap(), false, false)
        .unwrap()
        .js;
    assert!(js.contains("x_join"), "{js}");
}

#[test]
fn issue_1110_eight_deep_fn_and_multi_use_fn_share_bodies_in_web_js() {
    let src = r#"fn f0(x: number): number = x * 2 + 1
fn f1(x: number): number = f0(x) + f0(x + 1) + f0(x + 2)
fn f2(x: number): number = f1(x) + f1(x + 1) + f1(x + 2)
fn f3(x: number): number = f2(x) + f2(x + 1) + f2(x + 2)
fn f4(x: number): number = f3(x) + f3(x + 1) + f3(x + 2)
fn f5(x: number): number = f4(x) + f4(x + 1) + f4(x + 2)
fn f6(x: number): number = f5(x) + f5(x + 1) + f5(x + 2)
fn f7(x: number): number = f6(x) + f6(x + 1) + f6(x + 2)
fn f8(x: number): number = f7(x) + f7(x + 1) + f7(x + 2)
component Repro
  state n = 1
  derive out = f8(n)
  view
    text `${out}`
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(plan.fn_count(), 9);
    let emitted = crate::emit::emit(&plan, false, false).unwrap().js;
    for k in 0..9 {
        assert_eq!(
            emitted.matches(&format!("const $fn_{k}=")).count(),
            1,
            "expected one declaration for $fn_{k}:\n{emitted}"
        );
    }

    // Extract the emitted `$fn_0`..`$fn_8` declarations and execute `$fn_8(1)` in Bun.
    let mut uses = Uses::default();
    let scope = Scope::default();
    let derive_js = function(
        &plan,
        plan.shared(plan.derives[0].body),
        &scope,
        0,
        &mut uses,
    )
    .unwrap();
    let fns_js = crate::fns::declarations(&uses);
    let script = format!("const s_0 = () => 1;\n{fns_js}console.log(({derive_js})());\n");
    let output = bun_command().args(["-e", &script]).output().unwrap();
    assert!(
        output.status.success(),
        "bun failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "124659");

    // Multi-use 20-op fn emits one `$fn_0` definition instead of duplicating ~380 B per call site.
    let multi = |calls: usize| {
        let mut s = String::from(
            "fn work(a: number, b: number): number = ((a + b) * 3 - (a - b) * 2 + (a * b) + floor((a + 1) / (b + 2)) + max(a, b) + min(a, b) + ((a > b) ? (a * 5 + 7) : (b * 4 + 9)))\ncomponent App\n  state n = 3\n  view\n    column\n",
        );
        for i in 0..calls {
            s.push_str(&format!("      text `${{work(n + {i}, n + {})}}`\n", i + 1));
        }
        s
    };
    let js1 = crate::emit::emit(&contract::compile(&multi(1)).unwrap(), false, false)
        .unwrap()
        .js;
    let js8 = crate::emit::emit(&contract::compile(&multi(8)).unwrap(), false, false)
        .unwrap()
        .js;
    assert_eq!(js1.matches("const $fn_0=").count(), 1);
    assert_eq!(js8.matches("const $fn_0=").count(), 1);
    let per_site_raw = (js8.len() - js1.len()) / 7;
    assert!(
        per_site_raw < 140,
        "expected small per-call-site growth in app.js, got {per_site_raw} B (js1={}, js8={})",
        js1.len(),
        js8.len()
    );
}

#[test]
fn issue_4056_child_derive_call_fn_beside_checked_part_emits_call_in_web_js() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let rt_path = root.join("host/web-js/rt.js");
    let budget_path = root.join("host/web-js/budget.js");

    let emit_rows_derive = |src: &str, name: &str| -> (String, String, Uses) {
        let plan = contract::compile(src).unwrap();
        assert_eq!(plan.fn_count(), 1);
        let emitted = crate::emit::emit(&plan, false, false).unwrap().js;
        assert_eq!(emitted.matches("const $fn_0=").count(), 1, "{emitted}");
        let rows_derive = plan
            .derives
            .iter()
            .find(|d| plan.str(d.name).starts_with("rows#"))
            .expect("child `rows` derive row");
        let mut uses = Uses::default();
        let scope = Scope::default();
        let derive_js =
            function(&plan, plan.shared(rows_derive.body), &scope, 0, &mut uses).unwrap();
        assert!(
            derive_js.contains("$fn_0("),
            "child derive must call $fn_0, got: {derive_js}"
        );
        let fns_js = crate::fns::declarations(&uses).replace("$fn_0", name);
        (derive_js.replace("$fn_0", name), fns_js, uses)
    };

    let same_type = r##"fn joined(a: string[], b: string[]): string[] = a.concat(b)
style Check
  width=24 height=24 background-color="#eeeeee"
  :checked
    background-color="#222222"
component App
  view
    Checked()
component Checked
  state items: string[] = ["a", "b", "c"]
  state more: string[] = ["x"]
  derive rows = joined(items, more)
  view
    row
      button role="checkbox" aria-checked=(rows.length > 0) class=Check
      text rows.join(",")
"##;
    let mismatched = r##"fn ordered(xs: string[], desc: bool): string[] = desc ? sortBy(xs, x => x, "desc") : sortBy(xs, x => x)
style Check
  width=24 height=24 background-color="#eeeeee"
  :checked
    background-color="#222222"
component App
  view
    Checked()
component Checked
  state items: string[] = ["c", "a", "b"]
  state desc = false
  derive rows = ordered(items, desc)
  view
    row
      button role="checkbox" aria-checked=(rows.length > 0) class=Check
      text rows.join(",")
"##;

    let (joined_js, joined_fn, joined_uses) = emit_rows_derive(same_type, "$fn_joined");
    let (ordered_js, ordered_fn, ordered_uses) = emit_rows_derive(mismatched, "$fn_ordered");

    let mut rt_imports: std::collections::BTreeSet<String> = joined_uses.names;
    rt_imports.extend(ordered_uses.names);
    let mut budget_imports: std::collections::BTreeSet<String> = joined_uses.budget;
    budget_imports.extend(ordered_uses.budget);

    let mut module_src = String::new();
    if !rt_imports.is_empty() {
        module_src.push_str(&format!(
            "import {{{}}} from {};\n",
            rt_imports.into_iter().collect::<Vec<_>>().join(","),
            serde_json::to_string(rt_path.to_str().unwrap()).unwrap()
        ));
    }
    if !budget_imports.is_empty() {
        module_src.push_str(&format!(
            "import {{{}}} from {};\n",
            budget_imports.into_iter().collect::<Vec<_>>().join(","),
            serde_json::to_string(budget_path.to_str().unwrap()).unwrap()
        ));
    }
    let mut consts = joined_uses.consts;
    consts.extend(ordered_uses.consts);
    for (name, val) in consts {
        module_src.push_str(&format!("const {name}={val};\n"));
    }
    module_src.push_str(&joined_fn);
    module_src.push_str(&ordered_fn);
    module_src.push_str(&format!(
        "let items, second;\n\
         const s_0 = () => items;\n\
         const s_1 = () => second;\n\
         items = ['a', 'b', 'c']; second = ['x'];\n\
         const joined = ({joined_js})().join(',');\n\
         items = ['c', 'a', 'b']; second = false;\n\
         const asc = ({ordered_js})().join(',');\n\
         second = true;\n\
         const desc = ({ordered_js})().join(',');\n\
         console.log(JSON.stringify({{ joined, asc, desc }}));\n"
    ));

    let module_file =
        std::env::temp_dir().join(format!("exact-issue4056-bun-{}.mjs", std::process::id()));
    std::fs::write(&module_file, &module_src).unwrap();
    let runner_script = format!(
        "import {{mock}} from 'bun:test';\n\
         mock.module('./host/web-js/navigation.js', () => import('./host/web/navigation.js'));\n\
         mock.module('./host/web-js/names.js', () => ({{sourceTypes: {{}}}}));\n\
         await import({});\n",
        serde_json::to_string(module_file.to_str().unwrap()).unwrap()
    );
    let out = bun_command()
        .args(["-e", &runner_script])
        .current_dir(&root)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&module_file);
    assert!(
        out.status.success(),
        "bun failed: {}\nmodule:\n{module_src}",
        String::from_utf8_lossy(&out.stderr)
    );
    let actual: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("valid JSON from bun");
    assert_eq!(
        actual,
        serde_json::json!({
            "joined": "a,b,c,x",
            "asc": "a,b,c",
            "desc": "c,b,a",
        })
    );
}

#[test]
fn map_and_filter_emit_one_module_helper_each_and_share_the_callers_steps() {
    let plan = contract::compile(
        r#"component App
  state xs: number[] = [1, 2, 3]
  derive a = xs.map(x => x + 1).filter(x => x > 2)
  derive b = xs.map(x => x * 10).filter(x => x > 0)
  derive nested = range(260).map(i => range(260).map(j => i + j))
  view
    text `${a.length + b.length + nested.length}`
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert_eq!(js.matches("const $$map=").count(), 1, "{js}");
    assert_eq!(js.matches("const $$flt=").count(), 1, "{js}");
    assert_eq!(
        js.matches("\"IterationLimit\"").count(),
        2,
        "map and filter loops should not be duplicated inline:\n{js}"
    );

    let mut uses = super::Uses::default();
    let scope = super::Scope::default();
    let nested = plan
        .derives
        .iter()
        .find(|d| plan.str(d.name) == "nested")
        .unwrap();
    let nested_fn = super::function(&plan, plan.code(nested.body), &scope, 0, &mut uses).unwrap();
    let map_helper = uses.consts.get("$$map").unwrap();
    let flt_plan = contract::compile(
        "component App\n  state xs: number[] = [1, 2]\n  derive all = xs.filter(x => x > 0)\n  view\n    text `${all.length}`\n",
    )
    .unwrap();
    let mut flt_uses = super::Uses::default();
    let _ = super::function(
        &flt_plan,
        flt_plan.code(flt_plan.derives[0].body),
        &scope,
        0,
        &mut flt_uses,
    )
    .unwrap();
    let flt_helper = flt_uses.consts.get("$$flt").unwrap();
    // budget.js without its imports, whose names the script declares.
    let budget = include_str!("../budget.js")
        .lines()
        .filter(|line| !line.starts_with("import "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("export ", "");
    let script = format!(
        r#"class Refusal extends Error {{}}
class EvaluationTrap extends Error {{}}
const text = () => {{}}, segmentOf = s => s, say = () => {{}}, consoleAlert = () => {{}};
const DEVELOPMENT_STORE = false, Probing = false;
{budget}
const $$map = {map_helper};
const $$flt = {flt_helper};
const empty = [];
let s = 0;
const mappedEmpty = $$map(empty, x => x + 1, () => ++s, 7);
const all = [1, 2, 3];
const keptAll = $$flt(all, x => x > 0, () => ++s, 9);
let trapped = null;
try {{ ({nested_fn})(); }} catch (e) {{ if (e instanceof Trap) trapped = [e.kind, e.pc]; else throw e; }}
console.log(JSON.stringify({{ emptySame: mappedEmpty === empty, emptySteps: s, allSame: keptAll === all, trapped }}));
"#
    );
    let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .expect("bun");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["emptySame"], true, "{got}");
    assert_eq!(got["emptySteps"], 3, "{got}");
    assert_eq!(got["allSame"], true, "{got}");
    assert_eq!(got["trapped"][0], "IterationLimit", "{got}");
    assert!(got["trapped"][1].as_u64().unwrap() > 0, "{got}");
}

#[test]
fn jump_labels_are_numbered_by_block_order_independent_of_varint_width() {
    let mut filler = String::new();
    for i in 0..140 {
        filler.push_str(&format!("  state pad{i} = \"p{i}\"\n"));
    }
    // Actions' nested `if`s, whose arms are statements: upstream's 1f333add5 writes a pure two-way choice in a
    // derive as a conditional expression, with no label.
    let pick = |name: &str, slot: &str, value: &str| {
        format!("  action {name}\n    if flag\n      if {slot} == \"{value}\"\n        {slot} = \"hit\"\n      else\n        {slot} = \"miss\"\n    else\n      {slot} = \"off\"\n")
    };
    let source = format!(
        "component App\n  state flag = true\n  state early = \"alpha\"\n{filler}  state late = \"omega\"\n{}{}  view\n    column\n      button press=a\n        text `${{early}}${{late}}`\n      button press=b\n        text \"b\"\n",
        pick("a", "early", "alpha"),
        pick("b", "late", "omega"),
    );
    let plan = contract::compile(&source).unwrap();
    let find_fn = |name: &str| {
        let d = plan
            .actions
            .iter()
            .find(|d| plan.str(d.name) == name)
            .unwrap();
        let mut uses = super::Uses::default();
        let scope = super::Scope {
            action: true,
            ..super::Scope::default()
        };
        super::function(&plan, plan.code(d.body), &scope, 0, &mut uses).unwrap()
    };
    let fa = find_fn("a");
    let fb = find_fn("b");
    assert!(fa.contains("L0:{") && fa.contains("L1:{"), "{fa}");
    let early_slot = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "early")
        .unwrap();
    let late_slot = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "late")
        .unwrap();
    let normalized = fb
        .replace(&format!("s_{late_slot}"), &format!("s_{early_slot}"))
        .replace("\"omega\"", "\"alpha\"");
    assert_eq!(
        fa, normalized,
        "varint width changed jump label names:\n{fa}\nvs\n{fb}"
    );
}
