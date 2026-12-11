//! The runner's reserved sources the JS runtime answers itself (facts.js):
//! each declared reader's fields, checked against the runner's names.

use crate::emit::{surface_type_json, value_js};
use exact_plan::{Plan, Value};
use std::fmt::Write as _;

/// The reserved sources facts.js answers (LLP 1071 §7): each declared
/// record's fields checked against the runner's names and passed by name;
/// `exactSurface` readers with their surface and shape. `exactTime`'s
/// readers too, though the entry answers it (build.mjs). Returns the import,
/// with `viewportAhead` where the entry called it (`viewport_ahead`,
/// viewport.rs `fit`).
pub fn reserved(plan: &Plan, body: &mut String, viewport_ahead: bool) -> Result<String, String> {
    use exact_runner::{
        delivery, native_geometry as geometry, page, surface_record, time, viewport,
    };
    let mut imports = Vec::new();
    for (source, fields, name) in [
        ("exactViewport", viewport::FIELDS, "viewport"),
        ("exactTime", time::FIELDS, "time"),
        ("exactPage", page::FIELDS, "page"),
        ("exactDelivery", &delivery::FIELDS[..], "delivery"),
        ("exactSurface", &[][..], "surfaces"),
        ("exactCanvasPerformance", &[][..], "canvasPerformance"),
        (
            "exactActivities",
            &[
                "activities",
                "frequentPushesEnabled",
                "linked",
                "pushToStartToken",
                "pushToStartActivities",
            ][..],
            "activities",
        ),
        // @ref LLP 1123 D6 — the browser's layout, the quantities only a native host has unavailable
        (geometry::GEOMETRY, geometry::GEOMETRY_FIELDS, "geometry"),
        (geometry::CHAIN, geometry::CHAIN_FIELDS, "nativeChain"),
        (
            geometry::UNSETTLED,
            geometry::UNSETTLED_FIELDS,
            "safeAreaUnsettled",
        ),
    ] {
        // Each reader by its resource name: its fields (by its own shape),
        // with what the build baked for delivery, or its surface and shape.
        let mut readers = Vec::new();
        for r in plan
            .resources
            .iter()
            .filter(|r| plan.str(r.source) == source)
        {
            let resource = plan.str(r.name);
            let t = &plan.types[r.ty.0 as usize];
            if t.kind != exact_plan::TypeKind::Record {
                return Err(format!("resource {resource}: `{source}` answers a record"));
            }
            let entry = if matches!(source, "exactSurface" | "exactCanvasPerformance") {
                if source == "exactCanvasPerformance" {
                    exact_runner::canvas_performance::validate(plan, r.ty)?;
                }
                let surface = surface_record::surface_name(plan, r).ok_or_else(|| {
                    format!("resource {resource}: `{source}` takes one string-literal surface name")
                })?;
                let keep = if r.keep
                    && !r.transient
                    && source == "exactSurface"
                    && plan.surfaces.iter().any(|s| plan.str(s.name) == surface)
                {
                    surface_record::keep_signature(plan, r.ty)
                        .map(|signature| {
                            let hex = signature
                                .to_bytes()
                                .iter()
                                .map(|b| format!("{b:02x}"))
                                .collect::<String>();
                            serde_json::to_string(&hex).unwrap()
                        })
                        .unwrap_or_else(|| "false".into())
                } else {
                    "false".into()
                };
                format!(
                    "{},{},{keep}",
                    serde_json::to_string(surface).unwrap(),
                    surface_type_json(plan, r.ty),
                )
            } else {
                let mut names = Vec::new();
                for f in t.fields.iter() {
                    let field = plan.str(plan.fields[f.0 as usize].name);
                    if !fields.contains(&field) {
                        return Err(format!("resource {resource}: `{source}` has no `{field}`"));
                    }
                    names.push(serde_json::to_string(field).unwrap());
                }
                if source == "exactViewport" {
                    viewport::validate_resource(plan, r)
                        .map_err(|e| format!("resource {resource}: {e:?}"))?;
                } else if source == "exactPage" {
                    page::validate_resource(plan, r)
                        .map_err(|e| format!("resource {resource}: {e:?}"))?;
                }
                let baked = plan.bytes(r.initial);
                if source == "exactDelivery" && !baked.is_empty() {
                    let v = Value::from_bytes(baked).map_err(|e| e.to_string())?;
                    format!("[{}],{}", names.join(","), value_js(&v))
                } else if matches!(source, "exactViewport" | "exactGeometry") {
                    format!("[{}],{}", names.join(","), surface_type_json(plan, r.ty))
                } else {
                    format!("[{}]", names.join(","))
                }
            };
            readers.push(format!(
                "{}:[{entry}]",
                serde_json::to_string(resource).unwrap()
            ));
        }
        if !readers.is_empty() {
            let full = source == "exactViewport" && viewport::plan_reads_fullscreen(plan);
            let helper = if full { "viewportFullscreen" } else { name };
            if source == "exactPage" {
                let _ = write!(
                    body,
                    "${helper}({{{}}},{});",
                    readers.join(","),
                    serde_json::to_string(plan.manifest_lang()).unwrap()
                );
            } else {
                let _ = write!(body, "${helper}({{{}}});", readers.join(","));
            }
            imports.push(format!("{helper} as ${helper}"));
        }
    }
    if viewport_ahead {
        imports.push("viewportAhead as $viewportAhead".into());
    }
    let facts = if imports.is_empty() {
        String::new()
    } else {
        format!("import{{{}}}from\"./facts.js\";", imports.join(","))
    };
    // The tools after the modules, whose origins they stand beside (calls.js).
    crate::calls::controls(plan, body);
    Ok(facts + &modules(plan, body) + &crate::calls::tools(plan, body))
}

/// The declared sources' registration (`fetches`) as an exported
/// `prepareSources`, which the app calls first and a `pages=` enumeration
/// calls without booting the app (build.mjs `__pages`): the import, the
/// function and its call. A plan with none adds nothing to the module.
pub(super) fn prepared_sources(plan: &Plan) -> (String, String, &'static str) {
    let mut body = String::new();
    let import = fetches(plan, &mut body);
    if body.is_empty() {
        return (import, String::new(), "");
    }
    let prepare = format!("export function prepareSources(){{{body}}}");
    (import, prepare, "prepareSources();")
}

/// The sources declared in Contract (LLP 1162.001), which fetches.js answers
/// as the runner's `fetches.rs` does: each by its name, `[method, url,
/// origin, parameter names, headers, body, document, pointer, parameter
/// types, answer type, its grant]`, the grant `net.fetch <origin>`
/// normalized as the build normalizes a module's (admission's
/// `createGrantSet` takes no other). Returns the import, empty for a plan
/// with none.
fn fetches(plan: &Plan, body: &mut String) -> String {
    if plan.fetches.is_empty() {
        return String::new();
    }
    let json = |s: &str| serde_json::to_string(s).unwrap();
    let rows: Vec<String> = (plan.fetches.iter())
        .map(|row| {
            let signature = &plan.sources[row.source.0 as usize];
            let names: Vec<String> = plan.fetch_parts(row.params).map(|(n, _)| json(n)).collect();
            let headers: Vec<String> = (plan.fetch_parts(row.headers))
                .map(|(n, v)| format!("[{},{}]", json(n), json(v)))
                .collect();
            let types: Vec<String> = (signature.params.iter())
                .map(|p| crate::emit::type_json(plan, plan.source_params[p.0 as usize].ty))
                .collect();
            let grant = format!("net.fetch {}", plan.str(row.origin));
            format!(
                "{}:[{},{},{},[{}],[{}],{},{},{},[{}],{},{}]",
                json(plan.str(signature.name)),
                json(plan.str(row.method)),
                json(plan.str(row.url)),
                json(plan.str(row.origin)),
                names.join(","),
                headers.join(","),
                json(plan.str(row.body)),
                json(plan.str(row.document)),
                json(plan.str(row.pointer)),
                types.join(","),
                crate::emit::type_json(plan, signature.ty),
                exact_runner::grants::normalized_json(&grant),
            )
        })
        .collect();
    let _ = write!(body, "$fetches({{{}}});", rows.join(","));
    "import{fetches as $fetches}from\"./fetches.js\";".into()
}

/// The extensions the plan's module names, events and package views belong to, each
/// once, in order.
pub fn extensions(plan: &Plan) -> Vec<String> {
    plan.package_extensions()
        .keys()
        .map(|e| (*e).to_owned())
        .collect()
}

/// A native module's sources and sends (LLP 1133.002 D13, §6), which
/// modules.js answers as the runner's `modules.rs` does: each by its
/// source's name, `[extension.name, send, its substitute, its type, when it
/// asks for permission, its options record's type or null, live]`, an enum's
/// members spelled out, so a preferred value outside them is refused; then a
/// loader of each extension's web implementation (`ext-<name>.js`, which
/// the build writes beside the app, LLP 1133.002 D15); then each package
/// view, by its tag, `[extension, displayed, binding props, agent vocabulary]` (views.js);
/// then the events the root hears.
fn modules(plan: &Plan, body: &mut String) -> String {
    if plan.modules.is_empty() && plan.views.is_empty() && plan.module_events.is_empty() {
        return String::new();
    }
    let rows = module_rows(plan);
    let loaders: Vec<String> = extensions(plan)
        .iter()
        .map(|e| {
            format!(
                "{}:()=>import({})",
                serde_json::to_string(e).unwrap(),
                serde_json::to_string(&format!("./ext-{e}.js")).unwrap()
            )
        })
        .collect();
    let views: Vec<String> = (plan.views.iter())
        .map(|v| {
            let binds: Vec<&str> = plan.str(v.binds).split_whitespace().collect();
            format!(
                "{}:[{},{},{},{},{}]",
                serde_json::to_string(plan.str(v.tag)).unwrap(),
                serde_json::to_string(plan.str(v.extension)).unwrap(),
                v.displayed,
                serde_json::to_string(&binds).unwrap(),
                plan.str(v.agent),
                serde_json::to_string(plan.str(v.package)).unwrap(),
            )
        })
        .collect();
    // Each event the root hears (LLP 1133.004 D6): its action, taken when
    // the event is heard (the actions are declared after this call), how it
    // is raised, its hold, its parameters' types, its name and a wake's
    // budget (LLP 1133.017 D5).
    let events: Vec<String> = (plan.module_events.iter())
        .map(|e| {
            let action = plan.action(e.action);
            let params: Vec<String> = (action.params.iter())
                .map(|p| surface_type_json(plan, plan.param(p).ty))
                .collect();
            format!(
                "{}:[()=>a_{},{},{},[{}],{},{}]",
                serde_json::to_string(&format!(
                    "{}.{}",
                    plan.str(e.extension),
                    plan.str(e.declared)
                ))
                .unwrap(),
                e.action.0,
                serde_json::to_string(plan.str(e.raised)).unwrap(),
                e.hold,
                params.join(","),
                serde_json::to_string(plan.str(action.name)).unwrap(),
                e.budget
            )
        })
        .collect();
    let _ = write!(
        body,
        "$modules({rows},{{{}}},{{{}}},{{{}}});",
        loaders.join(","),
        views.join(","),
        events.join(",")
    );
    "import{modules as $modules}from\"./modules.js\";".into()
}

/// The rows of `modules`, a JavaScript object literal. A source whose readers
/// each name their own shape (`answersWidget`, LLP 1126.005 D4) has an eighth
/// element mapping each resource's name to the type one request answers.
pub(super) fn module_rows(plan: &Plan) -> String {
    let mut rows = Vec::new();
    for m in &plan.modules {
        let source = &plan.sources[m.source.0 as usize];
        let key = format!("{}.{}", plan.str(m.extension), plan.str(m.declared));
        let options = (plan.source_params.get(source.params.start as usize))
            .filter(|_| source.params.len > 0)
            .map_or("null".into(), |p| surface_type_json(plan, p.ty));
        let substitute = plan.str(m.substitute);
        let mut row = format!(
            "{}:[{},{},{substitute},{},{},{options},{}",
            serde_json::to_string(plan.str(source.name)).unwrap(),
            serde_json::to_string(&key).unwrap(),
            m.send,
            surface_type_json(plan, source.ty),
            serde_json::to_string(plan.str(m.request)).unwrap(),
            m.live,
        );
        let readers = serde_json::from_str(substitute)
            .ok()
            .and_then(|sub| exact_runner::runner::source_answer_readers(plan, m, &sub));
        if let Some(readers) = readers {
            let readers: Vec<String> = readers
                .map(|(name, answer_ty)| {
                    format!(
                        "[{}]:{}",
                        serde_json::to_string(name).unwrap(),
                        surface_type_json(plan, answer_ty),
                    )
                })
                .collect();
            let _ = write!(row, ",{{{}}}", readers.join(","));
        }
        row.push(']');
        rows.push(row);
    }
    format!("{{{}}}", rows.join(","))
}

/// The plan's viewport comparisons for the renderers (LLP 1048.007 D2):
/// `[[query, v => v.<fact> <op> <constant>], …]`, each predicate read
/// against the viewport a render saw; `[]` for a plan that reads no viewport,
/// or that reads it in a way no media query tells (`activation`'s `kept`).
pub fn viewport_media(plan: &Plan) -> String {
    use exact_plan::Opcode;
    use exact_runner::viewport_reads::{Constant, Media, Reads};
    let reads = Reads::of_code(plan);
    let media = match reads.media() {
        Some(media) => media,
        None if reads.reads("fullscreen") => vec![Media::fullscreen()],
        None => return "[]".into(),
    };
    let rows: Vec<String> = media
        .iter()
        .map(|m| {
            let op = match m.op {
                Opcode::Lt => "<",
                Opcode::Le => "<=",
                Opcode::Gt => ">",
                Opcode::Ge => ">=",
                Opcode::Eq => "===",
                _ => "!==",
            };
            let constant = match &m.constant {
                Constant::Number(n) => value_js(&Value::Number(*n)),
                Constant::Str(s) => serde_json::to_string(s).unwrap(),
                Constant::Bool(b) => b.to_string(),
            };
            format!(
                "[{},v=>v.{}{op}{constant}]",
                serde_json::to_string(&m.query).unwrap(),
                m.fact
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

/// What an undeclared route's inferred activation asks of a render (LLP
/// 1048.007 D1, `exact_runner::activation`), for `render.mjs`.
pub fn activation(plan: &Plan) -> String {
    use exact_runner::activation::{runtime_kept, REPLAYED, WOKEN};
    let waits: Vec<&str> = REPLAYED.iter().chain(&WOKEN).map(|k| k.name()).collect();
    // The primary input, which a request says only by its device class: a page is kept apart for a phone only when
    // the plan reads it, in code or in a `media` block.
    let reads = exact_runner::viewport_reads::Reads::of(plan);
    let code_reads = exact_runner::viewport_reads::Reads::of_code(plan);
    let mut viewport_fields: Vec<&str> = exact_runner::viewport::FIELDS
        .iter()
        .copied()
        .filter(|field| code_reads.reads(field))
        .collect();
    viewport_fields.sort_unstable();
    format!(
        "{{waits:{},kept:{},viewport:{},viewportFields:{},input:{},tools:{}}}",
        serde_json::to_string(&waits).unwrap(),
        runtime_kept(plan) || exact_runner::activation::wake_code(plan).is_none(),
        code_reads.any(),
        serde_json::to_string(&viewport_fields).unwrap(),
        reads.reads("pointer")
            || reads.reads("hover")
            || reads.reads("anyPointer")
            || reads.reads("anyHover"),
        exact_runner::activation::offers_tools(plan)
    )
}

#[test]
fn a_view_carries_its_agent_vocabulary_without_module_names() {
    let mut plan = exact_plan::builder::PlanBuilder::new(0, 0)
        .finish()
        .unwrap();
    plan.add_view(
        "words-panel",
        ("words", "@fixture/words"),
        false,
        &[],
        r#"{"heard":"string"}"#,
    );
    let mut body = String::new();
    modules(&plan, &mut body);
    assert!(
        body.contains(r#""words-panel":["words",false,[],{"heard":"string"},"@fixture/words"]"#)
    );
    assert!(body.contains(r#""words":()=>import("./ext-words.js")"#));
}

#[test]
fn event_only_extensions_have_web_loaders() {
    let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
    let body = b.code(exact_plan::asm::Asm::new());
    let action = b.action("hear", &[], &[], body);
    b.module_event(("bell", "@fixture/bell"), "chime", action, "emit", 4, 0);
    let plan = b.finish().unwrap();
    assert_eq!(extensions(&plan), ["bell"]);
    let mut body = String::new();
    let imports = modules(&plan, &mut body);
    assert!(imports.contains("./modules.js"));
    assert!(body.contains("./ext-bell.js"), "{body}");
}

#[test]
fn frozen_is_a_valid_page_field_and_unknown_names_refuse() {
    let source = "shape Page\n  frozen: bool\n  lang: string\n  dir: enum<\"ltr\", \"rtl\">\ncomponent App\n  resource page = exactPage() as shape Page\n  view\n    text `${page.frozen}|${page.lang}|${page.dir}`\n";
    let mut plan = contract::compile(source).unwrap();
    let mut body = String::new();
    assert!(reserved(&plan, &mut body, false)
        .unwrap()
        .contains("page as $page"));
    assert!(body.contains("\"frozen\",\"lang\",\"dir\""));
    assert!(body.contains("},\"en\");"), "{body}");
    plan.set_lang("en");
    let mut explicit_en = String::new();
    reserved(&plan, &mut explicit_en, false).unwrap();
    assert_eq!(explicit_en, body);
    plan.set_lang("pt-BR");
    let mut with_lang = String::new();
    reserved(&plan, &mut with_lang, false).unwrap();
    assert!(with_lang.contains("},\"pt-BR\");"), "{with_lang}");
    let plan = contract::compile(&source.replace("frozen", "freezing")).unwrap();
    assert!(reserved(&plan, &mut String::new(), false)
        .unwrap_err()
        .contains("has no `freezing`"));
    let bad_dir = contract::compile(
        "shape Page\n  direction: string\ncomponent App\n  resource page = exactPage() as shape Page\n  view\n    text page.direction\n",
    )
    .unwrap();
    assert!(reserved(&bad_dir, &mut String::new(), false)
        .unwrap_err()
        .contains("has no `direction`"));
}

#[test]
fn authored_width_media_does_not_mark_js_build_as_viewport_dependent() {
    let media_only = contract::compile(
        r#"routes nav
  home "/" render=request
style Shell
  display="flex"
  flex-direction="column"
  @media (width >= 900px)
    flex-direction="row"
component App
  view
    main class=Shell
      text "One"
"#,
    )
    .unwrap();
    assert_eq!(viewport_media(&media_only), "[]");
    assert!(activation(&media_only).contains("viewport:false"));
    assert!(activation(&media_only).contains("viewportFields:[]"));

    let with_code = contract::compile(
        r#"shape Viewport
  width: number
component App
  resource viewport = exactViewport() as shape Viewport
  view
    box padding=8
      @media (width >= 900px)
        padding=24
      text (viewport.width >= 640 ? "wide" : "narrow")
"#,
    )
    .unwrap();
    let media = viewport_media(&with_code);
    assert!(media.contains("(width >= 640px)"), "{media}");
    assert!(!media.contains("900px"), "{media}");
    assert!(activation(&with_code).contains("viewport:true"));
    assert!(activation(&with_code).contains(r#"viewportFields:["width"]"#));
    assert!(activation(&with_code).contains("input:false"));

    let with_pointer = contract::compile(
        "shape Viewport\n  pointer: string\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.pointer == \"coarse\" ? \"touch\" : \"mouse\")\n",
    )
    .unwrap();
    assert!(activation(&with_pointer).contains("input:true"));
    assert!(activation(&with_pointer).contains(r#"viewportFields:["pointer"]"#));

    let with_fullscreen = contract::compile(
        "shape Viewport\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.fullscreen ? \"full\" : \"window\")\n",
    )
    .unwrap();
    assert_eq!(
        viewport_media(&with_fullscreen),
        r#"[["fullscreen",v=>v.fullscreen===true]]"#
    );
    assert!(activation(&with_fullscreen).contains("kept:false"));
    let mut plain_body = String::new();
    let plain_imports = reserved(&with_code, &mut plain_body, false).unwrap();
    assert!(
        plain_imports.contains("viewport as $viewport"),
        "{plain_imports}"
    );
    assert!(
        !plain_imports.contains("viewportFullscreen"),
        "{plain_imports}"
    );
    let mut full_body = String::new();
    let full_imports = reserved(&with_fullscreen, &mut full_body, false).unwrap();
    assert!(
        full_imports.contains("viewportFullscreen as $viewportFullscreen"),
        "{full_imports}"
    );
    assert!(full_body.contains("$viewportFullscreen("), "{full_body}");

    // Whole width beside fullscreen keeps `kept:true` for inferred routes while still
    // emitting the fullscreen wake entry for explicit `activate=interaction` routes.
    let width_and_fullscreen = contract::compile(
        "shape Viewport\n  width: number\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.width}:${viewport.fullscreen}`\n",
    )
    .unwrap();
    assert_eq!(
        viewport_media(&width_and_fullscreen),
        r#"[["fullscreen",v=>v.fullscreen===true]]"#
    );
    assert!(activation(&width_and_fullscreen).contains("kept:true"));
    assert!(activation(&width_and_fullscreen).contains(r#"viewportFields:["fullscreen","width"]"#));

    // `gpuTier: enum<"low", "mid", "high">` validates against `Page::default().gpu_tier()`.
    let gpu_enum = contract::compile(
        "shape Viewport\n  gpuTier: enum<\"low\", \"mid\", \"high\">\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.gpuTier\n",
    )
    .unwrap();
    assert!(reserved(&gpu_enum, &mut String::new(), false)
        .unwrap()
        .contains("viewport as $viewport"));

    // Gated (`when active` starting false) wrong-typed viewport fields and
    // narrow viewport/page enums are refused before emit.
    for wrong in [
        "shape Viewport\n  fullscreen: string\ncomponent App\n  state active = false\n  resource viewport = exactViewport() when active as shape Viewport\n  view\n    text \"wait\"\n",
        "shape Viewport\n  width: string\ncomponent App\n  state active = false\n  resource viewport = exactViewport() when active as shape Viewport\n  view\n    text \"wait\"\n",
        "shape Viewport\n  pointer: enum<\"fine\">\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.pointer\n",
        "shape Page\n  visibilityState: enum<\"visible\">\ncomponent App\n  resource page = exactPage() as shape Page\n  view\n    text page.visibilityState\n",
    ] {
        let plan = contract::compile(wrong).unwrap();
        let err = reserved(&plan, &mut String::new(), false).unwrap_err();
        assert!(err.contains("Shape"), "{wrong}: {err}");
    }
}

#[test]
fn kept_surface_emits_order_independent_enum_signature() {
    let emit = |fields: &str| {
        let source = format!(
            "shape PushPermissionStatus\n{fields}component App\n  resource hud = exactSurface(\"world\") as shape PushPermissionStatus keep\n  view\n    column\n      canvas surface=world() width=10 height=10\n      text `${{hud.available}}`\n"
        );
        let plan = contract::compile(&source).unwrap();
        let mut body = String::new();
        reserved(&plan, &mut body, false).unwrap();
        // Extract the third element (hex signature string) of `"hud":["world",..., "<hex>"]`.
        let end = body.rfind("\"]});").expect("keep hex signature");
        let start = body[..end].rfind('"').expect("hex start") + 1;
        body[start..end].to_owned()
    };
    let old_order = emit(
        "  available: bool\n  state: enum<\"granted\", \"prompt\", \"denied\", \"unknown\">\n",
    );
    let new_order = emit(
        "  available: bool\n  state: enum<\"unknown\", \"granted\", \"prompt\", \"denied\">\n",
    );
    let widened = emit("  available: bool\n  state: enum<\"unknown\", \"granted\", \"prompt\", \"denied\", \"other\">\n");
    let swapped = emit(
        "  state: enum<\"unknown\", \"granted\", \"prompt\", \"denied\">\n  available: bool\n",
    );
    assert_eq!(old_order, new_order);
    assert_ne!(new_order, widened);
    assert_ne!(new_order, swapped);
}
