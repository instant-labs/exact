use super::*;

pub(super) fn read_request(stream: &mut TcpStream, within: Duration) -> Result<Request, ()> {
    let until = Instant::now() + within;
    let mut bytes = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(());
        }
        let _ = stream.set_read_timeout(Some(left));
        let n = stream.read(&mut chunk).map_err(|_| ())?;
        if n == 0 || bytes.len() + n > 128 << 10 {
            return Err(());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    // Bytes past the head are a second request sent before this one's
    // answer (pipelining): answered by closing, as before keep-alive.
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").ok_or(())? + 4;
    let pipelined = bytes.len() > end;
    let text = String::from_utf8(bytes).map_err(|_| ())?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().ok_or(())?.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(());
    };
    if !version.starts_with("HTTP/1.")
        || !target.starts_with('/')
        || target.chars().any(char::is_control)
    {
        return Err(());
    }
    let headers: Vec<_> = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .collect();
    let faults = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("x-exact-faults"));
    // A 64 KiB table expands in base64; ordinary request fields retain their 16 KiB bound.
    if end.saturating_sub(faults.map_or(0, |(name, value)| name.len() + value.len() + 3)) > 16 << 10
    {
        return Err(());
    }
    let faults = faults.map(|(_, value)| value.trim().to_string());
    let if_none_match = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("if-none-match"))
        .map(|(_, value)| value.trim().to_string());
    let revalidate = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("cache-control")
            && value.split(',').any(|part| {
                matches!(
                    part.trim().to_ascii_lowercase().as_str(),
                    "no-cache" | "no-store" | "max-age=0"
                )
            })
    });
    let no_store = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("cache-control")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("no-store"))
    });
    let accepts = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("accept-encoding"))
        .map_or_else(Accepts::default, |(_, value)| Accepts::parse(value));
    let cdn = headers
        .iter()
        .any(|(name, _)| name.trim().eq_ignore_ascii_case("cdn-loop"));
    // A structured field's byte sequence: `:<base64>:`.
    let dictionary = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("available-dictionary"))
        .and_then(|(_, value)| value.trim().strip_prefix(':')?.strip_suffix(':'))
        .map(str::to_string);
    let navigate = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("sec-fetch-dest")
            && value.trim().eq_ignore_ascii_case("document")
    });
    let close = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("connection")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("close"))
    });
    let keep = version == "HTTP/1.1" && !close && !pipelined && matches!(method, "GET" | "HEAD");
    let seed = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-seed"))
        .and_then(|(_, value)| value.trim().parse::<u32>().ok());
    let page = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-page-url"))
        .and_then(|(_, value)| crate::page_url::named(value));
    let bake = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-bake"))
        .map(|(_, value)| value.trim())
        .filter(|key| !key.is_empty())
        .map(str::to_string);
    let draw = headers
        .iter()
        .find(|(name, _)| {
            name.trim()
                .eq_ignore_ascii_case(crate::own_server::DRAW_HEADER)
        })
        .map(|(_, value)| value.trim())
        .filter(|token| !token.is_empty() && !token.chars().any(char::is_control))
        .map(str::to_string);
    Ok(Request {
        faults,
        keep,
        seed,
        page,
        bake,
        hints: crate::viewport::Hints::parse(&headers),
        method: method.to_string(),
        target: target.to_string(),
        if_none_match,
        revalidate,
        no_store: no_store || seed.is_some() || draw.is_some(),
        draw,
        accepts,
        cdn,
        dictionary,
        navigate: navigate && version == "HTTP/1.1",
    })
}

/// Strip `base` from an incoming request target, returning an app-relative
/// path and query beginning with `/`, or `None` when outside the mount.
pub(super) fn strip_base<'a>(target: &'a str, base: &str) -> Option<&'a str> {
    if base == "/" {
        return Some(target);
    }
    target.starts_with(base).then(|| &target[base.len() - 1..])
}

/// Prefix an app-relative location with `base` (`/` leaves it unchanged).
pub(super) fn with_base(location: &str, base: &str) -> String {
    if base == "/" {
        location.to_owned()
    } else {
        format!("{}{location}", base.trim_end_matches('/'))
    }
}

pub(super) fn as_dictionary(response: &mut Response, request: &Request, base: &str) {
    if !request.cdn {
        response.headers.push((
            "Use-As-Dictionary",
            format!("match=\"{base}*\", match-dest=(\"document\")"),
        ));
    }
}

/// A kept page as `finish` sends it, or as its best variant once that is
/// made, whose 304 is decided here: `finish` leaves a response with its
/// `Vary` as it is.
pub(super) fn plain(
    mut response: Response,
    best: Option<&encode::Best>,
    request: &Request,
    base: &str,
) -> Response {
    if let Some(tag) = held_tag(&response, request) {
        return not_modified(response, tag);
    }
    as_dictionary(&mut response, request, base);
    if let Some((encoding, body)) = best.and_then(|best| best.pick(request.accepts)) {
        response.headers.push(("Vary", "Accept-Encoding".into()));
        encoded(&mut response, encoding.name(), body.to_vec());
    }
    response
}

/// Of a kept page's encodings' tags, the one the request holds. They all
/// decode to the same bytes, so a client holding any has the page: a
/// browser back with a dictionary still gets its 304.
pub(super) fn held_tag(response: &Response, request: &Request) -> Option<String> {
    let (_, tag) = response.headers.iter().find(|(name, _)| *name == "ETag")?;
    let tag = tag.trim_end_matches('"');
    ["", "-br", "-gzip", "-dcb"]
        .into_iter()
        .map(|coding| format!("{tag}{coding}\""))
        .find(|held| encode::none_match(request.if_none_match.as_deref(), held))
}

/// A 304 for a kept page the client holds as `tag`, which it keeps.
pub(super) fn not_modified(mut response: Response, tag: String) -> Response {
    let vary = if tag.ends_with("-dcb\"") {
        "Accept-Encoding, Available-Dictionary"
    } else {
        "Accept-Encoding"
    };
    for (name, value) in &mut response.headers {
        if *name == "ETag" {
            value.clone_from(&tag);
        }
    }
    response.headers.push(("Vary", vary.into()));
    response.status = 304;
    response
}

/// Whether the request's `If-None-Match` is the page's own ETag, as a client
/// that took it uncompressed holds it.
pub(super) fn identity(response: &Response, request: &Request) -> bool {
    response
        .headers
        .iter()
        .any(|(name, value)| *name == "ETag" && request.if_none_match.as_ref() == Some(value))
}

/// A kept page as `dcb` against the dictionary its request named, with its
/// own ETag and a `Vary` that names the dictionary.
pub(super) fn dictionary_compressed(
    mut response: Response,
    body: Vec<u8>,
    request: &Request,
    base: &str,
) -> Response {
    if let Some(tag) = held_tag(&response, request) {
        return not_modified(response, tag);
    }
    response
        .headers
        .push(("Vary", "Accept-Encoding, Available-Dictionary".into()));
    encoded(&mut response, "dcb", body);
    as_dictionary(&mut response, request, base);
    response
}

/// `response`, a kept page whose hash is `page`, against `dictionary`, which
/// the request named: compressed now, as a page is as it is sent, and kept
/// beside the page's other variants, inside the cache's budget.
pub(super) fn pair(
    response: Response,
    page: &str,
    dictionary: &[u8],
    request: &Request,
    shared: &Shared,
) -> Response {
    use sha2::{Digest, Sha256};
    let made = encode::against(
        &response.body,
        dictionary,
        &Sha256::digest(dictionary).into(),
    );
    {
        let mut pages = shared.pages.lock().unwrap();
        let named = request.dictionary.clone().unwrap_or_default();
        if let Some(kept) = pages
            .iter_mut()
            .find(|kept| kept.target == request.target && kept.hash == page)
        {
            kept.pairs.insert(named, made.clone());
        }
        while over(&pages, 0) {
            pages.pop_front();
        }
    }
    match made {
        Some(body) => dictionary_compressed(response, body, request, &shared.base),
        None => plain(response, None, request, &shared.base),
    }
}

/// Large assets bypass compression and memory caches. Hash in a fixed buffer
/// for a content validator, rewind, then copy to the socket in a fixed buffer.
/// As with every response, slow clients occupy one bounded worker until timeout.
pub(super) fn stream_file(path: &Path, kind: &str, request: &Request) -> Option<Response> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let capacity = remaining.min(buffer.len() as u64) as usize;
        let count = file.read(&mut buffer[..capacity]).ok()?;
        if count == 0 {
            return None;
        }
        hash.update(&buffer[..count]);
        remaining -= count as u64;
    }
    file.rewind().ok()?;
    let etag = format!("\"{:x}\"", hash.finalize());
    let fresh = encode::none_match(request.if_none_match.as_deref(), &etag);
    Some(Response {
        status: if fresh { 304 } else { 200 },
        headers: vec![
            ("Content-Type", kind.into()),
            ("Cache-Control", "no-cache".into()),
            ("ETag", etag),
        ],
        body: Vec::new(),
        file: Some((Arc::new(file), size)),
        streamed: false,
        csp: None,
    })
}

/// Whether a query asks for agent mode: its first `agent`, as
/// `URLSearchParams.get` reads it, is empty or `1` (LLP 1069.007 D2).
pub(super) fn asks_agent(query: &str) -> bool {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "agent")
        .is_some_and(|(_, value)| value.is_empty() || value == "1")
}

/// `render`, booting under the page launch's `seed` when its server drew one ([`Request::seed`]), else under the
/// render's default launch (seed 0).
pub(super) fn seeded<T>(seed: Option<u32>, render: impl FnOnce() -> T) -> T {
    match seed {
        Some(seed) => exact_runner::time::launching_with(
            exact_runner::time::Launch {
                place: Some(exact_runner::time::Place {
                    seed: f64::from(seed),
                    ..Default::default()
                }),
                ..exact_runner::time::Launch::NONE
            },
            render,
        ),
        None => render(),
    }
}
