//! The Content-Security-Policy of the pages the render server serves (LLP
//! 1048.000 D11), the boundary there, since the web runtime's admission is
//! parity (LLP 1133.036 D5), and which the app may widen.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// The boot-document hiding CSS rule emitted by `direct::SHELL_HIDDEN`.
const SHELL_HIDDEN_CSS: &str = "#exact-root[data-boot]{display:none}";

/// Canonical ordering for Exact's built-in directives when serializing headers.
const DIRECTIVE_ORDER: [&str; 14] = [
    "default-src",
    "script-src",
    "style-src",
    "style-src-elem",
    "style-src-attr",
    "img-src",
    "media-src",
    "font-src",
    "connect-src",
    "worker-src",
    "frame-src",
    "object-src",
    "base-uri",
    "frame-ancestors",
];

/// A resolved Content-Security-Policy for a rendered Exact site: the parsed
/// enforce and report-only directive maps plus the collected script hashes,
/// style hashes, and connect sources.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CspPolicy {
    /// Enforced `Content-Security-Policy` directives (`None` when disabled by `host.web.csp: false`).
    pub enforce: Option<BTreeMap<String, Vec<String>>>,
    /// Report-only `Content-Security-Policy-Report-Only` directives, if configured.
    pub report_only: Option<BTreeMap<String, Vec<String>>>,
    /// Collected `'sha256-...'` hashes for admitted inline scripts.
    pub script_hashes: Vec<String>,
    /// Collected `'sha256-...'` hashes for admitted inline `<style>` elements.
    pub style_hashes: Vec<String>,
    /// Collected `connect-src` sources derived from `'self'` and the app's network grants.
    pub connect_sources: Vec<String>,
}

impl CspPolicy {
    /// Format the enforced and report-only policies as HTTP header lines terminated by `\r\n`.
    pub fn header_lines(&self) -> String {
        let mut out = String::new();
        if let Some(value) = self.enforce_header() {
            let _ = write!(out, "Content-Security-Policy: {value}\r\n");
        }
        if let Some(report_only) = &self.report_only {
            let value = format_policy(report_only);
            let _ = write!(out, "Content-Security-Policy-Report-Only: {value}\r\n");
        }
        out
    }

    /// Format the enforced `Content-Security-Policy` directive list, if enabled.
    pub fn enforce_header(&self) -> Option<String> {
        self.enforce.as_ref().map(format_policy)
    }

    /// Return per-response CSP `(header_name, header_value)` pairs when `html`
    /// contains inline `<style>` elements whose hashes are not already covered
    /// by this base policy (for example `<style data-exact-page>` and
    /// `<style data-exact-dyn>` on buffered rendered pages).
    #[allow(dead_code)]
    pub(crate) fn page_headers_for_html(&self, html: &str) -> Vec<(&'static str, String)> {
        if self.enforce.is_none() && self.report_only.is_none() {
            return Vec::new();
        }
        let hashes = extract_inline_style_hashes(html);
        if hashes.iter().all(|h| self.style_hashes.contains(h)) {
            return Vec::new();
        }
        let extended = self.with_extra_style_hashes(&hashes);
        let mut out = Vec::new();
        if let Some(value) = extended.enforce_header() {
            out.push(("Content-Security-Policy", value));
        }
        if let Some(report_only) = &extended.report_only {
            out.push((
                "Content-Security-Policy-Report-Only",
                format_policy(report_only),
            ));
        }
        out
    }

    /// Return a copy of this policy with `extra_hashes` appended (deduplicated) to
    /// `style_hashes` and to `style-src-elem` in both `enforce` and `report_only`,
    /// preserving any `.gen/csp.json` widenings.
    pub fn with_extra_style_hashes(&self, extra_hashes: &[String]) -> CspPolicy {
        let mut next = self.clone();
        for hash in extra_hashes {
            let hash = hash.trim();
            if hash.is_empty() {
                continue;
            }
            push_unique(&mut next.style_hashes, hash.to_owned());
            for map in [next.enforce.as_mut(), next.report_only.as_mut()]
                .into_iter()
                .flatten()
            {
                if let Some(sources) = map.get_mut("style-src-elem") {
                    if !sources.iter().any(|s| s == "'unsafe-inline'") {
                        push_unique(sources, hash.to_owned());
                    }
                } else {
                    let inherited = map
                        .get("style-src")
                        .cloned()
                        .unwrap_or_else(|| vec!["'self'".to_owned()]);
                    if !inherited.iter().any(|s| s == "'unsafe-inline'") {
                        let mut sources = inherited;
                        push_unique(&mut sources, hash.to_owned());
                        map.insert("style-src-elem".to_owned(), sources);
                    }
                }
            }
        }
        next
    }
}

/// Format a directive map into a single CSP header value, keeping Exact's built-in
/// directives in canonical order followed by any additional directives alphabetically.
fn format_policy(map: &BTreeMap<String, Vec<String>>) -> String {
    let mut parts = Vec::with_capacity(map.len());
    let format_one = |name: &str, values: &[String]| {
        if values.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {}", values.join(" "))
        }
    };
    for name in DIRECTIVE_ORDER {
        if let Some(values) = map.get(name) {
            parts.push(format_one(name, values));
        }
    }
    for (name, values) in map {
        if !DIRECTIVE_ORDER.contains(&name.as_str()) {
            parts.push(format_one(name, values));
        }
    }
    parts.join("; ")
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.is_empty() && !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}

/// Compute a CSP3 `'sha256-...'` hash token for raw bytes.
fn sha256_bytes_token(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "'sha256-{}'",
        exact_data::envelope::base64(&Sha256::digest(bytes))
    )
}

/// Compute a CSP3 `'sha256-...'` hash token for inline HTML text after HTML's
/// input-stream newline normalization (`\r\n` and `\r` -> `\n`, HTML 13.2.3.5).
fn sha256_text_token(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    sha256_bytes_token(normalized.as_bytes())
}

/// Whether `host` matches CSP3's `host-part` (`1*host-char *("." 1*host-char) ["."]`).
/// Rejects bracketed IPv6 literals, percent-encoded delimiters, and non-ASCII bytes.
fn is_csp_host(host: &str) -> bool {
    let body = host.strip_suffix('.').unwrap_or(host);
    !body.is_empty()
        && body.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Serialize a parsed network grant origin as a CSP3 host source, omitting the
/// scheme's default port and rejecting hosts that are not valid CSP3 `host-part`s.
fn csp_origin(origin: &ibex2::grant::Origin, wildcard: bool) -> Option<String> {
    let default_port = match origin.scheme.as_str() {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        _ => return None,
    };
    if !is_csp_host(&origin.host) {
        return None;
    }
    let prefix = if wildcard { "*." } else { "" };
    if origin.port == default_port {
        Some(format!("{}://{prefix}{}", origin.scheme, origin.host))
    } else {
        Some(format!(
            "{}://{prefix}{}:{}",
            origin.scheme, origin.host, origin.port
        ))
    }
}

struct BasePolicy {
    directives: Vec<(String, String)>,
    script_hashes: Vec<String>,
    style_hashes: Vec<String>,
    connect_sources: Vec<String>,
}

fn build_base(grants: &str, dist: &Path) -> BasePolicy {
    let mut connect_sources = vec!["'self'".to_owned()];
    for line in grants.lines() {
        let Ok(set) = ibex2::grant::GrantSet::parse(line) else {
            continue;
        };
        for grant in set.iter() {
            // An origin is the one the grant admits, serialized as a CSP3 host
            // source (ASCII `host-char`, dotted-decimal IPv4, no default port,
            // no path). `local-network` (LLP 1133.036 D5) has no CSP source for
            // private address ranges, so it emits `.local`. `loopback` (LLP 1016
            // D6) has no CSP3 grammar for CIDR ranges or bracketed IPv6 literals,
            // so it emits the spellable subset (`127.0.0.1:*`, `localhost:*`,
            // `localhost.:*`).
            use ibex2::grant::Grant;
            let source = match grant {
                Grant::Fetch(origin) | Grant::WebSocket(origin) => csp_origin(origin, false),
                Grant::FetchSubdomains(origin) | Grant::WebSocketSubdomains(origin) => {
                    csp_origin(origin, true)
                }
                Grant::FetchScheme(scheme) | Grant::WebSocketScheme(scheme) => {
                    Some(format!("{scheme}:"))
                }
                Grant::FetchLocalNetwork { .. } => {
                    Some("http://*.local:* https://*.local:*".to_owned())
                }
                Grant::WebSocketLocalNetwork { .. } => {
                    Some("ws://*.local:* wss://*.local:*".to_owned())
                }
                Grant::FetchLoopback => Some(
                    "http://127.0.0.1:* https://127.0.0.1:* http://localhost:* https://localhost:* http://localhost.:* https://localhost.:*"
                        .to_owned(),
                ),
                Grant::WebSocketLoopback => Some(
                    "ws://127.0.0.1:* wss://127.0.0.1:* ws://localhost:* wss://localhost:* ws://localhost.:* wss://localhost.:*"
                        .to_owned(),
                ),
                _ => None,
            };
            if let Some(source) = source {
                for token in source.split_ascii_whitespace() {
                    push_unique(&mut connect_sources, token.to_owned());
                }
            }
        }
    }
    // The admitted TypeScript module and its host prelude run in a private
    // same-origin realm. Admit their exact baked bytes, never arbitrary inline JS.
    // A document's one inline script, the host's capture script, likewise.
    // The JavaScript runtime's capture script too (LLP 1071): its pages carry
    // that one; and the script a boot document's page removes it with (LLP
    // 1048.005).
    let mut script_hashes = Vec::new();
    for bytes in [
        include_str!("../../web/scheme.js").trim_end().as_bytes(),
        crate::page::capture().as_bytes(),
        crate::page::capture_js().as_bytes(),
        crate::page::capture_js_for(true).as_bytes(),
        crate::page::scroll_document_js().as_bytes(),
        crate::direct::boot_swap_js().as_bytes(),
    ] {
        push_unique(&mut script_hashes, sha256_bytes_token(bytes));
    }
    // And the JavaScript target's entry, which an `--inline` shell holds,
    // under its content name (`routes.json` `files`, LLP 1153.004 D4).
    let entry = crate::files::content_files(dist).remove("app.js");
    for file in ["module-binary.js", "module-prelude.js", "app.js"]
        .into_iter()
        .chain(entry.as_deref())
    {
        if let Ok(bytes) = std::fs::read(dist.join(file)) {
            push_unique(&mut script_hashes, sha256_bytes_token(&bytes));
        }
    }
    let style_hashes = vec![sha256_text_token(SHELL_HIDDEN_CSS)];
    let mut script_sources = vec!["'self'".to_owned(), "'wasm-unsafe-eval'".to_owned()];
    script_sources.extend(script_hashes.iter().cloned());
    let mut style_elem_sources = vec!["'self'".to_owned()];
    style_elem_sources.extend(style_hashes.iter().cloned());
    let directives = vec![
        ("default-src".to_owned(), "'self'".to_owned()),
        ("script-src".to_owned(), script_sources.join(" ")),
        ("style-src".to_owned(), "'self'".to_owned()),
        ("style-src-elem".to_owned(), style_elem_sources.join(" ")),
        ("style-src-attr".to_owned(), "'none'".to_owned()),
        ("img-src".to_owned(), "'self' data: blob: https:".to_owned()),
        ("media-src".to_owned(), "'self' blob: https:".to_owned()),
        ("font-src".to_owned(), "'self' data:".to_owned()),
        ("connect-src".to_owned(), connect_sources.join(" ")),
        ("worker-src".to_owned(), "'self' blob:".to_owned()),
        ("frame-src".to_owned(), "'self' https:".to_owned()),
        ("object-src".to_owned(), "'none'".to_owned()),
        ("base-uri".to_owned(), "'self'".to_owned()),
        ("frame-ancestors".to_owned(), "'self'".to_owned()),
    ];
    BasePolicy {
        directives,
        script_hashes,
        style_hashes,
        connect_sources,
    }
}

/// Exact's strict base policy (D11): scripts only from the app's origin or by hash,
/// styles from the app's origin or hashed `<style>` elements with inline `style="..."`
/// attributes forbidden (`style-src-attr 'none'`), and fetches and sockets to the
/// origins the app's grants name.
#[allow(dead_code)]
pub(crate) fn csp(grants: &str, dist: &Path) -> String {
    build_base(grants, dist)
        .directives
        .into_iter()
        .map(|(name, value)| format!("{name} {value}").trim_end().to_owned())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Scan rendered HTML for `<style ...>...</style>` elements (ignoring HTML comments
/// and `<script>` blocks) and return deduplicated `'sha256-...'` hash tokens in
/// document order after HTML newline normalization (`\r\n`/`\r` -> `\n`).
pub fn extract_inline_style_hashes(html: &str) -> Vec<String> {
    let mut hashes = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        i += rel_lt;
        if html[i..].starts_with("<!--") {
            match html[i + 4..].find("-->") {
                Some(end) => {
                    i = i + 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        if matches_open_tag(bytes, i, b"script") {
            let Some((tag_end, self_closing)) = find_tag_end(bytes, i) else {
                break;
            };
            i = tag_end + 1;
            if !self_closing {
                match find_close_tag(bytes, i, b"script") {
                    Some((_, close_end)) => i = close_end,
                    None => break,
                }
            }
            continue;
        }
        if matches_open_tag(bytes, i, b"style") {
            let Some((tag_end, self_closing)) = find_tag_end(bytes, i) else {
                break;
            };
            let content_start = tag_end + 1;
            if self_closing {
                i = content_start;
                continue;
            }
            let Some((close_start, close_end)) = find_close_tag(bytes, content_start, b"style")
            else {
                break;
            };
            let body = &html[content_start..close_start];
            push_unique(&mut hashes, sha256_text_token(body));
            i = close_end;
            continue;
        }
        i += 1;
    }
    hashes
}

fn matches_open_tag(bytes: &[u8], at: usize, name: &[u8]) -> bool {
    let start = at + 1;
    let end = start + name.len();
    if end > bytes.len() {
        return false;
    }
    if !bytes[start..end].eq_ignore_ascii_case(name) {
        return false;
    }
    matches!(
        bytes.get(end),
        Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
    )
}

fn find_tag_end(bytes: &[u8], start: usize) -> Option<(usize, bool)> {
    let mut i = start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => {
                let mut prev = i;
                while prev > start + 1 && bytes[prev - 1].is_ascii_whitespace() {
                    prev -= 1;
                }
                let self_closing = prev > start + 1 && bytes[prev - 1] == b'/';
                return Some((i, self_closing));
            }
            None => {}
        }
        i += 1;
    }
    None
}

fn find_close_tag(bytes: &[u8], from: usize, name: &[u8]) -> Option<(usize, usize)> {
    let html = std::str::from_utf8(bytes).ok()?;
    let mut i = from;
    while i + 2 + name.len() < bytes.len() {
        let rel = html[i..].find('<')?;
        i += rel;
        if i + 2 + name.len() >= bytes.len() {
            break;
        }
        if bytes[i + 1] == b'/' && bytes[i + 2..i + 2 + name.len()].eq_ignore_ascii_case(name) {
            let mut j = i + 2 + name.len();
            if matches!(
                bytes.get(j),
                Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
            ) {
                while j < bytes.len() && bytes[j] != b'>' {
                    j += 1;
                }
                if j < bytes.len() {
                    return Some((i, j + 1));
                }
                return None;
            }
        }
        i += 1;
    }
    None
}

fn to_directive_map(list: Vec<(String, String)>) -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    for (name, value) in list {
        let tokens = value
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        map.insert(name, tokens);
    }
    map
}

/// Resolve Exact's structured Content-Security-Policy (D11): Exact's strict base
/// policy, the shell's `host.web.head` scripts and `<style>` blocks admitted by
/// hash, and the app's widenings from `.gen/csp.json` (`host.web.csp` and
/// `host.web.cspReportOnly`). `origin` is `--origin`: a script `src` there is
/// `'self'`'s already.
pub fn resolve(
    grants: &str,
    dist: &Path,
    shell: &str,
    origin: Option<&str>,
) -> Result<CspPolicy, String> {
    let BasePolicy {
        directives: mut exact,
        mut script_hashes,
        mut style_hashes,
        connect_sources,
    } = build_base(grants, dist);
    let mut extra_scripts: Vec<String> = Vec::new();
    for script in crate::page::head_scripts(shell) {
        if let Some(src) = &script.src {
            if let Some(from) = script_origin(src, origin) {
                push_unique(&mut extra_scripts, from);
            }
        } else if runs(script.kind.as_deref()) {
            let token = sha256_text_token(&script.text);
            push_unique(&mut script_hashes, token.clone());
            push_unique(&mut extra_scripts, token);
        }
    }
    if let Some(inline) = crate::page::inline_js_entry(shell) {
        let token = sha256_text_token(&inline);
        push_unique(&mut script_hashes, token.clone());
        push_unique(&mut extra_scripts, token);
    }
    if let Some((_, value)) = exact.iter_mut().find(|(name, _)| name == "script-src") {
        let existing: Vec<String> = value.split_ascii_whitespace().map(str::to_owned).collect();
        for token in extra_scripts {
            if !existing.iter().any(|s| s == &token) {
                value.push(' ');
                value.push_str(&token);
            }
        }
    }
    for token in extract_inline_style_hashes(shell) {
        push_unique(&mut style_hashes, token);
    }
    if let Some((_, value)) = exact.iter_mut().find(|(name, _)| name == "style-src-elem") {
        let mut sources = vec!["'self'".to_owned()];
        sources.extend(style_hashes.iter().cloned());
        *value = sources.join(" ");
    }
    let app: serde_json::Value = match std::fs::read_to_string(dist.join(".gen/csp.json")) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!(".gen/csp.json: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(e) => return Err(format!(".gen/csp.json: {e}")),
    };
    if !app.is_object() && !app.is_null() {
        return Err(".gen/csp.json: not an object".into());
    }
    let mut enforce = None;
    let mut report_only = None;
    for (key, default, slot) in [
        ("csp", true, &mut enforce),
        ("cspReportOnly", false, &mut report_only),
    ] {
        let policy = match app.get(key) {
            None | Some(serde_json::Value::Null) if default => Some(exact.clone()),
            None | Some(serde_json::Value::Null) | Some(serde_json::Value::Bool(false)) => None,
            Some(serde_json::Value::Object(said)) => {
                Some(widened(&exact, said).map_err(|e| format!("host.web.{key}: {e}"))?)
            }
            Some(other) => {
                return Err(format!(
                    "host.web.{key}: {other} is not false or an object of directives"
                ))
            }
        };
        *slot = policy.map(to_directive_map);
    }
    Ok(CspPolicy {
        enforce,
        report_only,
        script_hashes,
        style_hashes,
        connect_sources,
    })
}

/// The CSP header lines a page carries (D11): [`resolve`] formatted as HTTP header
/// lines terminated by `\r\n`.
#[allow(dead_code)]
pub fn headers(
    grants: &str,
    dist: &Path,
    shell: &str,
    origin: Option<&str>,
) -> Result<String, String> {
    Ok(resolve(grants, dist, shell, origin)?.header_lines())
}

/// Resolve the structured [`CspPolicy`] for a built `dist` directory, loading its
/// shell (`shell.html`, else `index.html`).
pub fn page_csp(grants: &str, dist: &Path, origin: Option<&str>) -> Result<CspPolicy, String> {
    let shell = ["shell.html", "index.html"]
        .iter()
        .find_map(|name| std::fs::read_to_string(dist.join(name)).ok())
        .ok_or_else(|| "the dist has no shell".to_owned())?;
    resolve(grants, dist, &shell, origin)
}

/// Whether CSP governs an inline script of this `type` (HTML, "prepare the
/// script element"): a classic script, a module, an import map or
/// speculation rules. Any other type is a data block, which never runs.
fn runs(kind: Option<&str>) -> bool {
    let Some(kind) = kind.map(|kind| kind.trim().to_ascii_lowercase()) else {
        return true;
    };
    const JAVASCRIPT: [&str; 16] = [
        "application/ecmascript",
        "application/javascript",
        "application/x-ecmascript",
        "application/x-javascript",
        "text/ecmascript",
        "text/javascript",
        "text/javascript1.0",
        "text/javascript1.1",
        "text/javascript1.2",
        "text/javascript1.3",
        "text/javascript1.4",
        "text/javascript1.5",
        "text/jscript",
        "text/livescript",
        "text/x-ecmascript",
        "text/x-javascript",
    ];
    kind.is_empty()
        || JAVASCRIPT.contains(&kind.as_str())
        || matches!(kind.as_str(), "module" | "importmap" | "speculationrules")
}

/// A script `src`'s origin as a CSP host source, or `None` when it is the
/// page's own (`origin`, or a path on it). The origin, not the path: a script
/// that adds another from its own origin would otherwise need the app's
/// policy, and CSP ignores a path after a redirect. A protocol-relative `src`
/// takes the page's scheme, so its source names none: a host source without
/// one matches the page's scheme and `https` (CSP3, "Does url match
/// expression in origin with redirect count?").
fn script_origin(src: &str, origin: Option<&str>) -> Option<String> {
    let base = url::Url::parse(origin.unwrap_or("https://exact.invalid/")).ok()?;
    let url = base.join(src.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.origin() == base.origin() {
        return None;
    }
    if src.trim_start().starts_with("//") {
        let host = url.host_str()?;
        return Some(
            url.port()
                .map_or(host.to_string(), |port| format!("{host}:{port}")),
        );
    }
    Some(url.origin().ascii_serialization())
}

/// The directives a fetch directive Exact does not write falls back to, in
/// order (CSP3, "Get the effective directive for request" and its fallback
/// list); `None` for a directive with no fallback.
fn fallback(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "script-src-elem" | "script-src-attr" => &["script-src", "default-src"],
        "style-src-elem" | "style-src-attr" => &["style-src", "default-src"],
        "worker-src" => &["child-src", "script-src", "default-src"],
        "frame-src" => &["child-src", "default-src"],
        "child-src" | "connect-src" | "font-src" | "img-src" | "manifest-src" | "media-src"
        | "object-src" | "script-src" | "style-src" => &["default-src"],
        _ => return None,
    })
}

/// `exact` with the app's directives (D11): a list adds its sources after
/// Exact's, or after what a directive Exact does not write fell back to; a
/// string replaces the value, its word `exact` standing for those same
/// sources. A directive Exact does not write goes after Exact's.
fn widened(
    exact: &[(String, String)],
    said: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<(String, String)>, String> {
    let mut policy = exact.to_vec();
    let value_of = |name: &str| {
        exact
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    for (name, value) in said {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("{name:?} is not a directive name in lower case"));
        }
        let ours = value_of(name)
            .or_else(|| fallback(name)?.iter().find_map(|f| value_of(f)))
            .unwrap_or_default();
        let written = match value {
            serde_json::Value::Array(items) => {
                let mut sources = ours.clone();
                for item in items {
                    let Some(source) = item
                        .as_str()
                        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b.is_ascii_whitespace()))
                    else {
                        return Err(format!("{name}: {item} is not one source"));
                    };
                    sources.push(' ');
                    sources.push_str(source);
                }
                sources.trim().to_string()
            }
            serde_json::Value::String(text) => text
                .split_ascii_whitespace()
                .map(|word| if word == "exact" { ours.as_str() } else { word })
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            other => {
                return Err(format!(
                    "{name}: {other} is not a list of sources or a string"
                ))
            }
        };
        // CSP3's `directive-value` (§2.3): visible ASCII but `,` (a second
        // policy) and `;` (a second directive), and the spaces between sources.
        if !written
            .bytes()
            .all(|b| matches!(b, b'\t' | b' ' | 0x21..=0x2B | 0x2D..=0x3A | 0x3C..=0x7E))
        {
            return Err(format!(
                "{name}: {written:?} holds a comma, a semicolon, a line break or a character outside ASCII"
            ));
        }
        match policy.iter_mut().find(|(n, _)| n == name) {
            Some((_, slot)) => *slot = written,
            None => policy.push((name.clone(), written)),
        }
    }
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dist(label: &str) -> std::path::PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "exact-csp-test-{}-{}-{id}",
            std::process::id(),
            label
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_policy_forbids_unsafe_inline_and_hashes_shell_styles() {
        let dist = temp_dist("default");
        let shell = "<!doctype html><html><head><style>body{margin:0}</style><style data-fonts>@font-face{font-family:A}</style></head><body><div id=\"exact-root\"></div></body></html>";
        let policy = resolve("", &dist, shell, None).unwrap();
        let enforce = policy.enforce.as_ref().unwrap();
        assert_eq!(
            enforce.get("style-src").unwrap(),
            &vec!["'self'".to_owned()]
        );
        assert_eq!(
            enforce.get("style-src-attr").unwrap(),
            &vec!["'none'".to_owned()]
        );
        let style_elem = enforce.get("style-src-elem").unwrap();
        assert!(style_elem.contains(&"'self'".to_owned()));
        assert!(style_elem.contains(&sha256_text_token(SHELL_HIDDEN_CSS)));
        assert!(style_elem.contains(&sha256_text_token("body{margin:0}")));
        assert!(style_elem.contains(&sha256_text_token("@font-face{font-family:A}")));
        assert!(!style_elem.iter().any(|s| s == "'unsafe-inline'"));

        let header = policy.enforce_header().unwrap();
        assert!(!header.contains("'unsafe-inline'"));
        assert!(header.contains("style-src 'self'; style-src-elem 'self' "));
        assert!(header.contains("style-src-attr 'none'"));
        assert_eq!(
            headers("", &dist, shell, None).unwrap(),
            policy.header_lines()
        );
        let _ = std::fs::remove_dir_all(&dist);
    }

    #[test]
    fn extract_inline_style_hashes_normalizes_newlines_and_skips_scripts_and_comments() {
        let html = concat!(
            "<!-- <style>commented{color:red}</style> -->",
            "<script>const s = '<style>in-script{color:blue}</style>';</script>",
            "<stylesheet>not-a-style{}</stylesheet>",
            "<style data-exact-page>a{color:red}\r\nb{color:green}</style>",
            "<style data-exact-dyn>#exact-root#exact-root .xd1{opacity:.5;}</style>",
            "<STYLE>a{color:red}\nb{color:green}</STYLE>",
            "<style data-attr=\">\">c{display:flex}</style>"
        );
        let hashes = extract_inline_style_hashes(html);
        assert_eq!(
            hashes,
            vec![
                sha256_text_token("a{color:red}\nb{color:green}"),
                sha256_text_token("#exact-root#exact-root .xd1{opacity:.5;}"),
                sha256_text_token("c{display:flex}"),
            ]
        );
    }

    #[test]
    fn with_extra_style_hashes_appends_to_enforce_and_report_only_without_duplicates() {
        let dist = temp_dist("extra");
        std::fs::create_dir_all(dist.join(".gen")).unwrap();
        std::fs::write(
            dist.join(".gen/csp.json"),
            r#"{"csp":{"style-src-elem":["https://styles.example"]},"cspReportOnly":{"style-src-elem":["https://report.example"]}}"#,
        )
        .unwrap();
        let shell = "<html><head><style>.a{color:red}</style></head><body><div id=\"exact-root\"></div></body></html>";
        let base = resolve("", &dist, shell, None).unwrap();
        let dyn_hash = sha256_text_token("#exact-root#exact-root .xd1{color:blue;}");
        let existing_hash = sha256_text_token(".a{color:red}");
        let extended = base.with_extra_style_hashes(&[
            existing_hash.clone(),
            dyn_hash.clone(),
            dyn_hash.clone(),
        ]);

        assert_eq!(
            extended
                .style_hashes
                .iter()
                .filter(|h| **h == dyn_hash)
                .count(),
            1
        );
        let enf = extended
            .enforce
            .as_ref()
            .unwrap()
            .get("style-src-elem")
            .unwrap();
        assert!(enf.contains(&"https://styles.example".to_owned()));
        assert!(enf.contains(&dyn_hash));
        assert_eq!(enf.iter().filter(|h| **h == existing_hash).count(), 1);
        let rep = extended
            .report_only
            .as_ref()
            .unwrap()
            .get("style-src-elem")
            .unwrap();
        assert!(rep.contains(&"https://report.example".to_owned()));
        assert!(rep.contains(&dyn_hash));
        let _ = std::fs::remove_dir_all(&dist);
    }

    #[test]
    fn page_csp_loads_shell_and_serializes_as_camel_case_json() {
        let dist = temp_dist("page_csp");
        std::fs::write(
            dist.join("shell.html"),
            "<!doctype html><html><head><style>.s{display:block}</style></head><body><div id=\"exact-root\"></div></body></html>",
        )
        .unwrap();
        let policy = page_csp("", &dist, None).unwrap();
        let json = serde_json::to_value(&policy).unwrap();
        assert!(json.get("enforce").unwrap().is_object());
        assert!(json.get("reportOnly").unwrap().is_null());
        assert!(json.get("scriptHashes").unwrap().is_array());
        assert!(json.get("styleHashes").unwrap().is_array());
        assert!(json.get("connectSources").unwrap().is_array());
        assert_eq!(json["connectSources"], serde_json::json!(["'self'"]));
        assert!(json["styleHashes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some(sha256_text_token(".s{display:block}").as_str())));
        let _ = std::fs::remove_dir_all(&dist);
    }
}
