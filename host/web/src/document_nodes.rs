//! The build's node table (`.gen/nodes.json`, written by `host/web-js`
//! `node_table.rs`): what the JavaScript runtime gives each plan node's
//! element when it builds it. A document written with it carries the same
//! class and marks, so adopting it writes neither (LLP 1048.000 D6).

use super::NodeTables;
use crate::document::Source;
use exact_kernel::{NodeFacts, StyleId, ViewId};
use exact_plan::Plan;
use exact_runner::DocTree;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Scoped filtered SVG reference index reused across one `KernelSource` document write
    /// without growing unboundedly; cleared when `KernelSource` drops.
    static KERNEL_SOURCE_AMONG: RefCell<Option<(usize, exact_kernel::svg::refs::IdIndex<u32>)>> =
        const { RefCell::new(None) };
}

/// A kernel's tree; `bare`: the live wasm host's resolved text-style fills.
pub(crate) struct KernelSource<'k> {
    pub(crate) kernel: &'k exact_kernel::Kernel,
    pub(crate) row_themed: &'k dyn Fn(ViewId, StyleId) -> bool,
    pub(crate) site: &'k dyn Fn(ViewId) -> Option<exact_plan::NodesId>,
    pub(crate) bare: bool,
}

impl Drop for KernelSource<'_> {
    fn drop(&mut self) {
        let key = self as *const Self as usize;
        KERNEL_SOURCE_AMONG.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(k, _)| *k == key) {
                *slot = None;
            }
        });
    }
}

impl Source for KernelSource<'_> {
    fn js_styles(&self) -> bool {
        !self.bare
    }
    fn facts(&self, id: ViewId) -> Option<NodeFacts<'_>> {
        self.kernel.node(id).map(|n| n.facts())
    }
    fn children(&self, id: ViewId) -> Cow<'_, [ViewId]> {
        Cow::Owned(
            self.kernel
                .node(id)
                .map(|n| n.children())
                .unwrap_or_default(),
        )
    }
    fn resolve(&self, from: ViewId, id: &str) -> Option<ViewId> {
        self.kernel.resolve_id(from, id)
    }
    fn resolve_among(
        &self,
        from: ViewId,
        id: &str,
        keep: &dyn Fn(ViewId) -> bool,
    ) -> Option<ViewId> {
        let key = self as *const Self as usize;
        KERNEL_SOURCE_AMONG.with(|slot| {
            let mut slot = slot.borrow_mut();
            let index = match &mut *slot {
                Some((k, idx)) if *k == key => idx,
                other => {
                    *other = Some((key, exact_kernel::svg::refs::IdIndex::default()));
                    &other.as_ref().expect("just inserted").1
                }
            };
            self.kernel.resolve_id_among_in(index, from, id, keep)
        })
    }
    fn with_style_rows<'s>(
        &self,
        id: ViewId,
        style: Cow<'s, exact_kernel::StyleProps>,
    ) -> Cow<'s, exact_kernel::StyleProps> {
        match self.kernel.node(id) {
            Some(node) if self.bare => crate::host::element::with_style_rows(
                crate::host::element::animation_style(self.kernel, &node, style),
                self.kernel,
                &node,
            ),
            _ => style,
        }
    }
    fn row_themed(&self, id: ViewId, style: StyleId) -> bool {
        (self.row_themed)(id, style)
    }
    fn site(&self, id: ViewId) -> Option<exact_plan::NodesId> {
        (self.site)(id)
    }
}

impl Source for DocTree {
    fn facts(&self, id: ViewId) -> Option<NodeFacts<'_>> {
        DocTree::facts(self, id)
    }
    fn children(&self, id: ViewId) -> Cow<'_, [ViewId]> {
        Cow::Borrowed(self.node(id).map_or(&[][..], |n| n.children.as_slice()))
    }
    fn resolve(&self, from: ViewId, id: &str) -> Option<ViewId> {
        self.resolve_id(from, id)
    }
    fn resolve_among(
        &self,
        from: ViewId,
        id: &str,
        keep: &dyn Fn(ViewId) -> bool,
    ) -> Option<ViewId> {
        self.resolve_id_among_cached(from, id, keep)
    }
    fn site(&self, id: ViewId) -> Option<exact_plan::NodesId> {
        self.node(id).and_then(|n| n.site)
    }
    fn row_themed(&self, id: ViewId, style: StyleId) -> bool {
        DocTree::row_themed(self, id, style)
    }
}

/// One plan node's element as the runtime builds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeMarks {
    /// Its static class name (`c_<hash>`, `ci_<hash>`, or legacy `c<n>`); `None` for none.
    pub class: Option<String>,
    /// Its static `data-` attributes.
    pub attrs: Vec<(String, String)>,
    /// What the runtime writes beside a bound style row, by the row and in the runtime's order: a mark
    /// (`data-exact-top-width`), a bound z-index's attribute (`data-exact-zi`), or the property a bound font
    /// size keeps a text style's fill in (`--exact-style-line-height`). The flag says that fill is conditional
    /// on the control's shell (`css::text_style::SHELL_LEADING`), which the runtime decides from the node's
    /// literal rows.
    pub bound: Vec<(u16, String, bool)>,
    /// Whether the runtime writes the element's `id` from a binding.
    pub id: bool,
    /// Whether the element's literal SVG `id` repeats under a `for` and takes a per-view DOM id.
    pub each_id: bool,
    /// The texts a bound style row's binding can give it that the runtime writes as given and the kernel holds
    /// in another form ([`kept_as`]), by the row: listed where the binding gives nothing but literals.
    pub texts: Vec<(u16, String)>,
    /// Literal SVG reference targets resolved in the template tree: `(row, authored_id, target_view)`,
    /// where `row == 0` is SVG `href` and `row == style_id as u16 + 1` is a CSS URL row.
    pub refs: Vec<(u16, String, u32)>,
}

/// What a document writes for style row `id` when its literal value is `text` (without reading a
/// theme): `unset` for an unsetting keyword, or the renderer's serialized paint for any colour
/// value `ColorValue::parse_light_dark` or `Color::parse` accepts (`-exact-platform-color()`
/// included). Used by `host/web-js/src/node_table.rs` to detect paint collisions against literals.
pub fn held_as(id: exact_kernel::StyleId, text: &str) -> Option<String> {
    use exact_kernel::{Color, ColorValue, StyleCodec, StyleValue};
    let text = text.trim();
    let is = |word: &str| text.eq_ignore_ascii_case(word);
    if (is("inherit") || is("currentcolor")) && StyleValue::text_unsets(text, id) {
        return Some("unset".into());
    }
    let codec = id.codec();
    if !matches!(
        codec,
        StyleCodec::ColorValue | StyleCodec::KeywordColor | StyleCodec::Paint
    ) {
        return None;
    }
    let colour =
        ColorValue::parse_light_dark(text).or_else(|| Color::parse(text).map(ColorValue::Fixed))?;
    Some(match codec {
        StyleCodec::Paint => exact_kernel::svg::Paint::Color(colour).css(),
        _ => crate::css::colour(colour),
    })
}

/// What a document writes for style row `id` while its binding gives it `text`, where the JavaScript runtime
/// writes `text` itself and the two paint the same: `unset` for a keyword that leaves the row to what it inherits
/// (`StyleValue::text_unsets`), and the channels of a legacy colour or of a `light-dark()` of two. `None` for any
/// other text: a role, a theme's name and a colour in its own space are written alike by both.
pub fn kept_as(id: exact_kernel::StyleId, text: &str) -> Option<String> {
    use exact_kernel::{Color, ColorValue, StyleCodec, StyleValue};
    let text = text.trim();
    let is = |word: &str| text.eq_ignore_ascii_case(word);
    if (is("inherit") || is("currentcolor")) && StyleValue::text_unsets(text, id) {
        return Some("unset".into());
    }
    let codec = id.codec();
    if !matches!(
        codec,
        StyleCodec::ColorValue | StyleCodec::KeywordColor | StyleCodec::Paint
    ) {
        return None;
    }
    let pair = (text.get(..11)).is_some_and(|name| name.eq_ignore_ascii_case("light-dark("));
    let colour = match ColorValue::parse_light_dark(text) {
        Some(colour @ ColorValue::LightDark(..)) if pair => colour,
        Some(_) => return None,
        None => ColorValue::Fixed(Color::parse(text)?),
    };
    let held = match codec {
        StyleCodec::Paint => exact_kernel::svg::Paint::Color(colour).css(),
        _ => crate::css::colour(colour),
    };
    Some(held).filter(|held| held != text)
}

/// Where `style` declares `property`: the declaration, and its value.
fn declared(style: &str, property: &str) -> Option<(usize, std::ops::Range<usize>)> {
    let at = match style.starts_with(&format!("{property}:")) {
        true => 0,
        false => style.find(&format!(";{property}:"))? + 1,
    };
    let value = at + property.len() + 1;
    let end = style[value..]
        .find(';')
        .map_or(style.len(), |end| value + end);
    Some((at, value..end))
}

/// A plan as a short text: the hash, by the document digest's function, of
/// its encoding without what a bake writes into its resource rows: the
/// answers it compiled (`Plan::without_compiled_values`) and the mark of a
/// row whose source read the store (`reader`). A node table gives each
/// node, by its index, the class and marks the compiler made from that
/// plan's rows, so it is another plan's when this differs: an edit that
/// changes only a style can number the classes anew. What a bake writes is
/// left out because the compiler makes no class or mark from it
/// (`host/web-js/src/node_table.rs` tests it), so a site built from the
/// plan before its bake renders the baked plan, and the reverse.
pub fn plan_digest(plan: &Plan) -> String {
    let mut plan = plan.without_compiled_values();
    for row in &mut plan.resources {
        row.reader = false;
    }
    super::super::digest(&plan.encode(), "", "", "")
}

/// [`plan_digest`] of `plan` without the app it names; `None` for a plan that names none.
pub fn unnamed_digest(plan: &Plan) -> Option<String> {
    (!plan.app_id.is_empty()).then(|| {
        let mut plan = plan.clone();
        plan.app_id.clear();
        plan_digest(&plan)
    })
}

/// A node's declared `z-index` as the paint pass keeps it (paint.js: `data-exact-zi`, and a paint summary's):
/// clamped to ±`paint_order::Z_MAX`, whether or not it applies to the box, and `None` for `auto`.
pub(crate) fn z_index(style: &exact_kernel::StyleProps) -> Option<i32> {
    use exact_kernel::paint_order::Z_MAX;
    let declared = style.mask.has(exact_kernel::StyleId::ZIndex);
    style
        .z_index
        .filter(|_| declared)
        .map(|z| z.clamp(-Z_MAX, Z_MAX))
}

const SAID: &str = "data-exact-said";

/// The said word (element.rs, button_css.rs) that the runtime's mark `mark` stands for beside a bound row
/// (host/web-js `rows.rs` `style_row`).
fn said(mark: &str) -> Option<&'static str> {
    Some(match mark.strip_prefix("data-exact-")? {
        "top-width" | "top-style" => "border-top",
        "bottom-width" | "bottom-style" => "border-bottom",
        "background-image" => "background-image",
        "width" => "width",
        "height" => "height",
        "max-height" => "max-height",
        "padding-left" | "padding-right" => "padding-inline",
        "padding-top" | "padding-bottom" => "padding-block",
        _ => return None,
    })
}

impl NodeTables {
    /// The table `.gen/nodes.json` holds, without its media asset hashes;
    /// `None` when the text is not one.
    pub fn parse(json: &[u8]) -> Option<NodeTables> {
        let table: serde_json::Value = serde_json::from_slice(json).ok()?;
        let media = table
            .get("media")?
            .as_object()?
            .iter()
            .map(|(node, id)| Some((node.parse().ok()?, usize::try_from(id.as_u64()?).ok()?)))
            .collect::<Option<HashMap<u32, usize>>>()?;
        let nodes = table
            .get("nodes")?
            .as_object()?
            .iter()
            .map(|(node, marks)| {
                let attrs = marks
                    .get("attrs")?
                    .as_array()?
                    .iter()
                    .map(|pair| {
                        Some((pair.get(0)?.as_str()?.into(), pair.get(1)?.as_str()?.into()))
                    })
                    .collect::<Option<Vec<(String, String)>>>()?;
                let class = match marks.get("class")? {
                    serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                    serde_json::Value::String(_) | serde_json::Value::Null => None,
                    serde_json::Value::Number(n) => match u32::try_from(n.as_u64()?).ok()? {
                        0 => None,
                        id => Some(format!("c{id}")),
                    },
                    _ => return None,
                };
                let bound = match marks.get("bound") {
                    Some(bound) => bound
                        .as_array()?
                        .iter()
                        .map(|entry| {
                            let row = u16::try_from(entry.get(0)?.as_u64()?).ok()?;
                            let shell = entry.get(2).and_then(|shell| shell.as_bool());
                            Some((row, entry.get(1)?.as_str()?.into(), shell == Some(true)))
                        })
                        .collect::<Option<Vec<(u16, String, bool)>>>()?,
                    None => Vec::new(),
                };
                let texts = match marks.get("texts") {
                    Some(texts) => texts
                        .as_array()?
                        .iter()
                        .map(|entry| {
                            let row = u16::try_from(entry.get(0)?.as_u64()?).ok()?;
                            Some((row, entry.get(1)?.as_str()?.into()))
                        })
                        .collect::<Option<Vec<(u16, String)>>>()?,
                    None => Vec::new(),
                };
                let refs = match marks.get("refs") {
                    Some(refs) => refs
                        .as_array()?
                        .iter()
                        .map(|entry| {
                            let row = u16::try_from(entry.get(0)?.as_u64()?).ok()?;
                            let target = u32::try_from(entry.get(2)?.as_u64()?).ok()?;
                            Some((row, entry.get(1)?.as_str()?.into(), target))
                        })
                        .collect::<Option<Vec<(u16, String, u32)>>>()?,
                    None => Vec::new(),
                };
                let marks = NodeMarks {
                    class,
                    attrs,
                    bound,
                    id: marks.get("id").and_then(|id| id.as_bool()) == Some(true),
                    each_id: marks.get("eachId").and_then(|id| id.as_bool()) == Some(true),
                    texts,
                    refs,
                };
                Some((node.parse().ok()?, marks))
            })
            .collect::<Option<HashMap<u32, NodeMarks>>>()?;
        Some(NodeTables {
            media,
            nodes,
            sites: table.get("sites")?.as_bool()?,
            plan: table.get("plan")?.as_str()?.into(),
            unnamed: table
                .get("unnamed")
                .and_then(|digest| Some(digest.as_str()?.into())),
            media_assets: HashMap::new(),
        })
    }

    /// Whether the table was built from `plan`, or from `plan` before or after a bake named it: a plan compiled
    /// with no `app.json` names no app, and its bake names it after its data source (`contract::bake`), which
    /// is the directory's derived id or `app.ts`'s `appId`. Two plans that each name an app are one only when
    /// they name the same.
    pub fn of(&self, plan: &Plan) -> bool {
        let own = plan_digest(plan);
        self.plan == own
            || match plan.app_id.is_empty() {
                true => self.unnamed.as_deref() == Some(&own),
                false => unnamed_digest(plan).as_deref() == Some(&self.plan),
            }
    }

    /// Adds to `attrs`, the attributes of the element written for plan
    /// node `site`, the class and marks the runtime gives that element
    /// and the document did not write. An authored `class` stays the
    /// element's only one, as the runtime leaves it.
    pub fn mark(&self, site: u32, attrs: &mut Vec<(String, Option<String>)>) {
        let has =
            |attrs: &[(String, Option<String>)], name: &str| attrs.iter().any(|(n, _)| n == name);
        // A development build's elements name their plan node (LLP 1012.001.000 D6).
        if self.sites {
            attrs.push(("data-site".into(), Some(site.to_string())));
        }
        let Some(marks) = self.nodes.get(&site) else {
            return;
        };
        if let Some(class) = &marks.class {
            if !has(attrs, "class") {
                attrs.push(("class".into(), Some(class.clone())));
            }
        }
        for (name, value) in &marks.attrs {
            if !has(attrs, name) {
                attrs.push((name.clone(), Some(value.clone())));
            }
        }
    }

    /// Whether the element of plan node `site` has an `id` its author bound. The JavaScript runtime gives that
    /// element the id's value (tree.js `P`), where a literal `id` of an SVG element is a DOM id of the
    /// template's ([`NodeTables::view`]) beside `data-exact-id`, the name its author wrote (host/web-js
    /// `rows.rs` `exact_id`), and the runtime's template names a reference's target among the literal ids
    /// alone. So the document writes a bound id as it is held, and a reference (`url(#…)`, `href="#…"`) that no
    /// literal id answers as its author wrote it. Two bound ids that hold one value are two elements of one DOM
    /// id, as in the runtime.
    pub fn binds_id(&self, site: exact_plan::NodesId) -> bool {
        self.nodes.get(&site.0).is_some_and(|marks| marks.id)
    }

    /// Whether the element of plan node `site` has a literal SVG `id` under a `for`, so the runtime mints a
    /// distinct DOM id per instance and the render host names each copy for its own kernel view.
    pub fn per_view_id(&self, site: exact_plan::NodesId) -> bool {
        self.nodes.get(&site.0).is_some_and(|marks| marks.each_id)
    }

    /// Template-resolved target view for a literal SVG reference (`row == 0` for `href`,
    /// `row == style_id as u16 + 1` for a CSS URL row) when the target lives in an unmounted arm.
    pub fn static_ref(
        &self,
        site: exact_plan::NodesId,
        row: u16,
        id: &str,
    ) -> Option<exact_kernel::ViewId> {
        self.nodes
            .get(&site.0)?
            .refs
            .iter()
            .find_map(|(r, name, to)| (*r == row && name == id).then_some(*to))
    }

    /// The view a document for the JavaScript runtime names the DOM id of plan node `site`'s element for when
    /// it does not repeat under a `for`: the one the runtime's template holds for that node (host/web-js
    /// `style.rs` `static_tree`). The element's literal `id` and each reference to it are then what the
    /// runtime's `h` attributes and static class say, and adopting them writes neither.
    pub fn view(site: exact_plan::NodesId) -> exact_kernel::ViewId {
        site.0 + 1
    }

    /// [`NodeTables::mark`], and then what the runtime writes on the element beside its bound style rows
    /// (host/web-js `rows.rs` `style_row`), as `node` holds them. A mark is there while its row is declared,
    /// a clear included, and `data-exact-hidden` while the display is `none`; rows that share a mark share
    /// one answer, which is there while any of them says so. A bound font size adds to `style` the property
    /// its text style's fill is kept in, and a filled row that holds nothing is written as that property. A
    /// bound `z-index` is `data-exact-zi` with its integer ([`z_index`]), which paint.js reads. A bound row is
    /// written as a text the table lists for it ([`NodeMarks::texts`]) where the node's row holds what that
    /// text is held as and no other listed text is held the same way. The table lists a row's texts only
    /// where its binding gives nothing but literals, so the text is the one the binding gave.
    pub fn write(
        &self,
        site: u32,
        node: &exact_kernel::NodeFacts<'_>,
        attrs: &mut Vec<(String, Option<String>)>,
        style: &mut String,
        row_themed: &dyn Fn(exact_kernel::StyleId) -> bool,
    ) {
        use exact_kernel::StyleId;
        // On the JS target, style-derived marks come from the static template (`marks.attrs`)
        // or a bound style row (`marks.bound`), never from an SSR-evaluated `@media` rule.
        attrs.retain(|(n, _)| {
            !matches!(
                n.as_str(),
                "data-exact-hidden"
                    | "data-exact-fixed"
                    | "data-exact-hit-slop"
                    | "data-exact-press"
                    | "data-exact-timeline"
                    | "data-exact-anim-state"
                    | "data-exact-clock"
                    | "data-exact-drag-timeline"
                    | "data-exact-scroll-timeline"
                    | "data-exact-view-timeline"
                    | "data-exact-layout-transition"
                    | "data-exact-exit-animation"
                    | "data-exact-fit"
                    | "data-exact-symbol-effect"
            )
        });
        self.mark(site, attrs);
        // A word the kernel says of a bound row that the runtime marks instead (`bound`) is the mark's to say,
        // as in the runtime's element: the sheets read either. The other words stay, a bound value's among
        // them, which no template holds: a button's fill, an `appearance` at `none`, a tablist's `position`.
        let marks = self.nodes.get(&site);
        let bound = marks.map_or(&[][..], |marks| &marks.bound);
        let template = marks.and_then(|marks| marks.attrs.iter().find(|(name, _)| name == SAID));
        let template = template.map_or("", |(_, words)| words);
        let marked = |word: &str| {
            bound.iter().any(|(_, mark, _)| said(mark) == Some(word))
                && !template.split(' ').any(|w| w == word)
        };
        if let Some(at) = attrs.iter().position(|(name, _)| name == SAID) {
            let words = attrs[at].1.as_deref().unwrap_or_default();
            let words: Vec<&str> = words.split(' ').filter(|word| !marked(word)).collect();
            match words.is_empty() {
                true => drop(attrs.remove(at)),
                false => attrs[at].1 = Some(words.join(" ")),
            }
        }
        let texts = self.nodes.get(&site).map_or(&[][..], |marks| &marks.texts);
        for (row, text) in texts {
            let Some(id) = StyleId::from_bit(u32::from(*row)) else {
                continue;
            };
            if row_themed(id) {
                continue;
            }
            let Some(held) = kept_as(id, text) else {
                continue;
            };
            let Some((_, value)) = declared(style, &crate::css::property_name(id)) else {
                continue;
            };
            let other = |(r, t): &(u16, String)| {
                r == row && t.trim() != text.trim() && kept_as(id, t).as_ref() == Some(&held)
            };
            if style[value.clone()] == held && !texts.iter().any(other) {
                style.replace_range(value, text.trim());
            }
        }
        let says = |row: u16| match StyleId::from_bit(u32::from(row)) {
            Some(StyleId::Display) => {
                node.style.display == exact_kernel::Display::None
                    && !exact_kernel::control::is_option_node(node.node_type, node.props)
            }
            Some(StyleId::PositionType) => {
                node.style.position_type == exact_kernel::PositionType::Fixed
            }
            Some(
                id @ (StyleId::HitSlopTop
                | StyleId::HitSlopRight
                | StyleId::HitSlopBottom
                | StyleId::HitSlopLeft),
            ) => node.style.mask.has(id),
            Some(StyleId::AnimationTimeline) => crate::host::element::has_clock(node.style),
            Some(StyleId::DragTimeline) => crate::host::element::has_drag_timeline(node.style),
            Some(StyleId::ScrollTimelineName) => {
                crate::host::element::has_scroll_timeline(node.style)
            }
            Some(StyleId::ViewTimelineName) => crate::host::element::has_view_timeline(node.style),
            Some(StyleId::LayoutTransition) => {
                crate::host::element::has_layout_transition(node.style)
            }
            Some(StyleId::ExitAnimation) => crate::host::element::has_exit_animation(node.style),
            Some(StyleId::Fit) => crate::host::element::has_fit(node.style),
            Some(StyleId::SymbolEffect) => crate::host::element::has_symbol_effect(node.style),
            Some(id) => node.style.written.has(id),
            None => false,
        };
        for (at, (_, name, shell)) in bound.iter().enumerate() {
            if let Some(filled) = name.strip_prefix("--exact-style-") {
                let Some((id, value)) = crate::css::text_style::bound_fill(node, filled, *shell)
                else {
                    continue;
                };
                if !node.style.mask.has(id) && !node.style.written.has(id) {
                    // The document's own declaration of the row is its fill, said directly.
                    if let Some((own, value)) = declared(style, filled) {
                        style.replace_range(own..(value.end + 1).min(style.len()), "");
                    }
                    style.push_str(&format!("{filled}:var({name});"));
                }
                style.push_str(&format!("{name}:{value};"));
            } else if name == "data-exact-zi" {
                attrs.retain(|(n, _)| n != name);
                if let Some(z) = z_index(node.style) {
                    attrs.push((name.clone(), Some(z.to_string())));
                }
            } else if name == "data-exact-press" {
                if !bound[..at].iter().any(|(_, earlier, _)| earlier == name) {
                    attrs.retain(|(n, _)| n != name);
                    let bound_press_translate = bound
                        .iter()
                        .any(|(row, _, _)| *row == StyleId::PressTranslate as u16);
                    let tokens =
                        crate::host::element::press_tokens(node.style, bound_press_translate);
                    if !tokens.is_empty() {
                        attrs.push((name.clone(), Some(tokens.join(" "))));
                    }
                }
            } else if name == "data-exact-timeline" {
                if !bound[..at].iter().any(|(_, earlier, _)| earlier == name) {
                    attrs.retain(|(n, _)| n != name);
                    if let Some(timeline) = crate::host::element::timeline_mark(node.style, *shell)
                    {
                        attrs.push((name.clone(), Some(timeline.to_string())));
                    }
                }
            } else if name == "data-exact-anim-state" {
                if !bound[..at].iter().any(|(_, earlier, _)| earlier == name) {
                    attrs.retain(|(n, _)| n != name);
                    if let Some(state) = crate::host::element::anim_state_mark(node.style) {
                        attrs.push((name.clone(), Some(state.to_string())));
                    }
                }
            } else if !bound[..at].iter().any(|(_, earlier, _)| earlier == name) {
                attrs.retain(|(n, _)| n != name);
                if bound.iter().any(|(row, n, _)| n == name && says(*row)) {
                    attrs.push((name.clone(), None));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_parses_and_marks_what_the_document_left_out() {
        let table = NodeTables::parse(
            br#"{"plan":"00","sites":true,"media":{"4":2},"nodes":{"4":{"class":7,"attrs":[["data-exact-f","2050"],["data-testid","built"]]}}}"#,
        )
        .unwrap();
        assert_eq!(table.media.get(&4), Some(&2));
        let mut attrs = vec![("data-testid".into(), Some("live".into()))];
        table.mark(4, &mut attrs);
        let text = |attrs: &[(String, Option<String>)]| {
            attrs
                .iter()
                .map(|(name, value)| format!("{name}={}", value.as_deref().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            text(&attrs),
            "data-testid=live data-site=4 class=c7 data-exact-f=2050"
        );
        // An authored class is the element's own, and a node the table lacks gets only its site.
        let mut authored = vec![("class".into(), Some("mine".into()))];
        table.mark(4, &mut authored);
        assert_eq!(
            text(&authored),
            "class=mine data-site=4 data-exact-f=2050 data-testid=built"
        );
        let mut other = Vec::new();
        table.mark(5, &mut other);
        assert_eq!(text(&other), "data-site=5");
        let hashed = NodeTables::parse(
            br#"{"plan":"00","sites":false,"media":{},"nodes":{"2":{"class":"c_1a2b3c4d","attrs":[]},"3":{"class":0,"attrs":[]}}}"#,
        )
        .unwrap();
        let mut h_attrs = Vec::new();
        hashed.mark(2, &mut h_attrs);
        assert_eq!(text(&h_attrs), "class=c_1a2b3c4d");
        let mut none_attrs = Vec::new();
        hashed.mark(3, &mut none_attrs);
        assert_eq!(text(&none_attrs), "");
        assert!(NodeTables::parse(br#"{"media":{}}"#).is_none());
    }

    #[test]
    fn kernel_source_resolve_among_reuses_filtered_index_and_clears_on_drop() {
        use exact_kernel::{Kernel, NodeType, Op, PropId, PropValue};
        use std::cell::Cell;

        let mut k = Kernel::with_monospace();
        let n = 64u32;
        let mut ops = Vec::with_capacity(n as usize * 5 + 8);
        ops.push(Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        });
        let mut children = Vec::with_capacity(n as usize + 1);
        for i in 0..n {
            let chart = 10 + i * 3;
            let def = 11 + i * 3;
            let use_node = 12 + i * 3;
            ops.push(Op::CreateView {
                id: chart,
                node_type: NodeType::View,
            });
            ops.push(Op::CreateView {
                id: def,
                node_type: NodeType::View,
            });
            ops.push(Op::CreateView {
                id: use_node,
                node_type: NodeType::View,
            });
            ops.push(Op::SetProp {
                id: def,
                prop: PropId::Id,
                value: PropValue::Str("shade".into()),
            });
            ops.push(Op::SetChildren {
                id: chart,
                children: vec![def, use_node],
            });
            children.push(chart);
        }
        let literal = 9000u32;
        ops.push(Op::CreateView {
            id: literal,
            node_type: NodeType::View,
        });
        ops.push(Op::SetProp {
            id: literal,
            prop: PropId::Id,
            value: PropValue::Str("shade".into()),
        });
        children.push(literal);
        ops.push(Op::SetChildren { id: 1, children });
        ops.push(Op::AttachRoot { id: 1 });
        k.apply(0, 1, &ops).unwrap();

        let themed = |_: ViewId, _: StyleId| false;
        let calls = Cell::new(0usize);
        {
            let src = KernelSource {
                kernel: &k,
                row_themed: &themed,
                site: &|_| None,
                bare: false,
            };
            for i in 0..n {
                let from = 12 + i * 3;
                assert_eq!(
                    src.resolve_among(from, "shade", &|v| {
                        calls.set(calls.get() + 1);
                        v == literal
                    }),
                    Some(literal)
                );
            }
        }
        assert_eq!(calls.get(), (n + 1) as usize);
        KERNEL_SOURCE_AMONG.with(|slot| assert!(slot.borrow().is_none()));
    }
}
