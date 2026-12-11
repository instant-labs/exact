//! The tests as JSON for the driver (LLP 1012).

use contract_syntax::{DuringOp, Expr, LayoutOperand, Step, TapForm, TestDecl, TicketAnswer};

/// A JSON string.
fn q(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// One test as JSON: `{"name":…,"line":n,"steps":[{"op":…}]}`, `line` its
/// `test` word's.
pub fn test_json(t: &TestDecl) -> String {
    let mut s = String::new();
    write_test_json(t, &mut s);
    s
}

fn write_test_json(t: &TestDecl, s: &mut String) {
    s.push_str("{\"name\":");
    q(&t.name, s);
    s.push_str(&format!(",\"line\":{}", t.span.line));
    if !t.hosts.is_empty() {
        s.push_str(",\"hosts\":[");
        for (i, h) in t.hosts.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            q(h, s);
        }
        s.push(']');
    }
    s.push_str(",\"steps\":");
    steps_json(&t.steps, s);
    s.push('}');
}

/// The tests as JSON for the driver: `[{"name":…,"line":n,"steps":[{"op":…}]}]`,
/// written by hand — no serde anywhere in the runtime (LLP 1012).
pub fn tests_json(tests: &[TestDecl]) -> String {
    let mut s = String::from("[");
    for (ti, t) in tests.iter().enumerate() {
        if ti > 0 {
            s.push(',');
        }
        write_test_json(t, &mut s);
    }
    s.push(']');
    s
}

#[test]
fn positioned_taps_keep_their_form_and_point_through_formatting_and_perf() {
    let src = "test \"positions\"\n  perf\n    tap \"pad\" at 40 30\n    tap \"pad\" contextmenu at 0.05 2\n    tap \"pad\" dblclick at -1 3\n";
    let tests = crate::tests(src).unwrap();
    let formatted = contract_syntax::fmt::format(src).unwrap();
    assert_eq!(
        tests_json(&tests),
        tests_json(&crate::tests(&formatted).unwrap())
    );
    let json: serde_json::Value = serde_json::from_str(&tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"][0]["steps"],
        serde_json::json!([
            {"op": "tap", "target": "pad", "form": "press", "at": [40, 30], "line": 3},
            {"op": "tap", "target": "pad", "form": "contextmenu", "at": [0.05, 2], "line": 4},
            {"op": "tap", "target": "pad", "form": "dblclick", "at": [-1, 3], "line": 5},
        ])
    );
    assert!(crate::tests("test \"dot\"\n  tap \"pad\" at .05 2\n").is_err());
    assert!(crate::tests("test \"order\"\n  tap \"pad\" at 1 2 contextmenu\n").is_err());
}

#[test]
fn other_tap_forms_refuse_the_extra_point() {
    for (step, form) in [
        ("tap midi \"keys\" 90 3c 64", "midi"),
        ("tap midi \"keys\" clock 120 100", "midi"),
        ("tap \"@browser\" dismissed", "held ticket"),
        ("tap \"@browser\" \"at\"", "held ticket"),
        ("tap listed alarms \"wake\"", "listed"),
        ("tap listed alarms \"wake\" kind alarm stop", "listed"),
        ("tap \"pad\" hover", "hover"),
        ("tap \"pad\" dblclick touch", "dblclick touch"),
        ("tap \"pad\" pinch 1.5 at 4 2", "pinch"),
        ("tap \"pad\" swipe down at 4 2", "swipe"),
        ("tap \"pad\" wheel -3 4", "wheel"),
        ("tap \"pad\" history -1", "history"),
        ("tap \"pad\" into \"row\"", "into"),
        ("tap \"pad\" modifiers \"\"", "modifiers"),
        ("tap \"pad\" modifiers \"Shift\"", "modifiers"),
        ("tap \"pad\" mediasession \"play\"", "mediasession"),
        ("tap \"pad\" mediasession \"seekto\" 10", "mediasession"),
        (
            "tap \"pad\" drop file \"a\" text \"b\" url \"https://example.com\"",
            "drop",
        ),
        ("tap \"pad\" drag 10 -5", "drag"),
        ("tap \"pad\" drag to \"row\" at 4 2", "drag"),
        ("tap \"pad\" drag 10 -5 from 4 2 then 5 0 over 100", "drag"),
    ] {
        crate::tests(&format!("test \"t\"\n  {step}\n")).unwrap();
        let error = crate::tests(&format!("test \"t\"\n  {step} at 1 2\n")).unwrap_err();
        assert_eq!(error.id, "syntax-tap-point-unsupported", "{step}");
        assert_eq!(
            error.message,
            format!("the `{form}` tap form does not support a point in a test"),
            "{step}"
        );
    }
}

#[test]
fn tap_point_refusal_names_the_full_form() {
    for (tail, form) in [
        ("contextmenu modifiers \"Shift\"", "contextmenu modifiers"),
        ("dblclick modifiers \"\"", "dblclick modifiers"),
        ("hover modifiers \"Shift\"", "hover modifiers"),
        ("wheel -3 4 hold", "wheel hold"),
        ("down", "down"),
    ] {
        let error =
            crate::tests(&format!("test \"t\"\n  tap \"pad\" {tail} at 1 2\n")).unwrap_err();
        assert_eq!(error.id, "syntax-tap-point-unsupported", "{tail}");
        assert_eq!(
            error.message,
            format!("the `{form}` tap form does not support a point in a test"),
            "{tail}"
        );
    }
}

/// A list of steps as JSON, each with its line.
fn steps_json(steps: &[Step], s: &mut String) {
    s.push('[');
    for (si, step) in steps.iter().enumerate() {
        if si > 0 {
            s.push(',');
        }
        step_json(step, s);
    }
    s.push(']');
}

/// A drag leg's `during` ops, when it names any.
fn during_json(during: &[DuringOp], s: &mut String) {
    if during.is_empty() {
        return;
    }
    s.push_str(",\"during\":[");
    for (i, op) in during.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        match op {
            DuringOp::Read(text) => q(text, s),
            DuringOp::Expect(step) => {
                debug_assert!(step.admitted_during_expect());
                step_json(step, s);
            }
        }
    }
    s.push(']');
}

/// What a `drop` or `dragenter` step carries: `files` always, `items` as `{"type","data"}` objects when there are
/// any, and `text` and `url` when written (LLP 1094.002 D6)
fn drag_offer_json(
    files: &[String],
    items: &[(String, String)],
    text: &Option<String>,
    url: &Option<String>,
    s: &mut String,
) {
    s.push_str("\"files\":[");
    for (i, file) in files.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        q(file, s);
    }
    s.push(']');
    if !items.is_empty() {
        s.push_str(",\"items\":[");
        for (i, (ty, data)) in items.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str("{\"type\":");
            q(ty, s);
            s.push_str(",\"data\":");
            q(data, s);
            s.push('}');
        }
        s.push(']');
    }
    for (key, value) in [("text", text), ("url", url)] {
        if let Some(value) = value {
            s.push_str(&format!(",\"{key}\":"));
            q(value, s);
        }
    }
}

/// One step as JSON: `{"op":…,…,"line":n}`.
fn step_json(step: &Step, s: &mut String) {
    let line = step.span().line;
    match step {
        Step::Scroll { target, .. } => {
            s.push_str("{\"op\":\"scroll\",\"target\":");
            q(target, s);
        }
        Step::Tap {
            target,
            form,
            modifiers,
            at,
            ..
        } => {
            s.push_str("{\"op\":\"tap\",\"target\":");
            q(target, s);
            s.push_str(",\"form\":");
            match form {
                TapForm::Press => s.push_str("\"press\""),
                TapForm::Hover => s.push_str("\"hover\""),
                TapForm::DoubleTap => s.push_str("\"dblclick\",\"touch\":true"),
                TapForm::Dblclick => s.push_str("\"dblclick\""),
                TapForm::Contextmenu => s.push_str("\"contextmenu\""),
                TapForm::History(delta) => s.push_str(&format!("\"history\",\"history\":{delta}")),
                TapForm::Into(key) => {
                    s.push_str("\"into\",\"key\":");
                    q(key, s);
                }
                TapForm::Pinch { scale, at } => {
                    s.push_str(&format!("\"pinch\",\"scale\":{scale}"));
                    if let Some((x, y)) = at {
                        s.push_str(&format!(",\"at\":[{x},{y}]"));
                    }
                }
                TapForm::Swipe { direction, at } => {
                    s.push_str(&format!("\"swipe\",\"direction\":\"{direction}\""));
                    if let Some((x, y)) = at {
                        s.push_str(&format!(",\"at\":[{x},{y}]"));
                    }
                }
                TapForm::Wheel { dx, dy } => {
                    s.push_str(&format!("\"wheel\",\"wheel\":[{dx},{dy}]"))
                }
                TapForm::Drop {
                    files,
                    items,
                    text,
                    url,
                    refused,
                } => {
                    s.push_str("\"drop\",");
                    drag_offer_json(files, items, text, url, s);
                    if *refused {
                        s.push_str(",\"refused\":true");
                    }
                }
                TapForm::DragEnter {
                    files,
                    items,
                    text,
                    url,
                } => {
                    s.push_str("\"dragenter\",");
                    drag_offer_json(files, items, text, url, s);
                }
                // @ref LLP 1098 D10 — the platform's action, never a press.
                TapForm::MediaSession { action, seconds } => {
                    s.push_str("\"mediasession\",\"action\":");
                    q(action, s);
                    if let Some(n) = seconds {
                        s.push_str(&format!(",\"seconds\":{n}"));
                    }
                }
            }
            if let Some((x, y)) = at {
                debug_assert!(
                    matches!(
                        form,
                        TapForm::Press | TapForm::Hover | TapForm::Dblclick | TapForm::Contextmenu
                    ) && modifiers.is_empty()
                );
                s.push_str(&format!(",\"at\":[{x},{y}]"));
            }
            if !modifiers.is_empty() {
                s.push_str(",\"modifiers\":");
                q(modifiers, s);
            }
        }
        Step::Drag {
            target,
            dx,
            dy,
            to,
            from,
            mouse,
            into,
            press,
            over,
            hold,
            during,
            modifiers,
            path,
            ..
        } => {
            s.push_str("{\"op\":\"drag\",\"target\":");
            q(target, s);
            match to {
                // LLP 1094 D12: the driver's `drag to`.
                Some((to, at)) => {
                    s.push_str(",\"to\":");
                    q(to, s);
                    if let Some((x, y)) = at {
                        s.push_str(&format!(",\"at\":[{x},{y}]"));
                    }
                }
                None => s.push_str(&format!(",\"dx\":{dx},\"dy\":{dy}")),
            }
            if let Some((x, y)) = from {
                s.push_str(&format!(",\"from\":[{x},{y}]"));
            }
            if *mouse {
                s.push_str(",\"mouse\":true");
            }
            if let Some(into) = into {
                s.push_str(",\"into\":");
                q(into, s);
            }
            for (name, ms) in [("press", press), ("over", over), ("hold", hold)] {
                if let Some(ms) = ms {
                    s.push_str(&format!(",\"{name}\":{ms}"));
                }
            }
            during_json(during, s);
            if !modifiers.is_empty() {
                s.push_str(",\"modifiers\":");
                q(modifiers, s);
            }
            if !path.is_empty() {
                s.push_str(",\"path\":[");
                for (i, leg) in path.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    s.push_str(&format!("{{\"dx\":{},\"dy\":{}", leg.dx, leg.dy));
                    for (name, ms) in [("over", leg.over), ("hold", leg.hold)] {
                        if let Some(ms) = ms {
                            s.push_str(&format!(",\"{name}\":{ms}"));
                        }
                    }
                    during_json(&leg.during, s);
                    s.push('}');
                }
                s.push(']');
            }
        }
        Step::Size { width, height, .. } => {
            s.push_str(&format!(
                "{{\"op\":\"size\",\"width\":{width},\"height\":{height}"
            ));
        }
        Step::Epoch { value, .. } => {
            s.push_str("{\"op\":\"epoch\",\"value\":");
            q(value, s);
        }
        Step::TimeZone { zone, .. } => {
            s.push_str("{\"op\":\"time-zone\",\"value\":");
            q(zone, s);
        }
        Step::At { location, .. } => {
            s.push_str("{\"op\":\"at\",\"value\":");
            q(location, s);
        }
        Step::Locale { tag, .. } => {
            s.push_str("{\"op\":\"locale\",\"value\":");
            q(tag, s);
        }
        Step::PreferExtension { key, value, .. } => {
            s.push_str("{\"op\":\"prefer-extension\",\"key\":");
            q(key, s);
            if let Some(json) = value {
                s.push_str(",\"value\":");
                s.push_str(json);
            } else {
                s.push_str(",\"clear\":true");
            }
        }
        Step::PreferPlatform { platform, .. } => {
            s.push_str("{\"op\":\"prefer-platform\",\"platform\":");
            q(platform, s);
        }
        Step::Prefer { name, value, .. } => {
            s.push_str("{\"op\":\"prefer\",\"name\":");
            q(name, s);
            s.push_str(",\"value\":");
            q(value, s);
        }
        Step::Seed { seed, .. } => {
            s.push_str(&format!("{{\"op\":\"seed\",\"value\":{seed}"));
        }
        Step::SignedIn { key, account, .. } => {
            s.push_str("{\"op\":\"signed-in\",\"key\":");
            q(key, s);
            s.push_str(",\"account\":");
            s.push_str(account);
        }
        Step::Secret { name, value, .. } => {
            s.push_str("{\"op\":\"secret\",\"name\":");
            q(name, s);
            s.push_str(",\"value\":");
            q(value, s);
        }
        Step::Stored {
            name,
            value,
            window,
            ..
        } => {
            s.push_str("{\"op\":\"stored\",\"name\":");
            q(name, s);
            if *window {
                s.push_str(",\"window\":true");
            }
            s.push_str(",\"json\":");
            q(value, s);
        }
        Step::Fresh { seed, .. } => {
            s.push_str("{\"op\":\"fresh\",\"seed\":");
            match seed {
                Some(path) => q(path, s),
                None => s.push_str("null"),
            }
        }
        Step::Type {
            target,
            text,
            append,
            ..
        } => {
            s.push_str("{\"op\":\"type\",\"target\":");
            q(target, s);
            s.push_str(",\"text\":");
            q(text, s);
            s.push_str(&format!(",\"append\":{append}"));
        }
        Step::Reload { .. } => s.push_str("{\"op\":\"reload\""),
        Step::Close { .. } => s.push_str("{\"op\":\"close\""),
        Step::Back { .. } => s.push_str("{\"op\":\"back\""),
        Step::Session { label, .. } => {
            s.push_str("{\"op\":\"session\",\"label\":");
            q(label, s);
        }
        Step::BeforeData { .. } => s.push_str("{\"op\":\"before-data\""),
        Step::FailFetch { prefix, times, .. } => {
            s.push_str("{\"op\":\"fail-fetch\",\"prefix\":");
            q(prefix, s);
            match times {
                Some(n) => s.push_str(&format!(",\"times\":{n}")),
                None => s.push_str(",\"times\":null"),
            }
        }
        Step::FailSource {
            source,
            message,
            times,
            ..
        } => {
            s.push_str("{\"op\":\"fail-source\",\"source\":");
            q(source, s);
            if let Some(message) = message {
                s.push_str(",\"message\":");
                q(message, s);
            }
            match times {
                Some(n) => s.push_str(&format!(",\"times\":{n}")),
                None => s.push_str(",\"times\":null"),
            }
        }
        Step::AnswerFetch {
            prefix,
            method,
            response,
            ..
        } => {
            s.push_str("{\"op\":\"answer-fetch\",\"prefix\":");
            q(prefix, s);
            if let Some(method) = method {
                s.push_str(",\"method\":");
                q(method, s);
            }
            s.push_str(",\"response\":");
            s.push_str(response);
        }
        Step::AnswerStream {
            prefix,
            method,
            stream,
            ..
        } => {
            s.push_str("{\"op\":\"answer-stream\",\"prefix\":");
            q(prefix, s);
            if let Some(method) = method {
                s.push_str(",\"method\":");
                q(method, s);
            }
            s.push_str(",\"stream\":");
            s.push_str(stream);
        }
        Step::AnswerSource { source, value, .. } => {
            s.push_str("{\"op\":\"answer-source\",\"source\":");
            q(source, s);
            s.push_str(",\"json\":");
            q(value, s);
        }
        Step::PassFetch { prefix, .. } => {
            s.push_str("{\"op\":\"pass-fetch\",\"prefix\":");
            q(prefix, s);
        }
        Step::HoldFetch { prefix, method, .. } => {
            s.push_str("{\"op\":\"hold-fetch\",\"prefix\":");
            q(prefix, s);
            if let Some(method) = method {
                s.push_str(",\"method\":");
                q(method, s);
            }
        }
        Step::ReleaseFetch { prefix, method, .. } => {
            s.push_str("{\"op\":\"release-fetch\",\"prefix\":");
            q(prefix, s);
            if let Some(method) = method {
                s.push_str(",\"method\":");
                q(method, s);
            }
        }
        Step::HoldSource { source, .. } => {
            s.push_str("{\"op\":\"hold-source\",\"source\":");
            q(source, s);
        }
        Step::ReleaseSource { source, .. } => {
            s.push_str("{\"op\":\"release-source\",\"source\":");
            q(source, s);
        }
        Step::PassSource { source, .. } => {
            s.push_str("{\"op\":\"pass-source\",\"source\":");
            q(source, s);
        }
        Step::PassStream { prefix, .. } => {
            s.push_str("{\"op\":\"pass-stream\",\"prefix\":");
            q(prefix, s);
        }
        Step::DropStream { prefix, .. } => {
            s.push_str("{\"op\":\"drop-stream\",\"prefix\":");
            q(prefix, s);
        }
        // @ref LLP 1116.006 D8 — the body as JSON text, the persona as `as`.
        Step::Request {
            method,
            path,
            body,
            persona,
            status,
            ..
        } => {
            s.push_str("{\"op\":\"request\",\"method\":");
            q(method, s);
            s.push_str(",\"path\":");
            q(path, s);
            for (key, value) in [("body", body), ("as", persona)] {
                s.push_str(&format!(",\"{key}\":"));
                match value {
                    Some(v) => q(v, s),
                    None => s.push_str("null"),
                }
            }
            // LLP 1116.010 D3: only when written, so a plain request's line is as it was.
            if let Some(status) = status {
                s.push_str(&format!(",\"expect\":{status}"));
            }
        }
        Step::Resize { width, height, .. } => {
            s.push_str(&format!(
                "{{\"op\":\"resize\",\"width\":{width},\"height\":{height}"
            ));
        }
        Step::Key {
            target,
            key,
            phase,
            duration,
            ..
        } => {
            s.push_str("{\"op\":\"key\",\"target\":");
            q(target, s);
            s.push_str(",\"key\":");
            q(key, s);
            if let Some(phase) = phase {
                s.push_str(",\"phase\":");
                q(phase, s);
            }
            if let Some(ms) = duration {
                s.push_str(&format!(",\"for\":{ms}"));
            }
        }
        Step::Pick { target, paths, .. } => {
            s.push_str("{\"op\":\"pick\",\"target\":");
            q(target, s);
            s.push_str(",\"paths\":[");
            for (i, path) in paths.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                q(path, s);
            }
            s.push(']');
        }
        Step::Authorize { cancel, .. } => {
            s.push_str(&format!("{{\"op\":\"authorize\",\"cancel\":{cancel}"));
        }
        Step::Presence { answer, .. } => {
            s.push_str("{\"op\":\"presence\",\"answer\":");
            q(answer, s);
        }
        Step::Ticket { target, answer, .. } => {
            s.push_str("{\"op\":\"ticket\",\"target\":");
            q(target, s);
            match answer {
                TicketAnswer::Choice(choice) => {
                    s.push_str(",\"choice\":");
                    q(choice, s);
                }
                TicketAnswer::Text(text) => {
                    s.push_str(",\"text\":");
                    q(text, s);
                }
            }
        }
        Step::TapListed {
            state,
            key,
            kind,
            choice,
            key_field,
            ..
        } => {
            s.push_str("{\"op\":\"tap-listed\",\"state\":");
            q(state, s);
            s.push_str(",\"key\":");
            q(key, s);
            if let Some(kind) = kind {
                s.push_str(",\"kind\":");
                q(kind, s);
            }
            if let Some(choice) = choice {
                s.push_str(",\"choice\":");
                q(choice, s);
            }
            if let Some(key_field) = key_field {
                s.push_str(",\"keyField\":");
                q(key_field, s);
            }
        }
        Step::Clipboard {
            target, edit, text, ..
        } => {
            s.push_str("{\"op\":\"clipboard\",\"target\":");
            q(target, s);
            s.push_str(",\"edit\":");
            q(edit, s);
            s.push_str(",\"text\":");
            q(text, s);
        }
        Step::Rotate { orientation, .. } => {
            s.push_str("{\"op\":\"rotate\",\"orientation\":");
            q(orientation, s);
        }
        Step::Fold { degrees, .. } => {
            s.push_str(&format!("{{\"op\":\"fold\",\"degrees\":{degrees}"));
        }
        Step::Background { ms, .. } => {
            s.push_str(&format!("{{\"op\":\"background\",\"ms\":{ms}"));
        }
        Step::KeyboardHeight { points, .. } => match points {
            Some(points) => {
                s.push_str(&format!("{{\"op\":\"keyboard-height\",\"points\":{points}"))
            }
            None => s.push_str("{\"op\":\"keyboard-height\",\"clear\":true"),
        },
        Step::AwaitKeyboard { overlap, .. } => {
            s.push_str(&format!(
                "{{\"op\":\"await-keyboard\",\"overlap\":{overlap}"
            ));
        }
        Step::Clock { arg, .. } => {
            s.push_str("{\"op\":\"clock\",\"arg\":");
            q(arg, s);
        }
        Step::Screenshot { path, .. } => {
            s.push_str("{\"op\":\"screenshot\",\"path\":");
            q(path, s);
        }
        Step::ExpectRefusal { target, .. } => {
            s.push_str("{\"op\":\"expect-refusal\",\"target\":");
            q(target, s);
        }
        Step::ExpectTree {
            target, present, ..
        } => {
            s.push_str("{\"op\":\"expect-tree\",\"target\":");
            q(target, s);
            s.push_str(&format!(",\"present\":{present}"));
        }
        Step::ExpectDisabled {
            target, disabled, ..
        } => {
            s.push_str("{\"op\":\"expect-disabled\",\"target\":");
            q(target, s);
            s.push_str(&format!(",\"disabled\":{disabled}"));
        }
        Step::ExpectOpen { target, open, .. } => {
            s.push_str("{\"op\":\"expect-open\",\"target\":");
            q(target, s);
            s.push_str(&format!(",\"open\":{open}"));
        }
        Step::ExpectSample {
            target,
            x,
            y,
            color,
            tolerance,
            ..
        } => {
            s.push_str("{\"op\":\"expect-sample\",\"target\":");
            q(target, s);
            s.push_str(&format!(
                ",\"x\":{x},\"y\":{y},\"tolerance\":{tolerance},\"color\":"
            ));
            q(color, s);
        }
        Step::ExpectScreenshot {
            target, reference, ..
        } => {
            s.push_str("{\"op\":\"expect-screenshot\",\"target\":");
            q(target, s);
            s.push_str(",\"reference\":");
            q(reference, s);
        }
        Step::ExpectFocused { target, .. } => {
            s.push_str("{\"op\":\"expect-focused\",\"target\":");
            q(target, s);
        }
        Step::ExpectLayout {
            target,
            dimension,
            comparison,
            value,
            tolerance,
            ..
        } => {
            s.push_str("{\"op\":\"expect-layout\",\"target\":");
            q(target, s);
            s.push_str(&format!(
                ",\"dimension\":\"{dimension}\",\"comparison\":\"{}\",\"value\":",
                comparison_name(*comparison)
            ));
            match value {
                LayoutOperand::Points(n) => s.push_str(&n.to_string()),
                LayoutOperand::BoxMeasure {
                    target,
                    dimension,
                    offset,
                } => {
                    s.push_str("{\"target\":");
                    q(target, s);
                    s.push_str(",\"dimension\":");
                    q(dimension, s);
                    if let Some(offset) = offset {
                        s.push_str(&format!(",\"offset\":{offset}"));
                    }
                    s.push('}');
                }
            }
            if let Some(tolerance) = tolerance {
                s.push_str(&format!(",\"tolerance\":{tolerance}"));
            }
        }
        Step::ExpectText { target, value, .. } | Step::ExpectName { target, value, .. } => {
            let subject = if matches!(step, Step::ExpectName { .. }) {
                "name"
            } else {
                "text"
            };
            s.push_str(&format!("{{\"op\":\"expect-{subject}\",\"target\":"));
            q(target, s);
            s.push_str(",\"value\":");
            q(value, s);
        }
        Step::ExpectWakelock { held, .. } => {
            s.push_str(&format!("{{\"op\":\"expect-wakelock\",\"held\":{held}"));
        }
        Step::ExpectDrag {
            target,
            kind,
            present,
            value,
            name,
            ..
        } => {
            s.push_str("{\"op\":\"expect-drag\",\"target\":");
            q(target, s);
            s.push_str(&format!(",\"present\":{present}"));
            for (key, field) in [("kind", kind), ("value", value), ("name", name)] {
                if let Some(text) = field {
                    s.push_str(&format!(",\"{key}\":"));
                    q(text, s);
                }
            }
        }
        Step::ExpectSound {
            src,
            present,
            at,
            gain,
            ends,
            playback_rate,
            pan,
            by,
            ..
        } => {
            s.push_str("{\"op\":\"expect-sound\",\"src\":");
            q(src, s);
            s.push_str(&format!(",\"present\":{present}"));
            for (key, n) in [
                ("at", at),
                ("gain", gain),
                ("ends", ends),
                ("playbackRate", playback_rate),
                ("pan", pan),
            ] {
                if let Some(n) = n {
                    s.push_str(&format!(",\"{key}\":{n}"));
                }
            }
            if let Some(by) = by {
                s.push_str(",\"by\":");
                q(by, s);
            }
        }
        Step::ExpectMediaSession { field, value, .. } => {
            s.push_str("{\"op\":\"expect-mediasession\",\"field\":");
            q(field, s);
            s.push_str(",\"value\":");
            match value {
                Some(v) => q(v, s),
                None => s.push_str("null"),
            }
        }
        Step::ExpectMediaSessionAction {
            action, present, ..
        } => {
            s.push_str("{\"op\":\"expect-mediasession\",\"action\":");
            q(action, s);
            s.push_str(&format!(",\"present\":{present}"));
        }
        // @ref LLP 1125 §4 — the driver's `prefer midi.*` and `tap midi`, and `state.midi.sent`.
        Step::Midi { step, .. } => midi_step(step, s),
        Step::ExpectState {
            name,
            comparison,
            value,
            ..
        } => {
            s.push_str("{\"op\":\"expect-state\",\"name\":");
            q(name, s);
            s.push_str(&format!(
                ",\"comparison\":\"{}\"",
                comparison_name(*comparison)
            ));
            match value {
                contract_syntax::StateOperand::Literal(value) => {
                    s.push_str(",\"value\":");
                    state_literal(value, s);
                }
                contract_syntax::StateOperand::State(path) => {
                    s.push_str(",\"state\":");
                    q(path, s);
                }
            }
        }
        Step::ExpectSent {
            source,
            path,
            times,
            comparison,
            value,
            ..
        } => {
            s.push_str("{\"op\":\"expect-sent\",\"source\":");
            q(source, s);
            if !path.is_empty() {
                s.push_str(",\"path\":");
                q(path, s);
            }
            if *times {
                s.push_str(",\"times\":true");
            }
            s.push_str(&format!(
                ",\"comparison\":\"{}\"",
                comparison_name(*comparison)
            ));
            match value {
                contract_syntax::StateOperand::Literal(value) => {
                    s.push_str(",\"value\":");
                    state_literal(value, s);
                }
                contract_syntax::StateOperand::State(path) => {
                    s.push_str(",\"state\":");
                    q(path, s);
                }
            }
        }
        Step::ExpectFetch {
            prefix,
            method,
            check,
            ..
        } => {
            use contract_syntax::{FetchCheck as F, StateComparison as C};
            s.push_str("{\"op\":\"expect-fetch\",\"prefix\":");
            q(prefix, s);
            if let Some(method) = method {
                s.push_str(",\"method\":");
                q(method, s);
            }
            match check {
                F::Times { comparison, values } => {
                    let val = if *comparison == C::In {
                        serde_json::to_string(values).unwrap()
                    } else {
                        values[0].to_string()
                    };
                    s.push_str(&format!(
                        ",\"kind\":\"times\",\"comparison\":\"{}\",\"value\":{val}",
                        comparison_name(*comparison)
                    ));
                }
                F::Method { comparison, values } => {
                    let val = if *comparison == C::In {
                        serde_json::to_string(values).unwrap()
                    } else {
                        serde_json::to_string(&values[0]).unwrap()
                    };
                    s.push_str(&format!(
                        ",\"kind\":\"method\",\"comparison\":\"{}\",\"value\":{val}",
                        comparison_name(*comparison)
                    ));
                }
                F::Body {
                    path,
                    comparison,
                    json,
                } => {
                    s.push_str(",\"kind\":\"body\"");
                    if !path.is_empty() {
                        s.push_str(",\"path\":");
                        q(path, s);
                    }
                    s.push_str(&format!(
                        ",\"comparison\":\"{}\",\"value\":{json}",
                        comparison_name(*comparison)
                    ));
                }
                F::HeaderPresence { name, present } => {
                    s.push_str(",\"kind\":\"header-presence\",\"header\":");
                    q(name, s);
                    s.push_str(&format!(",\"present\":{present}"));
                }
                F::HeaderValue {
                    name,
                    comparison,
                    values,
                } => {
                    let val = if *comparison == C::In {
                        serde_json::to_string(values).unwrap()
                    } else {
                        serde_json::to_string(&values[0]).unwrap()
                    };
                    s.push_str(",\"kind\":\"header\",\"header\":");
                    q(name, s);
                    s.push_str(&format!(
                        ",\"comparison\":\"{}\",\"value\":{val}",
                        comparison_name(*comparison)
                    ));
                }
            }
        }
        Step::Perf { steps, .. } => {
            s.push_str("{\"op\":\"perf\",\"steps\":");
            steps_json(steps, s);
        }
        Step::ExpectPerf {
            subject,
            target,
            at_most,
            value,
            ..
        } => {
            s.push_str("{\"op\":\"expect-perf\",\"subject\":");
            q(subject, s);
            s.push_str(",\"target\":");
            q(target, s);
            s.push_str(&format!(
                ",\"compare\":\"{}\",\"value\":{value}",
                if *at_most { "<=" } else { "==" }
            ));
        }
        Step::ExpectNoFailures { .. } => s.push_str("{\"op\":\"expect-no-failures\""),
    }
    s.push_str(&format!(",\"line\":{line}}}"));
}

/// A MIDI step's JSON: `prefer` with its `midi` facts, `tap-midi`, or
/// `expect-midi`, the bytes as numbers.
fn midi_step(step: &contract_syntax::MidiStep, s: &mut String) {
    use contract_syntax::MidiStep;
    let bytes = |data: &[u8]| {
        let b: Vec<String> = data.iter().map(|b| b.to_string()).collect();
        format!("[{}]", b.join(","))
    };
    let names = |list: &[String], s: &mut String| {
        s.push('[');
        for (i, n) in list.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            q(n, s);
        }
        s.push(']');
    };
    match step {
        MidiStep::Prefer {
            state,
            inputs,
            outputs,
        } => {
            s.push_str("{\"op\":\"prefer-midi\"");
            if let Some(state) = state {
                s.push_str(",\"state\":");
                q(state, s);
            }
            if let Some(inputs) = inputs {
                s.push_str(",\"inputs\":");
                names(inputs, s);
            }
            if let Some(outputs) = outputs {
                s.push_str(",\"outputs\":");
                names(outputs, s);
            }
        }
        MidiStep::Tap { input, data } => {
            s.push_str("{\"op\":\"tap-midi\",\"input\":");
            q(input, s);
            s.push_str(&format!(",\"data\":{}", bytes(data)));
        }
        MidiStep::TapClock { input, bpm, ms } => {
            s.push_str("{\"op\":\"tap-midi\",\"input\":");
            q(input, s);
            s.push_str(&format!(",\"clock\":{{\"bpm\":{bpm},\"ms\":{ms}}}"));
        }
        MidiStep::Expect {
            output,
            data,
            at,
            present,
        } => {
            s.push_str("{\"op\":\"expect-midi\",\"output\":");
            q(output, s);
            s.push_str(&format!(",\"data\":{},\"present\":{present}", bytes(data)));
            if let Some(at) = at {
                s.push_str(&format!(",\"at\":{at}"));
            }
        }
    }
}

/// The test file's scripts and parsed property lines for the driver.
pub fn authored_json(tests: &[TestDecl], properties: &[contract_syntax::PropertyDecl]) -> String {
    format!(
        "{{\"tests\":{},\"properties\":{}}}",
        tests_json(tests),
        properties_json(properties)
    )
}

/// Parsed property declarations as a JSON array for the driver.
pub fn properties_json(properties: &[contract_syntax::PropertyDecl]) -> String {
    use contract_syntax::{PropertyForm as F, PropertyKind as K, PropertyTest as T};
    let mut s = String::from("[");
    for (i, p) in properties.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"name\":");
        q(&p.name, &mut s);
        s.push_str(",\"kind\":");
        q(
            match &p.kind {
                K::Always => "always",
                K::After(_) => "after",
                K::Clock => "clock",
                K::NeverRefuses => "never-refuses",
            },
            &mut s,
        );
        if let K::After(action) = &p.kind {
            s.push_str(",\"action\":");
            q(action, &mut s);
        }
        s.push_str(&format!(",\"line\":{},\"lines\":[", p.span.line));
        for (j, line) in p.lines.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            s.push_str(&format!("{{\"line\":{},", line.span.line));
            match &line.form {
                F::Hold { name, test } => {
                    s.push_str("\"op\":\"expect-state\",\"name\":");
                    q(name, &mut s);
                    s.push_str(",\"test\":");
                    q(
                        match test {
                            T::Equal(_) => "equal",
                            T::Old => "old",
                            T::Add(_) => "add",
                            T::Subtract(_) => "subtract",
                            T::NotOld => "not-old",
                            T::In(_) => "in",
                            T::AtLeast(_) => "at-least",
                            T::AtMost(_) => "at-most",
                            T::Whole => "whole",
                            T::Stays(_) => "stays",
                        },
                        &mut s,
                    );
                    match test {
                        T::Equal(v) | T::Stays(v) => {
                            s.push_str(",\"value\":");
                            property_value(v, &mut s);
                        }
                        T::Add(n) | T::Subtract(n) | T::AtLeast(n) | T::AtMost(n) => {
                            s.push_str(&format!(",\"number\":{n}"))
                        }
                        T::In(values) => {
                            s.push_str(",\"values\":");
                            property_values(values, &mut s);
                        }
                        _ => {}
                    }
                }
                F::OnlyWrites(names) => {
                    s.push_str("\"op\":\"only-writes\",\"names\":[");
                    for (k, name) in names.iter().enumerate() {
                        if k > 0 {
                            s.push(',');
                        }
                        q(name, &mut s);
                    }
                    s.push(']');
                }
                F::Command { name, args } => {
                    s.push_str("\"op\":\"command\",\"name\":");
                    q(name, &mut s);
                    s.push_str(",\"args\":");
                    property_values(args, &mut s);
                }
            }
            s.push('}');
        }
        s.push_str("]}");
    }
    s.push(']');
    s
}

fn property_values(values: &[contract_syntax::PropertyValue], s: &mut String) {
    s.push('[');
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        property_value(v, s);
    }
    s.push(']');
}
fn property_value(v: &contract_syntax::PropertyValue, s: &mut String) {
    use contract_syntax::PropertyValue as V;
    match v {
        V::Number(n) => s.push_str(&format!("{{\"kind\":\"number\",\"value\":{n}}}")),
        V::String(t) => {
            s.push_str("{\"kind\":\"string\",\"value\":");
            q(t, s);
            s.push('}');
        }
        V::Bool(b) => s.push_str(&format!("{{\"kind\":\"bool\",\"value\":{b}}}")),
        V::None => s.push_str("{\"kind\":\"none\"}"),
        V::Some => s.push_str("{\"kind\":\"some\"}"),
        V::EmptyList => s.push_str("{\"kind\":\"empty-list\"}"),
    }
}

/// A comparison as the driver's script names it.
fn comparison_name(comparison: contract_syntax::StateComparison) -> &'static str {
    match comparison {
        contract_syntax::StateComparison::Equal => "equal",
        contract_syntax::StateComparison::NotEqual => "not-equal",
        contract_syntax::StateComparison::AtLeast => "at-least",
        contract_syntax::StateComparison::AtMost => "at-most",
        contract_syntax::StateComparison::In => "in",
    }
}

fn state_literal(value: &Expr, s: &mut String) {
    match value {
        Expr::Number(n, _) => s.push_str(&format!("{n}")),
        Expr::Str(t, _) => q(t, s),
        Expr::Bool(b, _) => s.push_str(&format!("{b}")),
        Expr::Some(inner, _) => state_literal(inner, s),
        Expr::List(items, _) => {
            s.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                state_literal(item, s);
            }
            s.push(']');
        }
        Expr::Call(_, fields, _) => {
            s.push('{');
            for (i, field) in fields.iter().enumerate() {
                let Expr::NamedArg(name, value, _) = field else {
                    unreachable!("state literal fields are named")
                };
                if i > 0 {
                    s.push(',');
                }
                q(name, s);
                s.push(':');
                state_literal(value, s);
            }
            s.push('}');
        }
        Expr::None(_) => s.push_str("null"),
        _ => unreachable!("state expectations contain only literals"),
    }
}

#[cfg(test)]
#[test]
fn a_name_expectation_compares_the_whole_accessible_name() {
    let parsed =
        crate::tests("test \"remove\"\n  expect name \"remove\" == \"Remove item\"\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op": "expect-name", "target": "remove", "value": "Remove item", "line": 2})
    );
    for op in ["!=", "contains", ">="] {
        let source = format!("test \"remove\"\n  expect name \"remove\" {op} \"Remove\"\n");
        let error = crate::tests(&source).unwrap_err();
        assert!(error.message.contains("=="), "{error:?}");
    }
}

#[cfg(test)]
#[test]
fn an_ios_background_interval_is_a_real_time_test_step() {
    let parsed = crate::tests("test \"resume\" on ios\n  background 1250\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op":"background", "ms":1250, "line":2})
    );
    for ms in ["", "-1", "0.5", "2147483648"] {
        assert!(crate::tests(&format!("test \"t\"\n  background {ms}\n")).is_err());
    }
    assert!(crate::tests("test \"t\"\n  perf\n    background 100\n").is_err());
}

#[cfg(test)]
#[test]
fn rotate_names_the_interface_orientation() {
    for orientation in [
        "portrait",
        "portraitUpsideDown",
        "landscapeLeft",
        "landscapeRight",
    ] {
        let parsed =
            crate::tests(&format!("test \"turn\" on ios\n  rotate {orientation}\n")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
        assert_eq!(
            json[0]["steps"][0],
            serde_json::json!({"op":"rotate", "orientation":orientation, "line":2})
        );
    }
    for invalid in ["", "faceUp", "landscape-left", "portrait extra"] {
        assert!(
            crate::tests(&format!("test \"turn\"\n  rotate {invalid}\n")).is_err(),
            "{invalid}"
        );
    }
}

#[cfg(test)]
#[test]
fn a_session_step_names_the_label_the_driver_switches_to() {
    // expo/exact#2342: a link's `target` window is read in the same test.
    let parsed = crate::tests(
        "test \"settings\" on macos\n  session settings\n  session \"window-2\"\n  session main\n",
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op":"session", "label":"settings", "line":2},
            {"op":"session", "label":"window-2", "line":3},
            {"op":"session", "label":"main", "line":4},
        ])
    );
    let e = crate::tests("test \"t\"\n  session\n").unwrap_err();
    assert!(
        e.message.starts_with("`session` takes a session's label"),
        "{e}"
    );
    for bad in [
        "  session \"\"",
        "  session main extra",
        "  perf\n    session settings",
    ] {
        assert!(
            crate::tests(&format!("test \"t\"\n{bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[cfg(test)]
#[test]
fn keyboard_height_and_await_keyboard_steps_parse_and_refuse_wall_wait_in_perf() {
    let parsed = crate::tests(
        "test \"keys\"\n  keyboard height 291\n  keyboard height 0\n  keyboard height 12.5\n  keyboard height clear\n  await keyboard overlap\n  await keyboard no overlap\n  perf\n    keyboard height 250\n",
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op":"keyboard-height", "points":291, "line":2},
            {"op":"keyboard-height", "points":0, "line":3},
            {"op":"keyboard-height", "points":12.5, "line":4},
            {"op":"keyboard-height", "clear":true, "line":5},
            {"op":"await-keyboard", "overlap":true, "line":6},
            {"op":"await-keyboard", "overlap":false, "line":7},
            {"op":"perf", "steps":[{"op":"keyboard-height", "points":250, "line":9}], "line":8},
        ])
    );
    for bad in [
        "  keyboard",
        "  keyboard height",
        "  keyboard height -1",
        "  keyboard height 10 extra",
        "  keyboard height clear extra",
        "  await",
        "  await keyboard",
        "  await keyboard no",
        "  await keyboard overlap extra",
        "  perf\n    await keyboard overlap",
        "  perf\n    await keyboard no overlap",
    ] {
        assert!(
            crate::tests(&format!("test \"t\"\n{bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[cfg(test)]
#[test]
fn a_test_carries_the_line_of_its_test_word() {
    let parsed =
        crate::tests("size 1280x800\n\ntest \"a\"\n  tap \"x\"\n\ntest \"b\"\n  tap \"y\"\n")
            .unwrap();
    let json: serde_json::Value = serde_json::from_str(&crate::tests_json(&parsed)).unwrap();
    assert_eq!(json[0]["line"], 3);
    assert_eq!(json[1]["line"], 6);
    // The inherited launch line keeps the file's line, not the test's.
    assert_eq!(json[0]["steps"][0]["line"], 1);
}
