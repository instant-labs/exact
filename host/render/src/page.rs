//! A rendered document as a page (LLP 1048.000 D3, D6, D7): the one place a
//! page is composed, for the build's `dist/` and the server alike.
#[path = "page_dyn.rs"]
mod dyn_style;

use crate::serve::deferred::{self, Checkpoints};
use crate::Rendered;
#[cfg(test)]
use dyn_style::for_runtime;
use dyn_style::{extract_dyn_style, for_runtime_pair};
use exact_web::document::HeroImage;

/// The capture script (LLP 1048.000 D6, 1048.001 D5): host code, inline in
/// every document's head, that queues clicks and Enter or Space keydowns from
/// first parse. Document glue selects which of these events replay as presses.
/// It restores a saved scheme and refreshes fragment and query links against
/// the reader's URL until document glue takes over (LLP 1007 §4).
/// After its first paint entry, a page that doesn't activate on interaction hands its wasm's
/// download, which the head's preload began, to the glue (`exact.runtime`).
/// A navigation that leaves the document stops that download, and removes the
/// preload, which would otherwise keep it going: the next document needs the
/// link. It holds no app logic. The
/// server's CSP admits it by hash; `scripts/boot.mjs` pins that hash and its
/// size.
pub fn capture() -> &'static str {
    concat!(
        include_str!("../../web/scheme.js"),
        include_str!("../../web/capture.js")
    )
    .trim_end()
}

/// The built shell with the renderer's `<head>` and the capture script in
/// place of its title and viewport meta, the document in `#exact-root`, and
/// its checkpoint, with the document's digest, before the glue. An idle
/// page keeps the shell's wasm and `navigation.js` preloads, so its runtime
/// downloads with the document, where a CDN would send them as a 103 (D3, as
/// built); an interaction page's are removed: it fetches nothing before a
/// handler's intent. Refuses a shell that no longer has those places.
pub fn page(shell: &str, rendered: &Rendered) -> Result<String, String> {
    page_at(shell, rendered, None)
}

pub(crate) fn page_at(
    shell: &str,
    rendered: &Rendered,
    checkpoints: Option<&Checkpoints>,
) -> Result<String, String> {
    if is_js(shell) {
        return Ok(page_with(shell, &Js::of(shell)?, rendered, checkpoints));
    }
    // The rendered head combines the shell's scheme bootstrap with its capture script.
    let scheme_head = format!(
        "<script data-exact-scheme>{}</script>\n",
        include_str!("../../web/scheme.js").trim_end()
    );
    let scheme_meta = if rendered.chooses_scheme {
        shell
            .lines()
            .find(|line| line.starts_with("<meta name=\"exact-scheme\""))
            .unwrap_or("<meta name=\"exact-scheme\" content=\"exact.state.#scheme\">")
    } else {
        ""
    };
    let state_prefix = shell
        .lines()
        .find_map(|line| {
            line.strip_prefix("<meta name=\"exact-state\" content=\"")?
                .split('"')
                .next()
        })
        .unwrap_or("exact.state.");
    let state_meta = persisted_state_meta(state_prefix, &rendered.persisted_state);
    let mut html = shell.replace(&scheme_head, "");
    for prefix in ["<meta name=\"exact-scheme\"", "<meta name=\"exact-state\""] {
        if let Some(meta) = shell.lines().find(|line| line.starts_with(prefix)) {
            html = html.replace(&format!("{meta}\n"), "");
        }
    }
    for line in shell.lines().filter(|line| line.contains(LAUNCH)) {
        html = html.replace(&format!("{line}\n"), "");
    }
    // From `start` through the first `end` after it.
    let cut = |html: &mut String, start: &str, end: &str, with: &str| -> Result<(), String> {
        let lacks = || format!("the shell has no `{start}`…`{end}`");
        let at = html.find(start).ok_or_else(lacks)?;
        let stop = html[at..].find(end).ok_or_else(lacks)? + at + end.len();
        html.replace_range(at..stop, with);
        Ok(())
    };
    let lang = lang_attr(&rendered.document.lang);
    cut(
        &mut html,
        "<html",
        ">",
        &format!(
            "<html lang=\"{lang}\" dir=\"{}\"{}>",
            rendered.document.dir,
            scroll_attr(rendered.document.scroll_document)
        ),
    )?;
    // The shell's viewport meta goes before the head, which has its own.
    cut(&mut html, "<meta name=\"viewport\"", ">\n", "")?;
    cut(
        &mut html,
        "<title>",
        "</title>\n",
        &format!(
            "{}\n{}{state_meta}<script>{}</script>\n",
            rendered.head,
            if scheme_meta.is_empty() {
                String::new()
            } else {
                format!("{scheme_meta}\n")
            },
            capture()
        ),
    )?;
    cut(&mut html, "<!-- Fetched in parallel", "-->\n", "")?;
    let interaction = rendered.activate == exact_plan::ActivatePolicy::Interaction;
    // The capture script claims only the shell's runtime preload. An
    // interaction page drops it and passes the build URL to document glue.
    let navigation = "<link rel=\"modulepreload\" href=\"./navigation.js\">\n";
    let preload = "<link rel=\"preload\" href=\"";
    let wasm = &format!("{preload}./app.wasm");
    let tail = "\" as=\"fetch\" crossorigin";
    let runtime_preload = html.match_indices(wasm).find_map(|(at, _)| {
        let from = at + preload.len();
        let end = from + html[from..].find('"')?;
        let href = &html[from..end];
        let close = html[end..].strip_prefix(tail)?;
        ((href == "./app.wasm" || href.starts_with("./app.wasm?")) && close.starts_with(">\n"))
            .then_some((at, end + tail.len(), href))
    });
    let (at, end, href) = runtime_preload.ok_or("shell has no app.wasm fetch preload")?;
    let build = if interaction {
        let build = format!(" data-wasm=\"{href}\"");
        html.replace_range(at..end + ">\n".len(), "");
        cut(&mut html, navigation, navigation, "")?;
        build
    } else {
        html.insert_str(end, " data-wasm");
        String::new()
    };
    let (open, close) =
        shell_root(&html).ok_or("the shell has no `<div id=\"exact-root\"></div>`")?;
    let document = format!("{}{}</div>", &html[open.clone()], rendered.document.root);
    html.replace_range(open.start..close, &document);
    let glue = "<script type=\"module\" src=\"./glue.js\"></script>";
    let entry = if interaction {
        "<script type=\"module\" src=\"./document-glue.js\"></script>"
    } else {
        glue
    };
    let wake = if rendered.wake.contains("\"fullscreen\"") {
        " data-wake=\"[[&quot;fullscreen&quot;,false]]\""
    } else {
        ""
    };
    let shell_base = crate::stream::base_href(shell)
        .filter(|b| b.starts_with('/') && b.ends_with('/') && !b.contains("//"))
        .unwrap_or("/");
    let (attributes, body) = deferred::checkpoint(
        &rendered.checkpoint,
        rendered.seed,
        rendered.activate,
        checkpoints,
        shell_base,
    );
    let checkpoint = format!(
        "<script type=\"application/vnd.exact.checkpoint\" data-digest=\"{}\" data-activate=\"{}\"{build}{wake}{attributes}>{body}</script>\n{entry}",
        rendered.digest, rendered.activate.name()
    );
    cut(&mut html, glue, glue, &checkpoint)?;
    // Counted outside script elements ([`blanked`]) and before the shell's
    // sheet, the first after the render's head (which may hold a sheet of
    // its own): after it, `host.web.head`'s entries are the app's.
    let seen = blanked(&html);
    let head_end = seen
        .find(&rendered.head)
        .map_or(0, |at| at + rendered.head.len());
    let own = &seen[..seen[head_end..]
        .find("<style>")
        .map_or(seen.len(), |at| at + head_end)];
    let viewports = own.matches("<meta name=\"viewport\"").count();
    let preloads = ["navigation.js", "glue.js"]
        .iter()
        .filter(|file| own.contains(&format!("preload\" href=\"./{file}")))
        .count()
        + usize::from(own.contains(" crossorigin data-wasm>"));
    let expected = if interaction { 0 } else { 2 };
    if viewports != 1 || preloads != expected || !html.contains(&rendered.head) {
        return Err("the shell no longer has the places a document goes".into());
    }
    if rendered.head.contains("data-exact-theme=\"head\"") {
        html = disable_manifest_theme_colors(&html);
    }
    Ok(html)
}

/// Temporarily disable shell manifest `<meta name="theme-color">` tags while an
/// active `head themeColor=` override is emitted in prerendered HTML, preserving
/// each tag's original `media` in `data-exact-media` for runtime restoration.
fn disable_manifest_theme_colors(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 64);
    let mut at = 0;
    while let Some(rel) = html[at..].find("<meta name=\"theme-color\"") {
        let start = at + rel;
        let Some(end_rel) = html[start..].find('>') else {
            break;
        };
        let end = start + end_rel + 1;
        out.push_str(&html[at..start]);
        let tag = &html[start..end];
        if tag.contains("data-exact-theme=") {
            out.push_str(tag);
        } else if let Some(m_start) = tag.find(" media=\"") {
            let val_start = m_start + " media=\"".len();
            if let Some(m_end_rel) = tag[val_start..].find('"') {
                let media = &tag[val_start..val_start + m_end_rel];
                let after = val_start + m_end_rel + 1;
                out.push_str(&tag[..m_start]);
                out.push_str(&tag[after..tag.len() - 1]);
                out.push_str(" data-exact-media=\"");
                out.push_str(media);
                out.push_str("\" media=\"not all\">");
            } else {
                out.push_str(tag);
            }
        } else {
            out.push_str(&tag[..tag.len() - 1]);
            out.push_str(" data-exact-media=\"\" media=\"not all\">");
        }
        at = end;
    }
    out.push_str(&html[at..]);
    out
}

/// The JavaScript runtime's capture script (LLP 1048.001 D5, as
/// `capture()`): presses, edits and the focus's last arrival in the root
/// before activation, handed to the runtime once (`taps`, which keeps none
/// of them, what was typed included) and replayed in order after adoption,
/// and each key that may be a rendered shortcut's
/// (`button[aria-keyshortcuts]`), which the input piece gives to the
/// shortcut rule as it starts. Consecutive `input` edits on the same
/// non-checkbox control coalesce within each visit. Each edit records its
/// control's value, checked state and selection at dispatch and refreshes
/// it at target and window bubble phases (leaving the last captured
/// snapshot intact if propagation stops); handoff drains pending edits,
/// refreshes each control's last edit from its live state, drops unchanged
/// `change` snapshots, and marks selection-only `change` restores.
/// The focus's first arrival (while `document.activeElement` is its target),
/// before any key, pointer, edit, or post-parse animation frame, from no
/// element, outside script focus methods and a page module's `connect`, at
/// the first `autofocus` element that was not ineligible at first paint or
/// `DOMContentLoaded`, while no element is `:target`, is marked `auto`: it
/// is the browser's autofocus (HTML, "flush autofocus candidates"). Any
/// later real focus clears a hidden boot root's restoration target
/// (`exact.h`). The reader's leaving the focused field for the page
/// (`document.activeElement` at the body or null) is kept as an arrival at
/// the body; a window blur (`document.activeElement` still on the field) or
/// a synthetic event on another element is ignored, and a focus fixup when
/// the field becomes hidden, disabled or inert clears its saved arrival. A
/// window refocus on the same focused element preserves its arrival in
/// place. A key, a pointer press (`pointerdown`, `click`) or an edit
/// (`input`, `change`) on the focused element marks its arrival as the
/// reader's, so the runtime leaves it in place; none of them wakes an
/// `interaction` page that a press or an edit would not. `taps(false)`
/// omits focus records for plans that need no early focus. While
/// `exact.quiet` is set, or while a boot root (`#exact-root[data-boot]`) is
/// hidden by `SHELL_HIDDEN`, the script's first listener, added ahead of
/// any the page adds, stops each focus event, noting in `exact.h` which
/// focusable control lost focus to that hiding so the swap restores only it
/// and releases it at once: the runtime and the boot swap move focus unheard
/// where the move is their own. It also starts the runtime, by the page's
/// policy ([`activate_js`]): an `eager` page's after first paint, once parsed;
/// an `idle` page's when the browser is idle after `load`; an `interaction`
/// page's at the first press, edit or such key, or at once where the device
/// keeps a secret or a declared persisted state (LLP 1048.003 D5, LLP 1116
/// D5); every page's
/// at a press or such a key that comes first; that of a page served at a
/// path that is not its own (`data-path` on its checkpoint, LLP 1048.000
/// D6) as an `eager` page's, whatever its policy; and, in a development build,
/// whose head says it admits agent mode (`<meta name="exact-agent">`, LLP
/// 1069.007 D2), every page's once the document is parsed where the query
/// asks for agent mode (`agent` alone or `agent=1`). A move of the focus
/// starts none, as the browser makes one itself for a served `autofocus`
/// field. If the load fails, the capture script drops the queued presses
/// and keys, keeps the edits and the focus's arrival, and retries at the
/// reader's next press, edit or such key. Where the head says the plan
/// offers tools to a browser's agent (`<meta name="exact-webmcp">`, which a
/// page that waits for interaction lacks) and the browser has
/// `document.modelContext.waitForToolsUntil` (Chrome 160), the script asks
/// the agent, while the head parses, to wait for them: the wait ends once
/// the runtime's first registrations settle (`exact.webmcpReady`), when the
/// load fails, or after 10 s. Once the browser is idle after
/// first paint, the script loads the page module named in the head
/// (`<meta name="exact-native">`, LLP 1067 D5) and calls its `connect` on
/// every page not under the agent.
/// First paint is the browser's first paint entry
/// ([Paint Timing](https://w3c.github.io/paint-timing/)) or, if it comes
/// first, 250 ms after the second frame that follows `load`: a browser
/// records no entry for a page that draws nothing, and WebKit none until a
/// page draws text or an image. During parsing (on native link actions and
/// first paint), at `interactive` (before deferred scripts run), and on
/// same-document path or query changes until hand-off, it refreshes every HTML
/// `a[data-exact-href]` against `location` (LLP 1007 §4).
pub fn capture_js() -> &'static str {
    concat!(
        include_str!("../../web/scheme.js"),
        include_str!("../../web-js/capture.js")
    )
    .trim_end()
}

const WEBMCP_META: &str = "<meta name=\"exact-webmcp\">\n";

const FULLSCREEN_WAKE: &str = "q==\"fullscreen\"?(d.fullscreenElement==d.documentElement)!=m||d.addEventListener(\"fullscreenchange\",function f(){(d.fullscreenElement==d.documentElement)!=m&&(d.removeEventListener(\"fullscreenchange\",f),g())}):(q=matchMedia(q))";

/// [`capture_js`], or its fullscreen-wake variant when `full` is true (LLP 1039 D7).
pub(crate) fn capture_js_for(full: bool) -> &'static str {
    if !full {
        return capture_js();
    }
    static FULL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FULL.get_or_init(|| {
        let (a, b) = capture_js()
            .split_once("(q=matchMedia(q))")
            .expect("capture.js wake");
        format!("{a}{FULLSCREEN_WAKE}{b}")
    })
}

fn wake_attr(wake: &str) -> String {
    if wake.is_empty() {
        String::new()
    } else {
        format!(" data-wake=\"{}\"", escape_attr(wake))
    }
}

/// `<meta name="exact-state">` naming the persisted slots the plan declares
/// (LLP 1048.003 D5, LLP 1116 D5), or empty when the plan declares none.
fn persisted_state_meta(prefix: &str, (app, window): &(Vec<String>, Vec<String>)) -> String {
    if app.is_empty() && window.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "<meta name=\"exact-state\" content=\"{}\"",
        escape_attr(prefix)
    );
    if !app.is_empty() {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(" data-app=\"{}\"", escape_attr(&app.join(" "))),
        );
    }
    if !window.is_empty() {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(" data-window=\"{}\"", escape_attr(&window.join(" "))),
        );
    }
    out.push_str(">\n");
    out
}

/// `<html data-scrolldocument>` when an element is the page's scroller
/// (LLP 1048.003 D4): the shell's rule reads the root, not a `:has()` over
/// the whole tree at every style recalculation.
fn scroll_attr(on: bool) -> &'static str {
    if on {
        " data-scrolldocument"
    } else {
        ""
    }
}

/// The mark a streamed page sets once its render finds the page's scroller,
/// its `<html>` having gone before (the only other inline script; the CSP
/// admits its bytes).
pub fn scroll_document_js() -> &'static str {
    "document.documentElement.setAttribute(\"data-scrolldocument\",\"\")"
}

/// A route's activation on the JavaScript runtime (LLP 1071 D6): what it
/// declared, with an undeclared one `eager`, the default (preloaded from
/// the head, run after first paint).
pub(crate) fn activate_js(activate: exact_plan::ActivatePolicy) -> &'static str {
    match activate {
        exact_plan::ActivatePolicy::Inferred => "eager",
        declared => declared.name(),
    }
}

/// Whether a page rendered with `activate` names the entry's preloads in its
/// head: not one that waits for the reader (`interaction`), nor one that never
/// loads the entry (`never`).
pub(crate) fn preloaded(activate: exact_plan::ActivatePolicy) -> bool {
    !matches!(activate_js(activate), "interaction" | "never")
}

/// Whether a page at `location` names the entry's preloads (and
/// `<meta name="exact-webmcp">`) in the head a server sends before its
/// render: an `interaction` route fetches nothing before intent, a `never`
/// route never loads the entry, and an undeclared one whose page may wait
/// does not know yet, so it names them after its head once its render chose
/// to run at once (`body_open_js`'s `late`, LLP 1048.007 D1). A plan that
/// offers web tools never waits on an undeclared route (`activation` makes it
/// `idle`), so both go early.
pub(crate) fn preloads_early(plan: &exact_plan::Plan, location: &str) -> bool {
    match exact_web::document::route_at(plan, location).map(|route| route.activate) {
        Some(exact_plan::ActivatePolicy::Interaction | exact_plan::ActivatePolicy::Never) => false,
        None | Some(exact_plan::ActivatePolicy::Inferred) => {
            let inference = crate::inference(plan, true);
            inference.never_waits() || inference.offers_tools()
        }
        Some(_) => true,
    }
}

/// [`page`] over a shell already read, with the build's analyzed sheet
/// when [`Js::with_rules`] gave it.
pub(crate) fn page_with(
    shell: &str,
    js: &Js,
    rendered: &Rendered,
    checkpoints: Option<&Checkpoints>,
) -> String {
    let preload = preloaded(rendered.activate);
    let document = &rendered.document;
    let scroll = document.scroll_document;
    let (lang, dir) = (&document.lang, &document.dir);
    let full = rendered.wake.contains("\"fullscreen\"");
    let head = head_js(shell, js, lang, dir, preload, scroll, full);
    let head = if rendered.head.contains("data-exact-theme=\"head\"") {
        disable_manifest_theme_colors(&head)
    } else {
        head
    };
    head + &body_js(shell, js, rendered, false, scroll, checkpoints)
}

/// [`page`] with the build's analyzed sheet (`.gen/page-style.json`), so
/// a JavaScript page carries only the rules its document can match (LLP
/// 1048.007 D4).
pub fn page_with_rules(shell: &str, rules: &str, rendered: &Rendered) -> Result<String, String> {
    if !is_js(shell) {
        return page(shell, rendered);
    }
    let js = Js::of(shell)?
        .with_rules(rules)
        .map_err(|e| format!("the analyzed sheet: {e}"))?;
    Ok(page_with(shell, &js, rendered, None))
}

/// What a JavaScript shell's pages are composed from, read once: a server
/// keeps it for every page it sends ([`crate::Server`]).
pub(crate) struct Js {
    at: Places,
    preloads: Vec<(usize, usize)>,
    classes: Classes,
    fonts: bool,
    /// The shell's `<style>…</style>` line, between the viewport meta and
    /// the root.
    sheet: Option<(usize, usize)>,
    /// The sheet as the build analyzed it ([`Js::with_rules`]): a page then
    /// carries its own rules after its head ([`body_open_js`]), and the head
    /// sent before the render carries none.
    rules: Option<Vec<crate::page_style::Rule>>,
    /// The module of each `defer="shown"` body by plan node (`.gen/views.json`, [`Js::with_views`]).
    views: std::collections::BTreeMap<u32, String>,
    /// The app's mount base path (`host.web.base`), defaulting to `"/"`.
    base: String,
}

impl Js {
    /// `shell`'s places, or why it lacks them.
    pub(crate) fn of(shell: &str) -> Result<Js, String> {
        let at = places(shell)?;
        let sheet = shell[at.title.1..at.root].find("<style>").and_then(|s| {
            let start = at.title.1 + s;
            let end = shell[start..at.root].find("</style>")? + start + "</style>".len();
            Some((start, end + usize::from(shell[end..].starts_with('\n'))))
        });
        let base = crate::stream::base_href(shell)
            .filter(|b| b.starts_with('/') && b.ends_with('/') && !b.contains("//"))
            .unwrap_or("/")
            .to_owned();
        Ok(Js {
            preloads: preloads(shell, &at),
            classes: classes(shell),
            fonts: shell.contains("as=\"font\""),
            sheet,
            rules: None,
            views: Default::default(),
            base,
            at,
        })
    }

    /// Override the mount base path (`routes.json` `"base"`).
    pub(crate) fn with_base(mut self, base: impl Into<String>) -> Js {
        self.base = base.into();
        self
    }

    /// With the build's deferred views (`.gen/views.json`, written by
    /// `host/web-js/build.mjs`): each plan node's module file, or why the
    /// file does not parse.
    pub(crate) fn with_views(mut self, json: &str) -> Result<Js, String> {
        let views = serde_json::from_str::<std::collections::BTreeMap<String, String>>(json)
            .map_err(|e| e.to_string())?;
        self.views = views
            .into_iter()
            .map(|(site, file)| {
                let site = site
                    .parse()
                    .map_err(|_| format!("`{site}` is no plan node"))?;
                Ok((site, file))
            })
            .collect::<Result<_, String>>()?;
        Ok(self)
    }

    /// With the build's analyzed sheet (`.gen/page-style.json`), or why it
    /// does not parse; unchanged when the shell has no sheet.
    pub(crate) fn with_rules(mut self, json: &str) -> Result<Js, serde_json::Error> {
        let rules = crate::page_style::parse(json)?;
        self.rules = self.sheet.and(Some(rules));
        Ok(self)
    }
}

/// Whether `shell` is the JavaScript runtime's, whose pages a server can
/// send in two parts ([`head_js`], [`body_js`]).
pub(crate) fn is_js(shell: &str) -> bool {
    js_entry(shell).is_some()
}

/// The body of an `--inline` shell's `<script type="module" data-entry="…">`,
/// or `None` when the shell loads an external entry or holds none.
pub(crate) fn inline_js_entry(shell: &str) -> Option<&str> {
    let (entry, url) = js_entry(shell)?;
    shell[entry.start..].strip_prefix("<script type=\"module\" data-entry=\"")?;
    let body_start = url.end + "\">".len();
    let body_end = entry.end - "</script>".len();
    Some(&shell[body_start..body_end])
}

/// The JavaScript runtime's entry after the shell's root, outside script
/// text ([`blanked`]), as the build marks it: `<script type="module"
/// data-entry src="…"></script>`, or `<script type="module" data-entry="…">`
/// in an `--inline` shell, which holds the bundle. Returns the entry's
/// range, where a page puts its checkpoint, and its URL's range: the
/// checkpoint names that URL for the capture script to load (LLP 1153.004
/// D4).
fn js_entry(shell: &str) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    const OPEN: &str = "<script type=\"module\" data-entry";
    let (_, root_end) = shell_root(shell)?;
    let seen = &blanked(shell)[root_end..];
    let at = seen.find(OPEN)?;
    let rest = &seen[at + OPEN.len()..];
    let value = rest
        .strip_prefix(" src=\"")
        .or_else(|| rest.strip_prefix("=\""))?;
    let url = value.find('"')?;
    let text = value[url..].strip_prefix("\">")?;
    let close = text.find("</script>")?;
    if !text[..close].trim().is_empty() {
        return None;
    }
    let url_at = root_end + at + OPEN.len() + (rest.len() - value.len());
    let end = url_at + url + "\">".len() + close + "</script>".len();
    Some((root_end + at..end, url_at..url_at + url))
}

/// The shell's places, in its order: `<html…>`, `<title>` through the
/// viewport meta's line, the root, the entry.
struct Places {
    html: (usize, usize),
    title: (usize, usize),
    /// The root's opening tag, and the end of its `</div>`.
    root: usize,
    root_open: usize,
    root_end: usize,
    entry: std::ops::Range<usize>,
    entry_url: std::ops::Range<usize>,
}

fn places(shell: &str) -> Result<Places, String> {
    let lacks = |what: &str| format!("the JavaScript shell has no `{what}`");
    let open = shell.find("<html").ok_or_else(|| lacks("<html"))?;
    let end = shell[open..].find('>').ok_or_else(|| lacks("<html>"))? + open + 1;
    let title = shell.find("<title>").ok_or_else(|| lacks("<title>"))?;
    let meta = shell[title..]
        .find("<meta name=\"viewport\"")
        .ok_or_else(|| lacks("viewport"))?
        + title;
    let stop = shell[meta..].find(">\n").ok_or_else(|| lacks("viewport"))? + meta + 2;
    let (root, root_end) =
        shell_root(shell).ok_or_else(|| lacks("<div id=\"exact-root\"></div>"))?;
    let (entry, entry_url) = js_entry(shell).ok_or_else(|| lacks("<script type=\"module\">"))?;
    if !(end <= title && stop <= root.start && root_end <= entry.start) {
        return Err("the JavaScript shell's places are out of order".into());
    }
    Ok(Places {
        html: (open, end),
        title: (title, stop),
        root: root.start,
        root_open: root.end,
        root_end,
        entry,
        entry_url,
    })
}

/// The shell's `modulepreload` lines and its [`SHEET_MARK`] between the
/// viewport meta and its sheet. After the sheet, `host.web.head`'s entries
/// are the app's.
fn preloads(shell: &str, places: &Places) -> Vec<(usize, usize)> {
    let shell = &blanked(shell);
    let mut found = Vec::new();
    let start_at = places.title.1;
    let end = shell[start_at..places.root]
        .find("<style>")
        .map_or(places.root, |at| at + start_at);
    for needle in [MODULE_PRELOAD, SHEET_MARK, LAUNCH_PRELOAD] {
        let mut from = start_at;
        while let Some(at) = shell[from..end].find(needle) {
            let at = at + from;
            let Some(stop) = shell[at..end].find(">\n") else {
                break;
            };
            let span = (at, at + stop + 2);
            if needle != LAUNCH_PRELOAD || shell[span.0..span.1].contains(LAUNCH) {
                found.push(span);
            }
            from = span.1;
        }
    }
    found.sort_unstable_by_key(|&(start, _)| start);
    found
}

/// A rendered page's `<html lang>` value, escaped: supplied by the plan
/// (the resolved strings table, else `Plan::manifest_lang()`, defaulting
/// to `"en"`; LLP 1069.000 D2, LLP 1115.000 D4.6).
fn lang_attr(lang: &str) -> String {
    let lang = if lang.is_empty() { "en" } else { lang };
    lang.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// One of the shell's `modulepreload` lines (`<link …>\n`), marked
/// `fetchpriority="low"` (LLP 1153.001 D8): a rendered page paints without
/// the runtime, which only adopts it (LLP 1048.001), so the runtime must not
/// compete with the page for the link. The shell a `client` route is sent
/// keeps it at the default priority: that page cannot paint until it runs.
/// The shell's [`SHEET_MARK`] is a preload of its sheet's file where the
/// page's head drops the sheet (`dropped`), and nothing elsewhere.
fn push_low(out: &mut String, line: &str, dropped: bool) {
    // The TypeScript seam's line, which only the shell keeps: a page starts
    // from its checkpoint and loads the seam at its first ask (LLP 1047.003
    // D6).
    if line.contains(ASKS) || line.contains(LAUNCH) {
        return;
    }
    let tag = line.trim_end_matches('\n').trim_end_matches('>');
    if let Some(href) = tag.strip_prefix(SHEET_MARK) {
        if dropped {
            out.push_str("<link rel=\"preload\" as=\"style\" href=\"");
            out.push_str(href);
            out.push_str(" fetchpriority=\"low\">\n");
        }
        return;
    }
    out.push_str(tag);
    out.push_str(" fetchpriority=\"low\">\n");
}

/// What of a JavaScript page comes before anything its render decides: the
/// doctype and `<html lang dir>`, the charset and base, the shell's
/// `<meta name="exact-webmcp">` when `preload`, the capture script, the entry's
/// `modulepreload`s at low priority when `preload` (an `interaction` page
/// has neither: it fetches nothing and registers no tool before intent) and
/// the stylesheet. A server sends it as a request arrives (LLP 1071 D6's early
/// flush), while the page's data is still being asked; the head stays open,
/// so what the render decides — the title, the metas, a late preload — still
/// lands in `<head>`.
pub(crate) fn head_js(
    shell: &str,
    js: &Js,
    lang: &str,
    dir: &str,
    preload: bool,
    scroll: bool,
    full: bool,
) -> String {
    let at = &js.at;
    let lang = lang_attr(lang);
    let mut out = String::with_capacity(at.root + 1024);
    out.push_str(&shell[..at.html.0]);
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!(
            "<html lang=\"{lang}\" dir=\"{dir}\"{}>",
            scroll_attr(scroll)
        ),
    );
    let fields = shell[at.html.1..at.title.0].replace(
        &format!(
            "<script data-exact-scheme>{}</script>\n",
            include_str!("../../web/scheme.js").trim_end()
        ),
        "",
    );
    if preload {
        out.push_str(&fields);
    } else {
        out.push_str(&fields.replace(WEBMCP_META, ""));
    }
    out.push_str("<script>");
    out.push_str(capture_js_for(full));
    out.push_str("</script>\n");
    let mut from = at.title.1;
    for &(start, stop) in &js.preloads {
        out.push_str(&shell[from..start]);
        if preload {
            push_low(&mut out, &shell[start..stop], js.rules.is_some());
        }
        from = stop;
    }
    match js
        .sheet
        .filter(|(start, _)| js.rules.is_some() && *start >= from)
    {
        Some((start, stop)) => {
            out.push_str(&shell[from..start]);
            out.push_str(&shell[stop..at.root]);
        }
        None => out.push_str(&shell[from..at.root]),
    }
    out
}

/// The rest of a JavaScript page, once its render is done: the head's
/// fields, the entry's `modulepreload`s when `late` (a page sent before its
/// render turned an `interaction` route `eager`), the page's own sheet, the
/// document in `#exact-root`, and its checkpoint in the entry's place,
/// which the capture script finds. The document goes as the runtime adopts
/// it ([`for_runtime`]).
pub(crate) fn body_js(
    shell: &str,
    js: &Js,
    rendered: &Rendered,
    late: bool,
    marked: bool,
    checkpoints: Option<&Checkpoints>,
) -> String {
    body_after_boot_js_with_sheet(shell, js, rendered, late, marked, None, checkpoints, false)
}

/// [`body_js`] carrying the shell's whole sheet (`Sheet::Whole`): for
/// early-flushed responses whose CSP header was already sent at startup.
pub(crate) fn body_js_whole(
    shell: &str,
    js: &Js,
    rendered: &Rendered,
    late: bool,
    marked: bool,
    checkpoints: Option<&Checkpoints>,
) -> String {
    body_after_boot_js_with_sheet(shell, js, rendered, late, marked, None, checkpoints, true)
}

pub(crate) fn body_after_boot_js(
    shell: &str,
    js: &Js,
    rendered: &Rendered,
    late: bool,
    marked: bool,
    boot: Option<&crate::direct::Boot>,
    checkpoints: Option<&Checkpoints>,
) -> String {
    body_after_boot_js_with_sheet(shell, js, rendered, late, marked, boot, checkpoints, false)
}

#[allow(clippy::too_many_arguments)]
fn body_after_boot_js_with_sheet(
    shell: &str,
    js: &Js,
    rendered: &Rendered,
    late: bool,
    marked: bool,
    boot: Option<&crate::direct::Boot>,
    checkpoints: Option<&Checkpoints>,
    force_whole_sheet: bool,
) -> String {
    let document = &rendered.document;
    let mut html = std::borrow::Cow::Borrowed(document.root.as_str());
    if let Some(at) = document
        .hero_image
        .as_ref()
        .and_then(|image| image.priority_at)
    {
        html.to_mut().insert_str(at, HeroImage::PRIORITY);
    }
    let mut root = String::with_capacity(document.root.len());
    let mut held = String::with_capacity(document.held.len());
    if rendered.runtime_form {
        root.push_str(&html);
        held.push_str(&document.held);
    } else {
        for_runtime_pair(&mut root, &mut held, &html, &document.held, &js.classes);
    }
    // The tokens `render.mjs` reads: the document, then the shell from its root.
    let style = (!force_whole_sheet)
        .then(|| {
            js.rules.as_ref().map(|rules| {
                let have =
                    crate::page_style::tokens(&(root.clone() + &held + &shell[js.at.root..]));
                crate::page_style::select(rules, &have)
            })
        })
        .flatten();
    // Hoist `<style data-exact-dyn>` beside `<style data-exact-page>` in the head for buffered
    // pages with an analyzed page sheet (`style.is_some() && boot.is_none()`) so progressive HTML
    // paints `#exact-root` with `.xdN` styles already active, while preserving `direct::stream`
    // parity for streaming and whole-sheet pages.
    let (held_body, dyn_style) = if style.is_some() && boot.is_none() {
        extract_dyn_style(&held)
    } else {
        (std::borrow::Cow::Borrowed(held.as_str()), None)
    };
    let mut out = boot.map_or_else(
        || {
            body_open_js(
                shell,
                js,
                &rendered.head,
                document.scroll_document,
                late,
                marked,
                style.as_deref().map_or(Sheet::Whole, Sheet::Own),
            )
        },
        |boot| boot.open(shell, js, document, late),
    );
    if let Some(dyn_tag) = dyn_style {
        let at = out.len() - root_open(shell).len();
        out.insert_str(at, "\n");
        out.insert_str(at, dyn_tag);
    }
    preload_image(&mut out, shell, document.hero_image.as_ref());
    preload_views(&mut out, shell, js, &document.shown_views);
    out.reserve(
        root.len() + held_body.len() + rendered.checkpoint.len() + shell.len() - js.at.root,
    );
    out.push_str(&root);
    let close = body_close_js(
        shell,
        js,
        &held_body,
        &rendered.digest,
        rendered.activate,
        &rendered.wake,
        (&rendered.state.location, &rendered.checkpoint),
        rendered.seed,
        checkpoints,
    );
    out.push_str(&crate::direct::close_after_boot(
        close,
        boot.map(|boot| boot.to(&document.controls)),
    ));
    out
}

/// Insert, before the root's opening tag, a preload of the module of each
/// `defer="shown"` body present in the document ([`exact_web::document::Document::shown_views`]),
/// at the runtime's priority on a rendered page.
pub(crate) fn preload_views(open: &mut String, shell: &str, js: &Js, views: &[u32]) {
    let mut links = String::new();
    for file in views.iter().filter_map(|view| js.views.get(view)) {
        links.push_str(&format!(
            "<link rel=\"modulepreload\" href=\"./{file}\" fetchpriority=\"low\">"
        ));
    }
    if !links.is_empty() {
        open.insert_str(open.len() - root_open(shell).len(), &links);
    }
}

/// Insert the hero's preload before the root's opening tag.
pub(crate) fn preload_image(open: &mut String, shell: &str, hero: Option<&HeroImage>) {
    if let Some(link) = hero.and_then(HeroImage::preload) {
        open.insert_str(open.len() - root_open(shell).len(), &link);
    }
}

/// Which sheet a page's rest carries when the build analyzed the shell's
/// (its head, sent before the render, carries none).
pub(crate) enum Sheet<'a> {
    /// The rules its document can match, which the runtime replaces with
    /// the whole sheet before its first render.
    Own(&'a str),
    /// The shell's whole sheet: a page sent before its document is written.
    Whole,
    /// None: an earlier part of the page carried it.
    Sent,
}

/// [`body_js`] through `<div id="exact-root">`: what goes before the
/// document, which a streamed page sends before its root is written
/// (LLP 1048.004 Q3), with the page's sheet when the build analyzed it
/// ([`Sheet`]).
pub(crate) fn body_open_js(
    shell: &str,
    js: &Js,
    head: &str,
    scroll: bool,
    late: bool,
    marked: bool,
    sheet: Sheet,
) -> String {
    let mut out = String::with_capacity(head.len() + 1024);
    if js.fonts {
        out.push_str(&without_fonts(head));
    } else {
        out.push_str(head);
    }
    out.push('\n');
    // A head sent before the render could not mark `<html>` (`scroll_attr`).
    if scroll && !marked {
        out.push_str("<script>");
        out.push_str(scroll_document_js());
        out.push_str("</script>\n");
    }
    if late {
        for &(start, stop) in &js.preloads {
            push_low(&mut out, &shell[start..stop], js.rules.is_some());
        }
    }
    match (sheet, js.sheet.filter(|_| js.rules.is_some())) {
        (Sheet::Own(style), _) => {
            out.push_str("<style data-exact-page>");
            out.push_str(style);
            out.push_str("</style>\n");
        }
        (Sheet::Whole, Some((start, stop))) => out.push_str(&shell[start..stop]),
        _ => {}
    }
    out.push_str(&shell[js.at.root..js.at.root_open]);
    out
}

/// [`body_js`] from the root's `</div>`: the `portal` holder `held`
/// ([`Document::held`](exact_web::document::Document::held)), then the rest
/// of the shell, with the checkpoint in the entry's place, and the seed its
/// server said the page was drawn under (`seed`). Its element names
/// the page's path (`data-path`: the checkpoint's `location` as the runtime
/// compares it with the browser's,
/// [`canonical_location`](exact_web::document::canonical_location) without
/// its query), which the capture script reads.
#[allow(clippy::too_many_arguments)]
pub(crate) fn body_close_js(
    shell: &str,
    js: &Js,
    held: &str,
    digest: &str,
    activate: exact_plan::ActivatePolicy,
    wake: &str,
    (location, checkpoint): (&str, &str),
    seed: Option<f64>,
    checkpoints: Option<&Checkpoints>,
) -> String {
    let (attributes, checkpoint) =
        deferred::checkpoint(checkpoint, seed, activate, checkpoints, &js.base);
    let canonical = exact_web::document::canonical_location(location);
    let raw_path = canonical
        .split_once('?')
        .map_or(canonical.as_str(), |(path, _)| path);
    let path = escape_attr(if raw_path.len() > 1 {
        raw_path.trim_end_matches('/')
    } else {
        raw_path
    });
    let at = &js.at;
    let mut out =
        String::with_capacity(shell.len() - at.root + held.len() + checkpoint.len() + 256);
    out.push_str("</div>");
    out.push_str(held);
    out.push_str(&shell[at.root_end..at.entry.start]);
    let wake = wake_attr(wake);
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!(
            "<script type=\"application/vnd.exact.checkpoint\" data-digest=\"{}\" data-activate=\"{}\" data-path=\"{path}\" data-entry=\"{}\"{}{attributes}>{}</script>",
            digest,
            activate_js(activate),
            &shell[at.entry_url.clone()],
            wake,
            checkpoint
        ),
    );
    out.push_str(&shell[at.entry.end..]);
    out
}

/// A JavaScript document's inline style as the runtime has it, for the
/// kernel-free writer ([`runtime_style`] over the shell's classes).
pub(crate) fn runtime_style_of(js: &Js) -> impl Fn(Option<&str>, &str, &mut String) -> bool + '_ {
    move |class: Option<&str>, css: &str, out: &mut String| {
        runtime_style(&js.classes, class, css, out)
    }
}

/// The head's fields without the plan's fonts, for a shell that declares
/// them (`host/web-js/build.mjs`: its stylesheet's faces, with their
/// `font-display`, and their preloads early in the head): a second rule for
/// a face would replace the shell's.
fn without_fonts(head: &str) -> String {
    const PRELOAD: &str = "<link rel=\"preload\" href=\"";
    let mut out = head.to_string();
    if let Some(at) = out.find("<style>@font-face") {
        if let Some(end) = out[at..].find("</style>") {
            out.replace_range(at..at + end + "</style>".len(), "");
        }
    }
    let mut from = 0;
    while let Some(at) = out[from..].find(PRELOAD).map(|at| at + from) {
        let Some(end) = out[at..].find('>').map(|end| at + end + 1) else {
            break;
        };
        if out[at..end].contains("as=\"font\"") {
            out.replace_range(at..end, "");
            from = at;
        } else {
            from = end;
        }
    }
    out
}

/// `html` with each script element's text blanked, byte for byte, so the
/// shell's places (its root, entry, preloads and viewport) are found only
/// in its own markup: a script's text, an `--inline` bundle's or a
/// `host.web.head` entry's, may spell any of them. A script element starts
/// where HTML's tokenizer starts one (HTML, 13.2.5 "Tokenization"): a
/// `<script` start tag in markup, not inside a comment, a quoted attribute
/// value, or the text of an element HTML reads as raw text or RCDATA
/// (`style`, `title`, `textarea`, …), which may hold that spelling. Its text
/// runs from the start tag's `>` to the first `</script` followed by
/// whitespace, `/` or `>` ("Script data state" and the end tag states after
/// it): an entry's text holds no `<!--` (`scripts/web-head.mjs`), so the
/// escaped states that could pass over that end tag are never entered. As
/// `render.mjs` `blanked`.
fn blanked(html: &str) -> String {
    let mut out = html.as_bytes().to_vec();
    crate::stream::shell_tags(html, |tag| {
        if tag.name.eq_ignore_ascii_case("script") {
            if let Some(text) = tag.raw_text {
                out[text].fill(b' ');
            }
        }
        true
    });
    String::from_utf8(out).expect("blanking keeps UTF-8")
}

/// The document's element in the shell, `<div id="exact-root"></div>`,
/// with what the build writes on it (`data-audio-session`, LLP 1096 D7):
/// its opening tag's range and where its `</div>` ends. The one outside
/// every script element ([`blanked`]).
fn shell_root(shell: &str) -> Option<(std::ops::Range<usize>, usize)> {
    const OPEN: &str = "<div id=\"exact-root\"";
    let shell = &blanked(shell);
    let at = shell.find(OPEN)?;
    let rest = &shell[at + OPEN.len()..];
    let attrs = match rest.strip_prefix(" data-audio-session=\"") {
        Some(value) => {
            let quote = value.find('"')?;
            if !value[..quote]
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-')
            {
                return None;
            }
            " data-audio-session=\"".len() + quote + 1
        }
        None => 0,
    };
    let open = at + OPEN.len() + attrs;
    shell[open..]
        .starts_with("></div>")
        .then(|| (at..open + 1, open + "></div>".len()))
}

/// The shell's root opening tag, attributes and all (`direct.rs` marks a
/// boot document's copy).
pub(crate) fn root_open(shell: &str) -> &str {
    shell_root(shell).map_or("<div id=\"exact-root\">", |(open, _)| &shell[open])
}

/// The shell stylesheet's static classes (`host/web-js/build.mjs`: `.c<n>{…}`
/// inside `#exact-root#exact-root{…}`), each by its name with its
/// declarations. Which class an element has is the build's to say (the node
/// table, `exact_web::document::NodeTables::mark`); these say what that
/// class already carries of the element's style.
pub(crate) struct Classes(std::collections::HashMap<String, Vec<String>>);

fn classes(shell: &str) -> Classes {
    let mut found = std::collections::HashMap::new();
    let Some(start) = shell.find("#exact-root#exact-root{") else {
        return Classes(found);
    };
    let mut rest = &shell[start + "#exact-root#exact-root{".len()..];
    while let Some(tail) = rest.strip_prefix('.') {
        let Some(open) = tail.find('{') else { break };
        let Some(close) = tail[open..].find('}') else {
            break;
        };
        let (name, css) = (&tail[..open], &tail[open + 1..open + close]);
        let valid = if let Some(hex) = name.strip_prefix("c_").or_else(|| name.strip_prefix("ci_"))
        {
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_')
        } else if let Some(digits) = name.strip_prefix('c') {
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        } else {
            false
        };
        if !valid {
            break;
        }
        found.insert(
            name.to_string(),
            declarations(css).map(str::to_string).collect(),
        );
        rest = &tail[open + close + 1..];
    }
    Classes(found)
}

/// A style's declarations, as the document and the stylesheet write them
/// (`name:value;` each).
fn declarations(css: &str) -> impl Iterator<Item = &str> {
    css.split(';').filter(|d| !d.is_empty())
}

/// An element's inline style (`css`, its text) as the runtime has it
/// (`for_runtime`) beside its `class`: the rows that class does not carry,
/// written to `out` as the `style` attribute, or nothing when it carries
/// them all; `false`, writing nothing, when `class` is no class of the
/// stylesheet's. The kernel-free writer shares it (LLP 1048.004).
pub(crate) fn runtime_style(
    classes: &Classes,
    class: Option<&str>,
    css: &str,
    out: &mut String,
) -> bool {
    let Some(carried) = class.and_then(|class| classes.0.get(class)) else {
        return false;
    };
    let mut rest = String::new();
    for d in declarations(css).filter(|d| !carried.iter().any(|c| c == d)) {
        rest.push_str(d);
        rest.push(';');
    }
    if !rest.is_empty() {
        out.push_str(" style=\"");
        out.push_str(&escape_attr(&rest));
        out.push('"');
    }
    true
}

/// An attribute value as the document writes it (`unescape`'s inverse).
fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
}

/// An attribute value's text: the references the document writes, read.
pub(crate) fn unescape(value: &str) -> std::borrow::Cow<'_, str> {
    if !value.contains('&') {
        return value.into();
    }
    value
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#13;", "\r")
        .replace("&amp;", "&")
        .into()
}

/// One script element among `host.web.head`'s entries (LLP 1048.000 D3):
/// its `src` and `type` attributes, read, and its text as the shell holds it.
pub(crate) struct HeadScript {
    pub src: Option<String>,
    pub kind: Option<String>,
    pub text: String,
}

/// The shell's `host.web.head` scripts: those between the end of its sheet,
/// after which the entries are the app's, and its root. Each start tag is as
/// `scripts/web-head.mjs` writes it: a bare attribute, or a value in double
/// quotes with `"`, `<`, `>` and `&` escaped.
pub(crate) fn head_scripts(shell: &str) -> Vec<HeadScript> {
    let seen = blanked(shell);
    let Some(from) = seen
        .find("<style>")
        .and_then(|at| seen[at..].find("</style>").map(|end| at + end))
    else {
        return Vec::new();
    };
    let to = seen[from..]
        .find("<div id=\"exact-root\"")
        .map_or(seen.len(), |at| at + from);
    let mut scripts = Vec::new();
    let mut at = from;
    while let Some(open) = seen[at..to].find("<script").map(|found| found + at) {
        let Some(close) = tag_end(&seen[open..to]).map(|found| found + open) else {
            break;
        };
        let Some(end) = seen[close..to].find("</script").map(|found| found + close) else {
            break;
        };
        let (mut src, mut kind) = (None, None);
        let mut rest = &shell[open + "<script".len()..close];
        while let Some(start) = rest.find(|c: char| !c.is_ascii_whitespace()) {
            rest = &rest[start..];
            let stop = rest
                .find(|c: char| c == '=' || c.is_ascii_whitespace())
                .unwrap_or(rest.len());
            let name = rest[..stop].to_ascii_lowercase();
            rest = &rest[stop..];
            let value = rest.strip_prefix("=\"").and_then(|value| {
                let q = value.find('"')?;
                rest = &value[q + 1..];
                Some(unescape(&value[..q]).into_owned())
            });
            match name.as_str() {
                "src" => src = value,
                "type" => kind = value,
                _ => {}
            }
        }
        scripts.push(HeadScript {
            src,
            kind,
            text: shell[close + 1..end].to_string(),
        });
        at = end;
    }
    scripts
}

/// Where a start tag ends: its first `>` outside a quoted attribute value.
pub(crate) fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    tag.bytes().position(|b| match quote {
        Some(q) => {
            if b == q {
                quote = None;
            }
            false
        }
        None if b == b'"' || b == b'\'' => {
            quote = Some(b);
            false
        }
        None => b == b'>',
    })
}

/// A `modulepreload` in the JavaScript shell's head (`host/web-js/build.mjs`).
const MODULE_PRELOAD: &str = "<link rel=\"modulepreload\" href=\"";
/// The mark on a preload that is the shell's alone: the TypeScript seam's
/// (LLP 1047.003 D6), and symbols.js's where a plan binds an image's source
/// (`host/web-js/image-source.js`).
pub(crate) const ASKS: &str = " data-exact-asks>";
/// A launch splash image preload (`host.web.launchImage`, `host/web/look.mjs`):
/// kept only on the client shell, stripped on pre-rendered pages.
const LAUNCH_PRELOAD: &str = "<link rel=\"preload\" as=\"image\" ";
pub(crate) const LAUNCH: &str = " data-exact-launch>";

/// The JavaScript shell's mark that a page whose head drops the shell's
/// sheet names the sheet's file, which its runtime takes as it starts
/// (`host/web-js/glue.mjs` `SHEET_MARK`, for a page that reads storage).
const SHEET_MARK: &str = "<meta name=\"exact-sheet\" content=\"";

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "page_control_size_tests.rs"]
mod control_size_tests;

#[cfg(test)]
mod preload_never_tests {
    use super::*;

    /// A page names the entry's preloads only where its capture script may
    /// load the entry before the reader acts: an `eager` or `idle` page, not
    /// one that waits for the reader (`interaction`) or never loads it
    /// (`never`). The page module's `exact-native` meta stays in every head.
    #[test]
    fn a_page_preloads_the_entry_only_where_it_may_load_it_unasked() {
        use exact_plan::ActivatePolicy;
        let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"exact-native\" content=\"./modules/index.js\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
        let js = Js::of(shell).unwrap();
        for (activate, preloads) in [
            (ActivatePolicy::Inferred, true),
            (ActivatePolicy::Eager, true),
            (ActivatePolicy::Idle, true),
            (ActivatePolicy::Interaction, false),
            (ActivatePolicy::Never, false),
        ] {
            let rendered = Rendered {
                document: exact_web::document::Document {
                    lang: "en".into(),
                    dir: "ltr".into(),
                    root: "<p>PAGE</p>".into(),
                    held: String::new(),
                    viewport_fit: None,
                    interactive_widget: None,
                    head: Default::default(),
                    route_title: None,
                    keyframes: String::new(),
                    scroll_document: false,
                    hero_image: None,
                    shown_views: Vec::new(),
                    controls: Vec::new(),
                },
                head: String::new(),
                checkpoint: "{}".into(),
                seed: None,
                digest: "0".into(),
                state: Default::default(),
                settled: crate::Settled::Complete,
                activate,
                wake: String::new(),
                runtime_form: false,
                chooses_scheme: false,
                persisted_state: Default::default(),
                drew: false,
                failed: Vec::new(),
                settle_ms: 0.0,
                project_ms: 0.0,
            };
            let page = page_with(shell, &js, &rendered, None);
            assert_eq!(
                page.contains("rel=\"modulepreload\""),
                preloads,
                "{activate:?}: {page}"
            );
            assert_eq!(preloaded(activate), preloads, "{activate:?}");
            assert!(
                page.contains("<meta name=\"exact-native\" content=\"./modules/index.js\">"),
                "{page}"
            );
        }
    }

    /// A page whose head drops the shell's sheet names the sheet's file with
    /// the entry's preloads, at low priority, where the shell marks it (a
    /// page that reads storage), since its runtime takes the file as it
    /// starts; a head that keeps the sheet, or names no preloads, names none.
    /// The mark itself is in no page.
    #[test]
    fn a_page_preloads_the_sheet_its_head_drops() {
        let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<meta name=\"exact-sheet\" content=\"./style.css\">\n<link rel=\"modulepreload\" href=\"./storage-fs.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
        let sheet =
            "<link rel=\"preload\" as=\"style\" href=\"./style.css\" fetchpriority=\"low\">\n";
        for rules in [false, true] {
            let js = Js::of(shell).unwrap();
            let js = if rules {
                js.with_rules("[]").unwrap()
            } else {
                js
            };
            for preload in [true, false] {
                let head = head_js(shell, &js, "en", "ltr", preload, false, false);
                assert_eq!(head.contains(sheet), rules && preload, "{head}");
                assert_eq!(
                    head.contains("<link rel=\"modulepreload\" href=\"./storage-fs.js\" fetchpriority=\"low\">\n"),
                    preload,
                    "{head}"
                );
                assert!(!head.contains("exact-sheet"), "{head}");
            }
            // A page sent before its render chose to run at once names them after its head.
            let open = body_open_js(shell, &js, "", false, true, false, Sheet::Sent);
            assert_eq!(open.contains(sheet), rules, "{open}");
            assert!(!open.contains("exact-sheet"), "{open}");
        }
    }
}
