//! A JavaScript page written from its runner's instance tree, with no
//! kernel, and sent as it is written (LLP 1048.004 D4, Q3).
//!
//! The server's navigation path flushes a page's head before its render
//! (LLP 1071 D6). Here the rest follows in the order the page holds it: the
//! head's fields and what else goes before the document — known from the
//! settled tree before any element is written — then the root, handed on
//! every [`exact_web::document::STREAM_CHUNK`] as the walk writes it in the
//! runtime's form, then the checkpoint. The bytes are the page
//! [`crate::page::body_js`] composes from a kernel render, but for the
//! digest, which is over the runtime's form of the root (the JavaScript
//! runtime never reads it).

use crate::page::{
    body_close_js, body_open_js, preload_image, preload_views, runtime_style_of, Js, Sheet,
};
use crate::{activation, direct_for, encoded, retire, settle_at_base, Ids, Projection, Rendered};
use exact_plan::{ActivatePolicy, PaintPolicy};
use exact_runner::DataSource;
use exact_web::document::{
    before_root_with, digest, project_tree, read_checkpoint, route_at, Document, NodeTables, Site,
    Writing,
};
use std::time::Duration;

pub(crate) struct Streamed {
    pub rendered: Rendered,
    /// The settled page alone, as a cache keeps it (LLP 1048.005 D5).
    pub body: String,
    pub boot: Option<Boot>,
}

/// Render `location` and write its page after the head a server flushed
/// (`body_js`'s bytes), handing each run to `send` as it is written.
/// `late`: whether the page, by the activation its render decides, needs
/// the entry's preloads its early head left out. `Ok(None)` when the page
/// has no direct render (the plan); nothing was sent. A tree the fold
/// cannot cover is written with a kernel here ([`crate::with_kernel`]),
/// keeping any boot document's head and swap.
/// `limit` bounds what is sent: a page past it is the error, with what went
/// before it sent.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_js<D: DataSource + 'static, F: Fn() -> D>(
    plan: &exact_runner::Program,
    data: &F,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    deadline: Duration,
    delivery: &exact_runner::delivery::Delivery,
    shell: &str,
    js: &Js,
    late: impl Fn(ActivatePolicy) -> bool,
    limit: usize,
    checkpoints: Option<&crate::serve::deferred::Checkpoints>,
    tables: Option<&NodeTables>,
    send: &mut dyn FnMut(&[u8]),
) -> Result<Option<Streamed>, String> {
    if !direct_for(plan, Ids::Any, Projection::Auto)? {
        return Ok(None);
    }
    // A route that paints its boot document first (`paint=boot`, LLP
    // 1048.005): the page with every answer still to come, its placeholders
    // showing, goes before the render waits on anything — after the head's
    // fields, which are the boot document's — in an `#exact-root` marked
    // `data-boot`. The settled page that follows hides it (a style, for a
    // reader without JavaScript) and removes it (a hashed inline script)
    // before the runtime adopts. A page with nothing to wait for has no
    // boot document: it settles as it boots.
    let paints_boot = route_at(plan, location).is_some_and(|r| r.paint == PaintPolicy::Boot);
    let defer_media = tables.is_some_and(|t| !t.media.is_empty());
    let mut boot: Option<Boot> = None;
    let settle_start = std::time::Instant::now();
    let mut page = {
        let mut on_boot = |runner: &mut exact_runner::Runner<crate::Anonymous<D>>| {
            if runner.pending().is_empty() {
                return;
            }
            let Ok(tree) = runner.document_tree() else {
                return;
            };
            let rewrite = runtime_style_of(js);
            let writing = Writing {
                location,
                origin: site.origin,
                js_target: true,
                style: Some(&rewrite),
                sink: None,
                prioritize_image: true,
                tables,
                anchors: None,
            };
            let Ok((document, _)) = project_tree(&tree, runner, writing) else {
                return;
            };
            let Ok(head) = document.page_head(plan, site, location) else {
                return;
            };
            let (keyframes, scroll) = (document.keyframes.clone(), document.scroll_document);
            let mut lead = body_open_js(shell, js, &head, scroll, false, false, Sheet::Whole);
            preload_image(&mut lead, shell, document.hero_image.as_ref());
            preload_views(&mut lead, shell, js, &document.shown_views);
            let open = crate::page::root_open(shell);
            let lead = lead.strip_suffix(open).unwrap_or(&lead);
            // The shell's root with its attributes (LLP 1096 D7), marked.
            let bytes = format!(
                "{lead}{} data-boot=\"\">{}</div>",
                &open[..open.len() - 1],
                document.root
            );
            send(bytes.as_bytes());
            boot = Some(Boot {
                sent: bytes.len(),
                keyframes,
                scroll,
                controls: document.controls,
            });
        };
        settle_at_base(
            plan,
            data,
            viewport,
            location,
            site.base,
            crate::render_ctx(
                site.origin,
                &crate::mounted_location(location, site.base),
                Some(shell),
            ),
            deadline,
            true,
            crate::render_time(),
            delivery,
            paints_boot.then_some(&mut on_boot as &mut dyn FnMut(&mut _)),
            None,
            defer_media,
            Ids::Any,
        )?
    };
    let settle_ms = settle_start.elapsed().as_secs_f64() * 1000.0;
    let project_start = std::time::Instant::now();
    let tree = match page.runner.document_tree() {
        Ok(tree) => tree,
        Err(why) => {
            // The kernel's document is another runner's: no view of it is a
            // boot control's, and the swap drops every queued event.
            if let Some(boot) = &mut boot {
                boot.controls.clear();
            }
            let rendered = crate::with_kernel(
                plan,
                data,
                page,
                &why,
                viewport,
                location,
                site,
                deadline,
                delivery,
                None,
                tables,
                Some(shell),
            )?;
            let late = late(rendered.activate);
            let body = crate::page::body_js_whole(shell, js, &rendered, late, false, checkpoints);
            let after_boot = boot.as_ref().map(|boot| {
                crate::page::body_after_boot_js(
                    shell,
                    js,
                    &rendered,
                    late,
                    false,
                    Some(boot),
                    checkpoints,
                )
            });
            let sent = after_boot.as_deref().unwrap_or(&body);
            let size = boot.as_ref().map_or(0, |boot| boot.sent) + sent.len();
            if size > limit {
                return Err(format!("the page is {size} bytes"));
            }
            send(sent.as_bytes());
            return Ok(Some(Streamed {
                rendered,
                body,
                boot,
            }));
        }
    };
    let state = read_checkpoint(&page.checkpoint).map_err(|e| format!("the checkpoint: {e}"))?;
    let handlers = tree.handlers(plan);
    let (activate, wake) = activation(
        plan,
        location,
        &state,
        &handlers,
        page.clocked,
        &viewport,
        true,
    );
    // The head's fields, before any element: the tree's head, its first
    // root's viewport policies, and the `@keyframes` its elements name.
    let (keyframes, scroll, hero_image, shown_views) = before_root_with(&tree, plan, tables);
    let runner = &page.runner;
    let first = |id| {
        tree.roots()
            .first()
            .and_then(|root| tree.node(*root))
            .and_then(|n| n.props.str(id).map(str::to_owned))
    };
    let ahead = Document {
        lang: runner.page_lang().into(),
        dir: runner.direction().into(),
        root: String::new(),
        held: String::new(),
        viewport_fit: first(exact_kernel::PropId::ViewportFit),
        interactive_widget: first(exact_kernel::PropId::InteractiveWidget),
        head: tree.head(),
        route_title: exact_web::document::route_title(&tree, tree.roots()),
        keyframes,
        scroll_document: scroll,
        hero_image,
        shown_views,
        controls: Vec::new(),
    };
    let head = ahead
        .page_head(plan, site, location)
        .map_err(|e| e.to_string())?;
    let mut sent = boot.as_ref().map_or(0, |b| b.sent);
    let mut over = false;
    let mut hand = |bytes: &[u8]| {
        sent += bytes.len();
        if sent > limit {
            over = true;
        } else {
            send(bytes);
        }
    };
    let late = late(activate);
    // The page as a cache keeps it: the settled head, no boot document.
    let mut open = body_open_js(shell, js, &head, scroll, late, false, Sheet::Whole);
    preload_image(&mut open, shell, ahead.hero_image.as_ref());
    preload_views(&mut open, shell, js, &ahead.shown_views);
    match &boot {
        Some(boot) => {
            let mut more = boot.open(shell, js, &ahead, late);
            preload_image(&mut more, shell, ahead.hero_image.as_ref());
            preload_views(&mut more, shell, js, &ahead.shown_views);
            hand(more.as_bytes());
        }
        None => hand(open.as_bytes()),
    }
    let rewrite = runtime_style_of(js);
    let written = {
        let mut sink = |chunk: &str| hand(chunk.as_bytes());
        project_tree(
            &tree,
            runner,
            Writing {
                location,
                origin: site.origin,
                js_target: true,
                style: Some(&rewrite),
                sink: Some(&mut sink),
                prioritize_image: true,
                tables,
                anchors: None,
            },
        )
    };
    let (document, rest) = match written {
        Ok(done) => done,
        Err(e) => {
            retire(page, data);
            return Err(e.to_string());
        }
    };
    hand(rest.as_bytes());
    let checkpoint = page.checkpoint.clone();
    let digest = digest(&encoded(plan), location, &checkpoint, &document.root);
    let seed = page.runner.said_seed();
    let close = body_close_js(
        shell,
        js,
        &document.held,
        &digest,
        activate,
        &wake,
        (&state.location, &checkpoint),
        seed,
        checkpoints,
    );
    let to = boot.as_ref().map(|boot| boot.to(&document.controls));
    hand(close_after_boot(close.clone(), to).as_bytes());
    let (settled, drew) = (page.settled, crate::ambient_tainted(&mut page.runner));
    let failed = std::mem::take(&mut page.failed);
    retire(page, data);
    if over {
        return Err(format!("the page is {sent} bytes"));
    }
    let body = open + &document.root + &close;
    Ok(Some(Streamed {
        rendered: Rendered {
            document,
            head,
            checkpoint,
            seed,
            digest,
            state,
            settled,
            activate,
            wake,
            runtime_form: true,
            chooses_scheme: exact_runner::uses::chooses_scheme(plan),
            persisted_state: crate::persisted_state(plan),
            drew,
            failed,
            settle_ms,
            project_ms: project_start.elapsed().as_secs_f64() * 1000.0,
        },
        body,
        boot,
    }))
}

/// A boot document sent ahead of its settled page: its length, and what of
/// the head's fields the settled page need not repeat.
pub(crate) struct Boot {
    pub sent: usize,
    keyframes: String,
    scroll: bool,
    /// [`Document::controls`] of the boot document.
    controls: Vec<exact_kernel::ViewId>,
}

impl Boot {
    /// The boot head stays in place; only new keyframes and scroll policy follow it.
    pub(crate) fn open(&self, shell: &str, js: &Js, document: &Document, late: bool) -> String {
        let mut more = String::from(SHELL_HIDDEN);
        if document.keyframes != self.keyframes && !document.keyframes.is_empty() {
            more.push_str(&format!("<style>{}</style>", document.keyframes));
        }
        more.push_str(&body_open_js(
            shell,
            js,
            "",
            document.scroll_document && !self.scroll,
            late,
            false,
            Sheet::Sent,
        ));
        more
    }

    /// Each boot control's place among the settled page's `controls`, `-`
    /// where its view is gone: the swap's `data-to`. A view is one instance
    /// of the runner's tree, so the same view is the same logical control.
    pub(crate) fn to(&self, settled: &[exact_kernel::ViewId]) -> String {
        let at: std::collections::HashMap<_, _> =
            settled.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let places: Vec<String> = self
            .controls
            .iter()
            .map(|id| at.get(id).map_or_else(|| "-".into(), |i| i.to_string()))
            .collect();
        places.join(" ")
    }
}

/// `to`: [`Boot::to`], when a boot document went first.
pub(crate) fn close_after_boot(mut close: String, to: Option<String>) -> String {
    if let Some(to) = to {
        // Before the checkpoint lets the runtime adopt the settled root.
        close.insert_str(
            "</div>".len(),
            &format!("<script data-to=\"{to}\">{}</script>", boot_swap_js()),
        );
    }
    close
}

/// What hides a boot document once the settled page arrives, JavaScript or
/// none.
const SHELL_HIDDEN: &str = "<style>#exact-root[data-boot]{display:none}</style>";

/// The inline script that removes a boot document before the runtime adopts
/// the settled page: each press or edit the capture script queued on a boot
/// control moves to the same control in the settled page (an edit with the
/// control's value), and so does the focus, with its queued arrival, which
/// keeps its place and the element it came from. A focus on the body moves
/// only where [`SHELL_HIDDEN`] took it from that boot control (held in
/// `exact.h` by the capture script, released on swap) and no newer focus
/// transition has superseded it; focus lost earlier when a control became
/// disabled, hidden or inert is not restored. An arrival the capture script
/// marked `auto`, the browser's autofocus of the boot document, keeps the
/// mark, so the runtime makes the settled page's autofocus instead
/// (`host/web-js/page-checkpoint.js`). The script's own move of the focus is
/// not the reader's, and no listener hears it (the capture script's `quiet`);
/// the queue is the settled page's before the boot root goes, so an act a
/// listener makes as it goes is kept. Its `data-to` ([`Boot::to`]) names,
/// for the n-th `[data-exact-on]` element of the boot root, the place of the
/// same view among the settled root's; one whose view is gone, or which
/// hears other events now, takes its queued events with it. An element
/// inside a control is the one at the same place inside it. The server's
/// CSP admits the script by hash.
pub fn boot_swap_js() -> &'static str {
    concat!(
        "(()=>{let d=document,b=d.querySelector(\"#exact-root[data-boot]\"),",
        "s=d.querySelector(\"#exact-root:not([data-boot])\"),",
        "C=r=>[...r.querySelectorAll(\"[data-exact-on]\")],B=C(b),S=C(s),",
        "T=(d.currentScript?.dataset.to??\"\").split(\" \"),",
        "m=e=>{let c=e?.closest?.(\"[data-exact-on]\"),t=S[T[B.indexOf(c)]],p=[];",
        "if(!t||t.dataset.exactOn!=c.dataset.exactOn)return null;",
        "for(;e!=c;e=e.parentElement)p.unshift([...e.parentNode.children].indexOf(e));",
        "for(let n of p)t=t?.children[n];return t},",
        "x=self.exact??{},q=x.q??[],h=x.h,a=d.activeElement==d.body?h instanceof Node&&b.contains(h)&&q.some(i=>i.type==\"focus\"&&i.target==h)?h:null:d.activeElement,f=m(a),k=[];",
        "x.h=null;",
        "for(let i of q){if(!b.contains(i.target)){k.push(i);continue}let t=m(i.target);",
        "if(t&&(i.type!=\"focus\"||i.target==a)){if(i.type==\"focus\")b.contains(i.related)&&(i.related=m(i.related));",
        "else if(i.type!=\"click\"){t.value=i.target.value;t.checked=i.target.checked}i.target=t;k.push(i)}}",
        "q.splice(0,q.length,...k);x.quiet=1;try{b.remove();f?.focus()}finally{x.quiet=0}})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::body_js;
    use exact_plan::Value;
    use exact_runner::{Answer, DataError, Outcome, Request, Response, Store};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    /// The host work these tests hand out (LLP 1047.001 D12).
    struct TestWork;
    impl exact_runner::HostWork for TestWork {}

    const SHELL: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Cards</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="modulepreload" href="./app.js">
<style>p{margin:0}</style>
<div id="exact-root"></div>
<script type="module" data-entry src="./app.js"></script>
"#;
    const SOURCE: &str = r#"
routes nav
  home "/" render=cached paint=boot
  notfound render=build
component Cards
  resource cards = cards() as shape string[]
  view
    column
      head title="Cards"
      if cards.length == 0
        text "Loading cards"
      for card in cards key=card
        text card font-size="1.5vw"
"#;

    /// Holds its answer until the receiver hears, and counts the requests it runs.
    struct Cards(Arc<Mutex<Option<mpsc::Receiver<()>>>>, Arc<AtomicUsize>);

    impl Cards {
        fn held(hold: &Arc<Mutex<Option<mpsc::Receiver<()>>>>) -> Cards {
            Cards(hold.clone(), Default::default())
        }

        fn ready() -> Cards {
            Cards(Default::default(), Default::default())
        }
    }

    impl DataSource for Cards {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }

        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(Request::continuation::<TestWork>(1)))
        }

        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            self.1.fetch_add(1, Ordering::SeqCst);
            let hold = self.0.lock().unwrap().take();
            Some(Box::new(move || {
                if let Some(hold) = hold {
                    hold.recv_timeout(Duration::from_secs(30))
                        .expect("the boot document was not sent");
                }
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body: vec![],
                })
            }))
        }

        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::list(vec![
                Value::str("first"),
                Value::str("second"),
            ])))
        }
    }

    #[test]
    fn a_boot_document_is_replaced_when_the_settled_page_needs_a_kernel() {
        let plan = exact_runner::Program::new(contract::compile(SOURCE).unwrap());
        let (release, hold) = mpsc::channel();
        let hold = Arc::new(Mutex::new(Some(hold)));
        let mut release = Some(release);
        let mut sent = String::new();
        let streamed = render_js(
            &plan,
            &|| Cards::held(&hold),
            Default::default(),
            "/",
            &Site::default(),
            Duration::from_secs(30),
            &Default::default(),
            SHELL,
            &Js::of(SHELL).unwrap(),
            |_| false,
            usize::MAX,
            None,
            None,
            &mut |bytes| {
                sent.push_str(std::str::from_utf8(bytes).unwrap());
                if sent.contains("Loading cards</div></div></div>") {
                    if let Some(release) = release.take() {
                        assert!(sent.contains("data-boot=\"\""));
                        assert!(!sent.contains(">first<"));
                        release.send(()).unwrap();
                    }
                }
            },
        )
        .unwrap()
        .expect("a streamed page");
        let cached = streamed.body;
        assert!(release.is_none(), "the boot document released the answer");
        // The kernel's views are not the boot document's: its swap moves nothing.
        let swap = format!("</div><script data-to=\"\">{}</script>", boot_swap_js());
        let mut rest = sent.as_str();
        for part in [
            "<title>Cards</title>",
            "<div id=\"exact-root\" data-boot=\"\">",
            ">Loading cards<",
            SHELL_HIDDEN,
            "<div id=\"exact-root\">",
            ">first<",
            ">second<",
            &swap,
            "application/vnd.exact.checkpoint",
        ] {
            rest = rest
                .split_once(part)
                .unwrap_or_else(|| panic!("missing {part}: {sent}"))
                .1;
        }
        assert_eq!(sent.matches("<title>").count(), 1);
        assert_eq!(sent.matches("<meta name=\"viewport\"").count(), 1);
        assert!(!cached.contains("data-boot"));
        assert!(!cached.contains(boot_swap_js()));
        assert!(!cached.contains("Loading cards"));
        assert!(cached.contains(">first<") && cached.contains(">second<"));
    }

    /// A tree the fold does not cover (a `rem` length) is written by a kernel from the settled page's checkpoint: the
    /// page a kernel render serves, with each source asked once.
    #[test]
    fn a_page_the_fold_does_not_cover_asks_each_source_once() {
        use crate::compare::{without_clock, without_digest};
        let plan = contract::compile(SOURCE).unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let data = || Cards(Default::default(), asked.clone());
        let asks = || asked.swap(0, Ordering::SeqCst);
        let js = Js::of(SHELL).unwrap();
        let served =
            |page: &Rendered| without_digest(&body_js(SHELL, &js, page, false, false, None));
        let render = |projection| {
            crate::render_with_at(
                &plan,
                &data,
                Default::default(),
                "/",
                &Site::default(),
                Duration::from_secs(30),
                Ids::Any,
                projection,
                0.0,
                &Default::default(),
            )
            .unwrap()
        };
        let kernel = render(Projection::Kernel);
        assert!(kernel.document.root.contains(">second<"));
        assert_eq!(asks(), 1);
        let auto = render(Projection::Auto);
        assert_eq!(asks(), 1);
        assert_eq!(served(&auto), served(&kernel));
        let streamed = render_js(
            &exact_runner::Program::new(plan.clone()),
            &data,
            Default::default(),
            "/",
            &Site::default(),
            Duration::from_secs(30),
            &Default::default(),
            SHELL,
            &js,
            |_| false,
            usize::MAX,
            None,
            None,
            &mut |_| {},
        )
        .unwrap()
        .expect("a streamed page");
        assert_eq!(asks(), 1);
        assert_eq!(
            without_clock(&without_digest(&streamed.body)),
            without_clock(&served(&kernel))
        );
    }

    /// A boot control's queued events go to its own view in the settled
    /// page, or nowhere: a loading branch's button the answer replaced is not
    /// the button now at its place.
    #[test]
    fn a_boot_control_moves_only_to_its_own_view() {
        let source = r#"
routes nav
  home "/" render=cached paint=boot
  notfound render=build
component Cards
  state n = 0
  resource cards = cards() as shape string[]
  action bump
    n = n + 1
  view
    column
      if cards.length == 0
        button "Cancel" press=bump
      if cards.length > 0
        button "Delete" press=bump
      button "Keep" press=bump
      for group in [1e21, 1e21] key=group
        column
          input value="Draft"
          link href="/home"
            text "Home"
          for card in cards key=card
            button card press=bump
"#;
        let plan = exact_runner::Program::new(contract::compile(source).unwrap());
        let (release, hold) = mpsc::channel();
        let hold = Arc::new(Mutex::new(Some(hold)));
        let mut release = Some(release);
        let mut sent = String::new();
        let streamed = render_js(
            &plan,
            &|| Cards::held(&hold),
            Default::default(),
            "/",
            &Site::default(),
            Duration::from_secs(30),
            &Default::default(),
            SHELL,
            &Js::of(SHELL).unwrap(),
            |_| false,
            usize::MAX,
            None,
            None,
            &mut |bytes| {
                sent.push_str(std::str::from_utf8(bytes).unwrap());
                if sent.contains("data-boot=\"\">") {
                    if let Some(release) = release.take() {
                        release.send(()).unwrap();
                    }
                }
            },
        )
        .unwrap()
        .expect("a streamed page");
        let boot = sent.split_once(SHELL_HIDDEN).expect("a boot document").0;
        assert!(
            boot.contains(">Cancel<") && !boot.contains(">Delete<"),
            "{boot}"
        );
        // Cancel's view is gone; Keep is the settled page's second control.
        let swap = format!("<script data-to=\"- 1\">{}</script>", boot_swap_js());
        assert!(sent.contains(&swap), "{sent}");
        let paths: Vec<_> = streamed
            .rendered
            .document
            .root
            .split(" data-exact-replay=\"")
            .skip(1)
            .map(|attr| attr.split_once('"').unwrap().0.split_once(' ').unwrap().1)
            .collect();
        assert_eq!(
            paths,
            [
                "n:1e+21",
                "n:1e+21",
                "n:1e+21 s1:first",
                "n:1e+21 s1:second",
                "d1:n:1e+21",
                "d1:n:1e+21",
                "d1:n:1e+21 s1:first",
                "d1:n:1e+21 s1:second",
            ]
        );
        let result = crate::compare::location(
            &plan,
            &Cards::ready,
            Default::default(),
            "/",
            false,
            &Site::default(),
            Duration::from_secs(30),
            Some(SHELL),
            &Default::default(),
            None,
        );
        assert!(result.contains("\"same\":true"), "{result}");
    }

    /// A streamed page's head preloads the module of each shown `defer="shown"` body,
    /// matching a kernel-rendered page (`body_js`).
    #[test]
    fn a_streamed_page_preloads_its_shown_deferred_bodies_with_its_head() {
        let plan = contract::compile(
            r#"
component Box
  view
    column
      column defer="shown" testId="grid"
        text "Tile"
"#,
        )
        .unwrap();
        let data = Cards::ready;
        let kernel = crate::render_with(
            &plan,
            &data,
            Default::default(),
            "/",
            &Site::default(),
            Duration::from_secs(30),
            crate::Ids::Any,
            crate::Projection::Kernel,
        )
        .unwrap();
        let [view] = kernel.document.shown_views[..] else {
            panic!("{:?}", kernel.document.shown_views);
        };
        let js = Js::of(SHELL)
            .unwrap()
            .with_views(&format!(r#"{{"{view}":"view-e{view}-abc.js"}}"#))
            .unwrap();
        let preload = format!(
            "<link rel=\"modulepreload\" href=\"./view-e{view}-abc.js\" fetchpriority=\"low\">{}",
            crate::page::root_open(SHELL)
        );
        let mut sent = Vec::new();
        render_js(
            &exact_runner::Program::from(&plan),
            &data,
            Default::default(),
            "/",
            &Site::default(),
            Duration::from_secs(30),
            &Default::default(),
            SHELL,
            &js,
            |_| false,
            usize::MAX,
            None,
            None,
            &mut |bytes| sent.push(String::from_utf8(bytes.to_vec()).unwrap()),
        )
        .unwrap()
        .expect("a streamed page");
        assert!(sent[0].ends_with(&preload), "{}", sent[0]);
        let kernel = crate::page::body_js(SHELL, &js, &kernel, false, false, None);
        assert_eq!(kernel.matches(&preload).count(), 1, "{kernel}");
    }

    #[test]
    fn compare_accepts_an_asynchronous_boot_page() {
        let plan = contract::compile(&SOURCE.replace(" font-size=\"1.5vw\"", "")).unwrap();
        let result = crate::compare::location(
            &plan,
            &Cards::ready,
            Default::default(),
            "/",
            false,
            &Site::default(),
            Duration::from_secs(30),
            Some(SHELL),
            &Default::default(),
            None,
        );
        assert!(result.contains("\"same\":true"), "{result}");
    }
}
