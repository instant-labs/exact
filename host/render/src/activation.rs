//! A page's activation (LLP 1071 D6): the route's, or for an undeclared
//! route the one its render implies (LLP 1048.007 D1).

use exact_plan::Plan;
use exact_web::document::route_at;
use std::sync::Mutex;

/// The page's activation (LLP 1071 D6) and, for one that waits for the
/// reader, its viewport comparisons ([`Rendered::wake`]): the route's,
/// unless a partial document or a continuous handler needs the host's
/// ordinary boot. An undeclared route waits when its render left the
/// runtime nothing to do before the reader acts (LLP 1048.007 D1, as
/// `render.mjs` `infer` decides it): nothing in the plan only the runtime
/// keeps (`exact_runner::activation`), no answer pending, no stream to
/// subscribe again, nothing due on the clock, no handler the capture script
/// can neither replay nor wake for. Such a page is `idle` instead when the
/// plan offers tools to a browser's agent, which only the runtime registers.
pub(crate) fn activation(
    plan: &Plan,
    location: &str,
    state: &exact_runner::Checkpoint,
    handlers: &exact_kernel::SortedMap<exact_kernel::ViewId, Vec<exact_plan::EventKind>>,
    clocked: bool,
    viewport: &exact_runner::Viewport,
    js: bool,
) -> (exact_plan::ActivatePolicy, String) {
    let mut activation = route_at(plan, location)
        .map_or(exact_plan::ActivatePolicy::Inferred, |route| route.activate);
    if activation == exact_plan::ActivatePolicy::Inferred {
        let inference = inference(plan, js);
        let waits = !inference.never_waits()
            && state.pending.is_empty()
            && state.open.is_empty()
            && !clocked
            && exact_runner::activation::waits_with(handlers.values().flatten().copied());
        if waits && inference.tools {
            return (exact_plan::ActivatePolicy::Idle, String::new());
        }
        if let Some(media) = inference.media.as_deref().filter(|_| waits) {
            let wake = if media.is_empty() {
                String::new()
            } else {
                let row = |m: &exact_runner::viewport_reads::Media| {
                    format!(
                        "[{},{}]",
                        serde_json::to_string(&m.query).unwrap_or_default(),
                        m.holds(viewport)
                    )
                };
                format!("[{}]", media.iter().map(row).collect::<Vec<_>>().join(","))
            };
            return (exact_plan::ActivatePolicy::Interaction, wake);
        }
        return (activation, String::new());
    }
    // A partial document needs to finish without waiting for an action, and a
    // handler the capture script can neither replay nor wake for (a pan, a
    // wheel) needs the host's ordinary boot (undeclared: idle on the wasm
    // host, eager on the JavaScript one).
    if activation == exact_plan::ActivatePolicy::Interaction
        && (!state.pending.is_empty()
            || !exact_runner::activation::waits_with(handlers.values().flatten().copied()))
    {
        activation = exact_plan::ActivatePolicy::Inferred;
    }
    let wake = if activation == exact_plan::ActivatePolicy::Interaction
        && inference(plan, js).fullscreen
    {
        r#"[["fullscreen",false]]"#.into()
    } else {
        String::new()
    };
    (activation, wake)
}

/// What an inferred activation reads of a plan ([`activation`]), found once
/// per plan a process renders.
pub(crate) struct Inference {
    /// The plan's viewport comparisons as media queries; `None` when some
    /// reading has none.
    media: Option<Vec<exact_runner::viewport_reads::Media>>,
    /// The plan reads `exactViewport().fullscreen` (LLP 1039 D7).
    fullscreen: bool,
    /// The plan holds something only its runtime keeps.
    kept: bool,
    /// The plan offers tools to a browser's agent: a page that would wait
    /// for the reader is `idle` instead.
    tools: bool,
}

impl Inference {
    /// Whether no undeclared route's page of the plan can wait: then a
    /// server names the entry's preloads in the head it sends before the
    /// render ([`page::preloads_early`]).
    pub(crate) fn never_waits(&self) -> bool {
        self.kept || self.media.is_none()
    }

    /// Whether the plan offers tools to a browser's agent, so an undeclared
    /// route never waits for interaction ([`page::preloads_early`]).
    pub(crate) fn offers_tools(&self) -> bool {
        self.tools
    }
}

pub(crate) fn inference(plan: &Plan, js: bool) -> std::sync::Arc<Inference> {
    static KNOWN: Mutex<Vec<(Plan, bool, std::sync::Arc<Inference>)>> = Mutex::new(Vec::new());
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, _, found)) = known.iter().find(|(p, j, _)| p == plan && *j == js) {
        return std::sync::Arc::clone(found);
    }
    let found = std::sync::Arc::new(Inference {
        media: if js {
            exact_runner::activation::wake_code(plan)
        } else {
            exact_runner::activation::wake(plan)
        },
        fullscreen: exact_runner::viewport_reads::Reads::of_code(plan).reads("fullscreen"),
        kept: exact_runner::activation::runtime_kept(plan),
        tools: exact_runner::activation::offers_tools(plan),
    });
    if known.len() == 4 {
        known.remove(0);
    }
    known.push((plan.clone(), js, std::sync::Arc::clone(&found)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::{ActivatePolicy, EventKind, PaintPolicy, RenderPolicy};

    const AT: &str = "/domain-age-checker";

    /// The activation of a page at a route declared `activate=interaction`
    /// whose render left these handlers and pending answers.
    fn declared_interaction(handlers: &[EventKind], pending: &[&str]) -> ActivatePolicy {
        let mut builder = exact_plan::builder::PlanBuilder::new(0, 0);
        let route = builder.route("age", AT, None, false, false);
        builder.set_route_policy(
            route,
            RenderPolicy::Request,
            ActivatePolicy::Interaction,
            PaintPolicy::Settled,
        );
        let plan = builder.finish().unwrap();
        let state = exact_runner::Checkpoint {
            location: AT.to_owned(),
            pending: pending.iter().map(|name| (*name).to_owned()).collect(),
            ..Default::default()
        };
        let mut on = exact_kernel::SortedMap::new();
        on.insert(1, handlers.to_vec());
        activation(
            &plan,
            AT,
            &state,
            &on,
            false,
            &exact_runner::Viewport::default(),
            false,
        )
        .0
    }

    /// The site chrome's handlers, a mouse's hover and a pointer's down
    /// among them, are all ones the capture script replays, so a declared
    /// `interaction` page that carries them waits.
    #[test]
    fn a_declared_interaction_page_with_hover_handlers_waits() {
        let chrome = [
            EventKind::Press,
            EventKind::Hover,
            EventKind::Focusin,
            EventKind::Focusout,
            EventKind::Key,
            EventKind::Pointerdown,
        ];
        assert_eq!(
            declared_interaction(&chrome, &[]),
            ActivatePolicy::Interaction
        );
    }

    /// A handler the capture script can't replay, or an answer still
    /// pending, needs the host's ordinary boot.
    #[test]
    fn a_declared_interaction_page_with_a_wheel_or_a_pending_answer_starts() {
        assert_eq!(
            declared_interaction(&[EventKind::Press, EventKind::Wheel], &[]),
            ActivatePolicy::Inferred
        );
        assert_eq!(
            declared_interaction(&[EventKind::Press], &["saved"]),
            ActivatePolicy::Inferred
        );
    }
}
