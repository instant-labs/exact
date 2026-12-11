//! The page a render draws, as the browser holds it: its URL, whose origin is
//! the page's own, and its document base, the shell's `<base href>` resolved
//! from there by upstream's [`crate::source::render_ctx`]. The data module's
//! relative fetch resolves against the base, as the browser's does, and the
//! executor answers a request at the page's origin itself: from the app's
//! files, and under `net.fetch self` from the server that started this host
//! ([`crate::own_server`]), never from the network. The own server is asked
//! without the reader's cookies, so no request to the page's origin waits for
//! the browser as upstream's credentialed same-origin fetch does
//! (`RenderWeb::origin` is none, and `RenderWeb::page_origin` names it).
//!
//! The page's URL is the embedder's to name: a served page's `Exact-Page-Url`
//! (the URL the site's server was asked for, as it sees its scheme and host),
//! else `--origin` and the location. With neither, the location is at
//! [`NO_ORIGIN`], a name no network resolves, so what the page asks of its own
//! origin still reaches only its files and its own server.
use exact_runner::RenderWeb;
use std::cell::RefCell;
use std::sync::Arc;
use url::Url;

/// The origin of a page whose embedder named none: RFC 6761's `.invalid`,
/// which no resolver answers.
pub(crate) const NO_ORIGIN: &str = "http://render.invalid";

/// What the embedder named of the page a render on this thread draws ([`drawing`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawing {
    /// The page's whole URL ([`named`]).
    pub(crate) url: Option<Url>,
    /// The embedder's draw token (`Exact-Draw`), which only this render's requests to the own server carry.
    pub(crate) draw: Option<String>,
}

thread_local! {
    /// What the embedder named of the page this thread draws ([`drawing`]).
    static DRAWING: RefCell<Drawing> = RefCell::new(Drawing::default());
}

/// Run `render` with the page this thread draws as its embedder named it
/// (`page`), and put the outer one back however `render` leaves.
pub(crate) fn drawing<T>(page: Drawing, render: impl FnOnce() -> T) -> T {
    struct Restore(Drawing);
    impl Drop for Restore {
        fn drop(&mut self) {
            DRAWING.with(|d| *d.borrow_mut() = std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(DRAWING.with(|d| d.replace(page)));
    render()
}

/// The embedder's draw token for the page this thread draws (`Exact-Draw`), if it sent one.
pub(crate) fn draw() -> Option<String> {
    DRAWING.with(|d| d.borrow().draw.clone())
}

/// A page URL an embedder names: an absolute `http:` or `https:` URL with a
/// host and no credentials or fragment. Anything else names no page, and the
/// render falls back to its location.
pub(crate) fn named(value: &str) -> Option<Url> {
    let url = Url::parse(value.trim()).ok()?;
    let plain = url.username().is_empty() && url.password().is_none() && url.fragment().is_none();
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|h| !h.is_empty())
        && plain)
        .then_some(url)
}

/// The render context of the page this thread draws at `location` (a path
/// and query) for a host serving `origin` (`--origin`): the page is at the
/// URL its embedder named, else at `location` on `origin`, else on
/// [`NO_ORIGIN`]; its base is the shell's `<base href>` from there, and its
/// origin's requests are the host's own (module doc).
pub(crate) fn render_ctx(
    origin: Option<&str>,
    location: &str,
    shell: Option<&str>,
) -> Arc<RenderWeb> {
    let page = DRAWING.with(|d| d.borrow().url.clone());
    let (origin, location) = match &page {
        Some(url) => (
            url.origin().ascii_serialization(),
            &url[url::Position::BeforePath..],
        ),
        None => (
            origin.and_then(named).map_or_else(
                || NO_ORIGIN.to_owned(),
                |url| url.origin().ascii_serialization(),
            ),
            location,
        ),
    };
    let base = crate::source::render_ctx(Some(&origin), location, shell);
    Arc::new(RenderWeb {
        url: base.url.clone(),
        page_origin: Some(origin),
        ..RenderWeb::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{draw, drawing, named, render_ctx, Drawing, NO_ORIGIN};

    /// The base and the origin of the page drawn at `location`, which its embedder named `page`, on a host serving
    /// `origin`.
    fn drawn(
        page: Option<&str>,
        origin: Option<&str>,
        location: &str,
        shell: Option<&str>,
    ) -> (String, String) {
        let page = Drawing {
            url: page.and_then(named),
            draw: None,
        };
        let ctx = drawing(page, || render_ctx(origin, location, shell));
        assert_eq!(
            ctx.origin, None,
            "no request to the page's origin waits for the browser"
        );
        (ctx.url.clone().unwrap(), ctx.page_origin.clone().unwrap())
    }

    fn page(base: &str, origin: &str) -> (String, String) {
        (base.into(), origin.into())
    }

    #[test]
    fn a_page_its_embedder_names_is_drawn_there_with_the_shells_base() {
        let shell = Some("<meta charset=\"utf-8\">\n<base href=\"/_exact/app/\">\n");
        assert_eq!(
            drawn(
                Some("https://site.test/a/b?q=1"),
                Some("https://canonical.test"),
                "/a/b?q=1",
                shell
            ),
            page("https://site.test/_exact/app/", "https://site.test")
        );
        assert_eq!(
            drawn(Some("http://127.0.0.1:3100/a/b"), None, "/a/b", None),
            page("http://127.0.0.1:3100/a/b", "http://127.0.0.1:3100")
        );
    }

    #[test]
    fn a_page_named_by_its_location_alone_is_at_the_served_origin_or_none() {
        assert_eq!(
            drawn(None, Some("https://canonical.test"), "/a/b", None),
            page("https://canonical.test/a/b", "https://canonical.test")
        );
        assert_eq!(
            drawn(None, None, "/a/b", None),
            page("http://render.invalid/a/b", NO_ORIGIN)
        );
        // A location that would name another origin (a request target `//host/x`) stays on the page's.
        assert_eq!(
            drawn(None, None, "//elsewhere.example/x", None),
            page("http://render.invalid//elsewhere.example/x", NO_ORIGIN)
        );
    }

    #[test]
    fn the_scope_ends_with_its_render() {
        let page = || {
            (
                render_ctx(None, "/", None).page_origin.clone().unwrap(),
                draw(),
            )
        };
        let named_by = |url: &str, draw: &str| Drawing {
            url: named(url),
            draw: Some(draw.into()),
        };
        let outer = || ("https://a.test".to_owned(), Some("outer".to_owned()));
        drawing(named_by("https://a.test/", "outer"), || {
            assert_eq!(page(), outer());
            drawing(Drawing::default(), || {
                assert_eq!(page(), (NO_ORIGIN.to_owned(), None))
            });
            assert_eq!(page(), outer());
            let caught = std::panic::catch_unwind(|| {
                drawing(named_by("https://b.test/", "inner"), || {
                    assert_eq!(
                        page(),
                        ("https://b.test".to_owned(), Some("inner".to_owned()))
                    );
                    panic!("a render's panic")
                })
            });
            assert!(caught.is_err());
            assert_eq!(page(), outer());
        });
        assert_eq!(page(), (NO_ORIGIN.to_owned(), None));
    }

    #[test]
    fn only_an_absolute_http_url_names_a_page() {
        for value in [
            "/a/b",
            "site.test/a",
            "ftp://site.test/a",
            "https://user:pw@site.test/a",
            "https://site.test/a#part",
            "file:///etc/passwd",
            "data:text/plain,x",
            "https://",
        ] {
            assert_eq!(named(value), None, "{value}");
        }
        assert!(named("https://site.test/a?q=1").is_some());
    }

    /// A base at another origin is the page's base, as in the browser: a relative fetch resolves there, and so is no
    /// request to the page's own origin, which alone goes to the own server.
    #[test]
    fn a_base_at_another_origin_sends_a_relative_fetch_there_and_not_to_the_own_server() {
        let own = |shell: &str| {
            let page = Drawing {
                url: named("https://site.test/a/b"),
                draw: None,
            };
            let ctx = drawing(page, || render_ctx(None, "/a/b", Some(shell)));
            let url = url::Url::parse(ctx.url.as_deref().unwrap())
                .unwrap()
                .join("/services/x")
                .unwrap();
            let request = exact_runner::Request::get(url.as_str());
            crate::own_server::own_path(&request, ctx.page_origin.as_deref().unwrap())
        };
        assert_eq!(own("<base href=\"/app/\">").as_deref(), Some("/services/x"));
        assert_eq!(own("<base href=\"https://cdn.example/x/\">"), None);
    }
}

/// A page the render host keeps, or the site's server in front of it, is kept by its location, not by the origin it
/// was drawn at, and served at any of the site's origins. That holds because nothing of the page's origin reaches the
/// page a release serves: the browser adopts a checkpoint's answers by resource and arguments, a release's checkpoint
/// names no request's URL (`Runner::record_render_request`), and the own server is asked by path and query alone
/// (`own_server::forward`). A development build's checkpoint names the URLs for the driver's faults (faults.js
/// `checkpointFaults`), so there the page's origin shows, as this test checks too.
#[cfg(test)]
mod kept_tests {
    use super::{drawing, named, Drawing};
    use exact_plan::Value;
    use exact_runner::delivery::Delivery;
    use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store};
    use exact_web::document::Site;

    /// A data module's rooted fetch, `/services/x`, resolved against the page it is told it draws, answered by the
    /// source's own work (a continuation, so no process-wide own server or assets directory is set) with what the own
    /// server would send for that path, which `own_server::forward` asks by path alone.
    #[derive(Default)]
    struct Rooted(Option<String>);
    impl DataSource for Rooted {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn render_web(&mut self, render: Option<std::sync::Arc<exact_runner::RenderWeb>>) {
            self.0 = render.and_then(|r| r.url.clone());
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let base = url::Url::parse(self.0.as_deref().expect("a page")).unwrap();
            let mut request = Request::get(base.join("/services/x").unwrap().as_str());
            request.continuation = Some(1);
            Ok(Answer::Later(request))
        }
        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            Some(Box::new(|| {
                Outcome::Response(exact_runner::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"x".to_vec(),
                })
            }))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str(match outcome {
                Outcome::Response(_) => "answered",
                _ => "failed",
            })))
        }
    }

    fn drawn_at(origin: &str, production: bool) -> crate::Rendered {
        let plan = contract::compile(
            "component App\n  resource row = row() as shape string\n  view\n    text row\n",
        )
        .unwrap();
        let delivery = Delivery {
            production,
            ..Default::default()
        };
        let page = Drawing {
            url: named(&format!("{origin}/lists")),
            draw: None,
        };
        drawing(page, || {
            crate::render_with_at(
                &plan,
                &Rooted::default,
                Default::default(),
                "/lists",
                &Site::default(),
                crate::DEADLINE,
                crate::Ids::Any,
                crate::Projection::Kernel,
                1700000000000.,
                &delivery,
            )
        })
        .unwrap()
    }

    #[test]
    fn a_release_page_drawn_at_one_origin_is_the_same_page_at_another() {
        let (a, b) = (
            drawn_at("https://a.test", true),
            drawn_at("https://b.test", true),
        );
        assert!(a.checkpoint.contains("\"answered\""), "{}", a.checkpoint);
        assert_eq!(a.checkpoint, b.checkpoint);
        assert_eq!(a.document.root, b.document.root);
        assert_eq!(a.head, b.head);
        assert!(!a.checkpoint.contains("a.test"), "{}", a.checkpoint);
        // A development page names the URL its answer came from, at the origin it was drawn at.
        let (a, b) = (
            drawn_at("https://a.test", false),
            drawn_at("https://b.test", false),
        );
        assert!(
            a.checkpoint.contains("https://a.test/services/x"),
            "{}",
            a.checkpoint
        );
        assert!(
            b.checkpoint.contains("https://b.test/services/x"),
            "{}",
            b.checkpoint
        );
    }
}
