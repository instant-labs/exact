//! @ref LLP 1038 D2/D3 — one checked table, four positional shapes, encoded paths.

use super::*;

/// The router's table of the routes the author declared, unchecked: what a
/// location is matched against at run time (`Table::matches`), so what a
/// location written elsewhere (the manifest's `share_target.action`) is
/// checked against too.
pub fn table(routes: &contract_syntax::RoutesDecl) -> exact_route::Table {
    exact_route::Table {
        routes: routes
            .rows
            .iter()
            .map(|r| exact_route::Route {
                name: r.name.clone(),
                pattern: r.pattern.clone(),
                parent: r.parent,
                tab: r.tab,
                notfound: r.notfound,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// Why a pattern's escapes are not the one spelling of its URL, or None. The
/// URL Standard keeps an escape as written and the router compares paths as
/// serialized, while a host decodes every escape to find a file: an escape of
/// a character a path carries as itself (`%41`) or in lower case (`%c3`)
/// would be another route than the URL a browser sends for the same page.
/// Escapes of what a literal cannot hold raw (`%2F`, `%25`, `%3A`, …) stay.
fn escape_spelling(pattern: &str) -> Option<String> {
    // What a path carries as itself: printable ASCII that `canonical` leaves
    // raw and a literal admits, but `%` and `/`, which an escape alone means.
    let raw = |b: u8| (0x21..=0x7e).contains(&b) && !br#"%/\:?#*(){}+"<>^`|"#.contains(&b);
    let bytes = pattern.as_bytes();
    let (mut spelled, mut said, mut i) = (String::new(), None, 0);
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit));
        let (Some(hex), b'%') = (hex, bytes[i]) else {
            let len = pattern[i..].chars().next().map_or(1, char::len_utf8);
            spelled.push_str(&pattern[i..i + len]);
            i += len;
            continue;
        };
        let escape = &pattern[i..i + 3];
        let byte = u8::from_str_radix(&escape[1..], 16).ok()?;
        if raw(byte) {
            said.get_or_insert(format!(
                "`{escape}` escapes `{}`, which a URL carries as itself",
                byte as char
            ));
            spelled.push(byte as char);
        } else {
            if hex.iter().any(u8::is_ascii_lowercase) {
                said.get_or_insert(format!(
                    "a browser writes `{escape}` as `{}`",
                    escape.to_ascii_uppercase()
                ));
            }
            spelled.push_str(&escape.to_ascii_uppercase());
        }
        i += 3;
    }
    said.map(|said| format!("{said}; the router matches a path only as written, while a host serves both spellings alike: write `{spelled}`"))
}

pub(super) fn declare(file: &File, shapes: &mut Shapes) -> Result<(), TypeError> {
    let Some(routes) = &file.routes else {
        return Ok(());
    };
    if file.components.is_empty() {
        return err(
            "analyze-routes-not-root",
            "`routes` belongs in the app's root file beside a `component` declaration (importing a component with `use` alone does not define the root component)",
            routes.span,
        );
    }
    let mut table = table(routes);
    if let Err(e) = table.check() {
        let id = match e.code.as_str() {
            "route-duplicate" => "route-duplicate",
            "route-shadowed" => "route-shadowed",
            "route-parent-param" => "route-parent-param",
            "route-root" => "route-root",
            _ => "route-pattern",
        };
        return err(
            id,
            e.message,
            routes.rows.get(e.route).map_or(routes.span, |r| r.span),
        );
    }
    for row in &routes.rows {
        if let Some(message) = escape_spelling(&row.pattern) {
            return err(
                "route-pattern",
                format!("route {}: {message}", row.name),
                row.span,
            );
        }
    }
    // @ref LLP 1116.009 D2 — the `notfound` the compiler writes, beside the
    // table the author wrote and checked: the check above is of that table,
    // so a missing `/` is still refused.
    if contract_syntax::implicit_notfound(file) {
        let root = table.routes.iter().position(|r| r.tab).unwrap_or(0);
        table.routes.push(exact_route::Route {
            name: "notfound".into(),
            pattern: String::new(),
            parent: Some(root),
            tab: false,
            notfound: true,
            ..Default::default()
        });
    }
    for s in &file.shapes {
        if matches!(
            s.name.as_str(),
            "Router" | "Tab" | "Entry" | "Params" | "SharedFiles"
        ) {
            return err(
                "type-shape-reserved",
                format!("`{}` is declared by `routes`", s.name),
                s.span,
            );
        }
    }
    let record = |name: &str| Ty::Record(name.into());
    let list = |ty| Ty::List(Box::new(ty));
    for (name, fields) in [
        (
            "Router",
            vec![
                ("tab", Ty::String),
                ("tabs", list(record("Tab"))),
                ("next", Ty::Number),
            ],
        ),
        (
            "Tab",
            vec![("name", Ty::String), ("stack", list(record("Entry")))],
        ),
        (
            "Entry",
            vec![
                ("id", Ty::Number),
                ("name", Ty::String),
                ("url", Ty::String),
                ("tab", Ty::String),
                ("params", record("Params")),
                // @ref LLP 1153 D5 — beside the url, never part of it.
                ("fragment", Ty::String),
            ],
        ),
        // @ref LLP 1133.024 D3 — what `sharedFiles(entry, name)` answers.
        (
            "SharedFiles",
            vec![
                ("files", list(record("Picked"))),
                ("dropped", Ty::Number),
                ("pending", Ty::Number),
            ],
        ),
        (
            "Params",
            table
                .param_names()
                .into_iter()
                .map(|n| (n, Ty::String))
                .collect(),
        ),
    ] {
        shapes.map.insert(
            name.into(),
            fields.into_iter().map(|(n, t)| (n.into(), t)).collect(),
        );
    }
    shapes.routes = Some(table);
    Ok(())
}

/// A router value selects the roster overload even when an action has the
/// same name. Ordinary curried action references retain their precedence.
pub(super) fn value_call(name: &str, args: &[Expr], scope: &Scope, shapes: &Shapes) -> bool {
    shapes.routes.is_some()
        && Stdlib::from_name(name).is_some_and(|f| f.params().first() == Some(&"Router"))
        && args
            .first()
            .is_some_and(|e| infer(e, scope, shapes).ok() == Some(Ty::Record("Router".into())))
}

/// Router roster entries require the runtime context declared by `routes`.
/// The router's `push` and `replace` are also the web's list and text
/// spellings (`xs.push(x)`, `s.replace(a, b)`): a call that cannot be the
/// router's says what to write instead (@ref LLP 1088 D7.4).
pub(super) fn not_the_router(
    f: Stdlib,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    let list = || {
        args.first()
            .is_some_and(|a| matches!(infer(a, scope, shapes), Ok(Ty::List(_))))
    };
    let why = match f {
        Stdlib::Push if list() => {
            contract_syntax::idioms::refusal("push").expect("refused")
        }
        Stdlib::Replace if args.len() == 3 => "`replace(nav, location)` is the router's; for text, write `s.replaceAll(find, with)`, the web's `String.prototype.replaceAll` (LLP 1088 D2)".into(),
        _ => return Ok(()),
    };
    err("type-refused-idiom", why, span)
}

/// Whether a standard function exists only in an app with a `routes`
/// declaration: the router functions, and `encodeRouteSegment`.
pub fn needs_routes(f: Stdlib) -> bool {
    f.params()
        .iter()
        .copied()
        .chain(std::iter::once(f.returns()))
        .any(|ty| matches!(ty, "Router" | "Entry" | "list<Entry>"))
        || f == Stdlib::EncodeRouteSegment
}

pub(super) fn require_table(f: Stdlib, shapes: &Shapes, span: Span) -> Result<(), TypeError> {
    if needs_routes(f) && shapes.routes.is_none() {
        return err(
            "type-unknown-function",
            format!("declare `routes` to use `{}`", f.name()),
            span,
        );
    }
    Ok(())
}

pub(super) fn location(
    f: Stdlib,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    if !matches!(
        f,
        Stdlib::Open | Stdlib::Push | Stdlib::Replace | Stdlib::Go
    ) {
        return Ok(());
    }
    let Some(table) = &shapes.routes else {
        return Ok(());
    };
    match &args[1] {
        Expr::Template(parts, span) => {
            let call = path_call(parts, table, scope, shapes)
                .map(|c| match c.contains('`') {
                    true => format!(": write `` {c} ``"),
                    false => format!(": write `{c}`"),
                })
                .unwrap_or_default();
            err("route-template", format!("a computed location is `path(\"route\", …)`, which encodes each parameter (a `/` or `%` in a template's would make another location){call}"), *span)
        }
        Expr::Str(url, span) if table.matches_pattern(url).is_none() => {
            err("route-no-match", format!("no route matches `{url}`"), *span)
        }
        _ => Ok(()),
    }
}

/// The `path()` a template location spells, when each interpolation is a
/// whole segment of one route's pattern and simple enough to write back:
/// `` `/day/${d.key}` `` is `path("day", d.key)`. A query after it is
/// concatenated, `path("open") + `?u=${u}``.
fn path_call(
    parts: &[TemplatePart],
    table: &exact_route::Table,
    scope: &Scope,
    shapes: &Shapes,
) -> Option<String> {
    // Text that reads the same written back in a string or a template: no
    // escape, quote, backtick or `$` (the generic hint covers the rest).
    fn plain(s: &str) -> bool {
        !s.chars()
            .any(|c| matches!(c, '\\' | '`' | '"' | '$') || c.is_control())
    }
    fn written(e: &Expr) -> Option<String> {
        Some(match e {
            Expr::Ident(n, _) => n.clone(),
            Expr::Member(base, field, _) => format!("{}.{field}", written(base)?),
            Expr::Str(s, _) if plain(s) => format!("\"{s}\""),
            Expr::Number(n, _) => n.to_string(),
            Expr::Call(f, args, _) => {
                let args = args.iter().map(written).collect::<Option<Vec<_>>>()?;
                // A method, and `length`, as the author writes them.
                match (f.as_str(), args.split_first()) {
                    ("length", Some((recv, []))) => format!("{recv}.length"),
                    (m, Some((recv, rest))) if contract_syntax::idioms::is_method(m) => {
                        format!("{recv}.{m}({})", rest.join(", "))
                    }
                    _ => format!("{f}({})", args.join(", ")),
                }
            }
            _ => return None,
        })
    }
    if parts
        .iter()
        .any(|p| matches!(p, TemplatePart::Text(t) if !plain(t)))
    {
        return None;
    }
    // The path's segments, each its pieces, and the query's own text.
    let mut segments: Vec<Vec<Result<String, &Expr>>> = vec![Vec::new()];
    let mut query: Option<String> = None;
    for part in parts {
        match (part, query.as_mut()) {
            (TemplatePart::Text(t), Some(q)) => q.push_str(t),
            (TemplatePart::Expr(e), Some(q)) => q.push_str(&format!("${{{}}}", written(e)?)),
            (TemplatePart::Expr(e), None) => segments.last_mut()?.push(Err(e)),
            (TemplatePart::Text(t), None) => {
                for (i, c) in t.char_indices() {
                    match c {
                        '/' => segments.push(Vec::new()),
                        '?' | '#' => {
                            query = Some(t[i..].to_string());
                            break;
                        }
                        _ => match segments.last_mut()?.last_mut() {
                            Some(Ok(s)) => s.push(c),
                            _ => segments.last_mut()?.push(Ok(String::from(c))),
                        },
                    }
                }
            }
        }
    }
    let route = table.routes.iter().find(|r| {
        let pattern: Vec<&str> = r.pattern.split('/').collect();
        !r.notfound
            && pattern.len() == segments.len()
            && pattern
                .iter()
                .zip(&segments)
                .all(|(p, s)| match s.as_slice() {
                    [Err(_)] => p.starts_with(':'),
                    [Ok(text)] => p.starts_with(':') || *p == text.as_str(),
                    [] => p.is_empty(),
                    _ => false,
                })
    })?;
    let mut args = vec![format!("\"{}\"", route.name)];
    for (p, s) in route.pattern.split('/').zip(&segments) {
        match (p.starts_with(':'), s.as_slice()) {
            (true, [Err(e)]) => {
                let value = written(e)?;
                let ty = infer(e, scope, shapes).ok()?;
                args.push(if ty.is_string() || ty == Ty::Number {
                    value
                } else {
                    format!("`${{{value}}}`")
                });
            }
            (true, [Ok(text)]) => args.push(format!("\"{text}\"")),
            _ => {}
        }
    }
    let query = query.map(|q| format!(" + `{q}`")).unwrap_or_default();
    Some(format!("path({}){query}", args.join(", ")))
}

/// Expand the compiler's `path()` call to the ordinary template/roster AST.
/// Numbers use `toString` before the shared segment validator/encoder.
pub fn expand_path(
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Expr, TypeError> {
    let unknown = || {
        TypeError::rejected(
            "route-unknown",
            "`path()` needs a known route name and its exact parameter count",
            span,
        )
    };
    let Some(table) = &shapes.routes else {
        return err("route-unknown", "declare `routes` to use `path()`", span);
    };
    let Some(Expr::Str(name, _)) = args.first() else {
        return err(
            "route-unknown",
            "`path()` needs a string-literal route name as its first argument",
            span,
        );
    };
    // Table::path is the arity/name authority, including refusal of notfound.
    table
        .path(
            name,
            &args
                .iter()
                .skip(1)
                .map(|arg| match arg {
                    Expr::Str(value, _) => value.as_str(),
                    _ => "parameter",
                })
                .collect::<Vec<_>>(),
        )
        .map_err(|e| TypeError::rejected("route-unknown", e.message, span))?;
    let route = table
        .routes
        .iter()
        .find(|r| &r.name == name)
        .ok_or_else(unknown)?;
    let mut values = args.iter().skip(1);
    let mut parts = Vec::new();
    for (i, segment) in route.pattern.split('/').enumerate() {
        if i > 0 {
            parts.push(TemplatePart::Text("/".into()));
        }
        if segment.starts_with(':') {
            let arg = values.next().expect("arity checked");
            // A number's text is a template's, `${n}`, not a call: an app's
            // `fn toString` must not take it (lowering emits the roster's
            // `encodeRouteSegment` around each value itself, for the same reason).
            let value = match infer(arg, scope, shapes)? {
                ty if ty.is_string() => arg.clone(),
                Ty::Number => Expr::Template(vec![TemplatePart::Expr(arg.clone())], arg.span()),
                ty => {
                    return err_if_unknown(
                        &ty,
                        "type-argument",
                        format!("`path()` expects a string or number, given `{ty}`"),
                        arg.span(),
                    )
                }
            };
            parts.push(TemplatePart::Expr(Expr::Call(
                "encodeRouteSegment".into(),
                vec![value],
                arg.span(),
            )));
        } else if !segment.is_empty() {
            parts.push(TemplatePart::Text(segment.into()));
        }
    }
    Ok(Expr::Template(parts, span))
}

/// A route's `pages=` (LLP 1048.000 D2, LLP 1048.003 D5): a source call over
/// values that lists the values of the route's one parameter, `list<string>`.
/// The build asks it once, and the server for its sitemap. Its signature
/// joins the seam's.
pub(super) fn pages_source(
    row: &contract_syntax::RouteDecl,
    field: &contract_syntax::Attr,
    ct: &mut ComponentTypes,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    let params = row
        .pattern
        .split('/')
        .filter(|s| s.starts_with(':'))
        .count();
    if params != 1 {
        return err(
            "type-route-pages",
            format!(
                "`pages=` lists the values of one parameter; route `{}` has {params}",
                row.name
            ),
            field.span,
        );
    }
    let Expr::Call(source, args, _) = &field.value else {
        return err(
            "type-route-pages",
            format!(
                "`pages=` is a source call, `pages=source(…)` (route `{}`)",
                row.name
            ),
            field.span,
        );
    };
    let mut params = Vec::with_capacity(args.len());
    for (i, arg) in args.iter().enumerate() {
        let literal = match arg {
            Expr::Number(..) => Ty::Number,
            Expr::Str(..) => Ty::String,
            Expr::Bool(..) => Ty::Bool,
            other => {
                return err(
                    "type-route-pages",
                    format!(
                        "`pages=`'s arguments are values, asked once (route `{}`)",
                        row.name
                    ),
                    other.span(),
                )
            }
        };
        // A declared `source`'s parameter types the literal it takes, so a
        // member of its enum is that enum, as in a resource's call.
        let scope = Scope::default();
        params.push(
            crate::declared::argument(arg, i, source, &literal, &scope, shapes).unwrap_or(literal),
        );
    }
    let list = Ty::List(Box::new(Ty::String));
    record_source(ct, source, params, list, false, field.span, shapes)
}

/// `routes <slot> launch=(…)` (LLP 1038 D5): where a launch that no link,
/// page or window named opens, a location string. It runs before the router
/// is filled, so it reads only the root's states, each as it boots (its stored
/// value, else its initializer's), and never one whose initializer reads the
/// router, directly or through an earlier state.
pub(super) fn launch(
    routes: &contract_syntax::RoutesDecl,
    field: &contract_syntax::Attr,
    root: &Component,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    let router = routes.slot.as_str();
    let mut reads_router = vec![router];
    for s in root.states.iter().skip(1) {
        if crate::component::first_free(&s.expr, &|_| false, &mut |n| reads_router.contains(&n))
            .is_some()
        {
            reads_router.push(s.name.as_str());
        }
    }
    let state = |n: &str| root.states.iter().any(|s| s.name == n);
    let member = |n: &str| {
        state(n)
            || root.derives.iter().any(|d| d.name == n)
            || root.resources.iter().any(|r| r.name == n)
            || root.mutations.iter().any(|m| m.name == n)
            || root.actions.iter().any(|a| a.name == n)
    };
    let calls = |n: &str| root.actions.iter().any(|a| a.name == n);
    let refused = |n: &str| member(n) && (!state(n) || reads_router.contains(&n));
    if let Some((name, span)) =
        crate::component::first_free(&field.value, &calls, &mut |n| refused(n))
    {
        let reads = "`launch=` runs before the router is filled, and reads only the root's states";
        let message = if name == router {
            format!("`{name}` is the router `launch=` fills; {reads}")
        } else if state(&name) {
            format!("`{name}`'s initializer reads `{router}`; {reads} that start without it")
        } else {
            format!("`{name}` is not a state; {reads}")
        };
        return err("type-initializer-scope", message, span);
    }
    let ty = infer(&field.value, scope, shapes)?;
    if ty != Ty::String {
        return err_if_unknown(
            &ty,
            "type-route-launch",
            format!(
                "`launch=` is a location, a string such as `path(\"thread\", id)` or \"\" for none, not `{ty}`"
            ),
            field.value.span(),
        );
    }
    Ok(())
}

/// A route's `links=`: the values of its one parameter that a link
/// reaches in place, which the compiler reads as written, since the router
/// holds them before any source answers: a list of strings, or a call of a
/// `fn` with no parameters whose body is one.
pub fn links_values(
    row: &contract_syntax::RouteDecl,
    field: &contract_syntax::Attr,
    fns: &[contract_syntax::FnDecl],
) -> Result<Vec<String>, TypeError> {
    let params = row
        .pattern
        .split('/')
        .filter(|s| s.starts_with(':'))
        .count();
    if params != 1 {
        return err(
            "type-route-links",
            format!(
                "`links=` lists the values of one parameter; route `{}` has {params}",
                row.name
            ),
            field.span,
        );
    }
    let written = match &field.value {
        Expr::Call(name, args, _) if args.is_empty() => fns
            .iter()
            .find(|f| &f.name == name && f.params.is_empty())
            .map(|f| &f.body),
        value => Some(value),
    };
    let values = match written {
        Some(Expr::List(items, _)) => items
            .iter()
            .map(|item| match item {
                Expr::Str(value, _) => Some(value.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    match values {
        Some(values) => Ok(values),
        None => err(
            "type-route-links",
            format!(
                "`links=` is a list of strings the compiler reads as written: `links=[\"a\", \"b\"]`, or a call of a `fn` with no parameters whose body is one (route `{}`)",
                row.name
            ),
            field.span,
        ),
    }
}
