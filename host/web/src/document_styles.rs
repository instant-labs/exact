//! Deduplicated `.xdN` per-page style interning for served HTML so the document
//! writer emits zero inline `style="..."` attributes under strict CSP
//! (`style-src-attr 'none'`).

use super::{DocumentError, StyleRewrite};
use crate::document_keys::attribute;
use exact_kernel::ViewId;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

/// Interner for residual per-element SSR declarations, emitted as `.xdN`
/// rules in `<style data-exact-dyn>` so served HTML carries zero `style="..."`
/// attributes under strict CSP `style-src-attr 'none'`.
#[derive(Default)]
pub(super) struct PageStyles {
    by_css: HashMap<String, usize>,
    rules: Vec<String>,
}

impl PageStyles {
    pub(super) fn intern(&mut self, css: &str) -> String {
        let normalized = css.trim();
        let id = if let Some(&existing) = self.by_css.get(normalized) {
            existing
        } else {
            let next = self.rules.len() + 1;
            self.by_css.insert(normalized.to_owned(), next);
            self.rules.push(normalized.to_owned());
            next
        };
        format!("xd{id}")
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub(super) fn css(&self) -> String {
        let mut out = String::new();
        for (idx, decls) in self.rules.iter().enumerate() {
            let safe = decls.replace("</", "<\\/");
            let _ = write!(out, "#exact-root#exact-root .xd{}{{{safe}}}", idx + 1);
        }
        out
    }
}

/// Extract and unescape residual CSS written as ` style="..."` by `Writing::style`.
fn extract_rewritten_style(buf: &str) -> Option<String> {
    let body = buf.trim().strip_prefix("style=\"")?.strip_suffix('"')?;
    if body.is_empty() {
        return None;
    }
    if !body.contains('&') {
        return Some(body.to_owned());
    }
    Some(
        body.replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&#13;", "\r")
            .replace("&amp;", "&"),
    )
}

/// Write an element's attributes to `out`, interning any residual `style`
/// declarations into `page_styles` as a `.xdN` class token merged into `class`.
pub(super) fn write_open_attrs(
    out: &mut String,
    page_styles: &mut PageStyles,
    runtime: Option<StyleRewrite<'_>>,
    id: ViewId,
    element: &str,
    attrs: &[(String, Option<String>)],
) -> Result<(), DocumentError> {
    let class = attrs.iter().find(|(n, _)| n == "class");
    let class = class.and_then(|(_, value)| value.as_deref());
    let mut dyn_class: Option<String> = None;
    for (name, value) in attrs {
        if name == "style" {
            if let Some(css) = value.as_deref().filter(|s| !s.trim().is_empty()) {
                let residual = if let Some(rewrite) = runtime {
                    let mut buf = String::new();
                    if rewrite(class, css, &mut buf) {
                        extract_rewritten_style(&buf)
                    } else {
                        Some(css.to_owned())
                    }
                } else {
                    Some(css.to_owned())
                };
                if let Some(residual) = residual.filter(|s| !s.trim().is_empty()) {
                    dyn_class = Some(page_styles.intern(&residual));
                }
            }
        }
    }
    let mut emitted_class = false;
    for (name, value) in attrs {
        if name == "style" {
            continue;
        }
        // The runtime's form (`page::for_runtime_pair`): a link keeps an
        // empty `data-view`, no other element one.
        if runtime.is_some() && name == "data-view" {
            if element == "a" {
                out.push_str(" data-view");
            }
            continue;
        }
        if name == "class" {
            emitted_class = true;
            let existing = value.as_deref().unwrap_or_default();
            let combined: Cow<'_, str> = match &dyn_class {
                Some(xd) if existing.is_empty() => Cow::Borrowed(xd.as_str()),
                Some(xd) => Cow::Owned(format!("{existing} {xd}")),
                None => Cow::Borrowed(existing),
            };
            attribute(out, name, &combined).map_err(|reason| DocumentError {
                view: id,
                reason: format!("attribute `{name}`: {reason}"),
            })?;
            continue;
        }
        attribute(out, name, value.as_deref().unwrap_or_default()).map_err(|reason| {
            DocumentError {
                view: id,
                reason: format!("attribute `{name}`: {reason}"),
            }
        })?;
    }
    if let Some(xd) = &dyn_class {
        if !emitted_class {
            attribute(out, "class", xd).map_err(|reason| DocumentError {
                view: id,
                reason: format!("attribute `class`: {reason}"),
            })?;
        }
    }
    Ok(())
}
