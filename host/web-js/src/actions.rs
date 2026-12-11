//! Action registrations share compiled bodies and argument checks across component uses.
use super::{code, templates::Templates, type_code_numeric, Em, Scope};
use exact_kernel::NodeType;
use exact_plan::{EventKind, NodesRow};
use std::fmt::Write as _;

impl Em<'_> {
    pub(super) fn declare_actions(&mut self, body: &mut String) -> Result<(), String> {
        let plan = self.plan;
        let mut templates = Templates::default();
        let mut actions = String::new();
        for (i, r) in plan.actions.iter().enumerate() {
            // An action that touches row slots takes the row in force first.
            let rows = code::touches_rows(plan, plan.code(r.body));
            let scope = Scope {
                rows: rows.then(|| "$r".to_string()),
                action: true,
                capture: true,
                ..Scope::default()
            };
            let mut f = code::function(
                plan,
                plan.code(r.body),
                &code::evaluation(&scope, format!("action {:?}", plan.str(r.name)), false),
                r.params.len as usize,
                &mut self.uses,
            )
            .map_err(|e| format!("action {}: {e}", plan.str(r.name)))?;
            if rows {
                self.row_actions.insert(i);
                f = f.replacen('(', "($r,", 1).replace("($r,)", "($r)");
            }
            // Reading a captured prop through an action has the same limits as
            // reading it in place. Only authored arguments have a string budget
            // and require finite numbers (LLP 1090 D6).
            let (types, names): (Vec<_>, Vec<_>) = r
                .params
                .iter()
                .map(|p| {
                    let param = plan.param(p);
                    let name = param.declared_name(plan);
                    let hidden = name.starts_with('@');
                    let code = type_code_numeric(plan, param.ty, hidden);
                    let label = if !hidden && code == "s" {
                        scope.operand(serde_json::to_string(name).unwrap())
                    } else {
                        "0".into()
                    };
                    (scope.operand(serde_json::to_string(&code).unwrap()), label)
                })
                .unzip();
            let expr = if types.is_empty() {
                format!("act({f})")
            } else {
                let tail = if names.iter().any(|n| n != "0") {
                    format!(",{},[{}]", rows as u8, names.join(","))
                } else if rows {
                    ",1".into()
                } else {
                    String::new()
                };
                format!("act({f},[{}]{tail})", types.join(","))
            };
            let expr = templates.expression(expr);
            write!(actions, "const a_{i}={expr};").unwrap();
        }
        let (factories, actions) = templates.render(actions, false, "$action");
        body.push_str(&factories);
        body.push_str(&actions);
        Ok(())
    }

    pub(super) fn action_names(&mut self) -> String {
        if self.plan.actions.is_empty() {
            return String::new();
        }
        if !self.uses.commit_trap {
            self.uses.rt("act");
            return String::new();
        }
        let names = self
            .plan
            .actions
            .iter()
            .map(|r| {
                let name = self.plan.str(r.name).split('#').next().unwrap();
                debug_assert!(!name.contains(' '));
                name
            })
            .collect::<Vec<_>>()
            .join(" ");
        let factory = self.uses.rt("namedActions");
        format!(
            "const act={factory}({});",
            serde_json::to_string(&names).unwrap()
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn node_handlers(
        &mut self,
        i: u32,
        row: &NodesRow,
        node_type: NodeType,
        e: &str,
        virtualized: bool,
        filtered: &[EventKind],
        control: &str,
        scope: &Scope,
    ) -> Result<[String; 3], String> {
        let plan = self.plan;
        let mut edges = ["0".to_string(), "0".to_string(), "0".to_string()];
        for h in row.handlers.iter() {
            let h = plan.handler(h);
            if let Some((name, types)) = crate::events::declared(plan, h) {
                let (on, ve) = (self.uses.rt("on"), self.uses.rt("viewEvent"));
                let message = self.uses.rt("onMessage");
                let name = serde_json::to_string(&name).unwrap_or_default();
                let types = types.join(",");
                let a = h.action.0;
                let _ = write!(
                    self.out,
                    "{on}({e},\"message\",{ve}({name},[{types}],a_{a}),{message});"
                );
                continue;
            }
            if matches!(h.event, EventKind::Pinch | EventKind::Pinchrelease) {
                continue;
            }
            let mut args = Vec::new();
            for (k, a) in h.args.iter().enumerate() {
                let f = code::expression(
                    plan,
                    plan.code(plan.arg(a).expr),
                    &self.site_evaluation(
                        scope,
                        i,
                        format!("{} argument {}", h.event.name(), k + 1),
                        false,
                    ),
                    &mut self.uses,
                )?;
                args.push(f);
            }
            match h.event {
                EventKind::Navigate
                | EventKind::Press
                | EventKind::Change
                | EventKind::Input
                | EventKind::Hover
                | EventKind::Focus
                | EventKind::Blur
                | EventKind::Focusin
                | EventKind::Focusout
                | EventKind::Key
                | EventKind::Keycapture
                | EventKind::Keyup
                | EventKind::Submit
                | EventKind::Load
                | EventKind::Message
                | EventKind::Contextmenu
                | EventKind::Dblclick
                | EventKind::Pointerdown
                | EventKind::Pointercancel
                | EventKind::Pointerup
                | EventKind::Pointermove
                | EventKind::Copy
                | EventKind::Cut
                | EventKind::Paste
                | EventKind::Selectionchange
                | EventKind::Beforeinput
                | EventKind::Compositionstart
                | EventKind::Compositionend
                | EventKind::Beforeunload
                // @ref LLP 1125 D8 — midi.js's listeners, through `onMIDI`.
                | EventKind::Midimessage
                | EventKind::Wheel
                | EventKind::Drop
                | EventKind::Dragenter
                | EventKind::Dragover // @ref LLP 1094.000 D18: documents-glue.js's hover.
                | EventKind::Dragleave
                | EventKind::Dragstart // @ref LLP 1094.000 D16: drag-out.js tells the node.
                | EventKind::Dragend
                | EventKind::Atompress // LLP 1045.000 D7: the Markdown editor's and reader's.
                | EventKind::Play
                | EventKind::Playing
                | EventKind::Pause
                | EventKind::Ended
                | EventKind::Error
                | EventKind::Timeupdate
                | EventKind::Durationchange
                | EventKind::Loadedmetadata
                | EventKind::Canplay
                | EventKind::Waiting
                | EventKind::Seeking
                | EventKind::Seeked
                | EventKind::Ratechange
                | EventKind::Volumechange
                | EventKind::Fullscreenchange // @ref LLP 1042: through `media.js`, a bool payload
                // @ref LLP 1042 §9 — an image's, which picture-in-picture.js dispatches on it.
                | EventKind::Enterpictureinpicture
                | EventKind::Leavepictureinpicture
                | EventKind::Pictureinpictureerror
                // @ref LLP 1098 D6 — the media session's, through `media.js`.
                | EventKind::Seekbackward
                | EventKind::Seekforward
                | EventKind::Seekto
                | EventKind::Previoustrack
                | EventKind::Nexttrack
                | EventKind::Stop
                | EventKind::Scroll
                | EventKind::Refresh
                | EventKind::Pan
                | EventKind::Toggle
                | EventKind::Cancel
                | EventKind::Close
                | EventKind::Scrollend
                | EventKind::Scrolldragstart
                | EventKind::Scrolldragend
                | EventKind::Resize
                | EventKind::Intersect
                | EventKind::Currententrychange
                | EventKind::Navigatesuccess
                | EventKind::Navigateerror
                | EventKind::Newwindow // @ref LLP 1020.002 D5, D7: nothing fires them,
                | EventKind::Download // the browser opening its own and downloading,
                | EventKind::Capture // and the runtime refusing a capture (`onFrameCapture`)
                | EventKind::Userpromptopened // @ref LLP 1020.002 D9: the browser's own dialogs
                | EventKind::Historyswipe // @ref LLP 1115.000 D5.5: the browser shows its own arrow
                | EventKind::Swipe
                | EventKind::Select
                | EventKind::Keyboardgeometrychange => {} // @ref LLP 1057.001 §8.1 (swipe), LLP 1039 D11
                // The motion piece's: the swipe's holds, a pan's velocity.
                EventKind::Swiperight
                | EventKind::Swipeleft
                | EventKind::Panrelease
                | EventKind::Heightrelease
                | EventKind::Transformgeometry
                | EventKind::Transformrelease => self.motion = true,
                e if Self::list_event_slot(e).is_some() => {
                    if !virtualized {
                        return Err(Self::list_event_refusal(e));
                    }
                }
                EventKind::Reorderdrop if !virtualized => {
                    self.list = true;
                    self.motion = true;
                    self.out.push_str("$loadLists();");
                }
                EventKind::Reorderdrop | EventKind::Reordertargetchange if virtualized => {
                    self.motion = true
                }
                k => {
                    return Err(format!(
                        "node {i}: the `{}` event is not in the JS target",
                        k.name()
                    ))
                }
            }
            let on = self.uses.rt("on");
            if self.row_actions.contains(&(h.action.0 as usize)) {
                args.insert(0, scope.rows.clone().unwrap_or_else(|| "{}".into()));
            }
            // Evaluated in the action's commit (`.t`) so a trap refuses it (LLP 1090 D1).
            let action = scope.operand(format!("a_{}", h.action.0));
            let handler = if args.is_empty() {
                action
            } else {
                format!("{action}.t(()=>[{}])", args.join(","))
            };
            // The motion and input pieces' events (rt.js), only where used.
            if let Some(piece) = crate::events::piece(h.event) {
                let f = self.uses.rt(piece);
                let _ = write!(self.out, "{f}({e},{handler});");
                continue;
            }
            if h.event == EventKind::Navigate && node_type != NodeType::WebView {
                let nav = self.uses.rt("navigateTo");
                let _ = write!(self.out, "{nav}({handler});");
                continue;
            }
            // A list's edges and visible range are the runner's, from its window (list.js).
            if let Some(slot) = Self::list_event_slot(h.event) {
                edges[slot] = handler;
                continue;
            }
            // The event family's binder (rt.js), imported only where a plan binds it.
            let bind = crate::events::binder_for(plan, h).map(|b| format!(",{}", self.uses.rt(b)));
            let handler = if filtered.contains(&h.event) && plan.action(h.action).writes.len != 0 {
                format!("{}({e},{handler}{control})", self.uses.rt("filterInput"))
            } else {
                handler
            };
            let (bind, name) = (bind.unwrap_or_default(), h.event.name());
            let prefix = plan
                .event_record_prefix(h)
                .map_or(String::new(), |len| format!(",{len}"));
            let _ = write!(self.out, "{on}({e},\"{name}\",{handler}{bind}{prefix});");
        }
        Ok(edges)
    }
}

#[cfg(test)]
mod dispatched_tests {
    #[test]
    fn each_action_carries_its_name_for_the_dispatched_hatch() {
        // Without commit traps, the emitter attaches `.n` on bare `act(...)` actions.
        let simple = crate::emit::emit(
            &contract::compile("component App\n  state n = 0\n  action bump\n    n = n + 1\n  view\n    button press=bump \"+\"\n").unwrap(),
            false,
            false,
        )
        .unwrap()
        .js;
        assert!(simple.contains(".n=\"bump\";"), "{simple}");
        // With commit traps (`namedActions`), `act()` sets `.n` from the table and emits no duplicate `.n="..."`.
        let named = crate::emit::emit(
            &contract::compile("component App\n  state t = \"\"\n  action put(v: string, n: number)\n    t = v\n  view\n    button press=put(\"a\", range(1).length) \"+\"\n").unwrap(),
            false,
            false,
        )
        .unwrap()
        .js;
        assert!(
            named.contains("const act=namedActions(\"put\");"),
            "{named}"
        );
        assert!(!named.contains(".n=\"put\";"), "{named}");
    }

    fn document_tag<'r>(root: &'r str, testid: &str) -> Option<&'r str> {
        let at = root.find(&format!("data-testid=\"{testid}\""))?;
        Some(&root[root[..at].rfind('<')?..at + root[at..].find('>')?])
    }

    #[test]
    fn a_heading_holds_its_button_and_its_link_as_html_s_heading() {
        struct NoData;
        impl exact_runner::DataSource for NoData {
            fn query(
                &mut self,
                source: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(source.into()))
            }
        }
        exact_web::link(exact_web_capabilities::ALL);
        let plan = contract::compile(concat!(
            "component App\n  state open: bool = false\n  view\n    column\n",
            "      h3 testId=\"q\"\n        button testId=\"q-button\" press=flip\n          text testId=\"q-text\" \"Question\"\n",
            "      h1 testId=\"lead\"\n        text testId=\"lead-pre\" \"Read \"\n        link testId=\"lead-link\" href=\"/x\"\n          text \"the lead\"\n",
            "      view testId=\"by-role\" role=\"heading\" aria-level=4\n        text \"By role\"\n",
            "  action flip()\n    open = !open\n",
        ))
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        for tag in ["\"h3\"", "\"h1\"", "\"h4\""] {
            assert!(out.js.contains(tag), "the runtime makes {tag}: {}", out.js);
        }
        let mut runner = exact_runner::Runner::boot(
            plan,
            NoData,
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let kernel = exact_web::document::project_for_js_with(&runner, "/", None)
            .unwrap()
            .root;
        let tree = runner.document_tree().unwrap();
        let direct = exact_web::document::project_tree(
            &tree,
            &runner,
            exact_web::document::Writing::at("/"),
        )
        .unwrap()
        .0
        .root;
        for root in [&kernel, &direct] {
            for (testid, open) in [
                ("q", "<h3"),
                ("q-button", "<button"),
                ("q-text", "<span"),
                ("lead", "<h1"),
                ("lead-pre", "<span"),
                ("lead-link", "<a"),
                ("by-role", "<h4"),
            ] {
                let tag =
                    document_tag(root, testid).unwrap_or_else(|| panic!("{testid} in {root}"));
                assert!(tag.starts_with(&format!("{open} ")), "{testid}: {tag}");
            }
        }
    }

    #[test]
    fn a_heading_box_refuses_what_html_s_heading_cannot_hold() {
        for (children, why) in [
            (
                "        button \"Q\" press=go\n        column\n          text \"x\"\n",
                "not `column`",
            ),
            (
                "        link href=\"/x\"\n          text \"x\"\n        p \"para\"\n",
                "not `p`",
            ),
            (
                "        link href=\"/x\"\n          text \"x\"\n        h2 \"inner\"\n",
                "holds no heading",
            ),
        ] {
            let source = format!(
                "component App\n  view\n    column\n      h1\n{children}  action go()\n    let x = 1\n"
            );
            let error = contract::compile(&source).unwrap_err().to_string();
            assert!(
                error.contains("lower-heading-content") && error.contains(why),
                "{children}: {error}"
            );
        }
        let positional = "component App\n  view\n    column\n      h2 \"Title\"\n        link href=\"/y\"\n          text \"y\"\n";
        let error = contract::compile(positional).unwrap_err().to_string();
        assert!(
            error.contains("writes its text as a `text` child"),
            "{error}"
        );
        let runs =
            "component App\n  view\n    column\n      h2\n        text \"a\"\n        strong \"b\"\n";
        assert!(
            contract::compile(runs).is_ok(),
            "a heading of runs is a paragraph still"
        );
    }
}
