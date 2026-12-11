//! Static `@media` CSS rule projection and deduplication for the web JS target
//! (LLP 1048.003 D3, reopened 2026-11-30, expo/exact#2256).

use exact_kernel::{NodeRef, NodeType, StyleId, StyleMask, StyleProps};
use exact_plan::{NodesId, Plan};
use exact_runner::bridge;
use exact_web::host::template::{
    button_size_words, is_native_button, mark_padding, media_face_rows, Parts,
};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

/// Deduplicated table of `@media` rule sets emitted into `app.css` after `.cN`
/// and before `:hover` / `:focus-visible` looks.
#[derive(Default)]
pub(crate) struct Table {
    sets: Vec<(Vec<(String, String)>, bool)>,
    index: HashMap<(Vec<(String, String)>, bool), usize>,
    node_ids: BTreeMap<u32, usize>,
}

impl Table {
    /// Intern a node's media rules, recording its plan node id and returning
    /// the 1-based `data-exact-media` id when non-empty.
    pub(crate) fn intern(
        &mut self,
        node: u32,
        rules: &[(String, String)],
        is_root: bool,
    ) -> Option<usize> {
        let entries: Vec<(String, String)> = rules
            .iter()
            .filter(|(_, decls)| !decls.is_empty())
            .cloned()
            .collect();
        if entries.is_empty() {
            return None;
        }
        let key = (entries, is_root);
        let at = match self.index.get(&key) {
            Some(at) => *at,
            None => {
                let at = self.sets.len();
                self.sets.push(key.clone());
                self.index.insert(key, at);
                at
            }
        };
        let id = at + 1;
        self.node_ids.insert(node, id);
        Some(id)
    }

    /// The `data-exact-media` ids with a rule that `declares`.
    pub(crate) fn ids<'a>(
        &'a self,
        declares: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = usize> + 'a {
        let sets = self.sets.iter().enumerate();
        sets.filter(move |(_, (entries, _))| entries.iter().any(|(_, decls)| declares(decls)))
            .map(|(at, _)| at + 1)
    }

    /// Each node's `data-exact-media` id, for the node table (`node_table.rs`).
    pub(crate) fn node_ids(&self) -> &BTreeMap<u32, usize> {
        &self.node_ids
    }

    /// Emit all `@media` blocks in source cascade order.
    pub(crate) fn css(&self, use_targets: &crate::svg_use::UseTargets) -> String {
        let mut out = String::new();
        for (i, (entries, is_root)) in self.sets.iter().enumerate() {
            let id = i + 1;
            let in_use = use_targets.has_media(id);
            for (raw_cond, decls) in entries {
                if decls.is_empty() {
                    continue;
                }
                let (cond, pseudo) = raw_cond
                    .split_once('\0')
                    .unwrap_or((raw_cond.as_str(), ""));
                let selector = format!("#exact-root#exact-root [data-exact-media=\"{id}\"]{pseudo}");
                if in_use {
                    let use_sel = crate::svg_use::SELECTOR;
                    let _ = write!(
                        out,
                        "@media {cond}{{{selector},{use_sel}[data-exact-media=\"{id}\"]{pseudo}{{{decls}}}}}"
                    );
                } else {
                    let _ = write!(out, "@media {cond}{{{selector}{{{decls}}}}}");
                }
                if pseudo.is_empty() && decls.contains("outline-style:revert;") {
                    out.push_str(&exact_web::host::template::media_outline_revert_rules(
                        cond, &selector,
                    ));
                }
                if *is_root && pseudo.is_empty() {
                    let canvas = crate::canvas::rule(decls);
                    if !canvas.is_empty() {
                        let _ = write!(out, "@media {cond}{{{canvas}}}");
                    }
                }
            }
        }
        out
    }
}

/// Style rows that write the same CSS property in a `@media` cascade
/// (`Top`/`AnchorTop` -> `top`, `Bottom`/`AnchorBottom` -> `bottom`).
fn cascade_peer(style: StyleId) -> Option<StyleId> {
    match style {
        StyleId::Top => Some(StyleId::AnchorTop),
        StyleId::AnchorTop => Some(StyleId::Top),
        StyleId::Bottom => Some(StyleId::AnchorBottom),
        StyleId::AnchorBottom => Some(StyleId::Bottom),
        _ => None,
    }
}

fn same_cascade_row(a: StyleId, b: StyleId) -> bool {
    a == b || cascade_peer(a) == Some(b)
}

/// Populate `parts.media` for plan node `node_idx` from `plan.media`, lowering each rule's
/// literal style rows through `exact_web::css::css_text_relative_media` (preserving theme sentinels
/// for `modes.rs` substitution, explicit CSS-wide keywords like `unset`, and press-timing rows
/// for the node's `:active` press properties).
///
/// A native button's rule also carries its semantic face layout tokens (`media_face_rows`) and
/// says each size or padding word its rows write, a clear included, as `--exact-said-<word>: ;`.
/// neutral.css reads that token as it reads the marks `element.rs` writes for a literal row: an
/// attribute cannot follow the window's width.
pub(crate) fn populate(
    plan: &Plan,
    node_idx: usize,
    node: NodeRef<'_>,
    bound_press: StyleMask,
    parts: &mut Parts,
) -> Result<(), String> {
    let rows = plan.media_for(NodesId(node_idx as u32));
    if rows.is_empty() {
        return Ok(());
    }
    let native_button = is_native_button(node.node_type, node.props);
    let mut node_press = bound_press;
    for (id, _) in exact_web::css::PRESS_ROWS {
        if node.style.mask.has(id)
            && (id != StyleId::PressScale || exact_web::css::press_composes(node.style))
        {
            node_press.set(id);
        }
    }
    let fonts = exact_web::host::template::font_names(plan);
    let keyframes = bridge::keyframes(plan);
    for m in rows {
        let mut patch = StyleProps::default();
        let mut clears = Vec::new();
        let mut written = StyleMask::default();
        for row in m.bindings.iter().map(|b| plan.binding(b)) {
            let v = crate::style::literal(plan, plan.code(row.expr))
                .ok_or_else(|| format!("node {node_idx}: `@media` row must be literal"))?;
            // The rule's last declaration of a row is the one it holds, as the
            // runner applies them in order (`fold_into_doc`).
            let style = if bridge::unsets(row.id, &v) {
                // A form the browser has no counterpart for clears nothing (LLP 1123 D17)
                let style = StyleId::from_bit(row.id as u32);
                if let Some(style) = style {
                    patch.clear(StyleMask::of(style));
                    if let Some(peer) = cascade_peer(style) {
                        patch.clear(StyleMask::of(peer));
                    }
                }
                if let Some(style) =
                    style.filter(|s| exact_web::css::browserless_form(*s).is_none())
                {
                    // An empty value clears as `unset` does: a declaration
                    // with no value is invalid, and the browser drops it.
                    let kw = (v.as_str().map(str::trim)).filter(|kw| !kw.is_empty());
                    clears.retain(|(c, _)| !same_cascade_row(*c, style));
                    clears.push((style, kw.unwrap_or("unset").to_string()));
                }
                style
            } else {
                let style = if m.state == exact_plan::MEDIA_STATE_FOCUS_VISIBLE {
                    bridge::set_look_style(
                        &mut patch,
                        exact_kernel::LOOK_FOCUS_VISIBLE,
                        row.id,
                        row.written,
                        &v,
                        plan,
                    )
                } else {
                    bridge::set_binding_style(&mut patch, &row, &v, plan)
                }
                .map_err(|e| format!("node {node_idx}: `@media` style error: {e:?}"))?;
                if let Some(peer) = cascade_peer(style) {
                    patch.clear(StyleMask::of(peer));
                }
                clears.retain(|(c, _)| !same_cascade_row(*c, style));
                Some(style)
            };
            if let Some(style) = style.filter(|_| native_button && row.written) {
                written.set(style);
            }
        }
        let _ = keyframes.resolve(&mut patch.animation);
        let _ = keyframes.resolve(&mut patch.rare.exit_animation);
        let (mut css, skipped) =
            exact_web::css::css_text_relative_media(&patch, &fonts, node_press);
        // A rule's forms with no browser counterpart are warned for with the node's own (LLP 1123 D17)
        (parts.skipped).extend(
            (skipped.into_iter())
                .filter(|s| s.reason == exact_web::css::NO_BROWSER_FORM)
                .map(|s| (s.row.name().to_string(), s.reason)),
        );
        // A side's clear names the property the rule's values would: the
        // logical one where the rule writes its pair logically (`patch`).
        // A cleared side is written, so an unmarked pair is not taken for
        // one its author left unsaid.
        if patch.mask.has(StyleId::ControlSize)
            && exact_web::css::control_size::touch_floor(match patch.get(StyleId::ControlSize) {
                exact_kernel::RowValue::Enum(s) => s,
                _ => "",
            })
            .is_none()
        {
            css.push_str("--exact-touch-floor:initial;");
        }
        let cleared_ids: Vec<StyleId> = clears.iter().map(|(style, _)| *style).collect();
        for (style, _) in &clears {
            patch.written.set(*style);
        }
        for (style, kw) in clears {
            match style {
                StyleId::ControlSize | StyleId::ControlCornerStyle => {
                    css.push_str(&crate::style::clear_css(style, false, false));
                }
                StyleId::Scale if node_press.has(StyleId::PressScale) => {
                    css.push_str("--exact-scale:1;--exact-scale-y:1;");
                }
                _ => {
                    let property = exact_web::css::inline_side(&patch, style)
                        .map_or_else(|| crate::style::css_property(style), String::from);
                    let value = match style {
                        // `outline-style: unset` computes to `none` and hides the UA `:focus-visible`
                        // ring; `revert` restores the browser's ring over a base `outline="none"`.
                        StyleId::OutlineStyle => "revert",
                        StyleId::TextDecorationColor => {
                            "var(--exact-decoration-current,currentcolor)"
                        }
                        _ => kw.as_str(),
                    };
                    let _ = write!(css, "{property}:{value};");
                    if style == StyleId::ObjectFit {
                        css.push_str("--exact-tint-size:100% 100%;");
                    }
                    if style == StyleId::Transition && !node_press.is_empty() {
                        css.push_str("--exact-press-timing:initial;");
                    }
                }
            }
        }
        if native_button && m.state == exact_plan::MEDIA_STATE_BASE {
            media_face_rows(&patch, &cleared_ids, &mut css);
            for word in button_size_words(written) {
                let _ = write!(css, "--exact-said-{word}: ;");
            }
        }
        let cond = m.to_css();
        let key = match m.state_pseudo() {
            "" => cond,
            pseudo => format!("{cond}\0{pseudo}"),
        };
        parts.media.push((key, css));
    }
    Ok(())
}

/// Rewrites each `dst` custom-property copy in `css` to match the final `src`
/// declaration after `modes.rs` substitutes `var()` into `calc()` expressions.
/// When `append_missing` is true, appends copies that were not yet present.
/// When `skip_wide` is true, leaves CSS-wide clears (`unset`/`initial`/…) alone
/// so an unregistered custom property keeps its explicit `initial` reset.
fn refresh_copies(css: &mut String, pairs: &[(&str, &str)], append_missing: bool, skip_wide: bool) {
    let mut updated = Vec::new();
    for &(src, dst) in pairs {
        if let Some(value) = css
            .split(';')
            .rev()
            .find_map(|decl| decl.strip_prefix(src))
            .filter(|v| {
                !skip_wide
                    || !matches!(
                        v.trim(),
                        "unset" | "initial" | "inherit" | "revert" | "revert-layer"
                    )
            })
        {
            updated.push((dst, value.to_string()));
        }
    }
    if updated.is_empty() {
        return;
    }
    let mut out = String::with_capacity(css.len());
    let mut seen = vec![false; updated.len()];
    for decl in css.split_inclusive(';') {
        if let Some((i, (dst, value))) = updated
            .iter()
            .enumerate()
            .find(|(_, (dst, _))| decl.starts_with(dst))
        {
            seen[i] = true;
            out.push_str(dst);
            out.push_str(value);
            out.push(';');
        } else {
            out.push_str(decl);
        }
    }
    if append_missing {
        for (is_seen, (dst, value)) in seen.into_iter().zip(updated) {
            if !is_seen {
                out.push_str(dst);
                out.push_str(&value);
                out.push(';');
            }
        }
    }
    *css = out;
}

/// Refreshes bare buttons' inline padding copies (for a checked menu's mark
/// column, `mark_padding`) on both their base class and `@media` rules, keeps
/// native buttons' `--exact-button-*-gap` copies in sync with rewritten gap
/// declarations, and projects `font-size` on `select`/`input` controls that
/// declare `-exact-control-size` (clamping authored sizes to
/// `--exact-control-floor` and yielding implied sizes to
/// `--exact-control-size-used`, LLP 1069.011.001 D8, LLP 1104 D3). Runs after
/// `modes.rs` writes its tokens' `var()`s.
pub(crate) fn mark(plan: &Plan, parts: &mut [Option<Parts>]) {
    const MARK_PADDING: [(&str, &str); 3] = [
        ("padding-left:", "--exact-padding-left:"),
        ("padding-right:", "--exact-padding-right:"),
        ("padding-inline-start:", "--exact-padding-inline-start:"),
    ];
    const BUTTON_GAP: [(&str, &str); 2] = [
        ("row-gap:", "--exact-button-row-gap:"),
        ("column-gap:", "--exact-button-column-gap:"),
    ];
    debug_assert_eq!(plan.nodes.len(), parts.len(), "one part per node");
    for (i, (node, p)) in plan.nodes.iter().zip(parts).enumerate() {
        let Some(part) = p.as_mut() else {
            continue;
        };
        if matches!(part.tag.as_str(), "input" | "select")
            && exact_web::css::control_size::has_control_size(plan, NodesId(i as u32))
        {
            let written_font = node
                .bindings
                .iter()
                .map(|b| plan.binding(b))
                .filter(|b| {
                    b.kind == exact_plan::BindingKind::Style
                        && b.id == StyleId::FontSize as u16
                        && crate::style::binding_literal(plan, b).is_some()
                })
                .last()
                .is_some_and(|b| b.written);
            part.css = exact_web::css::control_size::control_font_size(&part.css, written_font);
            for (cond, decls) in &mut part.media {
                if !cond.contains('\0') {
                    *decls = exact_web::css::control_size::clamp_font_size(decls);
                }
            }
        }
        match NodeType::from_wire(node.node_type) {
            Some(NodeType::Pressable) => {
                refresh_copies(&mut part.css, &MARK_PADDING, true, false);
                for (cond, decls) in &mut part.media {
                    if cond.contains('\0') {
                        continue;
                    }
                    let copies = mark_padding(decls);
                    let start = copies.contains("--exact-padding-inline-start:");
                    let both = copies.contains("--exact-padding-left:")
                        && copies.contains("--exact-padding-right:");
                    // A rule names its pair's sides one way (`exact_web::css::inline_side`).
                    debug_assert!(!(start && both), "{decls}");
                    decls.push_str(&copies);
                    // neutral.css reads a physical side's copy before the logical
                    // start's, so a rule voids the copies of the other form that the
                    // class or an earlier rule wrote. A logical start then holds in
                    // either direction, and a clear of both physical sides leaves the
                    // mark the sheet's padding, as the same clear alone does.
                    if start {
                        decls.push_str(
                            "--exact-padding-left:initial;--exact-padding-right:initial;",
                        );
                    }
                    if both {
                        decls.push_str("--exact-padding-inline-start:initial;");
                    }
                }
            }
            Some(NodeType::Control) if part.props.contains_key("data-button-style") => {
                refresh_copies(&mut part.css, &BUTTON_GAP, false, true);
                for (cond, decls) in &mut part.media {
                    if !cond.contains('\0') {
                        refresh_copies(decls, &BUTTON_GAP, false, true);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn emits_deduplicated_media_css_after_base_before_hover_with_root_canvas_and_unset() {
        let plan = contract::compile(
            r##"component App
  view
    column testId="root" background-color="#ffffff" padding=12
      @media (min-width: 900px)
        background-color="#111111"
        padding=32
      button testId="a" background-color="#222222" padding-left=8
        @media (min-width: 900px)
          padding-left=24
          border-left-width="unset"
        :hover
          background-color="#333333"
        text "A"
      button testId="b" background-color="#222222" padding-left=8
        @media (min-width: 900px)
          padding-left=24
          border-left-width="unset"
        :hover
          background-color="#333333"
        text "B"
"##,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let base_at = out
            .css
            .find("#exact-root#exact-root{.c")
            .expect("base class block");
        let media_at = out
            .css
            .find("@media (min-width:900px){#exact-root#exact-root [data-exact-media=\"1\"]")
            .expect("media rule for root");
        let hover_at = out.css.find(":hover").expect("hover look rule");
        assert!(
            base_at < media_at,
            "media must follow base classes: {}",
            out.css
        );
        assert!(
            media_at < hover_at,
            "media must precede :hover looks: {}",
            out.css
        );
        // Root background-color mirrors onto :root canvas rule inside @media.
        assert!(
            out.css.contains(
                "@media (min-width:900px){:root{--exact-root-background:rgba(17,17,17,1);}}"
            ),
            "root canvas mirror missing: {}",
            out.css
        );
        // Two buttons with identical media rules share data-exact-media="2" (no "3").
        assert!(
            out.css.contains("[data-exact-media=\"2\"]")
                && !out.css.contains("[data-exact-media=\"3\"]"),
            "media rule sets should deduplicate: {}",
            out.css
        );
        // `unset` emits an explicit CSS declaration.
        assert!(
            out.css.contains("border-left-width:unset;"),
            "unset declaration missing: {}",
            out.css
        );
        // `.gen/nodes.json` records each plan node's 1-based `data-exact-media` id.
        let nodes: serde_json::Value = serde_json::from_str(&out.nodes).unwrap();
        let media = nodes["media"].as_object().expect("media table");
        assert_eq!(media.len(), 3, "{nodes}");
        let ids: Vec<u64> = media.values().map(|v| v.as_u64().unwrap()).collect();
        assert_eq!(ids.iter().filter(|&&id| id == 1).count(), 1, "{nodes}");
        assert_eq!(ids.iter().filter(|&&id| id == 2).count(), 2, "{nodes}");
    }

    #[test]
    fn substitutes_theme_tokens_inside_media_rules() {
        let plan = contract::compile(
            r##"theme
  surface = "light-dark(#ffffff, #101010)"
  accent = "light-dark(#0055cc, #66aaff)"

component App
  view
    box testId="panel" background-color="surface"
      @media (min-width: 900px)
        background-color="accent"
      text "Themed"
"##,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            out.css.contains(
                "@media (min-width:900px){#exact-root#exact-root [data-exact-media=\"1\"]"
            ),
            "media rule missing: {}",
            out.css
        );
        assert!(
            out.css.contains("light-dark(") || out.css.contains("var(--"),
            "theme token resolution missing: {}",
            out.css
        );
    }

    #[test]
    fn marks_written_button_sizes_and_padding_once_per_rule() {
        let plan = contract::compile(
            r#"component App
  view
    column
      button "Native"
        @media (min-width: 900px)
          height="unset"
          max-height=56
          width=80
          padding=4
        @media (min-width: 1200px)
          width=100
      box
        @media (min-width: 900px)
          height="unset"
          max-height=56
          width=80
          padding=4
"#,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let declarations: Vec<_> = out
            .css
            .split("@media ")
            .skip(1)
            .map(|rule| {
                rule.splitn(3, '{')
                    .nth(2)
                    .unwrap()
                    .split('}')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(declarations.len(), 3, "{}", out.css);
        assert!(declarations[0].contains("height:unset;"), "{}", out.css);
        assert!(declarations[1].contains("width:100px;"), "{}", out.css);
        assert!(declarations[2].contains("height:unset;"), "{}", out.css);
        assert_eq!(
            declarations
                .iter()
                .map(|rule| {
                    rule.split(';')
                        .filter(|part| part.starts_with("--exact-said-"))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>(),
            [
                vec![
                    "--exact-said-width: ",
                    "--exact-said-height: ",
                    "--exact-said-max-height: ",
                    "--exact-said-padding-inline: ",
                    "--exact-said-padding-block: ",
                ],
                vec!["--exact-said-width: "],
                vec![],
            ],
            "{}",
            out.css,
        );
    }

    /// A rule's clear of a side clears the property its value would
    /// declare: a logical side's logical one, so right to left it clears
    /// the start side, as the kernel does, and a physical side's own. An
    /// empty value clears as `unset` does.
    #[test]
    fn a_clear_of_a_side_names_the_property_its_value_would() {
        for (sides, clear, cleared, other) in [
            (
                "padding-inline-start=16 padding-inline-end=8",
                "padding-inline-start",
                "padding-inline-start:unset;",
                "padding-left",
            ),
            (
                "padding-left=16",
                "padding-left",
                "padding-left:unset;",
                "padding-inline",
            ),
        ] {
            for value in ["unset", ""] {
                let plan = contract::compile(&format!(
                    "component App\n  view\n    column direction=\"rtl\" {sides}\n      @media (min-width: 900px)\n        {clear}=\"{value}\"\n      text \"a\"\n"
                ))
                .unwrap();
                let css = crate::emit::emit(&plan, false, false).unwrap().css;
                let media = &css[css.find("@media (min-width:900px)").expect(&css)..];
                assert!(media.contains(cleared), "{value:?}: {css}");
                assert!(!media.contains(other), "{value:?}: {css}");
            }
        }
    }

    /// A bare button's rule copies its inline padding, a clear included,
    /// where a checked menu's mark column adds to it (neutral.css), as its
    /// class does. A start the rule writes logically voids the copies of the
    /// class's physical sides, which the mark reads first.
    #[test]
    fn a_bare_buttons_rule_copies_its_padding_for_the_menu_mark() {
        // The custom properties `node`'s `@media` rule writes, joined.
        let copies = |node: &str, base: &str, rule: &str| {
            let plan = contract::compile(&format!(
                "component App\n  view\n    {node} {base}\n      @media (min-width: 700px)\n        {rule}\n      text \"Go\"\n"
            ))
            .unwrap();
            let css = crate::emit::emit(&plan, false, false).unwrap().css;
            let media = &css[css.find("@media (min-width:700px)").expect(&css)..];
            let declarations = media.split('}').next().unwrap().split(['{', ';']);
            let copied: Vec<_> = declarations
                .filter(|d| d.starts_with("--exact-padding-"))
                .collect();
            copied.join(" ")
        };
        let bare = "button appearance=\"none\"";
        let (start8, start40) = ("padding-inline-start=8", "padding-inline-start=40");
        let voided = "--exact-padding-left:initial --exact-padding-right:initial";
        let logical = format!("--exact-padding-inline-start:40px {voided}");
        assert_eq!(copies(bare, start8, start40), logical);
        assert_eq!(copies(bare, "padding=8", start40), logical);
        let cleared = format!("--exact-padding-inline-start:unset {voided}");
        assert_eq!(
            copies(bare, "padding=8", "padding-inline-start=\"\""),
            cleared
        );
        assert_eq!(copies(bare, "padding=8", "padding-inline-end=40"), "");
        let physical = copies(bare, "padding-left=8", "padding-left=40");
        assert_eq!(physical, "--exact-padding-left:40px");
        assert_eq!(copies("column", start8, start40), "");
    }

    /// The mark copies a rule's padding as the rule declares it, so a
    /// development build copies a token's `var()`, not its sentinel.
    #[test]
    fn the_marks_copy_of_a_rules_token_math_is_its_declaration() {
        let plan = contract::compile("theme\n  gutter = \"12px\"\n\ncomponent App\n  view\n    button appearance=\"none\" padding=8\n      @media (min-width: 700px)\n        padding-inline-start=\"calc(gutter * 2)\"\n      text \"Go\"\n").unwrap();
        for (dev, start) in [(false, "24px"), (true, "calc((var(--x-gutter)) * 2)")] {
            let css = crate::emit::emit(&plan, false, dev).unwrap().css;
            let media = &css[css.find("@media (min-width:700px)").expect(&css)..];
            let rule = media.split('}').next().unwrap();
            assert!(
                rule.contains(&format!("{{padding-inline-start:{start};")),
                "{css}"
            );
            let copy = format!(";--exact-padding-inline-start:{start};");
            assert!(rule.contains(&copy), "{css}");
        }
    }

    /// A rule that writes both physical sides, a clear included, leaves the
    /// mark nothing of an earlier rule's logical start.
    #[test]
    fn a_later_rules_physical_sides_void_an_earlier_logical_start() {
        // The mark's custom properties once every rule matches, the later
        // declaration of each winning.
        let marked = |rules: &str| {
            let plan = contract::compile(&format!(
                "component App\n  view\n    button appearance=\"none\" padding=8\n{rules}      text \"Go\"\n"
            ))
            .unwrap();
            let css = crate::emit::emit(&plan, false, false).unwrap().css;
            let mut held = std::collections::BTreeMap::new();
            for rule in css.split("@media ").skip(1) {
                let declarations = rule.splitn(3, '{').nth(2).unwrap().split('}').next();
                for d in declarations.unwrap().split(';') {
                    if let Some((name, value)) = d.split_once(':') {
                        if name.starts_with("--exact-padding-") {
                            held.insert(name.to_string(), value.to_string());
                        }
                    }
                }
            }
            held
        };
        let start = "      @media (min-width: 700px)\n        padding-inline-start=40\n";
        for clear in ["padding=\"unset\"", "padding=12"] {
            let later = format!("      @media (min-width: 800px)\n        {clear}\n");
            assert_eq!(
                marked(&format!("{start}{later}")),
                marked(&later),
                "{clear}"
            );
        }
    }

    /// A rule's last declaration of a side is the one it holds, a value or
    /// a clear, as CSS and the runner have it.
    #[test]
    fn a_rules_last_declaration_of_a_side_wins() {
        for (rows, held, gone) in [
            (
                "padding-inline-start=\"unset\"\n        padding=12",
                "padding-inline-start:12px;",
                "unset",
            ),
            (
                "padding=12\n        padding-inline-start=\"unset\"",
                "padding-inline-start:unset;",
                "padding-inline-start:12px",
            ),
            (
                "padding-left=\"unset\"\n        padding=12",
                "padding-left:12px;",
                "unset",
            ),
        ] {
            let plan = contract::compile(&format!(
                "component App\n  view\n    column direction=\"rtl\"\n      @media (min-width: 900px)\n        {rows}\n      text \"a\"\n"
            ))
            .unwrap();
            let css = crate::emit::emit(&plan, false, false).unwrap().css;
            let media = &css[css.find("@media (min-width:900px)").expect(&css)..];
            assert!(media.contains(held), "{rows}: {css}");
            assert!(!media.contains(gone), "{rows}: {css}");
        }
    }

    #[test]
    fn box_transform_and_media_overrides_emit_css_without_row_collision() {
        let plan = contract::compile(
            r#"component App
  view
    column
      box width=100 height=40 transform="skewX(-3deg) scaleY(106%)" transform-origin="50% 0"
      box width=100 height=40 transform="skewX(3grad) scaleY(106%)"
      box width=100 height=40 transform="skewX(5deg) translateX(1in)"
      box width=100 height=40 transform="skewX(10deg)"
        @media (min-width: 600px)
          transform="skewX(-3deg)"
      box width=100 height=40 transform="skewX(10deg)"
        @media (min-width: 600px)
          transform="none"
"#,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let awning = exact_kernel::svg::TransformList::parse("skewX(-3deg) scaleY(1.06)")
            .unwrap()
            .css();
        let grad = exact_kernel::svg::TransformList::parse("skewX(2.7deg) scaleY(1.06)")
            .unwrap()
            .css();
        let inch = exact_kernel::svg::TransformList::parse("skewX(5deg) translateX(96px)")
            .unwrap()
            .css();
        assert!(
            out.css.contains(&format!("transform:{awning};")),
            "missing awning transform ({awning}): {}",
            out.css
        );
        assert!(
            out.css.contains(&format!("transform:{grad};")),
            "missing grad transform ({grad}): {}",
            out.css
        );
        assert!(
            out.css.contains(&format!("transform:{inch};")),
            "missing 1in transform ({inch}): {}",
            out.css
        );
        assert!(
            out.css.contains("transform:skewX(10deg);"),
            "base transform should stay on transform row: {}",
            out.css
        );
        assert!(
            out.css
                .contains("@media (min-width:600px){#exact-root#exact-root [data-exact-media=\"1\"]{transform:skewX(-3deg);}}"),
            "missing @media skewX: {}",
            out.css
        );
        assert!(
            out.css
                .contains("@media (min-width:600px){#exact-root#exact-root [data-exact-media=\"2\"]{transform:none;}}"),
            "missing @media none: {}",
            out.css
        );
    }

    #[test]
    fn media_outline_unset_emits_revert_and_decoration_color_unset_uses_decoration_current() {
        let plan = contract::compile(
            r##"component App
  action go
    let x = 0
  view
    column
      button "Go" appearance="none" outline="none" text-decoration-color="#0000ff" press=go
        @media (min-width: 600px)
          outline="unset"
          text-decoration-color="unset"
"##,
        )
        .unwrap();
        let css = crate::emit::emit(&plan, false, false).unwrap().css;
        let media = &css[css.find("@media (min-width:600px)").expect(&css)..];
        assert!(media.contains("outline-style:revert;"), "{media}");
        assert!(
            media.contains(
                "[data-exact-media=\"1\"]:where([data-exact-held~=focus-visible]:not(:focus-visible)"
            ),
            "held focus-visible companion rule missing: {media}"
        );
        assert!(media.contains("outline-style:auto;"), "{media}");
        assert!(!media.contains("outline-style:unset"), "{media}");
        assert!(
            media.contains("text-decoration-color:var(--exact-decoration-current,currentcolor);"),
            "{media}"
        );
    }

    #[test]
    fn media_control_size_clear_and_medium_project_custom_properties() {
        let plan = contract::compile(
            r#"component App
  view
    column
      select -exact-control-size="large"
        @media (min-width: 600px)
          -exact-control-size = "unset"
        option "One" value="a"
      button "Go" -exact-control-size="small"
        @media (min-width: 600px)
          -exact-control-size = "medium"
"#,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let media = &out.css[out.css.find("@media (min-width:600px)").expect(&out.css)..];
        assert!(
            !media.contains("control-size:unset"),
            "control-size must project through custom properties: {media}"
        );
        assert!(
            media.contains("--exact-control-font-size:initial;--exact-touch-floor:initial;"),
            "unset must reset control-size custom properties to initial: {media}"
        );
        assert!(
            media.contains("--exact-control-font-size:1rem;--exact-touch-floor:initial;"),
            "medium must set 1rem and clear touch-floor: {media}"
        );
    }

    #[test]
    fn native_button_media_emits_face_layout_rows_and_resets_base_overrides() {
        let plan = contract::compile(
            r#"component App
  view
    column
      button testId="to-column"
        @media (min-width: 900px)
          flex-direction="column"
          gap=4
          text-align="left"
          white-space="nowrap"
        image "symbol:star"
        text "Star"
      button testId="to-row" flex-direction="column" white-space="nowrap" text-align="left" gap=6
        @media (min-width: 900px)
          flex-direction="row"
          white-space="normal"
          text-align="unset"
          gap="unset"
        image "symbol:star"
        text "Star"
"#,
        )
        .unwrap();
        let css = crate::emit::emit(&plan, false, false).unwrap().css;
        let media = &css[css.find("@media (min-width:900px)").expect(&css)..];
        let mut rules = media.split("@media (min-width:900px)").skip(1);
        let to_column = rules.next().expect("to-column rule");
        for needle in [
            "flex-direction:column;",
            "--exact-button-leading-areas:\"image\" \"space\" \"title\";",
            "--exact-button-trailing-areas:\"title\" \"space\" \"image\";",
            "--exact-button-row-gap:4px;--exact-button-row-space:\"\";",
            "--exact-button-column-gap:4px;--exact-button-column-space:\"\";",
            "--exact-button-space-height:var(--exact-button-row-gap,1em);",
            "--exact-button-stacked:1;",
            "--exact-button-align:start;",
            "--exact-button-title-min:0px;",
        ] {
            assert!(to_column.contains(needle), "missing {needle}: {to_column}");
        }
        let to_row = rules.next().expect("to-row rule");
        for needle in [
            "flex-direction:row;",
            "--exact-button-leading-areas:\"image space title\";",
            "--exact-button-stacked:initial;",
            "--exact-button-title-min:initial;",
            "--exact-button-align:initial;",
            "--exact-button-row-gap:initial;--exact-button-row-space:\" \";",
            "--exact-button-column-gap:initial;--exact-button-column-space:\" \";",
        ] {
            assert!(to_row.contains(needle), "missing {needle}: {to_row}");
        }
    }

    #[test]
    fn bare_button_class_mark_padding_and_native_gap_follow_rewritten_token_math() {
        let dev_plan = contract::compile(
            "theme\n  gutter = \"12px\"\n\ncomponent App\n  view\n    column\n      button appearance=\"none\" padding-left=\"calc(gutter * 2)\"\n        text \"Item\"\n      button gap=\"calc(gutter * 2)\"\n        @media (min-width: 900px)\n          gap=\"calc(gutter * 3)\"\n        image \"symbol:star\"\n        text \"Star\"\n",
        )
        .unwrap();
        for (dev, twice, thrice) in [
            (false, "24px", "36px"),
            (
                true,
                "calc((var(--x-gutter)) * 2)",
                "calc((var(--x-gutter)) * 3)",
            ),
        ] {
            let css = crate::emit::emit(&dev_plan, false, dev).unwrap().css;
            assert!(
                css.contains(&format!("padding-left:{twice};")),
                "dev={dev}: {css}"
            );
            assert!(
                css.contains(&format!("--exact-padding-left:{twice};")),
                "dev={dev}: {css}"
            );
            assert!(
                css.contains(&format!("--exact-button-row-gap:{twice};")),
                "dev={dev}: {css}"
            );
            assert!(
                css.contains(&format!("--exact-button-row-gap:{thrice};")),
                "dev={dev}: {css}"
            );
            assert!(
                !css.contains("1400000") && !css.contains("700000"),
                "sentinel leaked in dev={dev}: {css}"
            );
        }
        let dir =
            std::env::temp_dir().join(format!("exact-web-js-mark-padding-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("app.forma"),
            "forma t\n\naxes\n  density = compact | cozy\n\ntheme\n  gutter = 8px\n    when density=cozy: 16px\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  view\n    button appearance=\"none\" padding-left=\"calc(gutter * 2)\"\n      text \"Item\"\n",
        )
        .unwrap();
        let varying_plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let css = crate::emit::emit(&varying_plan, false, false).unwrap().css;
        assert!(
            css.contains("--exact-padding-left:calc((var(--x-gutter)) * 2);"),
            "{css}"
        );
        assert!(!css.contains("1400000") && !css.contains("700000"), "{css}");
    }

    #[test]
    fn media_transition_on_pressable_emits_press_timing_and_preserves_base_cascade() {
        let plan = contract::compile(
            r#"component App
  state on = false
  action go
    on = not on
  view
    column
      button appearance="none" testId="media-only" press=go
        :active
          translate="0px 5px"
        @media (min-width: 900px)
          transition="translate 280ms linear"
        text "Media only"
      button appearance="none" testId="override" press=go transition="translate 180ms ease-in"
        :active
          translate="0px 5px"
        @media (min-width: 600px)
          transition="translate 320ms linear"
        @media (min-width: 900px)
          transition=""
        @media (min-width: 1200px)
          transition="none"
        text "Override"
      button appearance="none" testId="bound" press=go
        :active
          translate=(on ? "0px 5px" : "0px 2px")
        @media (min-width: 900px)
          transition="translate 240ms ease"
        text "Bound"
"#,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            out.css
                .contains(r#"--exact-press-timing:{"translate":[280.0,0.0,"linear"]};"#),
            "media-only missing press timing:\n{}",
            out.css
        );
        assert!(
            out.css
                .contains(r#"--exact-press-timing:{"translate":[180.0,0.0,"ease-in"]};"#),
            "base timing must stay in class stylesheet when @media overrides it:\n{}",
            out.css
        );
        assert!(
            !out.js
                .contains(r#"--exact-press-timing:{\"translate\":[180.0,0.0,\"ease-in\"]}"#),
            "base timing must not lift inline above @media:\n{}",
            out.js
        );
        assert!(
            out.css
                .contains(r#"--exact-press-timing:{"translate":[320.0,0.0,"linear"]};"#),
            "media override missing press timing:\n{}",
            out.css
        );
        assert!(
            out.css.contains("--exact-press-timing:initial;"),
            "media unset must clear press timing:\n{}",
            out.css
        );
        assert!(
            out.css.contains("--exact-press-timing:{};"),
            "media none must emit empty press timing:\n{}",
            out.css
        );
        assert!(
            out.css
                .contains(r#"--exact-press-timing:{"translate":[240.0,0.0,"ease"]};"#),
            "bound :active press row must emit @media press timing:\n{}",
            out.css
        );
        // Media transition patches must not clobber unmentioned base translate axes.
        let media = &out.css[out.css.find("@media ").expect(&out.css)..];
        assert!(
            !media.contains("--exact-translate-x:0px;"),
            "media transition must not overwrite base translate axes:\n{media}"
        );
    }

    #[test]
    fn media_object_fit_unset_resets_tint_size() {
        let plan = contract::compile(
            r#"component App
  view
    image "assets/a.png" -exact-tint-color="currentcolor" object-fit="cover" width=16 height=16 alt=""
      @media (min-width: 900px)
        object-fit="unset"
"#,
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let media = &out.css[out.css.find("@media ").expect(&out.css)..];
        assert!(
            media.contains("object-fit:unset;--exact-tint-size:100% 100%;"),
            "media object-fit=unset must reset --exact-tint-size:\n{media}"
        );
    }

    #[test]
    fn media_clear_before_later_row_or_anchor_inset_does_not_win() {
        // Button clear followed by shorthand padding lets the later padding win.
        let button_plan = contract::compile(
            r#"component App
  view
    button
      @media (min-width: 900px)
        padding-top="unset"
        padding=8
      text "Go"
"#,
        )
        .unwrap();
        let button_css = crate::emit::emit(&button_plan, false, false).unwrap().css;
        let media = &button_css[button_css
            .find("@media (min-width:900px)")
            .expect(&button_css)..];
        assert!(media.contains("padding-top:8px;"), "{media}");
        assert!(!media.contains("padding-top:unset"), "{media}");

        // Clear after shorthand padding keeps the later clear.
        let reverse_plan = contract::compile(
            r#"component App
  view
    button
      @media (min-width: 900px)
        padding=8
        padding-top="unset"
      text "Go"
"#,
        )
        .unwrap();
        let reverse_css = crate::emit::emit(&reverse_plan, false, false).unwrap().css;
        let rev_media = &reverse_css[reverse_css
            .find("@media (min-width:900px)")
            .expect(&reverse_css)..];
        assert!(rev_media.contains("padding-top:unset;"), "{rev_media}");
        assert!(!rev_media.contains("padding-top:8px;"), "{rev_media}");

        // Multiple shorthand/longhand clear-before-row pairs in `@media` keep authored order.
        let pairs_plan = contract::compile(
            r#"component App
  view
    column
      @media (min-width: 900px)
        margin-left="unset"
        margin=12
        border-top-width="unset"
        border="1px solid #111111"
        row-gap="unset"
        gap=10
      text "a"
"#,
        )
        .unwrap();
        let pairs_css = crate::emit::emit(&pairs_plan, false, false).unwrap().css;
        let pairs_media = &pairs_css[pairs_css
            .find("@media (min-width:900px)")
            .expect(&pairs_css)..];
        assert!(pairs_media.contains("margin-left:12px;"), "{pairs_media}");
        assert!(
            pairs_media.contains("border-top-width:1px;"),
            "{pairs_media}"
        );
        assert!(pairs_media.contains("row-gap:10px;"), "{pairs_media}");
        assert!(
            !pairs_media.contains("unset"),
            "earlier clears must be overridden by later shorthand rows:\n{pairs_media}"
        );

        // Cascade peer (`Top`/`AnchorTop`, `Bottom`/`AnchorBottom`) resolves clears in authored order.
        assert!(super::same_cascade_row(
            exact_kernel::StyleId::Top,
            exact_kernel::StyleId::AnchorTop
        ));
        assert!(super::same_cascade_row(
            exact_kernel::StyleId::Bottom,
            exact_kernel::StyleId::AnchorBottom
        ));
        assert!(!super::same_cascade_row(
            exact_kernel::StyleId::Top,
            exact_kernel::StyleId::Bottom
        ));
    }

    #[test]
    fn emits_capability_reduced_motion_and_pseudo_state_media_rules_without_code_vary() {
        let plan = contract::compile(
            r##"component App
  view
    column
      button "Tap" appearance="none" background-color="#111111" padding=8
        @media (hover: hover)
          :hover
            background-color="#222222"
          :focus-visible
            outline="2px solid #0055cc"
          :active
            opacity=0.8
        @media (min-width: 900px) and not (pointer: fine)
          padding=16
        @media (prefers-reduced-motion: reduce)
          transition="none"
"##,
        )
        .unwrap();
        assert!(!exact_runner::viewport_reads::Reads::of_code(&plan).any());
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            out.css.contains(
                "@media (hover:hover){#exact-root#exact-root [data-exact-media=\"1\"]:hover{background-color:rgba(34,34,34,1);}}"
            ),
            "hover media rule missing:\n{}",
            out.css
        );
        assert!(
            out.css.contains(
                "@media (hover:hover){#exact-root#exact-root [data-exact-media=\"1\"]:focus-visible{"
            ),
            "focus-visible media rule missing:\n{}",
            out.css
        );
        assert!(
            out.css.contains(
                "@media (hover:hover){#exact-root#exact-root [data-exact-media=\"1\"]:active{opacity:0.8;}}"
            ),
            "active media rule missing:\n{}",
            out.css
        );
        assert!(
            out.css.contains(
                "@media (min-width:900px) and (not (pointer:fine)){#exact-root#exact-root [data-exact-media=\"1\"]{"
            ),
            "combined negated pointer media rule missing:\n{}",
            out.css
        );
        assert!(
            out.css.contains(
                "@media (prefers-reduced-motion:reduce){#exact-root#exact-root [data-exact-media=\"1\"]{transition:none;}}"
            ),
            "reduced-motion media rule missing:\n{}",
            out.css
        );
    }
}
