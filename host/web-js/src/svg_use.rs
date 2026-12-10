//! SVG `id`s that a `use` in the plan can clone into its shadow tree: Chrome
//! cannot match `#exact-root#exact-root .cN` across that boundary. Static
//! `symbol` subtrees without `@media` rules keep both inline `style` (for inline
//! precedence over site stylesheets) and a dedicated `inline_class` omitted from
//! `#exact-root#exact-root{…}` and emitted only under [`SELECTOR`], so the DOM
//! element keeps its `class` attribute while Rust SSR's `runtime_style`
//! preserves its inline `style` before activation. Non-`symbol` `use` targets
//! (and `symbol` nodes governed by `@media`) carry `data-exact-use` and mirror
//! their static classes and `@media` rules under [`SELECTOR`], preserving their
//! light-DOM `(2, 1, 0)` specificity and CSS cascade before and after JS
//! activates.

use crate::style;
use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, NodesRow, Plan};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

/// How a node participates in SVG `<use>` shadow-tree cloning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    None,
    /// Inside an SVG `<symbol>`: static styles go inline when no `@media` rule
    /// governs the node.
    Symbol,
    /// Inside a non-`<symbol>` SVG element that a `<use>` can clone.
    Target,
}

/// Prefix selector for shadow-copied SVG nodes with specificity `(2, 0, 0)`,
/// matching `#exact-root#exact-root` so `&.cN` and `[data-exact-media="M"]`
/// keep `(2, 1, 0)` specificity inside `<use>` shadow trees without matching
/// elements outside `data-exact-use`. `:where([data-exact-use])` adds zero
/// specificity while keeping `page-style.mjs` token pruning; `:not(#_#a)`
/// matches every element (no element holds two distinct IDs) at `(2, 0, 0)`
/// per CSS Selectors Level 4.
pub(crate) const SELECTOR: &str = ":where([data-exact-use]):not(#_#a)";

fn has_url_call(v: &str) -> bool {
    v.as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"url("))
}

/// Style rows that accept an SVG `url(#…)` reference (host/web `element_svg.rs`).
pub(crate) fn can_url_ref(id: StyleId) -> bool {
    matches!(
        id,
        StyleId::Fill
            | StyleId::Stroke
            | StyleId::ClipPath
            | StyleId::SvgMask
            | StyleId::Filter
            | StyleId::MarkerStart
            | StyleId::MarkerMid
            | StyleId::MarkerEnd
    )
}

pub(crate) struct UseTargets {
    any: bool,
    has_literal_id: bool,
    ids: HashSet<String>,
    classes: BTreeSet<String>,
    /// Classes dedicated to inline-styled `<symbol>` nodes (`ci_<hash>`): kept in
    /// `Em::classes` for DOM `class` identity and modes/schemes/tinted-image scans,
    /// and emitted only under [`SELECTOR`], never inside `#exact-root#exact-root{…}`,
    /// so Rust SSR's `runtime_style` preserves their inline `style` before JS activates.
    inline_classes: BTreeSet<String>,
    inline_class_at: HashMap<String, String>,
    media: BTreeSet<usize>,
}

impl UseTargets {
    pub(crate) fn new(plan: &Plan) -> Self {
        let (mut any, mut has_literal_id, mut ids) = (false, false, HashSet::new());
        for row in plan.nodes.iter() {
            let kind = NodeType::from_wire(row.node_type);
            if kind.is_some_and(|t| t.is_svg_element())
                && row.bindings.iter().map(|b| plan.binding(b)).any(|b| {
                    b.kind == BindingKind::Prop
                        && b.id == PropId::Id as u16
                        && style::binding_literal(plan, &b)
                            .and_then(|v| v.as_str().map(str::to_string))
                            .is_some_and(|s| !s.is_empty())
                })
            {
                has_literal_id = true;
            }
            if kind != Some(NodeType::SvgUse) {
                continue;
            }
            let Some(b) = (row.bindings.iter().map(|b| plan.binding(b)))
                .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Href as u16)
            else {
                continue;
            };
            match style::literal(plan, plan.code(b.expr)) {
                Some(v) => {
                    if let Some(id) = v.as_str().and_then(|s| s.trim().strip_prefix('#')) {
                        ids.insert(id.to_string());
                    }
                }
                None => any = true,
            }
        }
        Self {
            any,
            has_literal_id,
            ids,
            classes: BTreeSet::new(),
            inline_classes: BTreeSet::new(),
            inline_class_at: HashMap::new(),
            media: BTreeSet::new(),
        }
    }

    pub(crate) fn style_uses_sr(&self, plan: &Plan, id: StyleId, code: &[u8]) -> bool {
        style::can_be(plan, code, &has_url_call) || (self.has_literal_id && can_url_ref(id))
    }

    pub(crate) fn prop_helper(
        &self,
        node_type: NodeType,
        prop: PropId,
        is_link: bool,
    ) -> &'static str {
        if self.has_literal_id && node_type.is_svg_element() && prop == PropId::Href && !is_link {
            "Pr"
        } else {
            "P"
        }
    }

    /// Whether a dynamic style row or SVG `href` can reference a rewritten element id.
    pub(crate) fn can_refer(&self, plan: &Plan) -> bool {
        plan.nodes.iter().any(|row| {
            let svg = NodeType::from_wire(row.node_type).is_some_and(|t| t.is_svg_element());
            row.bindings
                .iter()
                .map(|b| plan.binding(b))
                .any(|b| match b.kind {
                    BindingKind::Style => {
                        style::literal(plan, plan.code(b.expr)).is_none()
                            && (style::can_be(plan, plan.code(b.expr), &has_url_call)
                                || (self.has_literal_id
                                    && StyleId::from_bit(u32::from(b.id)).is_some_and(can_url_ref)))
                    }
                    BindingKind::Prop => {
                        self.has_literal_id
                            && svg
                            && b.id == PropId::Href as u16
                            && style::literal(plan, plan.code(b.expr)).is_none()
                    }
                })
        })
    }

    /// Intern a `ci_<hash>` class name dedicated to an inline-styled `<symbol>` node
    /// so it stays strictly disjoint from regular `c_<hash>` `#exact-root#exact-root`
    /// classes of the same CSS text.
    pub(crate) fn inline_class(
        &mut self,
        css: &str,
        classes: &mut Vec<(String, String)>,
        used_names: &mut HashMap<String, String>,
    ) -> String {
        if let Some(name) = self.inline_class_at.get(css) {
            return name.clone();
        }
        let name = crate::class_hash::alloc_class_name(css, true, used_names);
        classes.push((name.clone(), css.to_string()));
        self.inline_class_at.insert(css.to_string(), name.clone());
        self.inline_classes.insert(name.clone());
        name
    }

    pub(crate) fn is_inline_class(&self, name: &str) -> bool {
        self.inline_classes.contains(name)
    }

    pub(crate) fn matches(&self, plan: &Plan, row: &NodesRow) -> bool {
        if !self.any && self.ids.is_empty() {
            return false;
        }
        let Some(b) = (row.bindings.iter().map(|b| plan.binding(b)))
            .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Id as u16)
        else {
            return false;
        };
        match style::literal(plan, plan.code(b.expr)) {
            Some(v) => self.any || v.as_str().is_some_and(|s| self.ids.contains(s)),
            None => true,
        }
    }

    /// Whether node `i` is inside a `symbol` or an SVG element a `use` can
    /// clone (walking up via `parent_of`). `Symbol` takes precedence over
    /// `Target`.
    pub(crate) fn scope(
        &self,
        plan: &Plan,
        i: u32,
        parent_of: impl Fn(u32) -> Option<u32>,
    ) -> Scope {
        let (mut at, mut target) = (Some(i), false);
        let mut depth = 0usize;
        while let Some(n) = at {
            depth += 1;
            debug_assert!(depth <= plan.nodes.len(), "node parent cycle");
            let row = &plan.node(exact_plan::NodesId(n));
            let ty = NodeType::from_wire(row.node_type);
            if ty == Some(NodeType::SvgSymbol) {
                return Scope::Symbol;
            }
            if ty.is_some_and(|t| t == NodeType::Svg || t.is_svg_element())
                && self.matches(plan, row)
            {
                target = true;
            }
            at = parent_of(n);
        }
        if target {
            Scope::Target
        } else {
            Scope::None
        }
    }

    /// Mark a `symbol` or `use`-targeted element for shadow-tree CSS matching,
    /// recording its static class and `@media` id when present.
    pub(crate) fn mark(
        &mut self,
        class: Option<&str>,
        media: Option<usize>,
        attrs: &mut Vec<(String, String)>,
    ) {
        if let Some(name) = class {
            self.classes.insert(name.to_string());
        }
        if let Some(id) = media {
            debug_assert!(id >= 1, "data-exact-media ids are 1-based");
            self.media.insert(id);
        }
        if class.is_some() || media.is_some() {
            attrs.push(("data-exact-use".into(), String::new()));
        }
    }

    pub(crate) fn has_media(&self, id: usize) -> bool {
        self.media.contains(&id)
    }

    pub(crate) fn write_classes(&self, out: &mut String, classes: &[(String, String)]) {
        debug_assert!(
            self.inline_classes.is_subset(&self.classes),
            "every inline symbol class must be marked for shadow-tree emission"
        );
        if self.classes.is_empty() {
            return;
        }
        let by_name: HashMap<&str, &str> = classes
            .iter()
            .map(|(name, css)| (name.as_str(), css.as_str()))
            .collect();
        out.push_str(SELECTOR);
        out.push('{');
        for name in &self.classes {
            let css = by_name
                .get(name.as_str())
                .expect("recorded class name in Em::classes");
            let _ = write!(out, "&.{name}{{{css}}}");
        }
        out.push('}');
    }
}

#[cfg(test)]
mod tests {
    use super::SELECTOR;

    #[test]
    fn use_targets_emit_shadow_matchable_classes_without_breaking_cascade() {
        let with_use = contract::compile(
            "component App\n  view\n    svg width=80 height=40\n      defs\n        path id=\"lit\" d=\"M0 0 L10 10\" fill=\"#f97316\" cursor=\"grab\"\n        path id=\"unused\" d=\"M0 0 L10 10\" fill=\"#2563eb\" cursor=\"wait\"\n      use href=\"#lit\" cursor=\"pointer\"\n",
        )
        .unwrap();
        let out = crate::emit::emit(&with_use, false, false).unwrap();
        assert!(!out.js.contains("cursor:grab;"), "{}", out.js);
        assert!(out.js.contains("\"data-exact-use\":\"\""), "{}", out.js);
        let use_block = out
            .css
            .split_once(&format!("{SELECTOR}{{"))
            .and_then(|(_, rest)| rest.split_once("}}"))
            .map(|(block, _)| block)
            .expect(&out.css);
        assert!(
            use_block.contains("&.c")
                && use_block.contains("cursor:grab;")
                && !use_block.contains("cursor:wait;"),
            "{}",
            out.css
        );
        assert!(out.nodes.contains("data-exact-use"), "{}", out.nodes);

        let dynamic_use = contract::compile(
            "component App\n  state target = \"#slice\"\n  view\n    main\n      svg id=\"chart\" width=80 height=40 opacity=0.25\n        @media (min-width: 600px)\n          opacity=1\n        defs\n          path id=\"slice\" d=\"M0 0 L10 10\" cursor=\"crosshair\"\n        use href=target cursor=\"pointer\"\n",
        )
        .unwrap();
        let dyn_out = crate::emit::emit(&dynamic_use, false, false).unwrap();
        assert!(!dyn_out.js.contains("opacity:0.25;"), "{}", dyn_out.js);
        assert!(
            dyn_out.css.contains(&format!(
                "@media (min-width:600px){{#exact-root#exact-root [data-exact-media=\"1\"],{SELECTOR}[data-exact-media=\"1\"]{{opacity:1;}}}}"
            )),
            "{}",
            dyn_out.css
        );

        let no_use = contract::compile(
            "component App\n  view\n    svg width=80 height=40\n      path id=\"lit\" d=\"M0 0 L10 10\" cursor=\"grab\"\n",
        )
        .unwrap();
        let plain = crate::emit::emit(&no_use, false, false).unwrap();
        assert!(!plain.css.contains("data-exact-use"), "{}", plain.css);
        assert!(!plain.css.contains(SELECTOR), "{}", plain.css);
        assert!(!plain.js.contains("data-exact-use"), "{}", plain.js);
    }

    #[test]
    fn symbol_keeps_inline_static_styles_unless_media_governs_and_keeps_mode_class() {
        let sym = contract::compile(
            "component App\n  state clicks = 0\n  action hit\n    clicks = clicks + 1\n  view\n    svg width=80 height=80 viewBox=\"0 0 80 80\"\n      symbol id=\"sym\" viewBox=\"0 0 40 40\"\n        path d=\"M0 0 H40 V40 H0 Z\" fill=\"none\" pointer-events=\"all\"\n      use href=\"#sym\" x=20 y=20 width=40 height=40 press=hit\n",
        )
        .unwrap();
        let out = crate::emit::emit(&sym, false, false).unwrap();
        assert!(
            out.js
                .contains("\"style\":\"fill:none;pointer-events:all;\""),
            "{}",
            out.js
        );
        assert!(
            !out.js.contains("\"path\",0,"),
            "symbol path lost its DOM class:\n{}",
            out.js
        );
        let (sym_root, sym_tail) = out
            .css
            .split_once(&format!("}}{SELECTOR}{{"))
            .expect(&out.css);
        assert!(
            !sym_root.contains("pointer-events:all;") && sym_tail.contains("pointer-events:all;"),
            "symbol inline class must live only under SELECTOR:\n{}",
            out.css
        );
        assert!(out.nodes.contains("data-exact-use"), "{}", out.nodes);

        let slice_sym = contract::compile(
            "style Slice\n  fill = \"#2563eb\"\n\ncomponent App\n  state clicks = 0\n  action hit\n    clicks = clicks + 1\n  view\n    svg width=80 height=80 viewBox=\"0 0 80 80\"\n      symbol id=\"sym\" viewBox=\"0 0 40 40\"\n        path d=\"M0 0 H40 V40 H0 Z\" class=Slice\n      use href=\"#sym\" x=20 y=20 width=40 height=40 press=hit\n",
        )
        .unwrap();
        let slice_out = crate::emit::emit(&slice_sym, false, false).unwrap();
        assert!(
            slice_out.js.contains("\"style\":\"fill:#2563ebff;\"")
                && !slice_out.js.contains("\"path\",0,"),
            "{}",
            slice_out.js
        );
        let (slice_root, slice_tail) = slice_out
            .css
            .split_once(&format!("}}{SELECTOR}{{"))
            .expect(&slice_out.css);
        assert!(
            !slice_root.contains("fill:#2563ebff;") && slice_tail.contains("fill:#2563ebff;"),
            "{}",
            slice_out.css
        );

        let sym_media = contract::compile(
            "component App\n  view\n    svg width=80 height=80 viewBox=\"0 0 80 80\"\n      symbol id=\"sym\" viewBox=\"0 0 40 40\"\n        foreignObject width=40 height=40\n          view opacity=0.25\n            @media (min-width: 600px)\n              opacity=1\n      use href=\"#sym\" width=40 height=40\n",
        )
        .unwrap();
        let media_out = crate::emit::emit(&sym_media, false, false).unwrap();
        assert!(!media_out.js.contains("opacity:0.25;"), "{}", media_out.js);
        assert!(
            media_out.css.contains(&format!(
                "@media (min-width:600px){{#exact-root#exact-root [data-exact-media=\"1\"],{SELECTOR}[data-exact-media=\"1\"]{{opacity:1;}}}}"
            )),
            "{}",
            media_out.css
        );

        let sym_modes = contract::compile(
            "theme\n  ink = \"#111111\"\n\ncomponent App\n  view\n    svg width=80 height=80 viewBox=\"0 0 80 80\"\n      symbol id=\"sym\" viewBox=\"0 0 40 40\"\n        path d=\"M0 0 H40 V40 H0 Z\" fill=\"ink\" pointer-events=\"all\"\n      use href=\"#sym\" width=40 height=40\n",
        )
        .unwrap();
        let modes_out = crate::emit::emit(&sym_modes, false, true).unwrap();
        assert!(
            modes_out.js.contains("fill:var(--x-ink);")
                && modes_out.js.contains("pointer-events:all;")
                && modes_out.css.contains("fill:var(--x-ink);"),
            "js:\n{}\ncss:\n{}",
            modes_out.js,
            modes_out.css
        );

        // A themed symbol path keeps its mode class out of `#exact-root#exact-root{…}`
        // so Rust SSR's `runtime_style` preserves its inline `style`, while an
        // outside sibling with identical CSS keeps its own `#exact-root#exact-root` class.
        let themed_sym = contract::compile(
            "theme\n  ink = \"#111111\"\n\ncomponent App\n  view\n    main color-scheme=\"light\"\n      svg width=80 height=80 viewBox=\"0 0 80 80\"\n        symbol id=\"sym\" viewBox=\"0 0 40 40\"\n          path d=\"M0 0 H40 V40 H0 Z\" fill=\"ink\" cursor=\"crosshair\"\n        path d=\"M40 0 H80 V40 H40 Z\" fill=\"ink\" cursor=\"crosshair\"\n        use href=\"#sym\" width=40 height=40\n",
        )
        .unwrap();
        let themed_out = crate::emit::emit(&themed_sym, false, false).unwrap();
        let (root_block, tail) = themed_out
            .css
            .split_once(&format!("}}{SELECTOR}{{"))
            .expect(&themed_out.css);
        assert!(
            tail.contains("cursor:crosshair;--xi2:0;"),
            "themed symbol class missing under SELECTOR:\n{}",
            themed_out.css
        );
        // The symbol class (`ci_*`) and outside sibling class (`c_*`) must stay disjoint so
        // SSR strips only the non-symbol element's inline style.
        let sym_class = tail
            .split_once("&.")
            .and_then(|(_, rest)| rest.split_once('{'))
            .map(|(name, _)| name)
            .expect(tail);
        assert!(sym_class.starts_with("ci_"), "{sym_class}: {tail}");
        assert!(
            !root_block.contains(&format!(".{sym_class}{{")),
            "inline symbol class .{sym_class} leaked into #exact-root#exact-root:\n{}",
            themed_out.css
        );
        assert!(
            root_block.contains("cursor:crosshair;--xi2:0;"),
            "outside sibling lost its #exact-root#exact-root class:\n{}",
            themed_out.css
        );

        // An unrelated dynamic `<use href>` must not stop HTML inside a named
        // SVG's `foreignObject` from lowering conditional styles to `Pc`, while
        // HTML inside `<symbol>` stays unlowered.
        let fo_target = contract::compile(
            "component App\n  state tone = \"off\"\n  state target = \"#other\"\n  view\n    main id=\"dashboard\"\n      svg id=\"chart\" width=120 height=40\n        defs\n          path id=\"other\" d=\"M0 0 H10 V10 H0 Z\"\n        foreignObject x=0 y=0 width=120 height=40\n          text \"Hello\" id=\"label\" color=(tone == \"on\" ? \"#0000ff\" : \"#000000\")\n        use href=target\n",
        )
        .unwrap();
        let fo_out = crate::emit::emit(&fo_target, false, false).unwrap();
        assert!(
            fo_out.js.contains("Pc("),
            "foreignObject HTML in Scope::Target must still lower to Pc:\n{}",
            fo_out.js
        );
        let fo_symbol = contract::compile(
            "component App\n  state tone = \"off\"\n  view\n    svg width=120 height=40\n      symbol id=\"sym\" viewBox=\"0 0 120 40\"\n        foreignObject x=0 y=0 width=120 height=40\n          text \"Hello\" color=(tone == \"on\" ? \"#0000ff\" : \"#000000\")\n      use href=\"#sym\"\n",
        )
        .unwrap();
        let fo_sym_out = crate::emit::emit(&fo_symbol, false, false).unwrap();
        assert!(
            !fo_sym_out.js.contains("Pc("),
            "foreignObject HTML in Scope::Symbol must not lower to Pc:\n{}",
            fo_sym_out.js
        );
    }
}
