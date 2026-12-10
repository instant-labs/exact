//! HTML-only static subtrees (`tree.js` `st()`): subtrees whose nodes are all
//! statically partitioned (`PART_STATIC_SUBTREE`), non-SVG, non-interactive, and
//! free of runtime hooks serialize to a single static HTML string at compile time.
//! During adoption, `st()` skips the entire subtree in O(1) without walking its
//! descendants; inside toggling `when`/`match` arms, it detaches and caches the
//! root DOM node on unmount for O(1) remount.

use super::{admitted_on_the_page, answers, commands, rows, sites, Em, Site};
use crate::style;
use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, NodesId, Plan, RegionKind};
use exact_web::host::template::omits_empty;
use std::collections::HashMap;
use std::fmt::Write as _;

/// Minimum descendant element count (excluding the root of the static subtree)
/// required before emitting `st()`, avoiding wrapper overhead on trivial 1-2 node leaves.
const MIN_DESCENDANTS: u32 = 3;

/// Safe non-interactive, non-raw-text HTML elements eligible inside `st()`.
const STATIC_TAGS: &[&str] = &[
    "div",
    "span",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "main",
    "aside",
    "address",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "figure",
    "figcaption",
    "blockquote",
    "pre",
    "code",
    "strong",
    "em",
    "small",
    "mark",
    "del",
    "ins",
    "sub",
    "sup",
    "b",
    "i",
    "u",
    "s",
    "abbr",
    "cite",
    "q",
    "kbd",
    "samp",
    "var",
    "dfn",
    "bdi",
    "bdo",
    "hr",
    "br",
    "wbr",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "caption",
    "colgroup",
    "col",
];

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "img"
            | "input"
            | "br"
            | "hr"
            | "meta"
            | "link"
            | "source"
            | "area"
            | "col"
            | "embed"
            | "wbr"
    )
}

fn ineligible_root_tag(tag: &str) -> bool {
    matches!(
        tag,
        "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "caption"
            | "colgroup"
            | "col"
            | "hr"
            | "br"
            | "wbr"
    )
}

fn ineligible_parent_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table" | "thead" | "tbody" | "tfoot" | "tr" | "select" | "optgroup" | "colgroup"
    )
}

fn ineligible_attr(name: &str) -> bool {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
    {
        return true;
    }
    if name.starts_with("data-x-")
        || name.starts_with("data-symbol-")
        || name.starts_with("data-app-")
    {
        return true;
    }
    if name.eq_ignore_ascii_case("partition")
        || name.eq_ignore_ascii_case("appleAllowsBackForwardNavigationGestures")
        || name.eq_ignore_ascii_case("appleAllowsMagnification")
        || name.eq_ignore_ascii_case("appleInactiveSchedulingPolicy")
    {
        return true;
    }
    matches!(
        name,
        "class"
            | "style"
            | "href"
            | "src"
            | "poster"
            | "autofocus"
            | "draggable"
            | "contextpopover"
            | "contenteditable"
            | "inert"
            | "aria-labelledby"
            | "data-hatch"
            | "data-scrolldocument"
            | "data-dropaccept"
            | "data-dropreject"
            | "data-springload"
            | "data-button-style"
            | "aria-keyshortcuts"
            | "data-exact-view"
            | "data-exact-media"
            | "data-exact-looks"
            | "data-exact-id"
            | "data-exact-on"
            | "data-exact-policy"
            | "data-exact-zi"
            | "data-exact-own-isolation"
            | "data-exact-progress"
            | "data-exact-timeline"
            | "data-exact-anim-state"
            | "data-exact-press"
            | "data-exact-hit-slop"
            | "data-exact-fit"
            | "data-exact-layout-transition"
            | "data-exact-exit-animation"
            | "data-exact-picture"
            | "data-portal"
    )
}

/// Paint-active bits from `paint.js` that can cause isolation or emit a
/// `data-exact-paint` summary (positioned, stacks, policy, isolation, root,
/// layout, flow exclusions, or button fills). Plain layout/text boxes have none.
const PAINT_ACTIVE_BITS: u32 = 1 | 2 | 4 | 64 | 128 | 256 | 512 | 1024 | 24576;

/// Escape HTML text or double-quoted attribute value, matching
/// `host/web/src/document_keys.rs::escape` and `host/web-js/dom.js::esc`.
fn escape_html(out: &mut String, text: &str, attribute: bool) -> Result<(), &'static str> {
    let mut run = 0;
    for (at, b) in text.bytes().enumerate() {
        let reference = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' if attribute => "&quot;",
            b'\r' => "&#13;",
            0 => return Err("NUL character in static subtree HTML"),
            _ => continue,
        };
        out.push_str(&text[run..at]);
        out.push_str(reference);
        run = at + 1;
    }
    out.push_str(&text[run..]);
    Ok(())
}

/// Write an attribute using the exact bare-empty convention of `document_keys.rs::attribute`
/// and `dom.js::attr`.
fn write_attr(out: &mut String, name: &str, value: &str) -> Result<(), &'static str> {
    out.push(' ');
    out.push_str(name);
    if !value.is_empty() {
        out.push_str("=\"");
        escape_html(out, value, true)?;
        out.push('"');
    }
    Ok(())
}

/// Deterministic 128-bit hex content hash for collision-checked `s_<hash>` ids.
fn static_hash32(html: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in html.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
        h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h2 ^= u64::from(b).wrapping_add(h1.rotate_left(13));
    }
    h1 ^= html.len() as u64;
    h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
    h2 ^= (html.len() as u64).rotate_left(31);
    h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    format!("{h1:016x}{h2:016x}")
}

/// Deterministic collision-checked content id (`s_<hash8>`) for a static HTML payload.
fn alloc_static_id(html: &str, used: &mut HashMap<String, String>) -> String {
    let digest = static_hash32(html);
    for len in [8usize, 12, 32] {
        let cand = format!("s_{}", &digest[..len]);
        match used.get(&cand) {
            Some(existing) if existing == html => return cand,
            None => {
                used.insert(cand.clone(), html.to_string());
                return cand;
            }
            Some(_) => continue,
        }
    }
    let mut n = 1u32;
    loop {
        let cand = format!("s_{digest}_{n}");
        if !used.contains_key(&cand) {
            used.insert(cand.clone(), html.to_string());
            return cand;
        }
        n += 1;
    }
}

/// Whether `node` sits inside a toggling `when`/`match` arm and not inside any `each` list.
/// Cacheable static subtrees detach into `StaticTemplates` on unmount for O(1) remount.
fn is_cacheable(plan: &Plan, node: u32) -> bool {
    let mut in_toggle_arm = false;
    let mut cur_node = Some(NodesId(node));
    let mut cur_arm = None;
    let limit = plan.nodes.len() + plan.regions.len() + plan.arms.len() + 1;
    for _ in 0..limit {
        if let Some(n) = cur_node.take() {
            let row = plan.node(n);
            if row.parent.is_some() {
                cur_node = row.parent;
            } else {
                cur_arm = row.arm;
            }
        } else if let Some(a) = cur_arm.take() {
            let region = plan.region(plan.arm(a).region);
            match region.kind {
                RegionKind::Each => return false,
                RegionKind::When | RegionKind::Match => in_toggle_arm = true,
            }
            if region.parent.is_some() {
                cur_node = region.parent;
            } else {
                cur_arm = region.arm;
            }
        } else {
            break;
        }
    }
    in_toggle_arm
}

impl Em<'_> {
    /// Identify maximal HTML-only static subtrees eligible for `st()` and remove
    /// them (and their descendants) from `slice_nodes` and `repeated_nodes`.
    pub(super) fn init_static_subtrees(&mut self) {
        let count = self.plan.nodes.len();
        self.static_subtrees = vec![false; count];
        if self.dev_reload || self.site_attrs || self.portals {
            return;
        }
        let flags = self.answers.node_partition().flags.clone();
        let mut node_ok = vec![false; count];
        for i in 0..count as u32 {
            node_ok[i as usize] = self.static_node_ok(i, &flags);
        }

        // Bottom-up aggregation: a node's subtree is static iff it and all descendants are ok.
        let mut all_ok = vec![false; count];
        let mut elem_count = vec![0u32; count];
        fn aggregate(
            sites: &sites::Sites,
            plan: &Plan,
            site: Site,
            node_ok: &[bool],
            all_ok: &mut [bool],
            elem_count: &mut [u32],
        ) -> (bool, u32) {
            match site {
                Site::Node(n) => {
                    let mut ok = node_ok[n as usize];
                    let mut total = 1u32;
                    for &child in sites.of_node(n) {
                        let (child_ok, child_count) =
                            aggregate(sites, plan, child, node_ok, all_ok, elem_count);
                        ok &= child_ok;
                        total = total.saturating_add(child_count);
                    }
                    all_ok[n as usize] = ok;
                    elem_count[n as usize] = total;
                    (ok, total)
                }
                Site::Region(r) => {
                    for arm in plan.region(exact_plan::RegionsId(r)).arms.iter() {
                        for &child in sites.of_arm(arm.0) {
                            aggregate(sites, plan, child, node_ok, all_ok, elem_count);
                        }
                    }
                    (false, 0)
                }
            }
        }
        aggregate(
            self.sites,
            self.plan,
            Site::Node(self.sites.root),
            &node_ok,
            &mut all_ok,
            &mut elem_count,
        );

        // Top-down selection of maximal eligible roots (excluding root itself and SVG/table/select ancestors).
        let mut inside_static = vec![false; count];
        fn mark_subtree(sites: &sites::Sites, n: u32, inside: &mut [bool]) {
            inside[n as usize] = true;
            for &child in sites.of_node(n) {
                if let Site::Node(cn) = child {
                    mark_subtree(sites, cn, inside);
                }
            }
        }
        #[allow(clippy::too_many_arguments)]
        fn select(
            em: &Em<'_>,
            site: Site,
            in_svg: bool,
            parent_blocked: bool,
            all_ok: &[bool],
            elem_count: &[u32],
            selected: &mut [bool],
            inside: &mut [bool],
        ) {
            match site {
                Site::Node(n) => {
                    let row = em.plan.node(NodesId(n));
                    let nt = NodeType::from_wire(row.node_type);
                    let is_svg =
                        in_svg || nt.is_some_and(|t| t == NodeType::Svg || t.is_svg_element());
                    let tag = em.parts[n as usize].as_ref().map_or("", |p| p.tag.as_str());
                    if !is_svg
                        && !parent_blocked
                        && n != em.sites.root
                        && all_ok[n as usize]
                        && elem_count[n as usize] >= 1 + MIN_DESCENDANTS
                        && !ineligible_root_tag(tag)
                    {
                        selected[n as usize] = true;
                        mark_subtree(em.sites, n, inside);
                        return;
                    }
                    let child_blocked = ineligible_parent_tag(tag)
                        || (nt == Some(NodeType::Text)
                            && row.bindings.iter().any(|b| {
                                let b = em.plan.binding(b);
                                b.kind == BindingKind::Prop
                                    && matches!(
                                        PropId::from_wire(b.id),
                                        Some(PropId::Markup | PropId::Atoms)
                                    )
                            }));
                    for &child in em.sites.of_node(n) {
                        select(
                            em,
                            child,
                            is_svg,
                            child_blocked,
                            all_ok,
                            elem_count,
                            selected,
                            inside,
                        );
                    }
                }
                Site::Region(r) => {
                    for arm in em.plan.region(exact_plan::RegionsId(r)).arms.iter() {
                        for &child in em.sites.of_arm(arm.0) {
                            select(
                                em,
                                child,
                                in_svg,
                                parent_blocked,
                                all_ok,
                                elem_count,
                                selected,
                                inside,
                            );
                        }
                    }
                }
            }
        }
        let mut selected = vec![false; count];
        select(
            self,
            Site::Node(self.sites.root),
            false,
            false,
            &all_ok,
            &elem_count,
            &mut selected,
            &mut inside_static,
        );
        self.static_subtrees = selected;
        for (idx, &inside) in inside_static.iter().enumerate() {
            if inside {
                if let Some(slice) = self.slice_nodes.get_mut(idx) {
                    *slice = false;
                }
                if let Some(shape) = self.repeated_nodes.get_mut(idx) {
                    *shape = sites::MountShape::default();
                }
            }
        }
    }

    fn static_node_ok(&self, i: u32, flags: &[u8]) -> bool {
        if flags.get(i as usize).copied().unwrap_or(0) & answers::PART_STATIC_SUBTREE == 0 {
            return false;
        }
        let plan = self.plan;
        let row = plan.node(NodesId(i));
        if row.handlers.len > 0 || row.surface.is_some() {
            return false;
        }
        let Some(nt) = NodeType::from_wire(row.node_type) else {
            return false;
        };
        if nt == NodeType::Head || nt.is_metadata() || nt == NodeType::Svg || nt.is_svg_element() {
            return false;
        }
        let Some(parts) = self.parts.get(i as usize).and_then(Option::as_ref) else {
            return false;
        };
        if !STATIC_TAGS.contains(&parts.tag.as_str()) {
            return false;
        }
        if !parts.looks.is_empty() || !parts.media.is_empty() || !parts.svg_refs.is_empty() {
            return false;
        }
        if self.use_scope(i) != crate::svg_use::Scope::None {
            return false;
        }
        if self.panels.binary_search(&NodesId(i)).is_ok()
            || self.routes.binary_search(&NodesId(i)).is_ok()
            || self.answers.status_owner(i)
            || self
                .deferred_nodes
                .get(i as usize)
                .copied()
                .unwrap_or(false)
            || self.is_motion_node(i)
            || self.reorder_handle(i)
            || commands::keeps_link_role(plan, &row, parts)
        {
            return false;
        }
        if parts.css.contains("--exact-css-timeline:1;")
            || parts.css.contains("--xi")
            || parts.css.contains("var(--x-")
        {
            return false;
        }
        let mut css_check = parts.css.clone();
        if !rows::presence_decls(&mut css_check, &[]).is_empty() {
            return false;
        }
        for b in row.bindings.iter().map(|b| plan.binding(b)) {
            let Some(val) = style::binding_literal(plan, &b) else {
                return false;
            };
            match b.kind {
                BindingKind::Style => {
                    if b.id == StyleId::WrapFlow as u16 {
                        return false;
                    }
                }
                BindingKind::Prop => {
                    if admitted_on_the_page(b.id) {
                        return false;
                    }
                    let Some(prop) = PropId::from_wire(b.id) else {
                        return false;
                    };
                    if matches!(
                        prop,
                        PropId::Portal
                            | PropId::Defer
                            | PropId::Dataset
                            | PropId::ContextPopover
                            | PropId::ScrollFollowEnd
                            | PropId::ScrollTop
                            | PropId::ScrollLeft
                            | PropId::Value
                            | PropId::Checked
                            | PropId::Muted
                            | PropId::AccessibilityKeyShortcuts
                            | PropId::AccessibilityRoleDescription
                            | PropId::Wakelock
                            | PropId::Orientationlock
                            | PropId::Editable
                            | PropId::GlassGroup
                            | PropId::PanelHref
                    ) || (self.refs && prop == PropId::Id)
                    {
                        return false;
                    }
                    if omits_empty(prop, nt) && val.as_str().is_some_and(|s| s.is_empty()) {
                        return false;
                    }
                }
            }
        }
        for special in ["value", "scrollTop", "scrollLeft", "checked", "muted"] {
            if parts.props.contains_key(special) {
                return false;
            }
        }
        let (mut attrs, content, extra) = rows::attributes(&parts.tag, &parts.props, None);
        if !extra.is_empty() {
            return false;
        }
        attrs.retain(|(k, _)| k != "data-portal");
        if commands::dialog_glue(plan, &parts.tag, &attrs, NodesId(i))
            || answers::role_can(plan, i, &["radiogroup", "tablist", "menu"])
            || exact_web::host::template::tab_stop(&parts.tag, i == self.sites.root, &[])
        {
            return false;
        }
        for (k, v) in &attrs {
            if ineligible_attr(k) || v.contains('\0') {
                return false;
            }
        }
        if let Some(text) = &content {
            if text.contains('\0') || is_void_tag(&parts.tag) {
                return false;
            }
        }
        if is_void_tag(&parts.tag) && !self.sites.of_node(i).is_empty() {
            return false;
        }
        if self.paint {
            if self.media_paint.contains_key(&i) {
                return false;
            }
            if let Some((_, f)) = attrs.iter().find(|(k, _)| k == "data-exact-f") {
                let Ok(bits) = f.parse::<u32>() else {
                    return false;
                };
                if bits & PAINT_ACTIVE_BITS != 0 {
                    return false;
                }
            }
        }
        self.sites
            .of_node(i)
            .iter()
            .all(|child| matches!(child, Site::Node(_)))
    }

    /// Emit `st(parent, id, html, cacheable)` for an eligible static subtree root `i`,
    /// registering every descendant's static CSS class and `.gen/nodes.json` entry so
    /// Rust SSR and client fallback produce identical DOM.
    pub(super) fn emit_static_subtree(&mut self, i: u32, parent: &str) -> Result<(), String> {
        let mut html = String::new();
        self.serialize_static_node(i, &mut html)?;
        let id = alloc_static_id(&html, &mut self.static_ids);
        let cacheable = u8::from(is_cacheable(self.plan, i));
        let st = self.uses.rt("st");
        let _ = write!(
            self.out,
            "{st}({parent},{},{},{cacheable});",
            serde_json::to_string(&id).unwrap(),
            serde_json::to_string(&html).unwrap(),
        );
        Ok(())
    }

    fn serialize_static_node(&mut self, i: u32, out: &mut String) -> Result<(), String> {
        let parts = self.take_parts(i)?;
        let element = parts.tag.as_str();
        let (mut attrs, content, extra) = rows::attributes(element, &parts.props, None);
        attrs.retain(|(k, _)| k != "data-portal");
        let mut css = parts.css.clone();
        css.push_str(&extra);
        let class = self.static_style(i, &css, "", None, &mut attrs);
        self.nodes.record(i, &class, &attrs, &parts.svg_refs);

        out.push('<');
        out.push_str(element);
        if class != "0" {
            let cls = format!("c{class}");
            write_attr(out, "class", &cls).map_err(|e| format!("node {i}: {e}"))?;
        }
        for (k, v) in &attrs {
            write_attr(out, k, v).map_err(|e| format!("node {i}: {e}"))?;
        }
        out.push('>');

        if is_void_tag(element) {
            return Ok(());
        }
        if let Some(text) = &content {
            escape_html(out, text, false).map_err(|e| format!("node {i}: {e}"))?;
        }
        let children: Vec<u32> = self
            .sites
            .of_node(i)
            .iter()
            .map(|site| match *site {
                Site::Node(n) => Ok(n),
                Site::Region(_) => Err(format!("node {i}: region inside static subtree")),
            })
            .collect::<Result<_, _>>()?;
        for child in children {
            self.serialize_static_node(child, out)?;
        }
        out.push_str("</");
        out.push_str(element);
        out.push('>');
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource, Runner};
    use exact_web::document::project_for_js_with;

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource("none".into()))
        }
    }

    #[test]
    fn static_subtrees_emit_st_with_exact_ssr_dom_parity() {
        exact_web::link(exact_web_capabilities::ALL);
        let plan = contract::compile(concat!(
            "component App\n  state show = true\n  view\n    column padding=16\n",
            "      if show\n",
            "        section testId=\"hero\" padding=24\n",
            "          h2 \"Fast & <Safe>\" color=\"#112233\" testId=\"hero-title\"\n",
            "          p \"First paragraph with \\\"quotes\\\"\" color=\"#445566\"\n",
            "          ul\n",
            "            li\n",
            "              text \"Item one\"\n",
            "            li\n",
            "              text \"Item two\"\n",
            "      column testId=\"footer\" padding=8\n",
            "        text \"Line 1\"\n",
            "        text \"Line 2\"\n",
            "        text \"Line 3\"\n",
            "      column testId=\"tiny\"\n",
            "        text \"Only one child\"\n",
        ))
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        // Both static subtrees (>= 3 descendants) emit `st(...)`: hero inside `if` is cacheable (1),
        // footer at top level is non-cacheable (0), and tiny (< 3 descendants) stays `h(...)`.
        assert!(
            out.js.contains("st("),
            "expected st() in emitted JS:\n{}",
            out.js
        );
        assert!(
            out.js.contains(",1);") && out.js.contains(",0);"),
            "expected cacheable (1) and non-cacheable (0) st() calls:\n{}",
            out.js
        );
        assert!(out.js.contains("\"tiny\""), "{}", out.js);
        assert!(
            !out.js.contains("\"hero-title\",0")
                && out.js.contains("data-testid=\\\"hero-title\\\""),
            "hero descendants should live inside st() HTML string:\n{}",
            out.js
        );

        // Extract the `hero` HTML emitted inside `st(p, id, "<section ...>", 1)` and compare its
        // parsed DOM tree against Rust SSR's projected `<section ...>...</section>` using `.gen/nodes.json`.
        let st_at = out.js.find("st(").expect(&out.js);
        let st_call = &out.js[st_at..out.js[st_at..].find(");").unwrap() + st_at];
        let after_id = st_call
            .split_once(",\"")
            .unwrap()
            .1
            .split_once("\",\"")
            .unwrap()
            .1;
        let html_end = after_id.rfind("\",").unwrap();
        let st_html: String =
            serde_json::from_str(&format!("\"{}\"", &after_id[..html_end])).unwrap();

        let tables = exact_web::document::NodeTables::parse(out.nodes.as_bytes()).unwrap();
        let runner = Runner::boot(
            plan,
            NoData,
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let ssr = project_for_js_with(&runner, "/", Some(&tables)).unwrap();
        let start = ssr.root.find("<section ").expect(&ssr.root);
        let end =
            ssr.root[start..].find("</section>").expect(&ssr.root) + start + "</section>".len();
        let ssr_hero = &ssr.root[start..end];

        fn normalize_html(html: &str) -> Vec<(String, std::collections::BTreeMap<String, String>)> {
            let mut out = Vec::new();
            let mut rest = html;
            while let Some(lt) = rest.find('<') {
                let text = &rest[..lt];
                if !text.is_empty() {
                    out.push((format!("#text:{text}"), Default::default()));
                }
                let gt = rest[lt..].find('>').unwrap() + lt;
                let tag = &rest[lt + 1..gt];
                rest = &rest[gt + 1..];
                if let Some(close) = tag.strip_prefix('/') {
                    out.push((format!("</{close}>"), Default::default()));
                    continue;
                }
                let mut parts = tag.splitn(2, char::is_whitespace);
                let name = parts.next().unwrap().to_string();
                let mut attrs = std::collections::BTreeMap::new();
                let mut a = parts.next().unwrap_or("").trim();
                while !a.is_empty() {
                    let k_end = a
                        .find(|c: char| c == '=' || c.is_whitespace())
                        .unwrap_or(a.len());
                    let key = a[..k_end].to_string();
                    a = &a[k_end..];
                    let val = if let Some(after_eq) = a.strip_prefix("=\"") {
                        let v_end = after_eq.find('"').unwrap();
                        let v = after_eq[..v_end].to_string();
                        a = after_eq[v_end + 1..].trim_start();
                        v
                    } else {
                        a = a.trim_start();
                        String::new()
                    };
                    if matches!(key.as_str(), "data-view" | "data-exact-paint" | "style") {
                        continue;
                    }
                    let val = if key == "class" {
                        val.split_whitespace()
                            .filter(|c| !c.starts_with("xd"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        val
                    };
                    attrs.insert(key, val);
                }
                out.push((name, attrs));
            }
            out
        }

        assert_eq!(
            normalize_html(&st_html),
            normalize_html(ssr_hero),
            "st() fallback HTML must match Rust SSR DOM!\nst:  {st_html}\nssr: {ssr_hero}"
        );
    }
}
