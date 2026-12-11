//! The instance tree as a document's nodes, with no kernel (LLP 1048.004).
//!
//! A render whose runner mirrors no kernel (a detached one, whose updates
//! build no style or prop ops, [`Update::discard`]) writes its document from
//! here. Each node's rows and props are folded from the values its bindings
//! last took, as the ops a kernel would have applied leave them: a prop by
//! its declared kind, a style row through the kernel's own `set_dynamic`, a
//! value a row refuses (or `none`) unset. Its children are the tree's, in the
//! order the tree gives its kernel. What a kernel would have refused — a row
//! outside its domain, a child its parent can't hold, a tree too deep — is
//! refused here too, and so is what the fold doesn't cover (a virtualized
//! list, a viewport length or a hairline, a design's modes): the render then
//! writes it with a kernel.

use super::{theme::ThemeIndex, *};
use exact_kernel::id::IdMap;
use exact_kernel::{NodeFacts, PropList, SortedMap, StyleId};
use exact_plan::EventKind;
use std::rc::Rc;

/// One node of a document written without a kernel.
#[derive(Debug)]
pub struct DocNode {
    /// Its view, as the kernel would have named it.
    pub id: ViewId,
    /// Its type.
    pub node_type: NodeType,
    /// Its parent, `None` for a root.
    pub parent: Option<ViewId>,
    /// Its children, in order.
    pub children: Vec<ViewId>,
    /// Its rows. Nodes whose style bindings read nothing share one, so a
    /// projection can compute a style's CSS once for all of them.
    pub style: Rc<StyleProps>,
    /// Its props.
    pub props: PropList,
    /// Whether its plan site has host-known state looks (LLP 1121 D8).
    pub has_looks: bool,
    /// Style rows whose current value read a theme token when parsed.
    pub themed: exact_kernel::StyleMask,
    /// Whether it is a root.
    pub is_root: bool,
    /// The plan node it realizes; `None` for a virtualized list's spacer or
    /// row wrapper, which the list makes.
    pub site: Option<NodesId>,
}

/// A document's nodes, from the runner's instance tree ([`Tree::document`]).
#[derive(Debug, Default)]
pub struct DocTree {
    nodes: Vec<DocNode>,
    index: IdMap<ViewId, u32>,
    roots: Vec<ViewId>,
    /// The nodes each `id` prop names, in tree order.
    ids: std::collections::HashMap<String, Vec<ViewId>>,
    references: exact_kernel::svg::refs::IdIndex<ViewId>,
    /// Filtered SVG reference index shared across one document write (`resolve_id_among_cached`).
    filtered_references: exact_kernel::svg::refs::IdIndex<ViewId>,
    /// Its styles' wide colours, kept from the table's sweep.
    kept: exact_kernel::style::wide::Keep,
}

/// Why a tree has no kernel-free document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocTreeError {
    /// The fold doesn't cover this; a kernel render does.
    Unsupported(&'static str),
    /// A kernel would have refused the tree: a kernel render reports it.
    Refused(String),
}

impl std::fmt::Display for DocTreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocTreeError::Unsupported(what) => write!(f, "not written without a kernel: {what}"),
            DocTreeError::Refused(why) => write!(f, "a kernel would refuse the tree: {why}"),
        }
    }
}

impl DocTree {
    /// The roots, in order.
    pub fn roots(&self) -> &[ViewId] {
        &self.roots
    }

    /// Every node, parents before their children.
    pub fn nodes(&self) -> &[DocNode] {
        &self.nodes
    }

    /// Every node, mutably, for the props the runner adds after the fold.
    pub(crate) fn nodes_mut(&mut self) -> &mut [DocNode] {
        self.references.clear();
        self.filtered_references.clear();
        &mut self.nodes
    }

    /// The node `id`.
    pub fn node(&self, id: ViewId) -> Option<&DocNode> {
        self.index.get(&id).map(|i| &self.nodes[*i as usize])
    }

    /// Whether `id`'s `style` row read a theme token when folded.
    pub fn row_themed(&self, id: ViewId, style: StyleId) -> bool {
        self.node(id).is_some_and(|n| n.themed.has(style))
    }

    /// The facts a projection reads of node `id`.
    pub fn facts(&self, id: ViewId) -> Option<NodeFacts<'_>> {
        let node = self.node(id)?;
        let inline_run = node.node_type == NodeType::Text
            && node
                .parent
                .and_then(|p| self.node(p))
                .is_some_and(|p| p.node_type == NodeType::Text);
        Some(NodeFacts {
            id: node.id,
            node_type: node.node_type,
            style: &node.style,
            props: &node.props,
            has_looks: node.has_looks,
            is_root: node.is_root,
            inline_run,
            symbol_color: self.symbol_color(node),
        })
    }

    /// [`exact_kernel::NodeRef::symbol_color_said`] over this tree: the
    /// nearest node that sets `color` decides, said when its author wrote
    /// it, and where its author wrote none a start of the neutral sheet's
    /// that sets `color` (`says`'s) stops the walk: a route header's, a
    /// neutral alert's and its children's but its buttons', a plain dialog's
    /// and a default-surface popover's. (A field's start sets it too, and a
    /// field holds no image.)
    fn symbol_color(&self, node: &DocNode) -> bool {
        use exact_kernel::style::metrics::{column, Column};
        use exact_kernel::PropId;
        let symbol = node.node_type == NodeType::Image
            && node
                .props
                .str(PropId::ImageSource)
                .is_some_and(|s| s.starts_with("symbol:"));
        let parent = |n: &DocNode| n.parent.and_then(|p| self.node(p));
        if !symbol || parent(node).is_some_and(|p| p.node_type == NodeType::Control) {
            return false;
        }
        let neutral = column() == Column::Neutral;
        let alert = |n: &DocNode| {
            neutral
                && n.props.str(PropId::SemanticTag) == Some("dialog")
                && n.props.str(PropId::AccessibilityRole) == Some("alertdialog")
        };
        // Surface starts (`alert_context` 13, 15, 17, 23): a plain dialog
        // (neutral or Material), and a neutral non-menu default-surface popover.
        let surface = |n: &DocNode| {
            let role = n.props.str(PropId::AccessibilityRole);
            if n.props.str(PropId::Popover).is_some() {
                neutral
                    && role != Some("menu")
                    && n.props.bool(PropId::DefaultSurface) == Some(true)
            } else {
                matches!(column(), Column::Neutral | Column::Material)
                    && n.props.str(PropId::SemanticTag) == Some("dialog")
                    && role != Some("alertdialog")
            }
        };
        let button = |n: &DocNode| {
            n.node_type == NodeType::Pressable && n.props.str(PropId::Href).is_none()
                || exact_kernel::control::ControlKind::of(n.node_type, &n.props)
                    == Some(exact_kernel::control::ControlKind::Button)
        };
        let starts = |n: &DocNode| {
            let up = parent(n);
            neutral
                && n.props.str(PropId::SemanticTag) == Some("header")
                && up.is_some_and(|p| p.props.get(PropId::NavigationKey).is_some())
                || alert(n)
                || up.is_some_and(alert) && !button(n)
                || surface(n)
        };
        let mut at = Some(node);
        while let Some(n) = at {
            if n.style.written.has(StyleId::TextColor) {
                return true;
            }
            if n.style.mask.has(StyleId::TextColor) || starts(n) {
                return false;
            }
            at = parent(n);
        }
        false
    }

    /// The active head, as [`crate::Runner::head`] reads a kernel's tree.
    pub fn head(&self) -> crate::Head {
        crate::head::head_of(self.roots.clone(), |id| {
            self.node(id).map(|n| {
                (
                    n.node_type,
                    &n.props,
                    crate::head::Children::ids(&n.children),
                )
            })
        })
    }

    /// Every node's listener declarations, as [`crate::Runner::handlers`]
    /// reads them for a kernel's live views.
    pub fn handlers(&self, plan: &Plan) -> SortedMap<ViewId, Vec<EventKind>> {
        self.nodes
            .iter()
            .filter_map(|n| Some((n.id, plan.node(n.site?).handlers)))
            .filter(|(_, handlers)| handlers.len > 0)
            .map(|(id, handlers)| (id, handlers.iter().map(|h| plan.handler(h).event).collect()))
            .collect()
    }

    /// The node an SVG reference `#id` from `from` names, by the kernel's
    /// rule (`Kernel::resolve_id`): the one node with that `id`, or of
    /// several the nearest to `from`.
    pub fn resolve_id(&self, from: ViewId, id: &str) -> Option<ViewId> {
        self.references.resolve(
            id,
            self.node(from).map(|n| n.id),
            || self.ids.get(id).into_iter().flatten().copied(),
            |node| self.node(node).and_then(|n| n.parent),
            |node| {
                self.node(node)
                    .into_iter()
                    .flat_map(|n| n.children.iter().copied())
            },
        )
    }

    /// [`Self::resolve_id`] among the nodes `keep` admits, reusing `index` across lookups with one
    /// consistent filter (`Kernel::resolve_id_among_in`).
    pub fn resolve_id_among_in(
        &self,
        index: &exact_kernel::svg::refs::IdIndex<ViewId>,
        from: ViewId,
        id: &str,
        keep: impl Fn(ViewId) -> bool,
    ) -> Option<ViewId> {
        let named = self.ids.get(id)?;
        if named.is_empty() {
            return None;
        }
        index.resolve_cached_empty(
            id,
            self.node(from).map(|n| n.id),
            || named.iter().copied().filter(|node| keep(*node)),
            |node| self.node(node).and_then(|n| n.parent),
            |node| {
                self.node(node)
                    .into_iter()
                    .flat_map(|n| n.children.iter().copied())
            },
        )
    }

    /// [`Self::resolve_id_among_in`] using this document's own filtered index across one document
    /// write whose filter does not vary by reference.
    pub fn resolve_id_among_cached(
        &self,
        from: ViewId,
        id: &str,
        keep: impl Fn(ViewId) -> bool,
    ) -> Option<ViewId> {
        self.resolve_id_among_in(&self.filtered_references, from, id, keep)
    }

    /// [`Self::resolve_id`] among the nodes `keep` admits (`Kernel::resolve_id_among`).
    pub fn resolve_id_among(
        &self,
        from: ViewId,
        id: &str,
        keep: &dyn Fn(ViewId) -> bool,
    ) -> Option<ViewId> {
        self.resolve_id_among_in(&exact_kernel::svg::refs::IdIndex::default(), from, id, keep)
    }
}

impl Tree {
    /// The document's nodes, from the values the tree's bindings last took.
    pub(crate) fn document(
        &self,
        plan: &Plan,
        sites: &SiteIndex,
        theme: &ThemeIndex,
        fonts: Rc<RefCell<bridge::RuntimeFonts>>,
        viewport: &crate::viewport::Viewport,
        defer_media: bool,
        root: f32,
    ) -> Result<DocTree, DocTreeError> {
        if self.portals.is_some() {
            // The fold writes each node under its declared parent; only the
            // kernel's render shows a mover under its destination
            // (@ref LLP 1013.002 D7).
            return Err(DocTreeError::Unsupported("a portal"));
        }
        let mut build = Build {
            plan,
            sites,
            theme,
            fonts,
            viewport,
            defer_media,
            root,
            doc: DocTree::default(),
            shared: vec![None; plan.nodes.len()],
        };
        build.doc.roots = roots_of(&self.children);
        // What the fold parses is kept from the sweep until its keep is made.
        let _batch = exact_kernel::style::wide::Batch::open();
        build.children(&self.children, None, 0)?;
        // Its styles' wide colours, kept while the tree lives: it is no
        // kernel's (LLP 1121 stage 4).
        let nodes = &build.doc.nodes;
        build.doc.kept = exact_kernel::style::wide::Keep::of(|m| {
            for node in nodes {
                exact_kernel::style::wide::Colors::colors(&*node.style, m);
            }
        });
        Ok(build.doc)
    }
}

struct Build<'p> {
    plan: &'p Plan,
    sites: &'p SiteIndex,
    theme: &'p ThemeIndex,
    fonts: Rc<RefCell<bridge::RuntimeFonts>>,
    viewport: &'p crate::viewport::Viewport,
    defer_media: bool,
    /// The root font size, which `rem` is a multiple of.
    root: f32,
    doc: DocTree,
    /// Each plan node's rows when every style binding it has reads nothing:
    /// one allocation for all its instances.
    shared: Vec<Option<(Rc<StyleProps>, exact_kernel::StyleMask)>>,
}

impl Build<'_> {
    fn children(
        &mut self,
        children: &[Child],
        parent: Option<(ViewId, NodeType)>,
        depth: u32,
    ) -> Result<(), DocTreeError> {
        for child in children {
            match child {
                Child::Node(n) => self.node(n, parent, depth)?,
                Child::Region(r) => match &r.active {
                    Active::Arm { roots, .. } => self.children(roots, parent, depth)?,
                    Active::Rows { rows } => {
                        for row in rows {
                            self.children(&row.roots, parent, depth)?;
                        }
                    }
                },
            }
        }
        Ok(())
    }

    fn node(
        &mut self,
        n: &NodeInst,
        parent: Option<(ViewId, NodeType)>,
        depth: u32,
    ) -> Result<(), DocTreeError> {
        let wire = self.plan.node(n.node).node_type;
        let node_type = NodeType::from_wire(wire)
            .ok_or_else(|| DocTreeError::Refused(format!("unknown node type {wire}")))?;
        // What the kernel's `SetChildren` checks (`txn::validate`).
        if let Some((parent_view, parent_type)) = parent {
            let refuse = |why: &str| {
                Err(DocTreeError::Refused(format!(
                    "view {parent_view} ({parent_type:?}) and child {} ({node_type:?}): {why}",
                    n.view
                )))
            };
            if !parent_type.can_hold_children() {
                return refuse("a leaf holds no children");
            }
            if parent_type == NodeType::Text && !node_type.in_text() {
                return refuse("a paragraph holds only inline runs and images");
            }
            if parent_type.is_svg_container() != node_type.is_svg_element() {
                return refuse("an svg holds SVG elements, and they live only there");
            }
        }
        if depth > exact_kernel::MAX_DEPTH {
            return Err(DocTreeError::Refused(format!(
                "view {} is deeper than {}",
                n.view,
                exact_kernel::MAX_DEPTH
            )));
        }
        let (style, props, themed) = self.fold(n, node_type, parent.map(|(view, _)| view))?;
        let list = match n.list() {
            Some(list) => Some(
                list.document_children(self.plan)
                    .map_err(|e| DocTreeError::Refused(format!("{e:?}")))?,
            ),
            None => None,
        };
        let children = match &list {
            Some(list) => list
                .iter()
                .map(|child| match child {
                    ListChild::Fixed(view, _)
                    | ListChild::Spacer(view, _)
                    | ListChild::SlackSpacer(view, _)
                    | ListChild::Row(view, ..) => *view,
                })
                .collect(),
            None => roots_of(&n.children),
        };
        self.push(DocNode {
            id: n.view,
            node_type,
            parent: parent.map(|(view, _)| view),
            children,
            style,
            props,
            has_looks: self
                .plan
                .looks
                .binary_search_by_key(&n.node.0, |look| look.node.0)
                .is_ok(),
            themed,
            is_root: parent.is_none(),
            site: Some(n.node),
        });
        let here = Some((n.view, node_type));
        let Some(list) = list else {
            return self.children(&n.children, here, depth + 1);
        };
        // A virtualized list: its spacers and its mounted rows' wrappers,
        // which the list makes, around each row's root.
        if depth + 1 > exact_kernel::MAX_DEPTH {
            return Err(DocTreeError::Refused(format!(
                "view {} is deeper than {}",
                n.view,
                exact_kernel::MAX_DEPTH
            )));
        }
        for child in list {
            if let ListChild::Fixed(view, hidden) = child {
                if let Some(root) =
                    super::find::locate(&n.children, view, &mut Default::default(), None)
                {
                    self.node(root, here, depth + 1)?;
                    if hidden {
                        let index = self
                            .doc
                            .index
                            .get(&view)
                            .copied()
                            .expect("fixed root emitted");
                        self.doc.nodes[index as usize].props.set(
                            exact_kernel::PropId::Inert,
                            exact_kernel::PropValue::Bool(true),
                        );
                        self.doc.nodes[index as usize].props.set(
                            exact_kernel::PropId::AccessibilityElementsHidden,
                            exact_kernel::PropValue::Bool(true),
                        );
                    }
                }
                continue;
            }
            let (view, style, props, roots) = match child {
                ListChild::Fixed(..) => unreachable!(),
                ListChild::Spacer(view, style) => {
                    let mut props = PropList::new();
                    props.set(
                        exact_kernel::PropId::Dataset,
                        exact_kernel::PropValue::Str(r#"{"exact-list-spacer":""}"#.into()),
                    );
                    props.set(
                        exact_kernel::PropId::AccessibilityElementsHidden,
                        exact_kernel::PropValue::Bool(true),
                    );
                    (view, style, props, None)
                }
                ListChild::SlackSpacer(view, style) => {
                    let mut props = PropList::new();
                    props.set(
                        exact_kernel::PropId::Dataset,
                        exact_kernel::PropValue::Str(exact_kernel::rows::LIST_SLACK_DATASET.into()),
                    );
                    props.set(
                        exact_kernel::PropId::AccessibilityElementsHidden,
                        exact_kernel::PropValue::Bool(true),
                    );
                    (view, style, props, None)
                }
                ListChild::Row(view, style, props, roots) => (view, style, props, Some(roots)),
            };
            self.push(DocNode {
                id: view,
                node_type: NodeType::View,
                parent: Some(n.view),
                children: roots.map(roots_of).unwrap_or_default(),
                style: Rc::new(style),
                props,
                has_looks: false,
                themed: exact_kernel::StyleMask::EMPTY,
                is_root: false,
                site: None,
            });
            if let Some(roots) = roots {
                self.children(roots, Some((view, NodeType::View)), depth + 2)?;
            }
        }
        Ok(())
    }

    fn push(&mut self, node: DocNode) {
        if let Some(id) = node.props.str(exact_kernel::PropId::Id) {
            self.doc
                .ids
                .entry(id.to_string())
                .or_default()
                .push(node.id);
        }
        self.doc.index.insert(node.id, self.doc.nodes.len() as u32);
        self.doc.nodes.push(node);
    }

    /// The node's rows and props, as the kernel holds them after the ops its
    /// bindings' values made (`NodeInst::emit_bindings`).
    fn fold(
        &mut self,
        n: &NodeInst,
        node_type: NodeType,
        parent: Option<ViewId>,
    ) -> Result<(Rc<StyleProps>, PropList, exact_kernel::StyleMask), DocTreeError> {
        let plan = self.plan;
        let row = plan.node(n.node);
        let deps = &self.sites.data.deps;
        let constant = row.bindings.iter().all(|b| {
            plan.binding(b).kind != BindingKind::Style || deps.bindings[b.0 as usize].is_constant()
        });
        let shared = constant
            .then(|| self.shared[n.node.0 as usize].clone())
            .flatten();
        let mut props = PropList::new();
        let mut patch = StyleProps::default();
        let mut themed = exact_kernel::StyleMask::EMPTY;
        let themed_plan = !plan.theme.is_empty();
        for (i, b) in row.bindings.iter().enumerate() {
            let binding = plan.binding(b);
            let Some(value) = n.emitted(plan, self.sites, i) else {
                if n.is_trapped(b) && binding.kind == BindingKind::Style && shared.is_none() {
                    if let Some(style) = StyleId::from_bit(binding.id as u32) {
                        patch.clear(exact_kernel::StyleMask::of(style));
                        themed.clear(style);
                        if binding.written {
                            patch.written.set(style);
                        } else {
                            patch.written.clear(style);
                        }
                    }
                }
                continue;
            };
            let value = &value;
            let node_type = exact_kernel::NodeType::from_wire(row.node_type)
                .unwrap_or(exact_kernel::NodeType::View);
            match binding.kind {
                BindingKind::Prop => match bridge::prop_value(node_type, binding.id, value) {
                    Ok((prop, value)) => {
                        let value = bridge::icon_source(plan, prop, value);
                        let value = match prop {
                            exact_kernel::PropId::DecorationStyles => {
                                // A detached runner has no accepted paint to reuse.
                                self.theme.decoration_styles(n.view, &value).map_or_else(
                                    || {
                                        crate::decorations::resolve_styles(
                                            plan, n.tuple, &value, None,
                                        )
                                        .value
                                    },
                                    |styles| styles.value.clone(),
                                )
                            }
                            _ => bridge::atom_face_paint(plan, prop, value, &mut Vec::new()),
                        };
                        props.set(prop, value);
                    }
                    // Cleared, with a journal line on a kernel's commit.
                    Err(
                        bridge::BridgeError::PropKind { prop, .. }
                        | bridge::BridgeError::Unset(prop),
                    ) => {
                        props.remove(prop);
                    }
                    Err(e) => return Err(DocTreeError::Refused(format!("{e:?}"))),
                },
                BindingKind::Style if shared.is_some() => {}
                // `none` clears the row: unset in a fold from the default. An
                // authored CSS-wide clear keeps its declaration's intent, as a
                // kernel's `ClearStyle` does (`NodeInst::emit_bindings`).
                BindingKind::Style if matches!(value, Value::Option(None)) => {}
                BindingKind::Style if bridge::unsets(binding.id, value) => {
                    if let Some(style) = StyleId::from_bit(binding.id as u32) {
                        patch.clear(exact_kernel::StyleMask::of(style));
                        themed.clear(style);
                        if binding.written {
                            patch.written.set(style);
                        } else {
                            patch.written.clear(style);
                        }
                    }
                }
                BindingKind::Style => {
                    let (family_value, family_id) =
                        bridge::family_binding(plan, Some(&*self.fonts), &binding, value);
                    let styled = if let Some(id) = family_id {
                        if let Some(style) = StyleId::from_bit(binding.id as u32) {
                            themed.clear(style);
                        }
                        bridge::set_runtime_font_style(
                            &mut patch,
                            &binding,
                            id,
                            plan.stacks.len() + self.fonts.borrow().names().len(),
                        )
                    } else {
                        if themed_plan {
                            exact_kernel::style::theme::take_named();
                        }
                        let styled =
                            bridge::set_binding_style(&mut patch, &binding, family_value, plan);
                        if themed_plan {
                            let tokens = exact_kernel::style::theme::take_named();
                            if let Some(style) = StyleId::from_bit(binding.id as u32) {
                                if styled.is_ok() && tokens != 0 {
                                    themed.set(style);
                                } else {
                                    themed.clear(style);
                                }
                            }
                        }
                        styled
                    };
                    if let Ok(style) = styled {
                        if !binding.written {
                            patch.written.clear(style);
                        }
                    }
                    match styled {
                        Ok(StyleId::Animation) => {
                            self.sites.keyframes.resolve(&mut patch.animation);
                        }
                        Ok(StyleId::ExitAnimation) => {
                            self.sites.keyframes.resolve(&mut patch.rare.exit_animation);
                        }
                        Ok(StyleId::ViewTransitionNew) => {
                            self.sites
                                .keyframes
                                .resolve(&mut patch.rare.view_transition_new);
                        }
                        Ok(StyleId::ViewTransitionOld) => {
                            self.sites
                                .keyframes
                                .resolve(&mut patch.rare.view_transition_old);
                        }
                        Ok(_) => {}
                        // A value its row refuses is unset, its declaration's
                        // intent kept, as on a kernel (`ClearStyle`).
                        Err(
                            bridge::BridgeError::Style(_) | bridge::BridgeError::StyleKind { .. },
                        ) => {
                            if let Some(style) = StyleId::from_bit(binding.id as u32) {
                                patch.clear(exact_kernel::StyleMask::of(style));
                                if binding.written {
                                    patch.written.set(style);
                                } else {
                                    patch.written.clear(style);
                                }
                            }
                        }
                        Err(e) => return Err(DocTreeError::Refused(format!("{e:?}"))),
                    }
                }
            }
        }
        if let Some((style, themed)) = shared {
            return Ok((style, props, themed));
        }
        if !self.defer_media {
            super::media::fold_into_doc_viewport(
                plan,
                n.node,
                self.viewport,
                self.sites,
                &self.fonts,
                &mut patch,
                &mut themed,
            );
        }
        let around =
            !patch.relative.is_empty() && self.resolve(&mut patch, node_type, &props, parent)?;
        if !plan.axes.is_empty() || !plan.theme.is_empty() && patch.mask.has(StyleId::ColorScheme) {
            // A token's slice is the tuple around the node and a mode
            // boundary's implied rows, which the instance tree keeps
            // (LLP 1121 D7); the fold doesn't.
            return Err(DocTreeError::Unsupported(
                "a design's modes or a themed scheme boundary",
            ));
        }
        patch
            .validate_domain()
            .map_err(|e| DocTreeError::Refused(format!("view {}: {e:?}", n.view)))?;
        let style = Rc::new(patch);
        // An `em` that read the font size around the node is this instance's.
        if constant && !around {
            self.shared[n.node.0 as usize] = Some((Rc::clone(&style), themed));
        }
        Ok((style, props, themed))
    }

    /// Resolves the node's relative rows as a kernel's commit does
    /// (`txn::relative::resolve`): `font-size` first, its `em` the parent's
    /// font size, then each other row, its `em` the node's own; `rem`, a text
    /// style and a length ramp are the root's. Whether an `em` read the font
    /// size around the node.
    fn resolve(
        &self,
        patch: &mut StyleProps,
        node_type: NodeType,
        props: &PropList,
        parent: Option<ViewId>,
    ) -> Result<bool, DocTreeError> {
        use exact_kernel::style::relative::Unit;
        let control = has_control_font(node_type, props, patch);
        let rows: Vec<_> = patch.relative.iter().collect();
        // A viewport length and a hairline read the viewport and the
        // display's scale, which the fold doesn't hold; no other unit reads
        // `env` or `device` below.
        if rows
            .iter()
            .any(|(_, unit, _)| matches!(unit, Unit::Viewport(_) | Unit::Hairline))
        {
            return Err(DocTreeError::Unsupported("a viewport length or a hairline"));
        }
        let env = exact_kernel::Env::default();
        let mut around = false;
        let mut inherited = || {
            around = true;
            if control {
                // Its text start's font size, which the fold doesn't hold.
                return Err(DocTreeError::Unsupported(
                    "an em length a native control's font sets",
                ));
            }
            self.computed_font(parent)
        };
        let px = |unit: Unit, n, em| unit.px(n, self.root, em, 1.0, &env);
        if let Some((unit, n)) = patch.relative.get(StyleId::FontSize) {
            let em = if unit == Unit::Em { inherited()? } else { 0.0 };
            patch.resolve_relative(StyleId::FontSize, px(unit, n, em));
        }
        let reads_em = rows
            .iter()
            .any(|&(id, unit, _)| id != StyleId::FontSize && unit == Unit::Em);
        let em = if !reads_em {
            0.0
        } else if patch.mask.has(StyleId::FontSize) {
            patch.font_size
        } else {
            inherited()?
        };
        for (id, unit, n) in rows {
            if id != StyleId::FontSize {
                patch.resolve_relative(id, px(unit, n, em));
            }
        }
        Ok(around)
    }

    /// The font size node `view` computes, as a kernel's `computed_source`
    /// finds it: its own, else its parent's, else the root's. A native
    /// control's text start sets one the fold doesn't hold.
    fn computed_font(&self, mut view: Option<ViewId>) -> Result<f32, DocTreeError> {
        while let Some(node) = view.and_then(|v| self.doc.node(v)) {
            if node.style.mask.has(StyleId::FontSize) {
                return Ok(node.style.font_size);
            }
            if has_control_font(node.node_type, &node.props, &node.style) {
                return Err(DocTreeError::Unsupported(
                    "an em length a native control's font sets",
                ));
            }
            view = node.parent;
        }
        Ok(self.root)
    }
}

/// Whether a kernel gives the node a native control's text start, which sets
/// its font size (`NodeArena::control_text_start`): a native button or text
/// control.
fn has_control_font(node_type: NodeType, props: &PropList, style: &StyleProps) -> bool {
    node_type == NodeType::TextInput && style.appearance != exact_kernel::Appearance::None
        || exact_kernel::ControlKind::of(node_type, props)
            == Some(exact_kernel::ControlKind::Button)
}

/// One child of a virtualized list's view, as a document written without a
/// kernel holds it (LLP 1048.004): a spacer, or a mounted row's wrapper
/// around its root.
pub(in crate::instance) enum ListChild<'a> {
    /// A spacer: its view and style (its props are fixed: hidden).
    Spacer(ViewId, StyleProps),
    /// A leading underflow slack spacer (`align-content="end"`).
    SlackSpacer(ViewId, StyleProps),
    /// An authored fixed root, emitted by the owning node's ordinary children.
    Fixed(ViewId, bool),
    /// A mounted row: its wrapper, the wrapper's style and props, and the
    /// row's roots.
    Row(ViewId, StyleProps, exact_kernel::PropList, &'a [Child]),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn doc_tree_filtered_references_reuse_one_index_linearly() {
        let n = 128u32;
        let mut doc = DocTree::default();
        let style = Rc::new(StyleProps::default());
        let mut push_node =
            |id: ViewId, parent: Option<ViewId>, children: Vec<ViewId>, elem_id: Option<&str>| {
                let idx = doc.nodes.len() as u32;
                doc.index.insert(id, idx);
                let mut props = PropList::default();
                if let Some(name) = elem_id {
                    props.set(
                        exact_kernel::PropId::Id,
                        exact_kernel::PropValue::Str(name.into()),
                    );
                    doc.ids.entry(name.into()).or_default().push(id);
                }
                doc.nodes.push(DocNode {
                    id,
                    node_type: NodeType::View,
                    parent,
                    children,
                    style: Rc::clone(&style),
                    props,
                    has_looks: false,
                    themed: exact_kernel::StyleMask::EMPTY,
                    is_root: parent.is_none(),
                    site: None,
                });
            };
        let mut root_children = Vec::with_capacity(n as usize + 1);
        for i in 0..n {
            root_children.push(10 + i * 3);
        }
        let literal = 9000u32;
        root_children.push(literal);
        push_node(1, None, root_children, None);
        doc.roots.push(1);
        for i in 0..n {
            let chart = 10 + i * 3;
            let def = 11 + i * 3;
            let use_node = 12 + i * 3;
            push_node(chart, Some(1), vec![def, use_node], None);
            push_node(def, Some(chart), vec![], Some("shade"));
            push_node(use_node, Some(chart), vec![], None);
        }
        push_node(literal, Some(1), vec![], Some("shade"));

        // Cached resolution across N references scans the N+1 candidates once, not N*(N+1).
        let calls = Cell::new(0usize);
        for i in 0..n {
            let from = 12 + i * 3;
            assert_eq!(
                doc.resolve_id_among_cached(from, "shade", |v| {
                    calls.set(calls.get() + 1);
                    v == literal
                }),
                Some(literal)
            );
        }
        assert_eq!(calls.get(), (n + 1) as usize);

        // `nodes_mut()` clears the filtered cache too, and all-excluded candidates cache empty in O(N).
        let _ = doc.nodes_mut();
        let empty_calls = Cell::new(0usize);
        for i in 0..n {
            let from = 12 + i * 3;
            assert_eq!(
                doc.resolve_id_among_cached(from, "shade", |_| {
                    empty_calls.set(empty_calls.get() + 1);
                    false
                }),
                None
            );
        }
        assert_eq!(empty_calls.get(), (n + 1) as usize);
    }
}
