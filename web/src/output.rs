use crate::control_emission::{choose, pick};
use crate::diagnostic::{invalid, refusal, IO};
use crate::output_measure::{brotli_bytes, measure_brotli_parallel, Measure};
use crate::plan::Plan;
use crate::projection::{escape, Page};
use exact_diag::Diagnostic;
use exact_op::{Artifact, Outcome};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
};

pub(crate) const DOCUMENT_END: &str = "</body></html>";

pub(crate) fn plan_has_tabpanel(plan: &Plan) -> bool {
    *plan
        .facts
        .has_tabpanel
        .get_or_init(|| (0..plan.nodes.len()).any(|site| is_tabpanel(plan, site)))
}

/// True when a row with an authored `inert` can also be covered. Only a visit and a container
/// made of visits are covered.
pub(crate) fn covered_inert(plan: &Plan) -> bool {
    use exact_kernel_style::PropId::{Inert, NavigationKey};
    let has = |site, prop| crate::projection::props::has_prop(plan, site, prop);
    (0..plan.nodes.len()).any(|site| {
        has(site, Inert)
            && (has(site, NavigationKey)
                || crate::resource::navigation_shell(plan, exact_plan::NodesId(site as u32)))
    })
}

/// Whether a node is a page of a stack. The view's first element, whose key reads the router, is
/// the box around all pages.
pub(crate) fn is_page(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    use exact_plan::{Opcode, SlotsId};
    let key = crate::plan::first_prop(plan, node, exact_kernel_style::PropId::NavigationKey);
    key.is_some_and(|key| {
        let first = node.parent.is_none() && node.arm.is_none();
        Some(key.expr) != crate::resource::outlet_key(plan)
            && !(first
                && plan.any_instruction(vec![key.expr], |op| {
                    op.op == Opcode::LoadSlot && plan.router == Some(SlotsId(op.args[0] as u32))
                }))
    })
}

/// Whether a page that another can cover, or the tab panel around it, stands in the flow. An
/// absolute or fixed box takes no room there. A page that is a part of a table collapses in it,
/// and a split places its own panes.
pub(crate) fn page_in_flow(plan: &Plan) -> bool {
    use exact_kernel_style::{PropId, StyleId};
    *plan.facts.page_in_flow.get_or_init(|| {
        if !crate::routes::joined(plan) || crate::routes::split::selected(plan) {
            return false;
        }
        plan.nodes.iter().enumerate().any(|(site, node)| {
            let table = || {
                let tag = crate::projection::props::literal(plan, site, PropId::SemanticTag);
                tag.is_some_and(|tag| matches!(&*tag, "thead" | "tbody" | "tfoot" | "tr"))
            };
            let position = || {
                let style = crate::plan::first_style(plan, &node, StyleId::PositionType)?;
                crate::plan::scalar_literal(plan, style.expr)
            };
            (is_page(plan, &node) || is_tabpanel(plan, site))
                && !table()
                && !position().is_some_and(|v| matches!(v.as_str(), Some("absolute" | "fixed")))
        })
    })
}

/// Whether a page can lie under a modal: inert, but shown and still in the flow.
fn has_overlay(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_kernel_style::PropId::NavigationPresentation as u16
            && crate::routes::split::literal_value(plan, b.expr)
                .is_none_or(|v| matches!(v, "modal" | "sheet"))
    })
}

/// Before a navigation moves any page, record the size of each page in the flow: a covered page
/// keeps it, for its own lists and scrollers. Every page has an inline style, which the patch
/// writes again when the page returns. A page under a modal is inert and must not keep the size
/// there, so an app with modals holds it in properties that only the covering style reads.
pub(crate) fn hold_pages(plan: &Plan) -> String {
    if !page_in_flow(plan) {
        return String::new();
    }
    let (size, under_modal) = if has_overlay(plan) {
        (
            "--exact-page-w:${s.width};--exact-page-h:${s.height}",
            "if(n.inert)n.style.cssText+=n._box;",
        )
    } else {
        (
            "width:${s.width}!important;height:${s.height}!important",
            "",
        )
    };
    format!(
        "if(r._nav!==nav){{r._nav=nav;\
         for(const n of r.querySelectorAll('[data-route-pane]')){{const s=getComputedStyle(n);\
         if(s.position!=='fixed'){{n._box=`;{size}`;{under_modal}}}}}}}"
    )
}
// The patch has just written the page's styles again.
const HOLD_SIZE: &str = "if(row.inert&&node._box)node.style.cssText+=node._box;";

// Cancelling an inherited transition can start another one level down.
// Count descendants only when a second pass is necessary.
const PANE_INPUT: &str = "for(let c=1,k=0,n=1;c&&k<=n;k++){c=0;\
for(const a of node.getAnimations?.({subtree:true})||[])\
if(a.transitionProperty==='interactivity'||a.transitionProperty==='pointer-events'){a.cancel();c++;}\
if(c&&!k)n=node.querySelectorAll?.('*').length||0;}";
const PANEL_INPUT: &str = "if(node.parentElement?.getAttribute?.('role')==='tabpanel')\
for(const a of node.parentElement.getAnimations?.()||[])\
if(a.transitionProperty==='pointer-events'||a.transitionProperty==='interactivity')a.cancel();";

pub(crate) fn split_input_js(plan: &Plan) -> String {
    let tab = pick(plan_has_tabpanel(plan), PANEL_INPUT);
    format!("function routeSettleInput(node){{{tab}{PANE_INPUT}}}")
}

pub(crate) fn inert_patch(plan: &Plan, control_end: bool, split: bool) -> (&'static str, String) {
    let has_tabpanel = plan_has_tabpanel(plan);
    let has_inert = covered_inert(plan);
    let tab = pick(has_tabpanel && !split, PANEL_INPUT);
    let snap = choose(split, "routeSettleInput(node);", PANE_INPUT);
    let end = pick(control_end, "if(node.inert)controlInside(node,controlEnd);");
    let hold = pick(page_in_flow(plan), HOLD_SIZE);
    if has_tabpanel && has_inert && !split {
        let guard = "if(name==='inert'&&row.inert!==undefined)continue;if(name==='data-route-pane'&&node._cov===undefined)node._cov=node.getAttribute(name)==='';";
        let patch = format!(
            "if(row.inert!==undefined){{\
             const cov=!!row.inert,inert=cov||row.attrs.inert==='',\
             flip=node.inert!==inert,cf=node._cov!==undefined&&node._cov!==cov;\
             node._cov=cov;{hold}if(flip)node.inert=inert;\
             if(flip||cf){{{tab}}}if(flip){{{snap}{end}}}}}"
        );
        return (guard, patch);
    }
    let guard = pick(
        has_inert,
        "if(name==='inert'&&row.inert!==undefined)continue;",
    );
    let authored = pick(has_inert, "||row.attrs.inert===''");
    // The split commit owns visible lists. Making one inert mid-patch can
    // flush layout before the detail regains its width and clamp its scroll.
    let outside_list = pick(
        split && !plan.route_splits.is_empty(),
        "&&!routeSplitPanes.includes(node)",
    );
    let patch = format!("if(row.inert!==undefined{outside_list}){{const inert=!!row.inert{authored};{hold}if(node.inert!==inert){{node.inert=inert;{tab}{snap}{end}}}}}");
    (guard, patch)
}

pub(crate) fn is_tabpanel(plan: &Plan, site: usize) -> bool {
    crate::projection::props::literal(plan, site, exact_kernel_style::PropId::AccessibilityRole)
        .is_some_and(|role| role == "tabpanel")
}

// Normal declarations in the first layer yield to authored table collapse.
// Important declarations there keep later layers from delaying the clip.
pub(crate) fn covering_css<'a>(plan: &'a Plan) -> &'a str {
    plan.facts.covering_css.get_or_init(|| {
        // A modal leaves its immediate presenter inert but visible. A retained
        // modal in another tab is itself inert and must reveal nothing.
        let overlay = has_overlay(plan);
        let covered = if overlay {
            r#"[data-route-pane=""][inert]:not(:has(+[data-route-modal]:not([inert],[navigationpresentation=fullscreen])))"#
        } else {
            r#"[data-route-pane=""][inert]"#
        };
        let inactive = r#"[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>[data-route-pane]:not([data-route-pane=""][inert])))"#;
        let tabs = plan_has_tabpanel(plan);
        let panel = pick(
            tabs,
            format!("{inactive}{{pointer-events:none!important}}"),
        );
        let mut css = format!(
            "@layer{{:where({covered}){{visibility:hidden}}\
             [data-route-pane]{{transition-behavior:normal!important}}\
             {covered}{{clip-path:polygon(0 0)!important}}{panel}}}"
        );
        if page_in_flow(plan) {
            // `fixed` keeps a covered page out of the scroll range as well. A page that the script
            // has not measured keeps its own styles; a fallback of `revert-layer` would drop them.
            let out = "position:fixed!important";
            let panel = pick(
                tabs,
                format!("{inactive}{{{out};clip-path:polygon(0 0)!important}}"),
            );
            let size = pick(
                overlay,
                format!(
                    "{covered}[style*=\"--exact-page\"]{{width:var(--exact-page-w)!important;\
                     height:var(--exact-page-h)!important}}"
                ),
            );
            css.push_str(&format!(
                "@layer{{{covered}{{inset-inline:0;{out}}}{size}{panel}}}"
            ));
        }
        css
    })
}

pub(crate) fn covering_script_if(plan: &Plan, needed: bool) -> String {
    if !needed {
        return String::new();
    }
    let css = crate::sanitize::escape_inline_style(covering_css(plan));
    format!("document.head.insertAdjacentHTML('afterbegin','<style>{css}</style>');")
}

pub(crate) fn append_scheme(css: &mut String, scheme: &str) {
    use std::fmt::Write;
    write!(css, "html{{color-scheme:{scheme}}}").expect("writing CSS into a string");
}

const DOCUMENT_BASE_CSS: &str = "body{margin:0;font:1rem system-ui,sans-serif}";

pub(crate) fn document_sheet(css: &str) -> String {
    format!("{css}{DOCUMENT_BASE_CSS}")
}

/// Keep the script in place so it can still read its parent through document.currentScript.
pub(crate) fn session_asset(activation: &str) -> Option<(String, String, &[u8])> {
    let script = activation
        .strip_prefix("<script>")?
        .strip_suffix("</script>")?;
    if script.contains("</script>") {
        return None;
    }
    let digest = format!("{:x}", Sha256::digest(script.as_bytes()));
    let file = format!("assets/session.{}.js", &digest[..12]);
    let tag = format!(r#"<script src="/{file}"></script>"#);
    Some((file, tag, script.as_bytes()))
}

/// Hash the final script after CSS expansion.
/// Writes `links` last in the document's head, and says how many bytes that adds before its body.
pub(crate) fn link_in_head(html: &mut Vec<u8>, links: &str) -> usize {
    const END: &[u8] = b"</head>";
    let at = html
        .windows(END.len())
        .position(|bytes| bytes == END)
        .expect("a published document has a head");
    html.splice(at..at, links.bytes());
    links.len()
}

/// Hash the final script after CSS expansion. Keep its position and execution order.
pub(crate) fn cache_session(
    files: &mut BTreeMap<String, Vec<u8>>,
    activations: &BTreeMap<String, std::ops::Range<usize>>,
) {
    for (document, range) in activations {
        let html = files
            .get_mut(document)
            .expect("a published document exists");
        let activation = std::str::from_utf8(&html[range.clone()]).expect("generated script");
        let Some((file, tag, script)) = session_asset(activation) else {
            continue;
        };
        let bytes = script.to_vec();
        html.splice(range.clone(), tag.bytes());
        files.insert(file, bytes);
    }
}

pub(crate) fn open_document(
    title: &str,
    (lang, rtl): (&str, bool),
    page: &Page,
    styles: (&str, &str, &str),
    viewport: &str,
    editable_sheet: bool,
) -> String {
    let (order, css, sizes) = styles;
    let editable = pick(editable_sheet, " data-exact-edit-sheet");
    let mode = crate::window_mode::attribute(&page.root_mode);
    let title = page.head.title.as_deref().unwrap_or(title);
    let metadata = crate::head::tags(&page.head);
    let launch = &page.request_head.html;
    let (markup, scripts) = if launch.is_empty() {
        (page.html.as_str(), "")
    } else {
        // The launch starts before the data and scripts that follow the markup.
        page.html
            .split_at(page.html.len() - page.tail - page.activation.len())
    };
    let css = crate::sanitize::escape_inline_style(css);
    let preconnect = &page.request_head.preconnect;
    let preloads: String = page
        .hero_preloads
        .iter()
        .map(|href| {
            format!(
                r#"<link rel="preload" as="image" href="{}" fetchpriority="high">"#,
                escape(href)
            )
        })
        .collect();
    // Preserve comparison operators in the media prelude. Only raw-text
    // terminators need escaping in the generated size sheet.
    let sizes = if sizes.is_empty() || !page.media_styles {
        String::new()
    } else {
        format!(
            "<style>{}</style>",
            crate::sanitize::escape_inline_style(sizes)
        )
    };
    let app_head = &page.app_head;
    let root = pick(
        !app_head.is_empty() && !markup.contains(r#" id="exact-root""#),
        r#" id="exact-root""#,
    );
    let icon = if app_head.contains(r#"<link rel="icon""#) {
        ""
    } else {
        r#"<link rel="icon" href="data:,">"#
    };
    let dir = pick(rtl, r#" dir="rtl""#);
    let mut html = format!("<!doctype html><html lang=\"{}\"{dir}><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width,initial-scale=1{viewport}\">{icon}{preconnect}{preloads}{order}<style{editable}>{css}{DOCUMENT_BASE_CSS}</style>{sizes}{metadata}{}{app_head}</head><body{mode}{root}>", escape(lang), escape(title), page.host_head);
    // Leave room for the closing tags before retaining the document for assembly.
    html.reserve_exact(page.html.len() + launch.len() + DOCUMENT_END.len());
    html.push_str(markup);
    html.push_str(launch);
    html.push_str(scripts);
    html
}

#[cfg(test)]
pub(crate) fn publish(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_with_measure(out, files, Measure::ExactBrotli)
}

#[cfg(test)]
pub(crate) fn publish_with_measure(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_recorded(out, files, None, &mut Default::default(), measure)
}

/// The name a case-insensitive filesystem that ignores canonical Unicode equivalence
/// compares: the canonical caseless key, NFD(case fold(NFD(name))).
pub(crate) fn folded(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    nfd.normalize(&fold.fold_string(&nfd.normalize(name)))
        .into_owned()
}

/// The refusal for an external entry that collides with a published file: a
/// prefix that covers one, or an exact path that names one or the directory of
/// an `index.html` in any letter case.
pub(crate) fn external_collision<'a>(
    paths: &contract_syntax::ExternalPaths,
    names: impl Iterator<Item = &'a String> + Clone,
) -> Option<Box<Diagnostic>> {
    for prefix in &paths.prefixes {
        let covered = |f: &&String| contract_types::routes::under_prefix(f, &prefix[1..]);
        if let Some(file) = names.clone().find(covered) {
            return Some(invalid(
                format!("web_routes.external_paths covers /{file}"),
                "Remove the overlapping prefix from app.json",
            ));
        }
    }
    if paths.exact.is_empty() {
        return None;
    }
    let published: BTreeMap<_, _> = names.map(|f| (folded(f), f)).collect();
    paths.exact.iter().find_map(|path| {
        let file = folded(&path[1..]);
        let index = if file.is_empty() {
            "index.html".into()
        } else {
            format!("{file}/index.html")
        };
        let name = published.get(&file).or_else(|| published.get(&index))?;
        Some(invalid(
            format!("web_routes.external_exact entry {path} overlaps /{name}"),
            "Remove the overlapping path from app.json",
        ))
    })
}

fn overlap(previous: &str, name: &str) -> Box<Diagnostic> {
    invalid(
        format!("Publication paths overlap: {previous} and {name}"),
        "Choose output paths that differ on a case-insensitive filesystem",
    )
}

// Exact route rows take precedence over files. Decode one segment as the
// host does, so an escaped slash never turns into a path separator.
fn check_path(kind: &str, url: &str) -> Result<(), Box<Diagnostic>> {
    let Some(path) = url.strip_prefix('/') else {
        return Ok(());
    };
    let root = path.split(['/', '?', '#']).next().unwrap();
    let decoded = root
        .contains('%')
        .then(|| exact_location::decode_url(root, false));
    let root = decoded.as_deref().unwrap_or(root);
    // A script at the root has a digest between its name and its extension.
    let parts: Vec<_> = root.split('.').collect();
    let plain = match parts[..] {
        [name, digest, extension]
            if digest.len() == 12 && digest.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            format!("{name}.{extension}")
        }
        _ => root.to_owned(),
    };
    let suffix = if contract::WEB_OUTPUT_DIRECTORIES.contains(&root) {
        "/"
    } else if matches!(
        &*plain,
        "404.html"
            | "delivery.js"
            | "delivery.json"
            | "exact-modules.mjs"
            | "exact-motion.mjs"
            | "exact-preview.mjs"
            | "index.html"
            | "index.js"
            | "motion.wasm"
            | "provenance.json"
            | "routes.json"
            | "sdui-csp.json"
    ) {
        ""
    } else {
        return Ok(());
    };
    Err(invalid(
        format!("{kind} {url} uses reserved prefix /{root}{suffix}"),
        "Choose a path outside the web publisher's reserved paths",
    ))
}

pub(crate) fn check_declared_paths(
    plan: &Plan,
    manifest: &serde_json::Value,
) -> Result<(), Box<Diagnostic>> {
    for row in &plan.routes {
        check_path("Route", plan.str(row.pattern))?;
    }
    for row in &plan.redirects {
        check_path("Redirect", plan.str(row.from_pattern))?;
    }
    if let Some(entries) = manifest["web_entries"].as_array() {
        for entry in entries.iter().filter_map(serde_json::Value::as_str) {
            check_path("web_entries URL", entry)?;
        }
    }
    Ok(())
}

/// Check before generated documents enter the file map or reach staging.
pub(crate) fn check_document_assets(
    documents: &[(String, String)],
    assets: &crate::assets::Cache,
) -> Result<(), Box<Diagnostic>> {
    let mut keys: BTreeMap<_, _> = BTreeMap::new();
    for (authored, fp) in assets {
        keys.insert(folded(authored), authored.as_str());
        keys.insert(folded(&fp.published_path), fp.published_path.as_str());
    }
    for (url, doc) in documents {
        // A capture can materialize a reserved name through pages, links or snapshots.
        check_path("Document", url)?;
        let fdoc = folded(doc);
        if let Some(file) = keys.get(&fdoc) {
            return Err(invalid(
                format!("Generated document overlaps referenced asset {file}"),
                "Move the asset or choose a route with a different output path",
            ));
        }
        // Also refuse routes whose directory prefix collides with any authored asset file name.
        for (end, _) in fdoc.match_indices('/') {
            if let Some(previous) = keys.get(&fdoc[..end]) {
                return Err(overlap(previous, doc));
            }
        }
    }
    Ok(())
}

fn io_error(action: &'static str, fix: &'static str) -> impl FnOnce(std::io::Error) -> Diagnostic {
    move |error| refusal(IO, format!("Cannot {action}: {error}"), fix)
}

pub(crate) fn publish_recorded(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    receipt: Option<crate::build_record::Receipt>,
    assets: &mut crate::assets::Cache,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    let mut assets: BTreeMap<_, _> = assets
        .values_mut()
        .map(|fp| (fp.published_path.clone(), fp))
        .collect();
    let names: BTreeSet<_> = files.keys().chain(assets.keys()).cloned().collect();
    let mut keys = BTreeMap::new();

    for name in &names {
        if let Some(previous) = keys.insert(folded(name), name) {
            return Err(overlap(previous, name));
        }
    }
    for (path, name) in &keys {
        for (end, _) in path.match_indices('/') {
            if let Some(previous) = keys.get(&path[..end]) {
                return Err(overlap(previous, name));
            }
        }
    }
    let check_replaceable = || match &receipt {
        _ if !out.exists() => Ok(None),
        Some(receipt) => receipt.check_replaceable(out).map(Some),
        None => Err("This build keeps no record".into()),
    };
    let unrelated = |reason| {
        refusal(
            IO,
            format!("Output already exists; a build cannot erase unrelated files. {reason}"),
            "Move or delete the output directory, or choose a new output destination",
        )
    };
    check_replaceable().map_err(unrelated)?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(io_error(
        "create output parent",
        "Choose a writable output parent directory",
    ))?;
    let mut stage = tempfile::Builder::new()
        .prefix(".exact-site-")
        .tempdir_in(parent)
        .map_err(io_error(
            "create staging directory",
            "Choose a writable output parent",
        ))?;
    // Pre-hash all in-memory artifacts and deduplicate distinct blobs so
    // ExactBrotli runs in parallel across distinct digests while RawOnly
    // skips Brotli compression altogether (`LLP 1243.001` D1).
    let mut revisions: BTreeMap<&str, String> = BTreeMap::new();
    let mut distinct_blobs: BTreeMap<String, &[u8]> = BTreeMap::new();
    for (name, bytes) in &files {
        let revision = assets.get(name).map_or_else(
            || format!("{:x}", Sha256::digest(bytes)),
            |asset| asset.published_digest().to_owned(),
        );
        if measure == Measure::ExactBrotli {
            distinct_blobs.entry(revision.clone()).or_insert(bytes);
        }
        revisions.insert(name, revision);
    }
    let (compressed, compression_bytes) = match measure {
        Measure::ExactBrotli => measure_brotli_parallel(distinct_blobs.into_iter().collect())?,
        Measure::RawOnly => (BTreeMap::new(), 0),
    };
    #[cfg(not(test))]
    let _ = compression_bytes;
    let mut artifacts = Vec::new();
    let mut measured = Vec::new();
    for name in &names {
        let path = stage.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(io_error(
            "create artifact directory",
            "Restore write access to the output parent and retry",
        ))?;
        let write_refusal = |e| {
            refusal(
                IO,
                format!("Cannot write artifact {name}: {e}"),
                "Restore output write access and free disk space, then retry",
            )
        };
        let published = out.join(name);
        let asset = assets.get_mut(name);
        let (raw, brotli, revision) = if let Some(bytes) = files.get(name) {
            let revision = revisions
                .remove(name.as_str())
                .expect("precomputed revision for in-memory file");
            let brotli = (measure == Measure::ExactBrotli).then(|| compressed[&revision]);
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut file| file.write_all(bytes))
                .map_err(write_refusal)?;
            (bytes.len() as u64, brotli, revision)
        } else {
            let asset = asset
                .as_ref()
                .expect("only a retained asset can lack file bytes");
            let (raw, cached_brotli) = asset.reuse(&path).map_err(write_refusal)?;
            let brotli = match (measure, cached_brotli) {
                (Measure::RawOnly, _) => None,
                (_, Some(size)) => Some(size),
                (_, None) => Some(brotli_bytes(&std::fs::read(&path).map_err(write_refusal)?)?),
            };
            (raw, brotli, asset.published_digest().to_owned())
        };
        if let Some(asset) = asset {
            asset
                .installed(&path, published.clone(), brotli)
                .map_err(write_refusal)?;
        }
        artifacts.push(Artifact {
            path: published.to_string_lossy().into_owned(),
            revision,
            bytes: raw,
        });
        let entry = match brotli {
            Some(b) => json!({"file": name, "raw": raw, "brotli": b}),
            None => json!({"file": name, "raw": raw}),
        };
        measured.push(entry);
    }
    // Files may have been added while this build was staged.
    let replaced = check_replaceable().map_err(unrelated)?;
    let digests = artifacts.iter().map(|a| a.revision.clone());
    let digests = names.iter().cloned().zip(digests).collect();
    let mut receipt = receipt
        .map(|r| r.stage(out, stage.path(), digests))
        .transpose()?;
    let publish_error = || {
        io_error(
            "publish staging directory",
            "Choose a new output destination in a writable parent and retry",
        )
    };
    if let Some(sidecar) = replaced {
        let mut old = tempfile::Builder::new()
            .prefix(".exact-site-")
            .tempdir_in(parent)
            .map_err(publish_error())?;
        let kept = old.path().join("site");
        std::fs::rename(out, &kept).map_err(publish_error())?;
        if let Err(error) = std::fs::rename(stage.path(), out) {
            // Without the restore, the old site stays in its temporary directory.
            old.disable_cleanup(std::fs::rename(&kept, out).is_err());
            return Err(publish_error()(error).into());
        }
        let _ = std::fs::remove_file(sidecar);
    } else {
        std::fs::rename(stage.path(), out).map_err(publish_error())?;
    }
    stage.disable_cleanup(true);
    if let Some(receipt) = &mut receipt {
        receipt.disable_cleanup(true);
    }
    let mut outcome = Outcome::new(
        json!({"files":measured}),
        format!("Built {} files", names.len()),
    );
    outcome.artifacts = artifacts;
    #[cfg(test)]
    {
        outcome.result["compression_work"] = json!({
            "artifacts": compressed.len(), "bytes": compression_bytes
        });
    }
    Ok(outcome)
}

#[cfg(test)]
#[path = "publication_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "output_tests.rs"]
mod list_maximum_tests;
