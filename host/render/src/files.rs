//! The dist's files as the server names them (LLP 1048.000 D10): which
//! paths are files, their types, and the build a URL names.

use exact_runner::Outcome;
use exact_web::document::NodeTables;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The mount base path `routes.json` names (`host.web.base`), defaulting to `"/"`.
/// Refuses a base that does not start and end with `/`, or that contains `//`,
/// `/./`, `/../`, backslashes, query/fragment delimiters, quotes, or whitespace.
pub(crate) fn base(dist: &Path) -> Result<String, String> {
    let at = dist.join("routes.json");
    let bytes = match std::fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("/".into()),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let table: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    let Some(raw) = table.get("base") else {
        return Ok("/".into());
    };
    if raw.is_null() {
        return Ok("/".into());
    }
    let Some(base) = raw.as_str() else {
        return Err(format!("{}: `base` must be a string", at.display()));
    };
    validate_base(base)
        .map_err(|why| format!("{}: invalid `base` {base:?}: {why}", at.display()))?;
    Ok(base.to_owned())
}

fn validate_base(base: &str) -> Result<(), &'static str> {
    if !base.starts_with('/') || !base.ends_with('/') {
        return Err("must start and end with `/`");
    }
    if base.contains("//")
        || base.contains("/./")
        || base.contains("/../")
        || base.contains(['\\', '?', '#', '"'])
        || base
            .chars()
            .any(|c| c.is_control() || c.is_ascii_whitespace())
    {
        return Err("must not contain `//`, `/./`, `/../`, query, fragment, quotes, or whitespace");
    }
    Ok(())
}

/// The build's files named by their content (`routes.json` `files`, LLP
/// 1153.004 D4): from the name each had (`app.js`; a chunk's own) to the
/// name it is written as. Empty for a build without the table.
pub(crate) fn content_files(dist: &Path) -> HashMap<String, String> {
    std::fs::read(dist.join("routes.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|table| table.get("files")?.as_object().cloned())
        .map(|files| {
            files
                .into_iter()
                .filter_map(|(from, to)| Some((from, to.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// What a JavaScript shell's rendered pages are composed from besides the
/// shell, read from the build's `.gen` beside it: the analyzed sheet
/// (`page-style.json`, LLP 1048.007 D4) and the node tables. A build writes
/// both, so a site that lacks one, or holds one that does not parse, is
/// incomplete: its pages would carry the shell's whole sheet and no media
/// ids. The error names the file.
pub(crate) fn js_site(dist: &Path, shell: &str) -> Result<(crate::page::Js, NodeTables), String> {
    let at = dist.join(".gen/page-style.json");
    let named = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
    let rules = std::fs::read_to_string(&at).map_err(|e| named(&e))?;
    let js = crate::page::Js::of(shell)?
        .with_rules(&rules)
        .map_err(|e| named(&e))?;
    let at = dist.join(".gen/views.json");
    let js = match std::fs::read_to_string(&at) {
        Ok(views) => js
            .with_views(&views)
            .map_err(|e| format!("{}: {e}", at.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => js,
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    Ok((js, node_tables(dist)?))
}

/// Build-time tables for JavaScript-runtime pages: the node table
/// (`.gen/nodes.json`; an error naming the file when it is absent or is not
/// that table) and static media asset hashes (`routes.json` `mediaAssets`,
/// #2541; none for a build without them).
pub(crate) fn node_tables(dist: &Path) -> Result<NodeTables, String> {
    let at = dist.join(".gen/nodes.json");
    let named = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
    let bytes = std::fs::read(&at).map_err(|e| named(&e))?;
    let mut tables = NodeTables::parse(&bytes)
        .ok_or_else(|| named(&"it is not this build's node table; build the site again"))?;
    tables.media_assets = std::fs::read(dist.join("routes.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|table| table.get("mediaAssets")?.as_object().cloned())
        .map(|entries| {
            entries
                .into_iter()
                .filter_map(|(from, hash)| Some((from, hash.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Ok(tables)
}

/// Refuses `dist`'s node table when it was built from another plan than
/// `plan`, the one rendered: its classes and marks are that plan's, and
/// would land on this one's elements. The error names both plans by their
/// digests (`exact_web::document::plan_digest`), the rendered one as
/// `rendered` too, and says how to make them one: by rendering the plan the
/// build wrote beside the table, where that is the table's, and otherwise by
/// building the site again. A site with a base (`host.web.base`, which
/// `routes.json` names) is built from its own source alone: the web build
/// refuses a plan for one, so the error does not offer it.
pub(crate) fn same_plan(
    dist: &Path,
    tables: &NodeTables,
    plan: &exact_plan::Plan,
    rendered: &str,
) -> Result<(), String> {
    if tables.of(plan) {
        return Ok(());
    }
    let built = dist.join("app.plan");
    let own = matches!(
        std::fs::read(&built).map(|bytes| exact_plan::Plan::decode(&bytes)),
        Ok(Ok(own)) if tables.of(&own)
    );
    let based = std::fs::read(dist.join("routes.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|table| table.get("base").is_some());
    let built = built.display();
    let no_plan = "the web build takes no plan for a site with a base (`host.web.base`)";
    let fix = match (own, based) {
        (true, false) => format!(
            "render {built}, the plan that build compiled, or build the site from the plan \
             rendered (build.mjs <app> --plan <app.plan>)"
        ),
        (false, false) => "build the site again, from the plan rendered where another tool \
                           made it (build.mjs <app> --plan <app.plan>)"
            .into(),
        (true, true) => format!("render {built}, the plan that build compiled: {no_plan}"),
        (false, true) => format!("build the site again and render its {built}: {no_plan}"),
    };
    Err(format!(
        "{}: it was built from plan {}, and {rendered} is plan {}; {fix}",
        dist.join(".gen/nodes.json").display(),
        tables.plan,
        exact_web::document::plan_digest(plan),
    ))
}

/// Whether a path names a file (its last segment has an extension the
/// server knows as a type) rather than a page. A Markdown address is a
/// page's, as Bun's server has it (`FILE_EXTENSIONS`, scripts/origin.mjs).
pub(crate) fn asset_shaped(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or("");
    last.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && !["html", "md"]
                .iter()
                .any(|page| extension.eq_ignore_ascii_case(page))
            && content_type(extension) != "application/octet-stream"
    })
}

/// The build requested by the web build's `app.wasm?v=<16 hex digits>`.
/// A malformed or repeated version must never select a different build.
pub(crate) fn build_version(target: &str) -> Result<Option<String>, ()> {
    let Some((_, query)) = target.split_once('?') else {
        return Ok(None);
    };
    let mut version = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if key != "v" {
            continue;
        }
        if version.is_some() || !digest_prefix(&value) {
            return Err(());
        }
        version = Some(value.into_owned());
    }
    Ok(version)
}

fn digest_prefix(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A split build's `stages/<name>.<digest>.wasm`, named by its content:
/// compared with the unencoded bytes' hash, not just the shape of the name.
pub(crate) fn named_stage(path: &str, tag: &str) -> bool {
    path.strip_prefix("/stages/")
        .filter(|name| !name.contains('/'))
        .and_then(|name| name.strip_suffix(".wasm"))
        .and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(name, digest)| {
            !name.is_empty() && digest_prefix(digest) && tag.starts_with(digest)
        })
}

/// The web's auth callback page (LLP 1069.006 D4), served with no referrer
/// and never stored, as its script is.
pub(crate) const AUTH_CALLBACK: &str = "/.exact/auth/callback";

/// The path of the build's auth callback page: `routes.json` `authCallback`
/// (app.json's `host.web.authCallback`) where it is one the schema admits,
/// else [`AUTH_CALLBACK`].
pub(crate) fn auth_callback(dist: &Path) -> String {
    std::fs::read(dist.join("routes.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|table| Some(table.get("authCallback")?.as_str()?.to_owned()))
        .filter(|path| auth_callback_valid(path))
        .unwrap_or_else(|| AUTH_CALLBACK.into())
}

/// scripts/app.schema.json's `host.web.authCallback` pattern: `/`-led
/// segments of dot-separated URL-safe words, the last without a dot, outside
/// Exact's own trees in any letter case.
fn auth_callback_valid(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    let segments: Vec<&str> = rest.split('/').collect();
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'~' | b'-'))
    };
    let reserved = ["assets", "deck", ".exact", "__dev", "__exact"];
    !reserved.iter().any(|r| segments[0].eq_ignore_ascii_case(r))
        && segments.iter().all(|s| s.split('.').all(word))
        && segments.last().is_some_and(|s| word(s))
}

/// A public file inside `dist`. HTML is rendered, except under `/.exact/`,
/// where pages are served as written. `callback` is the auth callback page's path.
pub(crate) fn static_file(
    dist: &Path,
    path: &str,
    callback: &str,
) -> Option<(PathBuf, &'static str)> {
    let decoded = percent_decode(path, false)?;
    if decoded.split('/').any(|part| part == ".." || part == ".") || decoded.contains('\\') {
        return None;
    }
    let relative = decoded.trim_start_matches('/');
    if !public_path(Path::new(relative)) {
        return None;
    }
    let mut file = dist.join(relative);
    let exact = decoded.starts_with("/.exact/");
    if exact && file.is_dir() {
        file = file.join("index.html");
    }
    let root = dist.canonicalize().ok()?;
    let file = file.canonicalize().ok()?;
    if !public_path(file.strip_prefix(&root).ok()?) || !file.is_file() {
        return None;
    }
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    if extension.eq_ignore_ascii_case("html") && !exact {
        return None;
    }
    // The auth callback page (LLP 1069.006 D4): one page at exactly this path.
    if served_route(&root, &file).as_deref() == Some(callback) {
        return Some((file.clone(), content_type("html")));
    }
    Some((file.clone(), content_type(extension)))
}

/// `file`'s path in the canonical tree at `root`, `/`-led: what a request
/// spelt with doubled or trailing slashes (`/oauth//callback`) resolves to.
pub(crate) fn served_route(root: &Path, file: &Path) -> Option<String> {
    let parts: Vec<_> = file
        .strip_prefix(root)
        .ok()?
        .iter()
        .map(|p| p.to_string_lossy())
        .collect();
    Some(format!("/{}", parts.join("/")))
}

/// Hidden build files are private; the two root namespaces are public routes.
pub(crate) fn public_path(path: &Path) -> bool {
    path.components().enumerate().all(|(i, part)| {
        let std::path::Component::Normal(part) = part else {
            return false;
        };
        let part = part.to_string_lossy();
        !part.starts_with('.') || i == 0 && matches!(&*part, ".exact" | ".well-known")
    })
}

pub(crate) fn percent_decode(path: &str, allow_slash: bool) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            let byte = u8::from_str_radix(hex, 16).ok()?;
            if (!allow_slash && byte == b'/') || byte == 0 {
                return None;
            }
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A rooted path to one of the app's own files, as the web's data module
/// fetches one with no grant (`/assets/` in host/web-js/admission.js): every
/// segment letters, digits, `_` and `-`, the last with one extension. The
/// part after `/assets/`, or `None`; no `.`, `..` or query can match.
pub(crate) fn own_asset(url: &str) -> Option<&str> {
    let path = url.strip_prefix("/assets/")?;
    let word = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let (dirs, last) = path
        .rsplit_once('/')
        .map_or((None, path), |(d, l)| (Some(d), l));
    let (stem, extension) = last.split_once('.')?;
    let dirs_ok = dirs.is_none_or(|d| d.split('/').all(word));
    let extension_ok =
        !extension.is_empty() && extension.bytes().all(|b| b.is_ascii_alphanumeric());
    (dirs_ok && word(stem) && extension_ok).then_some(path)
}

/// The answer to a render's GET of `path` under the app's `assets`
/// directory: the file with its type, else 404 as a static server answers,
/// or refused when it is over `limit` bytes, the request's ceiling.
/// `path` stays inside the directory by its segments alone, and a link in
/// it is followed as the page's own server follows it: a build or test
/// sandbox stages each of the app's files as a link out of the directory.
pub(crate) fn asset_response(assets: &Path, path: &str, limit: usize) -> Outcome {
    let missing = Outcome::Response(exact_runner::Response {
        status: 404,
        headers: Vec::new(),
        body: Vec::new(),
    });
    let relative = Path::new(path);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return missing;
    }
    let file = assets.join(relative);
    let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
    match read_within(&file, limit) {
        Ok(Some(body)) => Outcome::Response(exact_runner::Response {
            status: 200,
            headers: vec![("content-type".into(), content_type(extension).into())],
            body,
        }),
        Ok(None) => crate::executor::over_limit(),
        Err(_) => missing,
    }
}

/// `file`'s bytes, or none when it is over `limit`: one whose size is over is
/// not read, and one that grows is read no further than a byte past it.
fn read_within(file: &Path, limit: usize) -> std::io::Result<Option<Vec<u8>>> {
    let file = std::fs::File::open(file)?;
    let size = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
    if size > limit {
        return Ok(None);
    }
    let mut body = Vec::with_capacity(size);
    file.take(limit as u64 + 1).read_to_end(&mut body)?;
    Ok((body.len() <= limit).then_some(body))
}

/// The media type of a file with this extension, in any letter case. Bun's
/// server names the same for each extension it knows (`WEB_CONTENT_TYPES`,
/// host/web/serve.mjs).
pub(crate) fn content_type(extension: &str) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "wgsl" => "text/wgsl",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "plan" => "application/vnd.exact.plan",
        "model" => "application/vnd.exact.model",
        "tex" => "application/vnd.exact.texture",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "vtt" => "text/vtt",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_miss_is_a_file_where_its_extension_has_a_type_and_a_page_otherwise() {
        for (path, file) in [
            ("/favicon.ico", true),
            ("/clips/intro.MP4", true),
            ("/assets/ship.model", true),
            ("/notes.md", false),
            ("/notes.MD", false),
            ("/old.html", false),
            ("/old.Html", false),
            ("/post/8", false),
            ("/v1.2", false),
            ("/.md", false),
        ] {
            assert_eq!(asset_shaped(path), file, "{path}");
        }
    }

    #[test]
    fn an_extension_names_its_type_in_any_letter_case() {
        assert_eq!(content_type("MP4"), content_type("mp4"));
        assert_eq!(content_type("Svg"), content_type("svg"));
        assert_ne!(content_type("MP4"), "application/octet-stream");
    }

    #[test]
    fn build_intermediates_are_neither_served_nor_compressed() {
        let dist = std::env::temp_dir().join(format!("exact-render-hidden-{}", std::process::id()));
        struct Remove(PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
        std::fs::create_dir_all(&dist).unwrap();
        let _remove = Remove(dist.clone());
        for name in [
            ".gen/plan.map.json",
            ".git/config",
            ".env",
            "assets/.hidden/data.json",
            ".exact/.env",
            ".well-known/.env",
            "assets/.exact/private.json",
            ".exact/auth/callback/index.html",
            ".exact/install/index.html",
            ".well-known/assetlinks.json",
            "assets/app.js",
        ] {
            let path = dist.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "private").unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dist.join(".gen"), dist.join("intermediates")).unwrap();
            std::os::unix::fs::symlink(&dist, dist.join("loop")).unwrap();
            std::os::unix::fs::symlink(dist.join("assets/app.js"), dist.join("alias.js")).unwrap();
            assert!(static_file(&dist, "/intermediates/plan.map.json", AUTH_CALLBACK).is_none());
            assert!(static_file(&dist, "/alias.js", AUTH_CALLBACK).is_some());
        }
        for path in [
            "/.gen/plan.map.json",
            "/%2egen/plan.map.json",
            "/.git/config",
            "/.env",
            "/assets/.hidden/data.json",
            "/assets/%2Ehidden/data.json",
            "/../.env",
            "/.exact/.env",
            "/.well-known/.env",
            "/assets/.exact/private.json",
            "/.exact/../.gen/plan.map.json",
            "/.exact/%2e%2e/.gen/plan.map.json",
        ] {
            assert!(static_file(&dist, path, AUTH_CALLBACK).is_none(), "{path}");
        }
        for path in [
            "/.exact/auth/callback",
            "/.exact/install/",
            "/.well-known/assetlinks.json",
            "/assets/app.js",
        ] {
            assert!(static_file(&dist, path, AUTH_CALLBACK).is_some(), "{path}");
        }
        let compressed = crate::encode::files(&dist);
        assert_eq!(compressed.len(), 2, "{compressed:?}");
        assert!(compressed.contains(
            &dist
                .join(".well-known/assetlinks.json")
                .canonicalize()
                .unwrap()
        ));
        assert!(compressed.contains(&dist.join("assets/app.js").canonicalize().unwrap()));
    }

    #[test]
    fn the_auth_callback_page_is_html_at_the_path_routes_json_names() {
        let dist =
            std::env::temp_dir().join(format!("exact-render-callback-{}", std::process::id()));
        std::fs::create_dir_all(dist.join("oauth")).unwrap();
        struct Remove(PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
        let _remove = Remove(dist.clone());
        assert_eq!(auth_callback(&dist), AUTH_CALLBACK);
        std::fs::write(
            dist.join("routes.json"),
            r#"{"routes":[],"authCallback":"/oauth/return"}"#,
        )
        .unwrap();
        std::fs::write(dist.join("oauth/return"), "<!doctype html>").unwrap();
        std::fs::write(dist.join("oauth/return.js"), "").unwrap();
        let callback = auth_callback(&dist);
        assert_eq!(callback, "/oauth/return");
        assert_eq!(
            static_file(&dist, "/oauth/return", &callback).unwrap().1,
            content_type("html")
        );
        assert_eq!(
            static_file(&dist, "/oauth/return.js", &callback).unwrap().1,
            content_type("js")
        );
        assert_eq!(
            static_file(&dist, "/oauth/return", AUTH_CALLBACK)
                .unwrap()
                .1,
            "application/octet-stream"
        );
        // A path the schema refuses names no callback: Exact's own stays.
        for bad in [
            "oauth/return",
            "/oauth/return/",
            "/oauth//return",
            "/oauth/../return",
            "/oauth/return.html",
            "/index.html",
            "/assets",
            "/deck/return",
            "/__dev/inspect",
            "/__exact",
            "/.exact/return",
            "/Assets/return",
            "/DECK/return",
            "/.Exact/return",
            "/__Dev/inspect",
            "/__Exact/trace",
        ] {
            std::fs::write(
                dist.join("routes.json"),
                format!(r#"{{"routes":[],"authCallback":{bad:?}}}"#),
            )
            .unwrap();
            assert_eq!(auth_callback(&dist), AUTH_CALLBACK, "{bad}");
        }
        std::fs::write(
            dist.join("routes.json"),
            r#"{"routes":[],"authCallback":"/v1.2/oauth"}"#,
        )
        .unwrap();
        assert_eq!(auth_callback(&dist), "/v1.2/oauth");
    }

    #[test]
    fn base_reads_and_validates_mount_path_from_routes_json() {
        let dist = std::env::temp_dir().join(format!("exact-render-base-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dist);
        std::fs::create_dir_all(&dist).unwrap();
        struct Remove(PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _remove = Remove(dist.clone());
        assert_eq!(base(&dist).unwrap(), "/");
        std::fs::write(dist.join("routes.json"), r#"{"routes":[]}"#).unwrap();
        assert_eq!(base(&dist).unwrap(), "/");
        for good in ["/", "/app/", "/sub/app/", "/v1.2/app/"] {
            std::fs::write(
                dist.join("routes.json"),
                format!(r#"{{"routes":[],"base":{good:?}}}"#),
            )
            .unwrap();
            assert_eq!(base(&dist).unwrap(), good, "{good}");
        }
        for bad in [
            "",
            "app/",
            "/app",
            "//",
            "/app//sub/",
            "/./",
            "/app/./",
            "/../",
            "/app/../",
            "/app?q=1/",
            "/app#x/",
            "/app /",
        ] {
            std::fs::write(
                dist.join("routes.json"),
                format!(r#"{{"routes":[],"base":{bad:?}}}"#),
            )
            .unwrap();
            assert!(base(&dist).is_err(), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod own_asset_tests {
    use super::{asset_response, own_asset};
    use crate::executor::answered;
    use exact_runner::{FailureKind, Outcome};

    /// More than any file here holds.
    const LIMIT: usize = 1 << 20;

    #[test]
    fn a_rooted_asset_path_is_the_part_after_assets() {
        assert_eq!(own_asset("/assets/a.json"), Some("a.json"));
        assert_eq!(own_asset("/assets/items/a.json"), Some("items/a.json"));
        assert_eq!(
            own_asset("/assets/content/en/how-to-choose_2.json"),
            Some("content/en/how-to-choose_2.json")
        );
    }

    #[test]
    fn no_other_path_is_an_asset() {
        for url in [
            "/assets/../app.plan",
            "/assets/items/../../app.plan",
            "/assets/./a.json",
            "/assets//a.json",
            "/assets/a.json?v=1",
            "/assets/a.json#top",
            "/assets/a.b.json",
            "/assets/.json",
            "/assets/a.",
            "/assets/a",
            "/assets/",
            "assets/a.json",
            "/api/a.json",
            "https://example.com/assets/a.json",
            "/assets/a%2e%2e/b.json",
            "/assets/a\\b.json",
        ] {
            assert_eq!(own_asset(url), None, "{url}");
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("exact-render-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets/items")).unwrap();
        dir
    }

    #[test]
    fn a_file_is_answered_with_its_type_and_a_missing_one_is_404() {
        let dir = scratch("answer");
        std::fs::write(dir.join("assets/items/a.json"), br#"{"name":"Alpha"}"#).unwrap();
        let found = answered(asset_response(&dir.join("assets"), "items/a.json", LIMIT));
        assert_eq!(found.status, 200);
        assert_eq!(found.body, br#"{"name":"Alpha"}"#);
        assert_eq!(
            found.headers,
            vec![("content-type".to_string(), "application/json".to_string())]
        );
        let missing = answered(asset_response(&dir.join("assets"), "items/b.json", LIMIT));
        assert_eq!((missing.status, missing.body.len()), (404, 0));
        let no_dir = answered(asset_response(&dir.join("absent"), "items/a.json", LIMIT));
        assert_eq!(no_dir.status, 404);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A file at the request's ceiling is answered; one byte past it is
    /// refused, as the core refuses an HTTP response over it.
    #[test]
    fn a_file_over_the_requests_ceiling_is_refused() {
        let dir = scratch("ceiling");
        std::fs::write(dir.join("assets/items/a.json"), br#"{"name":"Alpha"}"#).unwrap();
        let at = answered(asset_response(&dir.join("assets"), "items/a.json", 16));
        assert_eq!((at.status, at.body.len()), (200, 16));
        let over = asset_response(&dir.join("assets"), "items/a.json", 15);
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
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A sandbox that stages each input as a link (Bazel's processwrapper
    /// sandbox) links every asset to a file outside the directory.
    #[cfg(unix)]
    #[test]
    fn a_file_staged_as_a_link_is_answered() {
        let dir = scratch("link");
        std::fs::write(dir.join("staged.json"), br#"{"name":"Alpha"}"#).unwrap();
        std::os::unix::fs::symlink(dir.join("staged.json"), dir.join("assets/items/a.json"))
            .unwrap();
        let found = answered(asset_response(&dir.join("assets"), "items/a.json", LIMIT));
        assert_eq!(
            (found.status, found.body),
            (200, br#"{"name":"Alpha"}"#.to_vec())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_path_that_leaves_the_directory_is_404() {
        let dir = scratch("leave");
        std::fs::write(dir.join("secret.json"), b"{}").unwrap();
        for path in [
            "../secret.json",
            "items/../../secret.json",
            "/etc/hostname",
            "",
            "items",
        ] {
            assert_eq!(
                answered(asset_response(&dir.join("assets"), path, LIMIT)).status,
                404,
                "{path}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
