//! A page sent in two parts (LLP 1071 D6, the early flush): the head of a
//! JavaScript page as the request arrives, before any of its data is asked
//! ([`crate::page::head_js`]), then the rest when the render is done
//! ([`crate::page::body_js`]), as one chunked, compressed response.
//!
//! Only a browser's navigation (`Sec-Fetch-Dest: document`) to a rendered
//! route that isn't the not-found one is sent this way, and never a CDN's
//! request, a conditional one, or a `HEAD`: those wait for the render and
//! get its status, validators and caching as before. Once the head has gone
//! the status has too, so a flushed page is `200` and `private, no-cache`
//! (`no-store` for a `request` route or a page an embedder's `Exact-Draw`
//! names), with no ETag. What the render then decides goes in the page
//! instead:
//! - a head `status` (404, 410, 503) or a render at its deadline: the
//!   document the buffered answer would carry (at the deadline, with its
//!   placeholders and the checkpoint listing what is pending, which the
//!   runtime asks again), and the head's `robots` meta — never kept at the
//!   origin;
//! - a render that fails or panics: the same "couldn't be rendered" text a
//!   500 carries, after the head;
//! - a 200: kept at the origin as a buffered render is, so the next request
//!   is a hit with its ETag, unless a resource failed for its render.
//!
//! A crawler, `curl` or a CDN sends no `Sec-Fetch-Dest`, so every client
//! that reads a status still gets the right one; the server's log line has
//! it for flushed pages too.
//!
//! 103 Early Hints: before a flushed page, and before a CDN's buffered
//! render, the entry's `modulepreload`s go as `Link` headers. Chrome acts
//! on a 103 only over HTTP/2 or later, so on this HTTP/1.1 server's own
//! connections it changes nothing (the flushed head names the same
//! preloads at the same moment); a CDN in front, speaking HTTP/2 to the
//! browser, can forward it while this server renders.

use crate::encode::Accepts;
use std::io::Write;
use std::net::TcpStream;

/// The entry's `modulepreload`s in `shell`, resolved against its `<base
/// href>` as the page's own preloads are (`/` from the build, a release's
/// path from deploy), where a `Link` header would resolve them against the
/// request's path (LLP 1153.004 D5).
pub(crate) fn preload_paths(shell: &str) -> Vec<String> {
    let base = base_href(shell)
        .filter(|base| {
            base.starts_with('/')
                && base.ends_with('/')
                && !base.contains(['<', '>', ',', ';', '\r', '\n', ' '])
        })
        .unwrap_or("/");
    let mut found = Vec::new();
    let mut rest = shell;
    while let Some(at) = rest.find("<link rel=\"modulepreload\" href=\"") {
        rest = &rest[at + "<link rel=\"modulepreload\" href=\"".len()..];
        let Some(end) = rest.find('"') else { break };
        let href = &rest[..end];
        // Not the TypeScript seam's: a page loads it at its first ask (LLP
        // 1047.003 D6).
        let tag = &rest[end..rest.find('>').map_or(rest.len(), |at| at + 1)];
        if tag.contains(crate::page::ASKS) {
            rest = &rest[end..];
            continue;
        }
        if let Some(path) = href.strip_prefix("./") {
            if !path.contains(['<', '>', ',', ';', '\r', '\n', ' ']) {
                found.push(format!("{base}{path}"));
            }
        }
        rest = &rest[end..];
    }
    found
}

pub(crate) fn base_href(shell: &str) -> Option<&str> {
    let mut href = None;
    let mut templates = 0usize;
    shell_tags(shell, |tag| {
        if !tag.html {
            return true;
        }
        if tag.name.eq_ignore_ascii_case("template") {
            if tag.closing {
                templates = templates.saturating_sub(1);
            } else {
                templates += 1;
            }
        } else if templates == 0 && !tag.closing && tag.name.eq_ignore_ascii_case("base") {
            href = attribute(tag.attrs, "href");
        }
        href.is_none()
    });
    href
}

fn space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

/// Visit attributes and report whether the tag ended with a self-closing solidus.
fn attributes<'a>(mut attrs: &'a str, mut visit: impl FnMut(&'a str, &'a str) -> bool) -> bool {
    for _ in 0..attrs.len() {
        attrs = attrs.trim_start_matches(|c: char| c.is_ascii() && space(c as u8));
        if attrs.is_empty() {
            break;
        }
        if let Some(rest) = attrs.strip_prefix('/') {
            if rest.is_empty() {
                return true;
            }
            attrs = rest;
            continue;
        }
        let name_end = attrs
            .bytes()
            .skip(1)
            .position(|b| space(b) || matches!(b, b'=' | b'/'))
            .map_or(attrs.len(), |at| at + 1);
        let name = &attrs[..name_end];
        attrs = attrs[name_end..].trim_start_matches(|c: char| c.is_ascii() && space(c as u8));
        let mut value = "";
        if let Some(after) = attrs.strip_prefix('=') {
            attrs = after.trim_start_matches(|c: char| c.is_ascii() && space(c as u8));
            if let Some(q @ (b'\'' | b'"')) = attrs.bytes().next() {
                let Some(end) = attrs[1..].find(char::from(q)).map(|at| at + 1) else {
                    return false;
                };
                value = &attrs[1..end];
                attrs = &attrs[end + 1..];
            } else {
                let end = attrs.bytes().position(space).unwrap_or(attrs.len());
                value = &attrs[..end];
                attrs = &attrs[end..];
            }
        }
        if !visit(name, value) {
            break;
        }
    }
    false
}

fn attribute<'a>(attrs: &'a str, wanted: &str) -> Option<&'a str> {
    let mut found = None;
    attributes(attrs, |name, value| {
        if name.eq_ignore_ascii_case(wanted) {
            found = Some(value);
        }
        found.is_none()
    });
    found
}

pub(crate) struct ShellTag<'a> {
    pub(crate) name: &'a str,
    html: bool,
    closing: bool,
    attrs: &'a str,
    pub(crate) raw_text: Option<std::ops::Range<usize>>,
}

#[derive(Clone, Copy)]
enum Foreign {
    Svg,
    Math,
}

struct ForeignTag<'a> {
    name: &'a str,
    namespace: Foreign,
    html_children: bool,
    math_text: bool,
}

impl<'a> ForeignTag<'a> {
    fn new(name: &'a str, attrs: &str, namespace: Foreign) -> Self {
        let is = |wanted| name.eq_ignore_ascii_case(wanted);
        let (html_children, math_text) = match namespace {
            Foreign::Svg => (is("foreignObject") || is("desc") || is("title"), false),
            Foreign::Math => (
                is("annotation-xml")
                    && attribute(attrs, "encoding").is_some_and(|encoding| {
                        encoding.eq_ignore_ascii_case("text/html")
                            || encoding.eq_ignore_ascii_case("application/xhtml+xml")
                    }),
                ["mi", "mo", "mn", "ms", "mtext"].into_iter().any(is),
            ),
        };
        Self {
            name,
            namespace,
            html_children,
            math_text,
        }
    }

    fn admits_html(&self, name: &str) -> bool {
        self.html_children
            || self.math_text
                && !["mglyph", "malignmark"]
                    .into_iter()
                    .any(|tag| name.eq_ignore_ascii_case(tag))
    }
}

// HTML's foreign-content tree construction exits SVG or MathML when it meets
// these start tags, even without an explicit closing tag in the shell.
fn exits_foreign(name: &str, attrs: &str) -> bool {
    const HTML: &[&str] = &[
        "b",
        "big",
        "blockquote",
        "body",
        "br",
        "center",
        "code",
        "dd",
        "div",
        "dl",
        "dt",
        "em",
        "embed",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "head",
        "hr",
        "i",
        "img",
        "li",
        "listing",
        "menu",
        "meta",
        "nobr",
        "ol",
        "p",
        "pre",
        "ruby",
        "s",
        "small",
        "span",
        "strong",
        "strike",
        "sub",
        "sup",
        "table",
        "tt",
        "u",
        "ul",
        "var",
    ];
    HTML.iter().any(|tag| name.eq_ignore_ascii_case(tag))
        || name.eq_ignore_ascii_case("font")
            && ["color", "face", "size"]
                .into_iter()
                .any(|key| attribute(attrs, key).is_some())
}

/// Visit shell tags in source order without scanning comments, attributes, or raw text for tags.
pub(crate) fn shell_tags<'a>(html: &'a str, mut visit: impl FnMut(ShellTag<'a>) -> bool) {
    const RAW: [&str; 9] = [
        "script", "style", "title", "textarea", "xmp", "iframe", "noembed", "noframes", "noscript",
    ];
    let mut at = 0;
    let mut foreign: Vec<ForeignTag<'_>> = Vec::new();
    for _ in 0..html.len() {
        let Some(open) = html[at..].find('<').map(|i| at + i) else {
            break;
        };
        at = open + 1;
        if html[at..].starts_with("!--") {
            at = html[at + 3..]
                .find("-->")
                .map_or(html.len(), |i| at + 6 + i);
            continue;
        }
        if !foreign.is_empty() && html[at..].starts_with("![CDATA[") {
            at = html[at + 8..]
                .find("]]>")
                .map_or(html.len(), |i| at + 11 + i);
            continue;
        }
        let closing = html[at..].starts_with('/');
        let start = at + usize::from(closing);
        if !html
            .as_bytes()
            .get(start)
            .is_some_and(u8::is_ascii_alphabetic)
        {
            continue;
        }
        let ends_name = |b| space(b) || matches!(b, b'/' | b'>');
        let name_end = html[start..]
            .bytes()
            .position(ends_name)
            .map(|i| start + i)
            .unwrap_or(html.len());
        let name = &html[start..name_end];
        let Some(end) = crate::page::tag_end(&html[name_end..]).map(|i| name_end + i) else {
            break;
        };
        at = end + 1;
        let attrs = &html[name_end..end];
        if foreign.last().is_some_and(|tag| !tag.admits_html(name))
            && if closing {
                name.eq_ignore_ascii_case("br") || name.eq_ignore_ascii_case("p")
            } else {
                exits_foreign(name, attrs)
            }
        {
            let keep = foreign.iter().rposition(|tag| tag.admits_html(name));
            foreign.truncate(keep.map_or(0, |i| i + 1));
        }
        let mut svg_script = false;
        let in_html = if closing {
            if let Some(i) = foreign
                .iter()
                .rposition(|tag| tag.name.eq_ignore_ascii_case(name))
            {
                foreign.truncate(i);
                false
            } else {
                foreign.last().is_none_or(|tag| tag.admits_html(name))
            }
        } else {
            let outer = foreign.last().filter(|tag| !tag.admits_html(name));
            let namespace = match outer {
                Some(tag)
                    if tag.name.eq_ignore_ascii_case("annotation-xml")
                        && name.eq_ignore_ascii_case("svg") =>
                {
                    Some(Foreign::Svg)
                }
                Some(tag) => Some(tag.namespace),
                None if name.eq_ignore_ascii_case("svg") => Some(Foreign::Svg),
                None if name.eq_ignore_ascii_case("math") => Some(Foreign::Math),
                None => None,
            };
            if let Some(namespace) = namespace.filter(|_| !attributes(attrs, |_, _| true)) {
                svg_script =
                    matches!(namespace, Foreign::Svg) && name.eq_ignore_ascii_case("script");
                foreign.push(ForeignTag::new(name, attrs, namespace));
            }
            namespace.is_none()
        };
        let raw_text = (svg_script
            || in_html && !closing && RAW.iter().any(|raw| raw.eq_ignore_ascii_case(name)))
        .then(|| {
            let close = html[at..]
                .match_indices("</")
                .find_map(|(i, _)| {
                    let name_start = at + i + 2;
                    let name_end = name_start + name.len();
                    (html
                        .get(name_start..name_end)
                        .is_some_and(|end| end.eq_ignore_ascii_case(name))
                        && html
                            .as_bytes()
                            .get(name_end)
                            .copied()
                            .is_some_and(ends_name))
                    .then_some(at + i)
                })
                .unwrap_or(html.len());
            let text = at..close;
            at = close;
            text
        });
        if !visit(ShellTag {
            name,
            html: in_html,
            closing,
            attrs,
            raw_text,
        }) {
            break;
        }
    }
}

/// Send a 103 naming `paths` as `modulepreload`s, at low priority as the
/// page's head names them (`page::head_js`; HTML's Link header processing
/// reads `fetchpriority`). Best effort: a client that closed is found by
/// the response after it.
pub(crate) fn hint(out: &mut TcpStream, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let mut head = String::from("HTTP/1.1 103 Early Hints\r\n");
    for path in paths {
        head.push_str("Link: <");
        head.push_str(path);
        head.push_str(">; rel=modulepreload; fetchpriority=low\r\n");
    }
    head.push_str("\r\n");
    let _ = out.write_all(head.as_bytes());
}

/// Each write, one HTTP/1.1 chunk.
struct Chunked<'a>(&'a mut TcpStream);

impl Write for Chunked<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let mut frame = format!("{:x}\r\n", bytes.len()).into_bytes();
        frame.extend_from_slice(bytes);
        frame.extend_from_slice(b"\r\n");
        self.0.write_all(&frame)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

enum Encoder<'a> {
    Br(Box<brotli::CompressorWriter<Chunked<'a>>>),
    Gzip(flate2::write::GzEncoder<Chunked<'a>>),
    Plain(Chunked<'a>),
}

/// A page on its way: the headers and the head have gone.
pub(crate) struct Flush<'a> {
    encoder: Encoder<'a>,
    failed: bool,
}

impl<'a> Flush<'a> {
    /// Send a 200's headers — `cache` its `Cache-Control`, compressed as
    /// `accepts` allows (brotli at the quality a page is compressed at as
    /// it is sent, else gzip), `csp` its CSP header lines — and `head`,
    /// flushed through the encoder.
    pub(crate) fn open(
        out: &'a mut TcpStream,
        head: &str,
        cache: &str,
        accepts: Accepts,
        csp: &str,
        page: &str,
        keep: bool,
    ) -> Flush<'a> {
        let encoding = accepts.pick();
        let mut headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: {cache}\r\nVary: Accept-Encoding\r\n"
        );
        if let Some(encoding) = encoding {
            headers.push_str("Content-Encoding: ");
            headers.push_str(encoding.name());
            headers.push_str("\r\n");
        }
        headers.push_str(csp);
        headers.push_str(page);
        headers.push_str("X-Content-Type-Options: nosniff\r\nReferrer-Policy: strict-origin-when-cross-origin\r\nTransfer-Encoding: chunked\r\n");
        headers.push_str(if keep {
            "Connection: keep-alive\r\n\r\n"
        } else {
            "Connection: close\r\n\r\n"
        });
        let failed = out.write_all(headers.as_bytes()).is_err();
        let chunked = Chunked(out);
        let encoder = match encoding {
            Some(crate::encode::Encoding::Br) => Encoder::Br(Box::new(
                brotli::CompressorWriter::new(chunked, 4096, 5, 22),
            )),
            Some(crate::encode::Encoding::Gzip) => Encoder::Gzip(flate2::write::GzEncoder::new(
                chunked,
                flate2::Compression::new(6),
            )),
            None => Encoder::Plain(chunked),
        };
        let mut flush = Flush { encoder, failed };
        flush.send(head.as_bytes());
        flush
    }

    /// Send `bytes` now: written and flushed through the encoder.
    pub(crate) fn send(&mut self, bytes: &[u8]) {
        if self.failed {
            return;
        }
        let sent = match &mut self.encoder {
            Encoder::Br(w) => w.write_all(bytes).and_then(|()| w.flush()),
            Encoder::Gzip(w) => w.write_all(bytes).and_then(|()| w.flush()),
            Encoder::Plain(w) => w.write_all(bytes).and_then(|()| w.flush()),
        };
        self.failed = sent.is_err();
    }

    /// End the encoding and the chunked body.
    pub(crate) fn end(self) {
        if self.failed {
            return;
        }
        let chunked = match self.encoder {
            Encoder::Br(w) => Some(w.into_inner()),
            Encoder::Gzip(w) => w.finish().ok(),
            Encoder::Plain(w) => Some(w),
        };
        if let Some(Chunked(out)) = chunked {
            let _ = out.write_all(b"0\r\n\r\n");
            let _ = out.flush();
        }
    }
}

/// How long a kept connection may wait for its next request.
const IDLE: std::time::Duration = std::time::Duration::from_secs(2);

/// Wait on a kept connection (HTTP/1.1 keep-alive) for the client's next
/// request: true once its first byte is here; false when the client
/// closes, [`IDLE`] passes, the server drains, or another connection waits
/// for a worker (an idle connection never holds a worker a new one needs).
pub(crate) fn idle(
    stream: &TcpStream,
    waiting: &std::sync::Mutex<(std::collections::VecDeque<TcpStream>, usize)>,
    stop: &std::sync::atomic::AtomicBool,
) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    let until = std::time::Instant::now() + IDLE;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(10)));
    let mut byte = [0u8];
    while std::time::Instant::now() < until {
        match stream.peek(&mut byte) {
            Ok(0) => return false,
            Ok(_) => return true,
            Err(e) if matches!(e.kind(), WouldBlock | TimedOut) => {
                if stop.load(std::sync::atomic::Ordering::SeqCst)
                    || !waiting.lock().unwrap().0.is_empty()
                {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::preload_paths;

    /// A hint names the URL the page's own preload does: resolved against the
    /// shell's base, the build's `/` or a release's path that deploy writes
    /// (LLP 1153.004 D5).
    #[test]
    fn a_hint_names_the_url_of_the_pages_preload() {
        for (base, url) in [
            ("/", "/app-Ab12Cd34.js"),
            (
                "/.exact/root/web/releases/ab/",
                "/.exact/root/web/releases/ab/app-Ab12Cd34.js",
            ),
        ] {
            // The TypeScript seam's marked line is the shell's alone (LLP 1047.003 D6).
            let shell = format!(
                "<base href=\"{base}\">\n<link rel=\"modulepreload\" href=\"./app-Ab12Cd34.js\">\n<link rel=\"modulepreload\" href=\"./ts-data-Ab12Cd34.js\" data-exact-asks>\n"
            );
            assert_eq!(preload_paths(&shell), [url]);
        }
    }
}
