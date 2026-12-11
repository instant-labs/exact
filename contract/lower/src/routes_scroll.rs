use super::*;

/// Whether a route's content scroller is a grouped list (`list
/// appearance="auto"`, `listStyle` `inset-grouped` or `grouped`: the two that
/// draw the grouped grey), resolved as the hosts resolve it (LLP 1115.000
/// D11.1): the element a literal `navigationScroll` names by `id`, else the
/// shallowest one that scrolls on y, eight levels down at most, in tree
/// order at each depth. False where the compiler cannot tell (a computed
/// name or id, a class or a computed row on a box that may scroll): the
/// platform's default is then not supplied, as a doubt is never the author's
/// loss.
pub(super) fn scrolls_a_grouped_list<'a>(
    tag: &'a str,
    attrs: &'a [Attr],
    children: &'a [Node],
) -> bool {
    type El<'a> = (&'a str, &'a [Attr], &'a [Node]);
    // The elements `nodes` hold, through `if`, `for` and `match` but not
    // through an element, in order.
    let level = |nodes: &'a [Node], out: &mut Vec<El<'a>>| {
        for (node, ()) in Node::walk_with(nodes, (), |n, ()| match n {
            Node::Element { .. } | Node::Use { .. } | Node::Children { .. } => [None, None],
            _ => [Some(()), Some(())],
        }) {
            if let Node::Element {
                tag,
                attrs,
                children,
                ..
            } = node
            {
                out.push((tag, attrs, children));
            }
        }
    };
    let grouped = |(tag, attrs, _): &El| {
        matches!(
            crate::grouped::style(tag, attrs),
            Ok(Some("inset-grouped" | "grouped"))
        )
    };
    let named = attrs.iter().rev().find(|a| a.name == "navigationScroll");
    let named = match named.map(|a| &a.value) {
        None => None,
        Some(Expr::Str(name, _)) if name.is_empty() => None,
        Some(Expr::Str(name, _)) => Some(name),
        Some(_) => return false,
    };
    if let Some(name) = named {
        // Every element of the route: the carriers of the id must all be
        // grouped lists, and a computed id may name another.
        let (mut carriers, mut all, mut stack) = (Vec::new(), Vec::new(), Vec::new());
        level(children, &mut stack);
        while let Some(el) = stack.pop() {
            all.push(el);
            level(el.2, &mut stack);
        }
        for el in all {
            match el.1.iter().rev().find(|a| a.name == "id").map(|a| &a.value) {
                Some(Expr::Str(id, _)) if id == name => carriers.push(el),
                Some(Expr::Str(..)) | None => {}
                Some(_) => return false,
            }
        }
        return !carriers.is_empty() && carriers.iter().all(grouped);
    }
    // The route itself comes first, as the hosts' search starts at it.
    let mut row: Vec<El> = vec![(tag, attrs, children)];
    for _ in 0..8 {
        for el in &row {
            match scrolls_y(el.0, el.1) {
                Some(false) => {}
                Some(true) => return grouped(el),
                None => return false,
            }
        }
        let mut next = Vec::new();
        for el in &row {
            level(el.2, &mut next);
        }
        if next.is_empty() {
            break;
        }
        row = next;
    }
    false
}

/// Whether a box scrolls on y by its literal rows, `None` where a class, a
/// style or a computed row may say otherwise: a `scroll` or `list` unless an
/// overflow row stills it, a plain box only by `overflow` `auto` or `scroll`.
fn scrolls_y(tag: &str, attrs: &[Attr]) -> Option<bool> {
    let scroller = matches!(tag, "scroll" | "list");
    if !scroller && !PLAIN.contains(&tag) {
        return Some(false);
    }
    for a in attrs {
        match a.name.as_str() {
            "class" | "style" => return None,
            "flex-direction" if scroller => return None,
            name if name.starts_with("ua:") => return None,
            _ => {}
        }
    }
    let y = if scroller { "scroll" } else { "visible" };
    crate::overflow::Overflow::of(attrs, y).scrolls_y()
}
