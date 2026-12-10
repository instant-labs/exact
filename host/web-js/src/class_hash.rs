//! Deterministic FNV-1a content-addressed static CSS class names (`c_<hash8>`
//! for `#exact-root#exact-root` rules and `ci_<hash8>` for inline `<symbol>`
//! shadow-tree rules) with deterministic prefix-collision extension.

use std::collections::HashMap;

/// Dual FNV-1a 64-bit hash of `css`, returning 32 lowercase hex chars.
fn css_hash32(css: &str) -> String {
    let fnv = |basis: u64| {
        css.bytes()
            .fold(basis, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
    };
    format!(
        "{:016x}{:016x}",
        fnv(0xcbf29ce484222325),
        fnv(0x84222325cbf29ce4)
    )
}

/// Deterministic content-addressed CSS class name for static rule `css`.
/// Regular `#exact-root#exact-root` rules use `c_<hash8>`; inline `<symbol>`
/// rules use `ci_<hash8>` so the two namespaces are strictly disjoint.
#[allow(dead_code)]
pub(crate) fn class_name(css: &str, inline: bool) -> String {
    let prefix = if inline { "ci_" } else { "c_" };
    let digest = css_hash32(css);
    format!("{prefix}{}", &digest[..8])
}

/// Allocate a collision-checked content-addressed class name for `css`,
/// extending to 12 hex chars (then 32, then numeric suffix) on prefix collision.
pub(crate) fn alloc_class_name(
    css: &str,
    inline: bool,
    used_names: &mut HashMap<String, String>,
) -> String {
    let prefix = if inline { "ci_" } else { "c_" };
    let digest = css_hash32(css);
    for len in [8usize, 12, 32] {
        let cand = format!("{prefix}{}", &digest[..len]);
        match used_names.get(&cand) {
            Some(existing) if existing == css => return cand,
            None => {
                used_names.insert(cand.clone(), css.to_string());
                return cand;
            }
            Some(_) => continue,
        }
    }
    let mut n = 1u32;
    loop {
        let cand = format!("{prefix}{digest}_{n}");
        if !used_names.contains_key(&cand) {
            used_names.insert(cand.clone(), css.to_string());
            return cand;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn content_addressed_classes_are_stable_across_prior_insertions() {
        let base = contract::compile(
            "component App\n  view\n    column padding=8\n      text \"Keep\" color=\"#123456\" padding=12 testId=\"target\"\n",
        )
        .unwrap();
        let shifted = contract::compile(
            "component App\n  view\n    column padding=8\n      text \"Added\" color=\"#abcdef\" padding=4 testId=\"inserted\"\n      text \"Keep\" color=\"#123456\" padding=12 testId=\"target\"\n",
        )
        .unwrap();
        let out_base = crate::emit::emit(&base, false, false).unwrap();
        let out_shifted = crate::emit::emit(&shifted, false, false).unwrap();

        let class_for = |out: &crate::emit::Output, testid: &str| -> String {
            let table: serde_json::Value = serde_json::from_str(&out.nodes).unwrap();
            table["nodes"]
                .as_object()
                .unwrap()
                .values()
                .find(|entry| {
                    entry["attrs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|pair| pair[0] == "data-testid" && pair[1] == testid)
                })
                .unwrap()["class"]
                .as_str()
                .unwrap()
                .to_string()
        };

        let base_cls = class_for(&out_base, "target");
        let shifted_cls = class_for(&out_shifted, "target");
        let added_cls = class_for(&out_shifted, "inserted");
        assert!(
            base_cls.starts_with("c_") && base_cls.len() == 10,
            "{base_cls}"
        );
        assert_eq!(
            base_cls, shifted_cls,
            "inserting a styled node before target must not renumber its class"
        );
        assert_ne!(added_cls, shifted_cls);
        assert!(
            out_base.js.contains(&format!("\"{base_cls}\"")),
            "{}",
            out_base.js
        );
        assert!(
            out_shifted.js.contains(&format!("\"{shifted_cls}\"")),
            "{}",
            out_shifted.js
        );
        assert!(
            out_base.css.contains(&format!(".{base_cls}{{")),
            "{}",
            out_base.css
        );
        assert!(
            out_shifted.css.contains(&format!(".{shifted_cls}{{")),
            "{}",
            out_shifted.css
        );

        // Static class rules inside `#exact-root#exact-root{...}` must be sorted lexicographically.
        let root_rules = out_shifted
            .css
            .split_once("#exact-root#exact-root{")
            .and_then(|(_, rest)| rest.split_once("}}"))
            .map(|(block, _)| block)
            .expect(&out_shifted.css);
        let names: Vec<&str> = root_rules
            .split('.')
            .skip(1)
            .filter_map(|part| part.split('{').next())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(
            names, sorted,
            "static CSS rules must be emitted in sorted class-name order: {root_rules}"
        );
    }
}
