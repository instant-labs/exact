//! Compile-time checks for the `defer` attribute.

use crate::{err, LowerError};
use contract_syntax::{Attr, Expr};

/// A body built when it is first needed (`defer`): `open` on a `dialog`, or on a node with a
/// literal `popover`, whose body the platform shows only once it opens, builds it on its first
/// opening, or when its invoker is pressed or focused, and `idle` once the page is idle; `shown`,
/// on any node, builds it when the node is first drawn, adopting the body a server wrote.
pub(crate) fn check(tag: &str, attrs: &[Attr]) -> Result<(), LowerError> {
    let Some(a) = attrs.iter().find(|a| a.name == "defer") else {
        return Ok(());
    };
    if !matches!(&a.value, Expr::Str(v, _) if v == "open" || v == "idle" || v == "shown") {
        return err(
            "lower-defer",
            "`defer` is written `defer=\"open\"`, `defer=\"idle\"` or `defer=\"shown\"`, a literal: whether a body is in the app's first script is the build's",
            a.span,
        );
    }
    if matches!(&a.value, Expr::Str(v, _) if v == "shown") {
        return Ok(());
    }
    let popover = attrs
        .iter()
        .any(|b| b.name == "popover" && matches!(b.value, Expr::Str(..)));
    if tag != "dialog" && !popover {
        return err(
            "lower-defer",
            "`defer` is admitted on a `dialog` or a node with a literal `popover` only: a body built when it is first needed must be one the page shows only once it opens",
            a.span,
        );
    }
    Ok(())
}
