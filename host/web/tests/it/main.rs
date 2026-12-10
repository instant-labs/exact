//! The web host's integration tests: one binary, so one link and one launch.

mod again;
mod agent;
mod animation;
mod aria;
mod borders;
mod canvas;
mod collection;
mod decoding;
mod dev;
mod dev_fullscreen;
mod document;
mod height;
mod height_drag;
mod holds;
mod host;
mod icon_rule;
mod lengths;
mod listed;
mod lists;
mod looks;
mod modes;
mod namespace;
mod navigation;
mod output_freeze;
mod page;
mod paint_order;
mod pan_release;
mod parity;
mod presence;
mod projection;
mod request;
mod request_refusal;
mod spacing;
mod springs;
mod surface_record;
mod symbol_color;
mod tables;
mod tint;
mod transform_drag;
mod video;

/// An empty directory `<name>-<pid>` under the temp dir, removed when dropped.
struct TestDir(std::path::PathBuf);

impl TestDir {
    fn new(name: &str) -> TestDir {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TestDir(dir)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Resolve the `.xdN` declarations carried by an element's opening tag from `Document::held`.
pub(crate) fn dyn_style_for<'a>(open: &str, held: &'a str) -> &'a str {
    let Some((_, tail)) = open.split_once("class=\"") else {
        return "";
    };
    let Some((classes, _)) = tail.split_once('"') else {
        return "";
    };
    let Some(xd) = classes
        .split_ascii_whitespace()
        .find(|c| c.starts_with("xd") && c[2..].bytes().all(|b| b.is_ascii_digit()))
    else {
        return "";
    };
    let needle = format!(".{xd}{{");
    let Some((_, rest)) = held.split_once(&needle) else {
        return "";
    };
    rest.split_once('}').map(|(css, _)| css).unwrap_or("")
}

impl std::ops::Deref for TestDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}
