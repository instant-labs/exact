//! Per-page `.xdN` dynamic style extraction, class-covered declaration
//! stripping, and deterministic re-interning for served JavaScript pages.

use super::{declarations, runtime_style, unescape, Classes};
use std::borrow::Cow;
use std::collections::HashMap;

/// Extract the `<style data-exact-dyn>...</style>` element from `held`,
/// returning `(held_without_dyn, Some(dyn_element))` when present.
pub(super) fn extract_dyn_style(held: &str) -> (Cow<'_, str>, Option<&str>) {
    const OPEN: &str = "<style data-exact-dyn>";
    const CLOSE: &str = "</style>";
    let Some(start) = held.find(OPEN) else {
        return (Cow::Borrowed(held), None);
    };
    let body_start = start + OPEN.len();
    let Some(rel_end) = held[body_start..].find(CLOSE) else {
        return (Cow::Borrowed(held), None);
    };
    let end = body_start + rel_end + CLOSE.len();
    let mut stripped = String::with_capacity(held.len() - (end - start));
    stripped.push_str(&held[..start]);
    stripped.push_str(&held[end..]);
    (Cow::Owned(stripped), Some(&held[start..end]))
}

/// Extract `<style data-exact-dyn>...</style>` from `held`, returning
/// `(held_without_dyn, map)` where `map` maps each `xdN` class name to its raw
/// CSS declaration list.
fn split_dyn_style(held: &str) -> (Cow<'_, str>, HashMap<String, String>) {
    const OPEN: &str = "<style data-exact-dyn>";
    const CLOSE: &str = "</style>";
    const RULE_PREFIX: &str = "#exact-root#exact-root .xd";
    let mut rules = HashMap::new();
    let Some(start) = held.find(OPEN) else {
        return (Cow::Borrowed(held), rules);
    };
    let body_start = start + OPEN.len();
    let Some(rel_end) = held[body_start..].find(CLOSE) else {
        return (Cow::Borrowed(held), rules);
    };
    let body = &held[body_start..body_start + rel_end];
    let after = body_start + rel_end + CLOSE.len();
    for part in body.split(RULE_PREFIX).skip(1) {
        let Some((digits, rest)) = part.split_once('{') else {
            continue;
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(decls) = rest.strip_suffix('}') else {
            continue;
        };
        let unescaped = if decls.contains("<\\/") {
            decls.replace("<\\/", "</")
        } else {
            decls.to_owned()
        };
        rules.insert(format!("xd{digits}"), unescaped);
    }
    let mut stripped = String::with_capacity(held.len() - (after - start));
    stripped.push_str(&held[..start]);
    stripped.push_str(&held[after..]);
    (Cow::Owned(stripped), rules)
}

#[derive(Default)]
struct DynInterner {
    by_css: HashMap<String, usize>,
    rules: Vec<String>,
}

impl DynInterner {
    fn intern(&mut self, css: &str) -> String {
        let normalized = css.trim();
        let id = if let Some(&existing) = self.by_css.get(normalized) {
            existing
        } else {
            let next = self.rules.len() + 1;
            self.by_css.insert(normalized.to_owned(), next);
            self.rules.push(normalized.to_owned());
            next
        };
        format!("xd{id}")
    }

    fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    fn write_style(&self, out: &mut String) {
        use std::fmt::Write as _;
        out.push_str("<style data-exact-dyn>");
        for (idx, decls) in self.rules.iter().enumerate() {
            let safe = decls.replace("</", "<\\/");
            let _ = write!(out, "#exact-root#exact-root .xd{}{{{safe}}}", idx + 1);
        }
        out.push_str("</style>");
    }
}

/// The render host's document (`root` and `held`) as the JavaScript runtime
/// adopts it: an element with one of the stylesheet's static classes keeps only
/// the residual declarations that class does not carry (matching
/// `runtime_style_of` in `direct.rs` byte for byte), re-interned into
/// `<style data-exact-dyn>` in document order, and no element carries the view
/// ids only the wasm runtime reads — a link keeps an empty `data-view`, as the
/// runtime's own links have, which the shell's link rules select.
pub(super) fn for_runtime_pair(
    out_root: &mut String,
    out_held: &mut String,
    root: &str,
    held: &str,
    classes: &Classes,
) {
    let (held_stripped, old_dyn) = split_dyn_style(held);
    let mut new_dyn = DynInterner::default();
    for_runtime_with_dyn(out_root, root, classes, &old_dyn, &mut new_dyn);
    for_runtime_with_dyn(out_held, &held_stripped, classes, &old_dyn, &mut new_dyn);
    if !new_dyn.is_empty() {
        new_dyn.write_style(out_held);
    }
}

#[cfg(test)]
pub(super) fn for_runtime(out: &mut String, root: &str, classes: &Classes) {
    let old_dyn = HashMap::new();
    let mut new_dyn = DynInterner::default();
    for_runtime_with_dyn(out, root, classes, &old_dyn, &mut new_dyn);
}

fn for_runtime_with_dyn(
    out: &mut String,
    root: &str,
    classes: &Classes,
    old_dyn: &HashMap<String, String>,
    new_dyn: &mut DynInterner,
) {
    out.reserve(root.len());
    let mut rest = root;
    let mut attrs: Vec<(&str, Option<&str>)> = Vec::new();
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        rest = &rest[lt..];
        // A comment ends at `-->`; any other tag at its first `>` (the
        // document escapes `>` and `"` in attribute values).
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|at| at + 3)
        } else {
            rest.find('>').map(|at| at + 1)
        };
        let Some(end) = end else { break };
        let tag = &rest[..end];
        rest = &rest[end..];
        if tag.starts_with("</") || tag.starts_with("<!") {
            out.push_str(tag);
            continue;
        }
        start_tag(out, tag, classes, old_dyn, new_dyn, &mut attrs);
    }
    out.push_str(rest);
}

/// Residual declarations of `css` not already carried by `class` (when `class`
/// is a static stylesheet class), or `css` as-is when `class` is absent or
/// unknown.
fn residual_css(classes: &Classes, class: Option<&str>, css: &str) -> String {
    let Some(carried) = class.and_then(|class| classes.0.get(class)) else {
        return css.trim().to_owned();
    };
    let mut rest = String::new();
    for d in declarations(css).filter(|d| !carried.iter().any(|c| c == d)) {
        rest.push_str(d);
        rest.push(';');
    }
    rest
}

/// One start tag, as [`for_runtime_pair`] writes it; `attrs` is scratch.
fn start_tag<'t>(
    out: &mut String,
    tag: &'t str,
    classes: &Classes,
    old_dyn: &HashMap<String, String>,
    new_dyn: &mut DynInterner,
    attrs: &mut Vec<(&'t str, Option<&'t str>)>,
) {
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\n');
    let body = tag.trim_start_matches('<').trim_end_matches('>');
    let (body, close) = match body.strip_suffix('/') {
        Some(body) => (body, "/"),
        None => (body, ""),
    };
    let name_end = body.bytes().position(space).unwrap_or(body.len());
    attrs.clear();
    let mut rest = &body[name_end..];
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let stop = rest
            .bytes()
            .position(|b| b == b'=' || space(b))
            .unwrap_or(rest.len());
        let name = &rest[..stop];
        rest = &rest[stop..];
        if let Some(value) = rest.strip_prefix("=\"") {
            let Some(q) = value.find('"') else {
                return out.push_str(tag);
            };
            attrs.push((name, Some(&value[..q])));
            rest = &value[q + 1..];
        } else if rest.starts_with('=') {
            // An unquoted value: not what the document writes.
            return out.push_str(tag);
        } else {
            attrs.push((name, None));
        }
    }
    let class = attrs.iter().find(|(name, _)| *name == "class");
    let class = class.and_then(|(_, value)| *value);
    out.push('<');
    out.push_str(&body[..name_end]);
    for &(name, value) in attrs.iter() {
        match (name, value) {
            // The shell styles a link by `a[data-view]` (the runtime's
            // links carry an empty one); no other element needs its id.
            ("data-view", _) if &body[..name_end] == "a" => {
                out.push_str(" data-view");
                continue;
            }
            ("data-view", _) => continue,
            ("class", Some(raw_class)) if !old_dyn.is_empty() => {
                let mut static_tokens: Vec<&str> = Vec::new();
                let mut dyn_css: Option<&str> = None;
                for tok in raw_class.split_ascii_whitespace() {
                    if let Some(css) = old_dyn.get(tok) {
                        dyn_css = Some(css.as_str());
                    } else {
                        static_tokens.push(tok);
                    }
                }
                if let Some(css) = dyn_css {
                    let base = static_tokens.join(" ");
                    let base_opt = (!base.is_empty()).then_some(base.as_str());
                    let residual = residual_css(classes, base_opt, css);
                    let xd = (!residual.trim().is_empty()).then(|| new_dyn.intern(&residual));
                    match (base_opt, xd.as_deref()) {
                        (Some(b), Some(x)) => {
                            out.push_str(" class=\"");
                            out.push_str(b);
                            out.push(' ');
                            out.push_str(x);
                            out.push('"');
                        }
                        (Some(b), None) => {
                            out.push_str(" class=\"");
                            out.push_str(b);
                            out.push('"');
                        }
                        (None, Some(x)) => {
                            out.push_str(" class=\"");
                            out.push_str(x);
                            out.push('"');
                        }
                        (None, None) => {}
                    }
                    continue;
                }
            }
            ("style", Some(css)) if runtime_style(classes, class, &unescape(css), out) => {
                continue;
            }
            _ => {}
        }
        out.push(' ');
        out.push_str(name);
        if let Some(value) = value {
            out.push_str("=\"");
            out.push_str(value);
            out.push('"');
        }
    }
    out.push_str(close);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{body_js, classes, Js};
    use crate::Rendered;

    #[test]
    fn for_runtime_pair_strips_class_covered_xd_declarations_and_reinterns_residuals() {
        let shell = "<style>#exact-root#exact-root{.c_71cccf52{position:sticky;top:0rem;}.c_1234abcd{display:flex;}}</style>";
        let classes = classes(shell);
        let raw_root = "<header id=\"site-header\" class=\"c_71cccf52 xd1\" data-view=\"1\"></header><div class=\"c_1234abcd xd2\" data-view=\"2\"></div><span class=\"xd3\" data-view=\"3\"></span>";
        let raw_held = "<div hidden></div><style data-exact-dyn>#exact-root#exact-root .xd1{position:sticky;top:0rem;}#exact-root#exact-root .xd2{display:flex;opacity:0.5;}#exact-root#exact-root .xd3{opacity:0.5;}</style>";
        let (mut root, mut held) = (String::new(), String::new());
        for_runtime_pair(&mut root, &mut held, raw_root, raw_held, &classes);
        assert_eq!(
            root,
            "<header id=\"site-header\" class=\"c_71cccf52\"></header><div class=\"c_1234abcd xd1\"></div><span class=\"xd1\"></span>"
        );
        assert_eq!(
            held,
            "<div hidden></div><style data-exact-dyn>#exact-root#exact-root .xd1{opacity:0.5;}</style>"
        );
    }

    #[test]
    fn body_js_hoists_dyn_style_before_root_when_page_sheet_analyzed() {
        let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<style>#exact-root#exact-root{.c1{display:flex;}}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
        let js_whole = Js::of(shell).expect("shell parses");
        let js_page = Js::of(shell)
            .expect("shell parses")
            .with_rules("[]")
            .expect("empty rules parse");
        let rendered = Rendered {
            document: exact_web::document::Document {
                lang: "en".into(),
                dir: "ltr".into(),
                root: "<div class=\"c1 xd1\">hi</div>".into(),
                held: "<div hidden></div><style data-exact-dyn>#exact-root#exact-root .xd1{margin-top:1rem;}</style>".into(),
                viewport_fit: None,
                interactive_widget: None,
                head: Default::default(),
                route_title: None,
                keyframes: String::new(),
                scroll_document: false,
                hero_image: None,
                shown_views: Vec::new(),
                controls: Vec::new(),
            },
            head: "<title>App</title>".into(),
            checkpoint: "{}".into(),
            seed: None,
            digest: "0123456789abcdef".into(),
            state: Default::default(),
            settled: crate::Settled::Complete,
            activate: exact_plan::ActivatePolicy::Inferred,
            wake: String::new(),
            runtime_form: false,
            chooses_scheme: false,
            persisted_state: Default::default(),
            drew: false,
            failed: Vec::new(),
            settle_ms: 0.0,
            project_ms: 0.0,
        };
        let buffered = body_js(shell, &js_page, &rendered, false, false, None);
        let dyn_at = buffered
            .find("<style data-exact-dyn>")
            .expect("dyn style present");
        let root_at = buffered
            .find("<div id=\"exact-root\">")
            .expect("root present");
        assert!(
            dyn_at < root_at,
            "buffered page hoists dyn style before root: {buffered}"
        );
        let whole = body_js(shell, &js_whole, &rendered, false, false, None);
        let whole_dyn = whole
            .find("<style data-exact-dyn>")
            .expect("dyn style present");
        let whole_root = whole.find("<div id=\"exact-root\">").expect("root present");
        assert!(
            whole_dyn > whole_root,
            "whole-sheet page keeps dyn style in held: {whole}"
        );
    }
}
