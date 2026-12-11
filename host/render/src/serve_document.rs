use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn document<D: DataSource + 'static, F: Fn() -> D + Sync>(
    request: &Request,
    location: &str,
    policy: Option<RenderPolicy>,
    notfound: bool,
    route_can_set_status: bool,
    shared: &Shared,
    data: &F,
    early: Option<&mut TcpStream>,
) -> Response {
    let faults = match faults::launch(request, shared) {
        Ok(table) => table,
        Err(reply) => return reply,
    };
    let serve = &shared.serve;
    let started = Instant::now();
    // The reader's viewport, when the plan reads one (LLP 1048.006).
    let viewport = shared.reads.viewport(&request.hints, serve.viewport);
    let site = Site {
        name: &serve.name,
        origin: serve.origin.as_deref(),
        base: &shared.base,
    };
    let checkpoints = (faults.is_none() && deferred::kept(policy, serve.inline_checkpoints))
        .then_some(&shared.checkpoints);
    // @ref LLP 1071 D6 — the early flush (crate::stream): a browser's
    // navigation gets the page's head now; its rest follows the render.
    // Routes that bind `head status=` buffer so true 404/410/503 HTTP status
    // codes are returned rather than a committed 200 head.
    let js = shared.js && !notfound && !route_can_set_status && request.method == "GET";
    let preload = crate::page::preloads_early(&shared.plan, location);
    let mut early = early.filter(|_| js && faults.is_none());
    if let Some(out) = early.as_deref_mut().filter(|_| request.cdn && preload) {
        crate::stream::hint(out, &shared.hints);
    }
    let head = shared
        .early
        .as_ref()
        .zip(shared.composed.as_ref())
        .filter(|_| request.navigate && !request.cdn && request.if_none_match.is_none())
        .zip(early)
        .map(|((heads, at), out)| (at, heads[usize::from(!preload)].clone(), out));
    let mut flush = head.map(|(at, head, out)| {
        if preload {
            crate::stream::hint(out, &shared.hints);
        }
        // A page an embedder's `Exact-Draw` names is the reader's alone, as its
        // buffered answer says below; its head goes out before that answer.
        let cache = if policy == Some(RenderPolicy::Request) || request.draw.is_some() {
            "no-store"
        } else {
            "private, no-cache"
        };
        let early_headers = if serve.server_timing {
            format!(
                "{}Server-Timing: exact-head;dur={:.2}, exact-stream;desc=\"early\"\r\n",
                shared.page_headers,
                started.elapsed().as_secs_f64() * 1000.0
            )
        } else {
            shared.page_headers.clone()
        };
        let flush = crate::stream::Flush::open(
            out,
            &head,
            cache,
            request.accepts,
            &shared.csp,
            &early_headers,
            request.keep,
        );
        (flush, head, at)
    });
    // A flushed JavaScript page whose plan allows it is written from its
    // runner's instance tree and sent as it is written (LLP 1048.004).
    let mut streamed_body = false;
    // The page this render draws (`page_url`): the URL its embedder named, else this location at `--origin`,
    // with the embedder's `Exact-Draw` token for its requests to the own server.
    let drawn = crate::page_url::Drawing {
        url: request.page.clone(),
        draw: request.draw.clone(),
    };
    let rendered = seeded(request.seed, || {
        crate::page_url::drawing(drawn, || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut projection = Projection::Auto;
                if let Some((out, head, at)) = flush.as_mut() {
                    let mut send = |bytes: &[u8]| out.send(bytes);
                    let late = |activate: exact_plan::ActivatePolicy| {
                        !preload && crate::page::preloaded(activate)
                    };
                    if let Some(page) = crate::direct::render_js(
                        &shared.plan,
                        data,
                        viewport,
                        location,
                        &site,
                        serve.deadline,
                        &shared.delivery,
                        &shared.shell,
                        at,
                        late,
                        MAX_PAGE.saturating_sub(head.len()),
                        checkpoints,
                        Some(&shared.tables),
                        &mut send,
                    )? {
                        streamed_body = true;
                        return Ok((page.rendered, head.clone() + &page.body, 0.0));
                    }
                    // The direct writer requires a kernel; do not settle without one again.
                    projection = Projection::Kernel;
                }
                // A JavaScript page drops the document's view ids (page::for_runtime).
                let ids = if shared.js { Ids::Any } else { Ids::Runtime };
                render_with_faults_at(
                    &shared.plan,
                    data,
                    viewport,
                    location,
                    &site,
                    serve.deadline,
                    ids,
                    projection,
                    crate::render_time(),
                    &shared.delivery,
                    faults.as_ref(),
                    shared.js.then_some(&shared.tables),
                    Some(&shared.shell),
                )
                .and_then(|rendered| {
                    let style_started = Instant::now();
                    let html = match &flush {
                        Some((_, head, at)) => {
                            let late = !preload && crate::page::preloaded(rendered.activate);
                            head.clone()
                                + &crate::page::body_js_whole(
                                    &shared.shell,
                                    at,
                                    &rendered,
                                    late,
                                    false,
                                    checkpoints,
                                )
                        }
                        None => match &shared.composed {
                            Some(at) => {
                                crate::page::page_with(&shared.shell, at, &rendered, checkpoints)
                            }
                            None => page::page_at(&shared.shell, &rendered, checkpoints)?,
                        },
                    };
                    let style_ms = style_started.elapsed().as_secs_f64() * 1000.0;
                    if html.len() > MAX_PAGE {
                        return Err(format!("the page is {} bytes", html.len()));
                    }
                    Ok((rendered, html, style_ms))
                })
            }))
        })
    })
    .unwrap_or_else(|_| Err("the render panicked".into()));
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let (rendered, html, mut style_ms) = match rendered {
        Ok(done) => done,
        Err(error) => {
            crate::log(format_args!(
                "render {location} 500 {ms:.1}ms error={error:?}"
            ));
            if let Some((mut flush, _, _)) = flush {
                flush.send(UNAVAILABLE_AFTER_HEAD.as_bytes());
                flush.end();
                return Response {
                    streamed: true,
                    ..Response::text(500, "")
                };
            }
            return Response {
                status: 500,
                headers: vec![
                    ("Content-Type", "text/html; charset=utf-8".into()),
                    ("Cache-Control", "no-store".into()),
                ],
                file: None,
                streamed: false,
                csp: None,
                body: b"<!doctype html>\n<title>Unavailable</title>\n<p>This page couldn't be rendered.</p>\n".to_vec(),
            };
        }
    };
    let status = rendered.status(notfound);
    crate::log(format_args!(
        "render {location} {status} {ms:.1}ms answers={} pending={} bytes={}{}",
        rendered.state.answers.len(),
        rendered.state.pending.len(),
        html.len(),
        match (flush.is_some(), streamed_body) {
            (true, true) => " flushed streamed",
            (true, false) => " flushed",
            _ => "",
        }
    ));
    let streamed = flush.is_some();
    if let Some((mut flush, head, _)) = flush.take() {
        if !streamed_body {
            flush.send(&html.as_bytes()[head.len()..]);
        }
        flush.end();
    }
    let kept = policy == Some(RenderPolicy::Cached)
        && !serve.lifetime.is_zero()
        && !request.no_store
        && !rendered.drew;
    let response_csp = if !streamed || kept {
        let hash_started = Instant::now();
        let extra = csp::extract_inline_style_hashes(&html);
        let out = if extra.is_empty() {
            None
        } else {
            let lines = shared
                .csp_policy
                .with_extra_style_hashes(&extra)
                .header_lines();
            (lines != shared.csp).then_some(lines)
        };
        style_ms += hash_started.elapsed().as_secs_f64() * 1000.0;
        out
    } else {
        None
    };
    let mut response = Response {
        status,
        headers: vec![("Content-Type", "text/html; charset=utf-8".into())],
        body: html.into_bytes(),
        file: None,
        streamed: false,
        csp: response_csp,
    };
    if !streamed && serve.server_timing {
        let cache_desc = if policy == Some(RenderPolicy::Cached) && !serve.lifetime.is_zero() {
            "miss"
        } else {
            "bypass"
        };
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;
        response.headers.push((
            "Server-Timing",
            format!(
                "cache;desc=\"{cache_desc}\", exact-settle;dur={:.2}, exact-project;dur={:.2}, exact-style;dur={:.2}, exact-total;dur={:.2}",
                rendered.settle_ms, rendered.project_ms, style_ms, total_ms
            ),
        ));
    }
    let lifetime = serve.lifetime.as_secs();
    match status {
        503 => {
            response.headers.push(("Cache-Control", "no-store".into()));
            response.headers.push(("Retry-After", "1".into()));
        }
        // A page whose render drew randomness is the reader's alone, whatever
        // its status, as a draw is the device's (LLP 1069.005 D2); a page with a
        // failed resource or an embedder draw token is the reader's alone too,
        // so the next render asks again
        _ if rendered.drew
            || faults.is_some()
            || request.draw.is_some()
            || !rendered.failed.is_empty() =>
        {
            response.headers.push(("Cache-Control", "no-store".into()));
        }
        404 | 410 => {
            response
                .headers
                .push(("Cache-Control", "public, max-age=0, s-maxage=60".into()));
        }
        _ if policy == Some(RenderPolicy::Request) => {
            response.headers.push(("Cache-Control", "no-store".into()));
        }
        _ => response.headers.push((
            "Cache-Control",
            format!("public, max-age=0, s-maxage={lifetime}, stale-while-revalidate={lifetime}"),
        )),
    }
    if let Some(robots) = &rendered.document.head.robots {
        response.headers.push(("X-Robots-Tag", robots.clone()));
    }
    // Said to whatever serves the page on (a site's server), which then keeps
    // nothing of it either.
    if !rendered.failed.is_empty() {
        response
            .headers
            .push((FAILED_HEADER, rendered.failed.join(" ")));
    }
    response.streamed = streamed;
    // A flushed page's head went out before the render: its headers are
    // sent, so what follows reaches only the origin's cache, which keeps a
    // flushed 200 of a cached route. A page nothing keeps skips it (the
    // page's SHA-256 was ~3% of RealWorld's CPU per page).
    if streamed && !kept {
        return response;
    }
    let keys = keys(&rendered);
    if !keys.is_empty() {
        response.headers.push(("Surrogate-Key", keys.join(" ")));
        response.headers.push(("Cache-Tag", keys.join(",")));
    }
    if status != 503 {
        let tag = format!("\"{}\"", &hex(&response.body)[..32]);
        if request.if_none_match.as_deref() == Some(tag.as_str()) {
            response.status = 304;
        }
        response.headers.push(("ETag", tag));
    }
    response
}

/// The header naming the resources a page's render failed to get
/// ([`Rendered::failed`]), space-separated; a page that carries it is
/// `no-store` and never kept at the origin.
pub(crate) const FAILED_HEADER: &str = "Exact-Failed";

/// What a flushed page's rest is when its render fails: the 500's text,
/// after the head ([`crate::stream`]).
const UNAVAILABLE_AFTER_HEAD: &str =
    "<title>Unavailable</title>\n<p>This page couldn't be rendered.</p>\n";

/// The surrogate keys (D11): each answer's source, and its source with a
/// digest of its arguments — `post` purges every post page, `post:<hex>`
/// the pages that showed that one.
pub(super) fn keys(rendered: &Rendered) -> Vec<String> {
    let mut keys = Vec::new();
    for (_, source, args, _) in &rendered.state.answers {
        let bytes = exact_plan::Value::list(args.clone()).to_bytes();
        for key in [source.clone(), format!("{source}:{}", &hex(&bytes)[..16])] {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}
