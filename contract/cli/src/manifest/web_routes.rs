use contract_types::routes::under_prefix;
use serde_json::Value;

/// Keep the route restrictions identical for checking and publication.
pub fn reserved_literals_refusal(plan: &exact_plan::Plan) -> Option<&'static str> {
    if !plan.route_params.is_empty() || !plan.redirects.is_empty() {
        return Some(
            "web_routes.reserved_literals requires routes without typed parameters or redirects",
        );
    }
    let rows = plan.routes.iter().filter(|r| !r.notfound);
    let static_pages = rows
        .clone()
        .any(|r| plan.str(r.pages) == exact_plan::STATIC_PAGES);
    (static_pages && exact_route::loc::overlapping_captures(rows.map(|r| plan.str(r.pattern))))
        .then_some(
            "With static pages, web_routes.reserved_literals requires disjoint capture patterns",
        )
}

/// Top-level directories reserved for files written by the web publisher.
pub const WEB_OUTPUT_DIRECTORIES: &[&str] = &[
    ".exact",
    ".well-known",
    "assets",
    "drawers",
    "exact-app-modules",
    "exact-pkg",
    "exact-texts",
    "head",
    "regions",
    "routes",
    "sdui",
    "snapshots",
    "worlds",
];

/// Read the prefixes shared by Contract checking and publication.
pub fn external_paths(manifest: &Value) -> Result<Vec<String>, String> {
    let Some(entries) = manifest["web_routes"].get("external_paths") else {
        return Ok(Vec::new());
    };
    let invalid = "Use root-relative paths with unreserved segments in web_routes.external_paths";
    let paths: Vec<String> = serde::Deserialize::deserialize(entries).map_err(|_| invalid)?;
    for (index, path) in paths.iter().enumerate() {
        let tail = path.strip_prefix('/').ok_or(invalid)?;
        let root = tail.split('/').next().unwrap();
        if tail.split('/').any(|s| !exact_route::loc::plain_literal(s))
            || root.starts_with("__exact")
            || WEB_OUTPUT_DIRECTORIES.contains(&root)
            || matches!(root, "_exact" | "index.html" | "404.html" | "routes.json")
        {
            return Err(format!(
                "Remove reserved or invalid web_routes.external_paths entry {path:?}"
            ));
        }
        if paths[..index]
            .iter()
            .any(|p| under_prefix(p, path) || under_prefix(path, p))
        {
            return Err(format!(
                "Remove overlapping web_routes.external_paths entry {path:?}"
            ));
        }
    }
    for url in [&manifest["web_entries"], &manifest["web"]["url_states"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
    {
        let path = url.split(['?', '#']).next().unwrap();
        if paths.iter().any(|prefix| under_prefix(path, prefix)) {
            return Err(format!(
                "Remove {url} from static publication or web_routes.external_paths"
            ));
        }
    }
    Ok(paths)
}

/// Read exact external paths (including `"/"`) shared by Contract checking and publication.
pub fn external_exact(manifest: &Value) -> Result<Vec<String>, String> {
    let Some(entries) = manifest["web_routes"].get("external_exact") else {
        return Ok(Vec::new());
    };
    let invalid = "Use root-relative paths with unreserved segments in web_routes.external_exact";
    let paths: Vec<String> = serde::Deserialize::deserialize(entries).map_err(|_| invalid)?;
    let prefixes = external_paths(manifest)?;
    for (index, path) in paths.iter().enumerate() {
        if path != "/" {
            let tail = path.strip_prefix('/').ok_or(invalid)?;
            let root = tail.split('/').next().unwrap();
            if tail.split('/').any(|s| !exact_route::loc::plain_literal(s))
                || root.starts_with("__exact")
                || WEB_OUTPUT_DIRECTORIES.contains(&root)
                || matches!(root, "_exact" | "index.html" | "404.html" | "routes.json")
            {
                return Err(format!(
                    "Remove reserved or invalid web_routes.external_exact entry {path:?}"
                ));
            }
        }
        if paths[..index].contains(path) {
            return Err(format!(
                "Remove duplicate web_routes.external_exact entry {path:?}"
            ));
        }
        if prefixes.iter().any(|p| under_prefix(path, p)) {
            return Err(format!(
                "Remove web_routes.external_exact entry {path:?} already covered by web_routes.external_paths"
            ));
        }
    }
    for url in [&manifest["web_entries"], &manifest["web"]["url_states"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
    {
        let path = url.split(['?', '#']).next().unwrap();
        if paths.iter().any(|exact| path == exact) {
            return Err(format!(
                "Remove {url} from static publication or web_routes.external_exact"
            ));
        }
    }
    Ok(paths)
}

fn exact_overlaps_pattern(exact: &str, pattern: &str, document: bool, static_pages: bool) -> bool {
    if exact == pattern {
        return true;
    }
    if static_pages {
        // Static page sets (`pages=...`) only publish enumerated slugs; exact collisions with
        // published documents are rejected by the publisher's output-file overlap check.
        return false;
    }
    let e_parts: Vec<&str> = if exact == "/" {
        Vec::new()
    } else {
        exact.split('/').skip(1).collect()
    };
    let p_parts: Vec<&str> = if pattern == "/" {
        Vec::new()
    } else {
        pattern.split('/').skip(1).collect()
    };
    let matches_parts = |pat: &[&str]| {
        e_parts.len() == pat.len()
            && pat.iter().zip(&e_parts).all(|(p, e)| {
                p.starts_with(':') || exact_route::loc::fragment_id(p).as_deref() == Some(*e)
            })
    };
    if matches_parts(&p_parts) {
        return true;
    }
    if document {
        let mut doc_parts = p_parts;
        doc_parts.push("index.html");
        if matches_parts(&doc_parts) {
            return true;
        }
    }
    false
}

pub(crate) fn admit_external_paths(
    file: &mut contract_syntax::File,
    manifest: &Value,
) -> Result<(), String> {
    let paths = external_paths(manifest)?;
    let exact = external_exact(manifest)?;
    if paths.is_empty() && exact.is_empty() {
        return Ok(());
    }
    if let Some(routes) = &file.routes {
        let patterns = routes
            .rows
            .iter()
            .filter(|r| !r.notfound)
            .map(|r| {
                let has_pages = r.fields.iter().any(|f| f.name == "pages");
                let document = manifest["web_routes"]["client_shell"] != true
                    && (!r.pattern.split('/').any(|p| p.starts_with(':')) || has_pages);
                (&r.pattern, document, has_pages)
            })
            .chain(routes.redirects.iter().map(|r| (&r.from_pattern, false, false)));
        for (pattern, document, has_pages) in patterns {
            if paths.iter().any(|prefix| {
                let mut parts = pattern
                    .split('/')
                    .skip(1)
                    .chain(document.then_some("index.html"));
                prefix.split('/').skip(1).all(|s| {
                    parts.next().is_some_and(|p| {
                        p.starts_with(':') || exact_route::loc::fragment_id(p).as_deref() == Some(s)
                    })
                })
            }) {
                return Err(format!(
                    "Remove the web_routes.external_paths prefix that overlaps {pattern}"
                ));
            }
            if exact
                .iter()
                .any(|e| exact_overlaps_pattern(e, pattern, document, has_pages))
            {
                return Err(format!(
                    "Remove the web_routes.external_exact path that overlaps {pattern}"
                ));
            }
        }
    } else if exact.iter().any(|e| e == "/") {
        return Err("Remove the web_routes.external_exact path that overlaps /".to_string());
    }
    let vnext = file.names.vnext_mut();
    vnext.external_paths = paths;
    vnext.external_exact = exact;
    Ok(())
}
