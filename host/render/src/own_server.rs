//! A render's fetch of the app's own server: a data module's plain GET at the
//! page's origin under `net.fetch self` (its relative fetch resolved against
//! the page, as the browser's admission.js admits it), forwarded to the
//! server that started this host at a loopback origin (`--own-server`), as
//! the browser's page sends it to the site that served it. No cookie goes
//! along, no redirect is followed and no other origin is taken; anything
//! else goes to the executor's core, which admits only what a named line
//! does.
use exact_runner::{Outcome, Request, Response};
use std::borrow::Cow;
use std::sync::OnceLock;
use std::time::Duration;
use ureq::http::{HeaderName, HeaderValue};

/// The loopback header an embedder sets on a render request to identify one draw to its own server
/// (`--own-server`). Forwarded on own-server fetches for that render alone, never on external
/// requests, and never accepted from a data module's own `fetch` headers.
pub(crate) const DRAW_HEADER: &str = "exact-draw";

#[cfg(test)]
thread_local! {
    static TEST_OWN_SERVER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Scopes a loopback own-server address on this thread for tests without competing for the
/// process-wide `OnceLock`.
#[cfg(test)]
pub(crate) fn with_test_own_server<T>(address: &str, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Option<String>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(outer) = self.0.take() {
                TEST_OWN_SERVER.with(|slot| *slot.borrow_mut() = outer);
            }
        }
    }
    let _restore = Restore(Some(
        TEST_OWN_SERVER.with(|slot| slot.replace(Some(address.to_owned()))),
    ));
    f()
}

/// The own server's `host:port`, set once before the first render.
static OWN_SERVER: OnceLock<String> = OnceLock::new();

/// How long a forwarded GET may take, connecting and answering; a render's
/// own deadline still bounds the page.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The address an own-server `origin` names: an `http://` origin on loopback
/// (any of `127.0.0.0/8`, `[::1]` or `localhost`) with a port and no path.
fn own_server_address(origin: &str) -> Result<String, String> {
    let url = url::Url::parse(origin).map_err(|e| format!("{origin}: {e}"))?;
    let loopback = match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name == "localhost",
        None => false,
    };
    let bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    if url.scheme() != "http"
        || !loopback
        || url.port().is_none()
        || !bare
        || !url.username().is_empty()
    {
        return Err(format!(
            "{origin}: the own server is an http:// origin on loopback with a port and no path"
        ));
    }
    Ok(format!(
        "{}:{}",
        url.host_str().unwrap_or_default(),
        url.port().unwrap_or_default()
    ))
}

/// Forward the app's own-server GETs to `origin` ([`own_server_address`]).
/// Set once; an error says why `origin` is not one, or that it was set.
pub fn serve_own_server(origin: &str) -> Result<(), String> {
    let address = own_server_address(origin)?;
    OWN_SERVER
        .set(address)
        .map_err(|_| "the own server is set once".to_string())
}

/// The own server's address, when one is set: borrowed from the process-wide one, so a request that reaches the
/// executor's match allocates nothing for it; only a test's thread-scoped address is owned.
pub(crate) fn address() -> Option<Cow<'static, str>> {
    #[cfg(test)]
    if let Some(address) = TEST_OWN_SERVER.with(|slot| slot.borrow().clone()) {
        return Some(Cow::Owned(address));
    }
    OWN_SERVER
        .get()
        .map(|address| Cow::Borrowed(address.as_str()))
}

/// The grant line for the page's own origin. The grant set admits nothing
/// under it on a native host, which serves no page (exact_grants
/// `Grant::FetchSelf`); a render answers it here.
const OWN_ORIGIN: &str = "net.fetch self";

/// Whether a render's `grants` hold `net.fetch self`, under which its plain
/// GETs at the page's origin go to the own server.
pub(crate) fn own_origin(grants: &str) -> bool {
    grants.lines().any(|line| line.trim() == OWN_ORIGIN)
}

/// The path and query of a plain GET (no body, stream or file) at `origin`,
/// the page's: an absolute URL, as the data module's prelude resolves every
/// relative one against the page, whose scheme, host and port are the page's,
/// with no credentials. Anything else, a string no URL parser reads among
/// them, is no request to the page's own server. The executor asks only for a
/// render whose grants hold `net.fetch self`.
pub(crate) fn own_path(request: &Request, origin: &str) -> Option<String> {
    let url = url::Url::parse(&request.url).ok()?;
    let own = url.origin().ascii_serialization() == origin
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none();
    (crate::executor::plain_get(request) && own)
        .then(|| url[url::Position::BeforePath..url::Position::AfterQuery].to_owned())
}

/// The client that forwards: HTTP/1.1 on pooled loopback connections, with
/// no proxy, redirect or header of its own, and every status an answer.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .user_agent("")
            .accept("")
            .accept_encoding("identity")
            .build()
            .into()
    })
}

/// GET `path` from the server at `address` over HTTP/1.1, with the
/// request's headers but its cookie (and the hop's own), plus the render's
/// `Exact-Draw` context header when set, and its whole answer up to `limit`
/// bytes, the request's ceiling, past which it is refused; a failure to
/// reach it or read it is a 502, as a proxy answers.
pub(crate) fn forward(
    address: &str,
    path: &str,
    headers: &[(String, String)],
    limit: usize,
    draw: Option<&str>,
) -> Outcome {
    let mut request = agent().get(format!("http://{address}{path}"));
    for (name, value) in headers {
        let hop = matches!(
            name.to_ascii_lowercase().as_str(),
            "cookie" | "host" | "connection" | "accept-encoding" | "content-length" | DRAW_HEADER
        );
        if let (false, Ok(name), Ok(value)) = (
            hop,
            HeaderName::try_from(name),
            HeaderValue::try_from(value),
        ) {
            request = request.header(name, value);
        }
    }
    if let Some(value) = draw.and_then(|token| HeaderValue::try_from(token).ok()) {
        request = request.header(DRAW_HEADER, value);
    }
    let answer = request.call().and_then(|mut answer| {
        // A byte past the ceiling tells an answer over it from one at it.
        let body = answer
            .body_mut()
            .with_config()
            .limit(limit as u64 + 1)
            .read_to_vec()?;
        Ok((answer, body))
    });
    match answer {
        Ok((answer, body)) => Outcome::Response(Response {
            status: answer.status().as_u16(),
            headers: answer
                .headers()
                .iter()
                .filter(|(name, _)| {
                    !matches!(
                        name.as_str(),
                        "connection" | "transfer-encoding" | "set-cookie" | "keep-alive"
                    )
                })
                .map(|(name, value)| {
                    (
                        name.to_string(),
                        String::from_utf8_lossy(value.as_bytes()).into_owned(),
                    )
                })
                .collect(),
            body,
        }),
        Err(ureq::Error::BodyExceedsLimit(_)) => crate::executor::over_limit(),
        Err(e) => Outcome::Response(Response {
            status: 502,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: format!("own server {address}: {e}").into_bytes(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{forward, own_origin, own_path, serve_own_server};
    use crate::executor::answered;
    use exact_runner::{FailureKind, Outcome, Request};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    /// More than any answer here holds.
    const LIMIT: usize = 1 << 20;

    /// A request's head as `stream` sends it, or nothing once it closes.
    fn head(stream: &mut TcpStream) -> String {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
            head.push(byte[0]);
        }
        String::from_utf8_lossy(&head).into_owned()
    }

    /// A loopback server that answers each request with the next of
    /// `answers`, on one connection while the client keeps it, and hands back
    /// what it was sent.
    fn stand_in(
        answers: &'static [&'static str],
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let served = std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            let mut sent = Vec::new();
            for answer in answers {
                let mut request = head(&mut stream);
                if request.is_empty() {
                    stream = listener.accept().unwrap().0;
                    request = head(&mut stream);
                }
                sent.push(request);
                stream.write_all(answer.as_bytes()).unwrap();
            }
            sent
        });
        (address, served)
    }

    #[test]
    fn a_get_goes_to_the_own_server_without_its_cookie() {
        let (address, served) = stand_in(&["HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\nset-cookie: s=1\r\n\r\n{\"lists\":1}trailing"]);
        let response = answered(forward(
            &address,
            "/api/lists?page=2",
            &[
                ("accept".into(), "application/json".into()),
                ("Cookie".into(), "session=secret".into()),
            ],
            LIMIT,
            None,
        ));
        let sent = served.join().unwrap().remove(0);
        assert!(
            sent.starts_with("GET /api/lists?page=2 HTTP/1.1\r\n"),
            "{sent}"
        );
        assert!(sent.contains("accept: application/json"));
        assert!(!sent.to_ascii_lowercase().contains("cookie"), "{sent}");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"{\"lists\":1}");
        assert!(response.headers.iter().all(|(n, _)| n != "set-cookie"));
    }

    #[test]
    fn a_draw_token_is_forwarded_to_the_own_server_and_never_spoofed_by_js() {
        let (address, served) = stand_in(&[
            "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}",
        ]);
        let r1 = answered(forward(
            &address,
            "/api/directory/profile/view?domain=google.com&locale=en",
            &[("Exact-Draw".into(), "spoofed".into())],
            LIMIT,
            Some("draw-123"),
        ));
        let r2 = answered(forward(
            &address,
            "/api/directory/profile/view?domain=google.com&locale=en",
            &[("Exact-Draw".into(), "spoofed".into())],
            LIMIT,
            None,
        ));
        let sent = served.join().unwrap();
        assert_eq!(r1.status, 503);
        assert_eq!(r2.status, 200);
        assert!(
            sent[0]
                .to_ascii_lowercase()
                .contains("exact-draw: draw-123\r\n"),
            "{}",
            sent[0]
        );
        assert!(
            !sent[0].to_ascii_lowercase().contains("spoofed"),
            "{}",
            sent[0]
        );
        assert!(
            !sent[1].to_ascii_lowercase().contains("exact-draw"),
            "{}",
            sent[1]
        );
    }

    #[test]
    fn a_chunked_answer_is_read_whole() {
        let (address, served) = stand_in(&["HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\n\r\n5\r\n{\"lis\r\n6\r\nts\":1}\r\n0\r\n\r\n"]);
        let response = answered(forward(&address, "/api/lists", &[], LIMIT, None));
        served.join().unwrap();
        assert_eq!(
            (response.status, response.body.as_slice()),
            (200, b"{\"lists\":1}".as_slice())
        );
        assert!(response
            .headers
            .iter()
            .all(|(n, _)| n != "transfer-encoding"));
    }

    /// An answer at the request's ceiling is taken; one a byte past it is
    /// refused, as the core refuses an HTTP response over it, and its body
    /// is read no further.
    #[test]
    fn an_answer_over_the_requests_ceiling_is_refused() {
        let (address, served) = stand_in(&[
            "HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nfour",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfives\r\n0\r\n\r\n",
        ]);
        assert_eq!(
            answered(forward(&address, "/api/a", &[], 4, None)).body,
            b"four"
        );
        let over = forward(&address, "/api/b", &[], 4, None);
        served.join().unwrap();
        assert!(
            matches!(
                over,
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    ..
                }
            ),
            "{over:?}"
        );
    }

    #[test]
    fn a_cookie_the_own_server_sets_never_goes_back_to_it() {
        let (address, served) = stand_in(&[
            "HTTP/1.1 200 OK\r\nset-cookie: s=1; Path=/\r\ncontent-length: 2\r\n\r\n{}",
            "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n",
        ]);
        assert_eq!(
            answered(forward(&address, "/api/a", &[], LIMIT, None)).status,
            200
        );
        assert_eq!(
            answered(forward(&address, "/api/b", &[], LIMIT, None)).status,
            404
        );
        let sent = served.join().unwrap();
        assert!(sent[1].starts_with("GET /api/b HTTP/1.1\r\n"), "{sent:?}");
        assert!(!sent[1].to_ascii_lowercase().contains("cookie"), "{sent:?}");
    }

    #[test]
    fn an_unreachable_own_server_is_a_502() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        drop(listener);
        assert_eq!(
            answered(forward(&address, "/api/x", &[], LIMIT, None)).status,
            502
        );
    }

    #[test]
    fn a_redirect_is_an_answer() {
        let (address, served) =
            stand_in(&["HTTP/1.1 302 Found\r\nlocation: /elsewhere\r\ncontent-length: 0\r\n\r\n"]);
        let r = answered(forward(&address, "/get/acme.com", &[], LIMIT, None));
        served.join().unwrap();
        assert_eq!(r.status, 302);
        assert!(r
            .headers
            .iter()
            .any(|(n, v)| n == "location" && v == "/elsewhere"));
    }

    #[test]
    fn only_a_render_granted_its_own_origin_forwards() {
        assert!(own_origin(
            "net.fetch https://api.example.com\n  net.fetch self\n"
        ));
        assert!(!own_origin("net.fetch https://api.example.com"));
        assert!(!own_origin("net.fetch selfish.example"));
    }

    /// What the prelude hands the host for a fetch from a page at
    /// `https://site.test/a/b` (js/src/fetch-base.test.mjs), and what of it goes
    /// to the own server: a plain GET at the page's origin, by its path and query.
    #[test]
    fn only_a_plain_get_at_the_pages_origin_is_forwarded() {
        const PAGE: &str = "https://site.test";
        let own = |url: &str| own_path(&Request::get(url), PAGE);
        // A rooted path, a relative one (`data.json`), and an absolute URL at the page's origin.
        assert_eq!(
            own("https://site.test/services/rpc/x").as_deref(),
            Some("/services/rpc/x")
        );
        assert_eq!(
            own("https://site.test/a/data.json").as_deref(),
            Some("/a/data.json")
        );
        assert_eq!(
            own("https://site.test/get/acme.com?x=1#part").as_deref(),
            Some("/get/acme.com?x=1")
        );
        assert_eq!(
            own("https://SITE.test:443/api/lists").as_deref(),
            Some("/api/lists")
        );
        assert_eq!(
            own("https://site.test/assets/x.json").as_deref(),
            Some("/assets/x.json")
        );
        // Another origin, a scheme-relative URL resolved to one, another port or scheme, credentials.
        let credentials = ["https://", "user", ":", "pw", "@", "site.test/api/x"].concat();
        for url in [
            "https://elsewhere.example/api/x",
            "https://sub.site.test/api/x",
            "https://site.test:8443/api/x",
            "http://site.test/api/x",
            "https://site.test.elsewhere.example/api/x",
            credentials.as_str(),
        ] {
            assert_eq!(own(url), None, "{url}");
        }
        // A string the prelude never hands a host with a page: no URL, so no request of the page's.
        for url in [
            "/api/lists",
            "//site.test/api/x",
            "data.json",
            "",
            "https://",
        ] {
            assert_eq!(own(url), None, "{url:?}");
        }
        let mut post = Request::get("https://site.test/api/x");
        post.method = "POST".into();
        post.body = b"{}".to_vec();
        assert_eq!(own_path(&post, PAGE), None);
        // A page whose embedder named no origin is at render.invalid, which its own server answers.
        let unnamed = Request::get("http://render.invalid/services/rpc/x");
        assert_eq!(
            own_path(&unnamed, crate::page_url::NO_ORIGIN).as_deref(),
            Some("/services/rpc/x")
        );
        assert_eq!(own_path(&unnamed, PAGE), None);
    }

    #[test]
    fn the_own_server_is_a_loopback_http_origin_with_a_port() {
        // Each refusal leaves it unset, so the one origin accepted last is the only one set.
        assert!(serve_own_server("https://127.0.0.1:3100").is_err());
        assert!(serve_own_server("http://example.com:80").is_err());
        assert!(serve_own_server("http://127.0.0.1").is_err());
        assert!(serve_own_server("http://127.0.0.1:3100/api").is_err());
        assert!(serve_own_server("http://127.0.0.1:3100").is_ok());
        assert!(
            serve_own_server("http://127.0.0.1:3101").is_err(),
            "set once"
        );
    }
}

#[cfg(test)]
mod address_tests {
    use super::own_server_address;

    #[test]
    fn takes_a_loopback_origin_with_a_port_and_nothing_else() {
        let cases = [
            ("http://127.0.0.1:3000", Some("127.0.0.1:3000")),
            ("http://127.77.97.2:8811", Some("127.77.97.2:8811")),
            ("http://[::1]:8080", Some("[::1]:8080")),
            ("http://localhost:3000", Some("localhost:3000")),
            ("http://10.0.0.1:3000", None),
            ("http://example.com:3000", None),
            ("https://127.0.0.1:3000", None),
            ("http://127.0.0.1", None),
            ("http://127.0.0.1:3000/api", None),
            ("http://user@127.0.0.1:3000", None),
        ];
        for (origin, expected) in cases {
            assert_eq!(
                own_server_address(origin).ok().as_deref(),
                expected,
                "{origin}"
            );
        }
    }
}
