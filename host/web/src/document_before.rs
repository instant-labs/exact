//! The routes, document scroller and hero known before any opening tag streams.

use super::{
    attribute, bars::bar_header, props_of, tag_of, NodeFacts, PropId, Route, SortedMap, SortedSet,
    Source, ViewId,
};
use exact_plan::EventKind;

pub(super) fn first_prop<S: Source>(src: &S, roots: &[ViewId], id: PropId) -> Option<String> {
    roots
        .first()
        .and_then(|root| src.facts(*root))
        .and_then(|n| n.props.str(id).map(str::to_owned))
}

/// The image selected for a JavaScript page's preload and fetch priority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeroImage {
    /// The source URL before HTML escaping.
    pub src: String,
    /// The `<img>`'s `crossorigin` value, before HTML escaping.
    pub crossorigin: Option<String>,
    /// Byte offset in `Document::root` for adding a missing `fetchpriority` attribute.
    pub priority_at: Option<usize>,
}

impl HeroImage {
    /// The `<img>`'s priority attribute, which its preload carries too: the
    /// preload starts the request, at the preload's priority, so a preload
    /// without it fetches the hero at low priority (LLP 1048.007 D5).
    pub const PRIORITY: &'static str = " fetchpriority=\"high\"";

    /// The `<link rel="preload">` that makes the `<img>`'s request: its URL
    /// and `crossorigin`, escaped as the `<img>` escapes them, and its
    /// priority. Chrome leaves a preload of another CORS mode unused and
    /// fetches the image twice. `None` for a value with a NUL character,
    /// which the walk refuses too.
    pub fn preload(&self) -> Option<String> {
        let mut link = String::from("<link rel=\"preload\" as=\"image\"");
        attribute(&mut link, "href", &self.src).ok()?;
        if let Some(crossorigin) = &self.crossorigin {
            attribute(&mut link, "crossorigin", crossorigin).ok()?;
        }
        link.push_str(Self::PRIORITY);
        link.push('>');
        Some(link)
    }
}

/// Whether a node carries `data-exact-defer` or `data-exact-unloaded` via its `dataset` prop.
fn has_secondary_dataset(node: &NodeFacts<'_>) -> bool {
    node.props.str(PropId::Dataset).is_some_and(|json| {
        super::dataset(json)
            .into_iter()
            .any(|(k, _)| k == "exact-defer" || k == "exact-unloaded")
    })
}

/// Whether an `<img>`'s HTML attributes disqualify it from being selected as the LCP hero.
fn skip_hero_image_props(props: &SortedMap<String, String>) -> bool {
    props
        .get("loading")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("lazy"))
        || props
            .get("fetchpriority")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("low"))
        || props
            .get("role")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("complementary"))
        || props.contains_key("data-exact-defer")
        || props.contains_key("data-exact-unloaded")
}

#[derive(Default)]
pub(super) struct Before {
    pub routes: SortedMap<ViewId, Route>,
    pub bars: SortedSet<ViewId>,
    pub page: SortedSet<ViewId>,
    pub hero: Option<(ViewId, HeroImage)>,
    /// [`super::Document::shown_views`].
    pub shown_views: Vec<u32>,
    hero_seen: bool,
}

impl Before {
    pub fn new<S: Source>(
        src: &S,
        roots: &[ViewId],
        handlers: &SortedMap<ViewId, Vec<EventKind>>,
        lazy: &dyn Fn(ViewId) -> bool,
        assets: Option<&std::collections::HashMap<String, String>>,
    ) -> Self {
        let mut before = Self::default();
        let mut live = Vec::new();
        for root in roots {
            before.scan(
                src,
                handlers,
                lazy,
                assets,
                *root,
                false,
                false,
                false,
                exact_kernel::Visibility::Visible,
                false,
                &mut Vec::new(),
                &mut live,
            );
        }
        if let [path] = &live[..] {
            before.page = path.iter().copied().collect();
        }
        before
    }

    /// Each path from the roots to an element that is a page scroller on the
    /// page, not in a hidden route, as the walk will find them: found
    /// before any opening tag streams, marking the routes and the shown
    /// deferred bodies as it goes. `unwritten`: inside a body the walk leaves
    /// out (`defer="open"` or `"idle"`).
    #[allow(clippy::too_many_arguments)]
    fn scan<S: Source>(
        &mut self,
        src: &S,
        handlers: &SortedMap<ViewId, Vec<EventKind>>,
        lazy: &dyn Fn(ViewId) -> bool,
        assets: Option<&std::collections::HashMap<String, String>>,
        id: ViewId,
        hidden: bool,
        covered: bool,
        secondary: bool,
        mut visibility: exact_kernel::Visibility,
        unwritten: bool,
        path: &mut Vec<ViewId>,
        live: &mut Vec<Vec<ViewId>>,
    ) {
        let Some(node) = src.facts(id) else { return };
        if node.node_type.is_metadata() {
            return;
        }
        let hidden = hidden || self.routes.get(&id).is_some_and(|r| r.hidden);
        if !hidden
            && !matches!(
                node.node_type,
                exact_kernel::NodeType::SvgFe | exact_kernel::NodeType::SvgFilter
            )
            && node.props.bool(PropId::ScrollDocument) == Some(true)
        {
            live.push(path.clone());
        }
        let tag = tag_of(&node, false);
        // A popover or dialog is closed until a script opens it, and the
        // browser does not show a closed one.
        let covered = covered
            || self.routes.get(&id).is_some_and(|r| r.inert)
            || node.props.bool(PropId::Inert) == Some(true)
            || node.style.display == exact_kernel::Display::None
            || node.props.get(PropId::Popover).is_some()
            || tag == "dialog";
        let defer = node.props.str(PropId::Defer);
        // Secondary or deferred containers never supply the LCP hero candidate.
        let secondary = secondary
            || tag == "aside"
            || node
                .props
                .str(PropId::AccessibilityRole)
                .is_some_and(|r| r.trim().eq_ignore_ascii_case("complementary"))
            || defer.is_some()
            || has_secondary_dataset(&node);
        // Unlike `inert`, CSS `visibility` is inherited, and a descendant may
        // set it back to `visible`.
        if node.style.mask.has(exact_kernel::StyleId::Visibility) {
            visibility = node.style.visibility;
        }
        if !covered
            && !secondary
            && visibility == exact_kernel::Visibility::Visible
            && !self.hero_seen
            && tag == "img"
        {
            // A symbol is an icon, no hero, though one drawn from its file has
            // that file for its source.
            let props = props_of(&node);
            if !skip_hero_image_props(&props) {
                if let Some(source) = props.get("src").filter(|source| {
                    !source.is_empty()
                        && !source.starts_with("data:")
                        && !props.contains_key("data-symbol-source")
                }) {
                    // A first image in a repeated row is lazy; no later image replaces it.
                    self.hero_seen = true;
                    if !lazy(id) {
                        let src = match assets {
                            Some(assets) => {
                                super::rewrite_media_asset(assets, "img", "src", source)
                                    .into_owned()
                            }
                            None => source.to_owned(),
                        };
                        let hero = HeroImage {
                            src,
                            crossorigin: props.get("crossorigin").cloned(),
                            priority_at: None,
                        };
                        self.hero = Some((id, hero));
                    }
                }
            }
        }
        if !unwritten && defer == Some("shown") {
            if let Some(site) = src
                .site(id)
                .filter(|site| !self.shown_views.contains(&site.0))
            {
                self.shown_views.push(site.0);
            }
        }
        let unwritten = unwritten || defer.is_some_and(|when| when != "shown");
        let children = src.children(id);
        self.route_children(src, handlers, &node, &children);
        path.push(id);
        for child in children.iter().copied() {
            self.scan(
                src,
                handlers,
                lazy,
                assets,
                child,
                hidden,
                covered,
                secondary,
                visibility,
                unwritten,
                path,
                live,
            );
        }
        path.pop();
    }

    /// Mark the routes under a navigation root as `navigation.project` does;
    /// with tabs, as the `tabs` capability does.
    fn route_children<S: Source>(
        &mut self,
        src: &S,
        handlers: &SortedMap<ViewId, Vec<EventKind>>,
        node: &NodeFacts<'_>,
        children: &[ViewId],
    ) {
        if node.props.str(PropId::NavigationBack).is_none() {
            return;
        }
        let key = node.props.str(PropId::NavigationKey);
        let visit = node
            .props
            .get(PropId::NavigationVisit)
            .and_then(exact_kernel::PropValue::as_int);
        if let Some(tabs) = crate::link::linked().tabs {
            for (id, hidden, inert) in tabs(src, children, key, visit).1 {
                self.routes.insert(id, Route { hidden, inert });
                if let Some(header) = bar_header(src, handlers, id) {
                    self.bars.insert(header);
                }
            }
            return;
        }
        let routes: Vec<NodeFacts<'_>> = children
            .iter()
            .filter_map(|c| src.facts(*c))
            .filter(|c| c.props.str(PropId::NavigationKey).is_some())
            .collect();
        // A key that names no route leaves the stack as it is.
        let Some((_, selected)) =
            select_route_index(src, std::slice::from_ref(&routes), key, visit, |r| r.id)
        else {
            return;
        };
        let modal = routes[selected]
            .props
            .presentation()
            .is_some_and(exact_kernel::props::Presentation::sheet_like);
        for (index, route) in routes.iter().enumerate() {
            if let Some(header) = bar_header(src, handlers, route.id) {
                self.bars.insert(header);
            }
            let active = index == selected;
            let shown = active || (modal && index + 1 == selected);
            self.routes.insert(
                route.id,
                Route {
                    hidden: !shown,
                    inert: !active,
                },
            );
        }
    }
}

/// Match `routes.js`'s `selectIn`: when the navigation root carries a router visit
/// (`data-exact-visit`), prefer a route with the same `navigationKey` and visit,
/// falling back only to unvisited static routes with that key; otherwise prefer an
/// unvisited route with that key before any visited route with it.
pub(crate) fn select_route_index<S: Source + ?Sized, T>(
    src: &S,
    stacks: &[Vec<T>],
    key: Option<&str>,
    visit: Option<i64>,
    id_of: impl Fn(&T) -> ViewId,
) -> Option<(usize, usize)> {
    let key = key?;
    let locate = |want_visit: Option<Option<i64>>| {
        for (at, stack) in stacks.iter().enumerate() {
            if let Some(index) = stack.iter().position(|r| {
                src.facts(id_of(r)).is_some_and(|f| {
                    f.props.str(PropId::NavigationKey) == Some(key)
                        && want_visit.is_none_or(|w| {
                            f.props
                                .get(PropId::NavigationVisit)
                                .and_then(exact_kernel::PropValue::as_int)
                                == w
                        })
                })
            }) {
                return Some((at, index));
            }
        }
        None
    };
    if let Some(v) = visit {
        locate(Some(Some(v))).or_else(|| locate(Some(None)))
    } else {
        locate(Some(None)).or_else(|| locate(None))
    }
}

/// A navigation root's routes as `navigation.project` marks them when the
/// root has tabs (LLP 1075.003 §3.7), the `tabs` capability's walk:
/// `(selected_route, items)` where `items` is `(view, hidden, inert)` for
/// each tabpanel and each route. Every panel but the selected one is hidden
/// and inert, and each stack shows its own route; without tabs the stack is
/// the root's own rows. Empty when the key names no route, which leaves the
/// stack as it is.
pub type TabRoutes = fn(
    &dyn Source,
    &[ViewId],
    Option<&str>,
    Option<i64>,
) -> (Option<ViewId>, Vec<(ViewId, bool, bool)>);

/// [`TabRoutes`]: the panels are those the root's own tablist's tabs name
/// with `aria-controls`, in tab order — `navigation.js`'s `panelsOf`. A
/// tablist inside a route is that route's, never the root's.
pub fn tab_routes(
    src: &dyn Source,
    children: &[ViewId],
    key: Option<&str>,
    visit: Option<i64>,
) -> (Option<ViewId>, Vec<(ViewId, bool, bool)>) {
    // The root's tablists and tabpanels in tree order, none inside a route.
    let (mut lists, mut found) = (Vec::new(), Vec::new());
    let mut todo: Vec<ViewId> = children.iter().rev().copied().collect();
    while let Some(id) = todo.pop() {
        let Some(f) = src.facts(id) else { continue };
        match f.props.str(PropId::AccessibilityRole) {
            Some("tablist") => lists.push(id),
            Some("tabpanel") => found.push(id),
            _ => {}
        }
        if f.props.str(PropId::NavigationKey).is_none() {
            todo.extend(src.children(id).iter().rev());
        }
    }
    let mut panels = Vec::new();
    for list in lists {
        for tab in src.children(list).iter() {
            let Some(t) = src.facts(*tab) else { continue };
            let Some(target) = t
                .props
                .str(PropId::AccessibilityControls)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if t.props.str(PropId::AccessibilityRole) != Some("tab") {
                continue;
            }
            let id = |p: &ViewId| {
                src.facts(*p)
                    .is_some_and(|f| f.props.str(PropId::Id) == Some(target))
            };
            panels.extend(found.iter().find(|p| id(p)));
        }
        if !panels.is_empty() {
            break;
        }
    }
    // Each stack's routes: (view, modal).
    let mut stacks = Vec::new();
    let mut stack = |ids: &[ViewId]| {
        let mut routes = Vec::new();
        for id in ids {
            let Some(f) = src.facts(*id) else { continue };
            if f.props.str(PropId::NavigationKey).is_some() {
                let modal = f
                    .props
                    .presentation()
                    .is_some_and(exact_kernel::props::Presentation::sheet_like);
                routes.push((*id, modal));
            }
        }
        stacks.push(routes);
    };
    if panels.is_empty() {
        stack(children);
    }
    for panel in &panels {
        stack(&src.children(*panel));
    }
    let mut out = Vec::new();
    let Some((at, chosen)) = select_route_index(src, &stacks, key, visit, |r| r.0) else {
        return (None, out);
    };
    let selected_route = stacks[at].get(chosen).map(|r| r.0);
    for (index, panel) in panels.iter().enumerate() {
        out.push((*panel, index != at, index != at));
    }
    for (index, routes) in stacks.iter().enumerate() {
        let selected = if index == at {
            chosen
        } else {
            routes.len().saturating_sub(1)
        };
        let modal = routes.get(selected).is_some_and(|r| r.1);
        for (i, route) in routes.iter().enumerate() {
            let active = i == selected;
            let shown = active || (modal && i + 1 == selected);
            out.push((route.0, !shown, !active));
        }
    }
    (selected_route, out)
}

#[cfg(test)]
mod tests {
    use super::{skip_hero_image_props, Before, Source};
    use exact_kernel::{
        NodeFacts, NodeType, PropId, PropList, PropValue, SortedMap, StyleProps, ViewId,
    };
    use std::borrow::Cow;

    struct TestNode {
        id: ViewId,
        node_type: NodeType,
        props: PropList,
        style: StyleProps,
        children: Vec<ViewId>,
        is_root: bool,
    }

    struct TestTree(Vec<TestNode>);

    impl TestTree {
        fn container(id: ViewId, children: Vec<ViewId>, is_root: bool) -> TestNode {
            TestNode {
                id,
                node_type: NodeType::View,
                props: PropList::default(),
                style: StyleProps::default(),
                children,
                is_root,
            }
        }

        fn image(id: ViewId, src: &str) -> TestNode {
            let mut props = PropList::default();
            props.set(PropId::ImageSource, PropValue::from(src));
            TestNode {
                id,
                node_type: NodeType::Image,
                props,
                style: StyleProps::default(),
                children: Vec::new(),
                is_root: false,
            }
        }
    }

    impl Source for TestTree {
        fn facts(&self, id: ViewId) -> Option<NodeFacts<'_>> {
            self.0.iter().find(|n| n.id == id).map(|n| NodeFacts {
                id: n.id,
                node_type: n.node_type,
                style: &n.style,
                props: &n.props,
                has_looks: false,
                is_root: n.is_root,
                inline_run: false,
                symbol_color: false,
            })
        }

        fn children(&self, id: ViewId) -> Cow<'_, [ViewId]> {
            self.0
                .iter()
                .find(|n| n.id == id)
                .map_or(Cow::Borrowed(&[]), |n| Cow::Borrowed(&n.children))
        }

        fn resolve(&self, _from: ViewId, _id: &str) -> Option<ViewId> {
            None
        }

        fn resolve_among(
            &self,
            _from: ViewId,
            _id: &str,
            _keep: &dyn Fn(ViewId) -> bool,
        ) -> Option<ViewId> {
            None
        }

        fn site(&self, _id: ViewId) -> Option<exact_plan::NodesId> {
            None
        }
    }

    #[test]
    fn scan_skips_secondary_and_deferred_containers_and_selects_main_hero() {
        let mut aside = TestTree::container(2, vec![3], false);
        aside
            .props
            .set(PropId::SemanticTag, PropValue::from("aside"));

        let mut comp = TestTree::container(4, vec![5], false);
        comp.props
            .set(PropId::AccessibilityRole, PropValue::from("complementary"));

        let mut deferred = TestTree::container(6, vec![7], false);
        deferred.props.set(PropId::Defer, PropValue::from("shown"));

        let mut data_defer = TestTree::container(8, vec![9], false);
        data_defer.props.set(
            PropId::Dataset,
            PropValue::from("{\"exact-defer\":\"idle\"}"),
        );

        let mut data_unloaded = TestTree::container(10, vec![11], false);
        data_unloaded.props.set(
            PropId::Dataset,
            PropValue::from("{\"exact-unloaded\":\"1\"}"),
        );

        let main = TestTree::container(12, vec![13], false);
        let root = TestTree::container(1, vec![2, 4, 6, 8, 10, 12], true);

        let tree = TestTree(vec![
            root,
            aside,
            TestTree::image(3, "/aside.jpg"),
            comp,
            TestTree::image(5, "/complementary.jpg"),
            deferred,
            TestTree::image(7, "/deferred.jpg"),
            data_defer,
            TestTree::image(9, "/data-defer.jpg"),
            data_unloaded,
            TestTree::image(11, "/data-unloaded.jpg"),
            main,
            TestTree::image(13, "/hero.jpg"),
        ]);

        let handlers = SortedMap::new();
        let before = Before::new(&tree, &[1], &handlers, &|_| false, None);
        let (hero_id, hero) = before.hero.expect("primary hero should be selected");
        assert_eq!(hero_id, 13);
        assert_eq!(hero.src, "/hero.jpg");
    }

    #[test]
    fn scan_selects_no_hero_when_only_secondary_images_exist() {
        let mut aside = TestTree::container(2, vec![3], false);
        aside
            .props
            .set(PropId::SemanticTag, PropValue::from("aside"));
        let root = TestTree::container(1, vec![2], true);
        let tree = TestTree(vec![root, aside, TestTree::image(3, "/aside.jpg")]);
        let handlers = SortedMap::new();
        let before = Before::new(&tree, &[1], &handlers, &|_| false, None);
        assert!(before.hero.is_none());
    }

    #[test]
    fn skip_hero_image_props_filters_lazy_low_priority_and_deferred_attrs() {
        let mut plain = SortedMap::new();
        plain.insert("src".into(), "/hero.jpg".into());
        assert!(!skip_hero_image_props(&plain));

        let mut eager_high = plain.clone();
        eager_high.insert("loading".into(), "eager".into());
        eager_high.insert("fetchpriority".into(), "high".into());
        assert!(!skip_hero_image_props(&eager_high));

        for (k, v) in [
            ("loading", "lazy"),
            ("loading", "LAZY"),
            ("fetchpriority", "low"),
            ("fetchpriority", "LOW"),
            ("role", "complementary"),
            ("data-exact-defer", "open"),
            ("data-exact-unloaded", "1"),
        ] {
            let mut props = plain.clone();
            props.insert(k.into(), v.into());
            assert!(
                skip_hero_image_props(&props),
                "expected ({k}={v}) to be skipped as hero"
            );
        }
    }
}
