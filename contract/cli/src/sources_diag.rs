use super::*;

/// `use A, B from "path"` as a refusal names it.
pub(super) fn described(u: &UseDecl) -> String {
    let names = u
        .names
        .iter()
        .map(|n| n.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    format!("`use {names} from \"{}\"`", u.path)
}

pub(super) fn unknown(u: &UseDecl, n: &UseName, from: &Scope) -> CompileError {
    let mut choices = Vec::new();
    for (kind, label) in [
        (Kind::Component, "components"),
        (Kind::Call, "shapes and functions"),
        (Kind::Style, "styles"),
        (Kind::Decoration, "decorations"),
        (Kind::Atom, "atoms"),
        (Kind::Keyframes, "keyframes"),
        (Kind::Timeline, "timelines"),
    ] {
        let mut names: Vec<_> = from
            .names
            .keys()
            .filter(|(k, _)| *k == kind)
            .map(|(_, name)| format!("`{name}`"))
            .collect();
        names.sort();
        if !names.is_empty() {
            choices.push(format!("{label}: {}", names.join(", ")));
        }
    }
    let available = if choices.is_empty() {
        "this file declares nothing that can be used".to_owned()
    } else {
        format!("available {}", choices.join("; "))
    };
    name_error(
        "contract-use-unknown",
        format!(
            "`{}` declares no component, shape, style, function, keyframes, or timeline `{}`; {available}",
            u.path, n.name
        ),
        n.span,
    )
}

pub(crate) fn name_error(id: &str, message: String, span: Span) -> CompileError {
    CompileError {
        pass: "use",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    }
}

pub(super) fn use_error(id: &str, message: String, u: &UseDecl) -> CompileError {
    name_error(id, message, u.span)
}
