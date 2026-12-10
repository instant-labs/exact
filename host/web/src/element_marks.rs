//! Style-derived `data-exact-*` marks so base sheets and companion runtime modules
//! match semantic attributes instead of `[style*=]` or `[style$=]` selectors.
use exact_kernel::{SortedMap, StyleId};

pub(crate) fn insert_style_marks(
    style: &exact_kernel::StyleProps,
    out: &mut SortedMap<String, String>,
) {
    if has_hit_slop(style) {
        out.insert("data-exact-hit-slop".into(), String::new());
    }
    let press_words = press_tokens(style, false);
    if !press_words.is_empty() {
        out.insert("data-exact-press".into(), press_words.join(" "));
    }
    if let Some(timeline) = timeline_mark(style, false) {
        out.insert("data-exact-timeline".into(), timeline.into());
    }
    if has_clock(style) {
        out.insert("data-exact-clock".into(), String::new());
    }
    if let Some(state) = anim_state_mark(style) {
        out.insert("data-exact-anim-state".into(), state.into());
    }
    if has_drag_timeline(style) {
        out.insert("data-exact-drag-timeline".into(), String::new());
    }
    if has_scroll_timeline(style) {
        out.insert("data-exact-scroll-timeline".into(), String::new());
    }
    if has_view_timeline(style) {
        out.insert("data-exact-view-timeline".into(), String::new());
    }
    if has_layout_transition(style) {
        out.insert("data-exact-layout-transition".into(), String::new());
    }
    if has_exit_animation(style) {
        out.insert("data-exact-exit-animation".into(), String::new());
    }
    if has_fit(style) {
        out.insert("data-exact-fit".into(), String::new());
    }
    if has_symbol_effect(style) {
        out.insert("data-exact-symbol-effect".into(), String::new());
    }
}

pub(crate) fn has_hit_slop(style: &exact_kernel::StyleProps) -> bool {
    [
        StyleId::HitSlopTop,
        StyleId::HitSlopRight,
        StyleId::HitSlopBottom,
        StyleId::HitSlopLeft,
    ]
    .into_iter()
    .any(|id| style.mask.has(id))
}

pub(crate) fn press_tokens(
    style: &exact_kernel::StyleProps,
    bound_press_translate: bool,
) -> Vec<&'static str> {
    let shift =
        bound_press_translate || style.mask.union(style.written).has(StyleId::PressTranslate);
    let mut tokens = Vec::new();
    if crate::css::press_composes(style) {
        tokens.push("scale");
    }
    if style.mask.has(StyleId::PressTranslate) {
        tokens.push("translate");
    }
    if shift && style.mask.has(StyleId::Translate) {
        tokens.push("base-translate");
    }
    if style.mask.has(StyleId::PressOpacity) {
        tokens.push("opacity");
    }
    if style.mask.has(StyleId::PressOpacityTo) {
        tokens.push("opacity-to");
    }
    if style.mask.has(StyleId::PressBackgroundColor) {
        tokens.push("bg");
    }
    if style.mask.has(StyleId::PressColor) {
        tokens.push("color");
    }
    tokens
}

pub(crate) fn timeline_mark(
    style: &exact_kernel::StyleProps,
    css_named: bool,
) -> Option<&'static str> {
    if !style.mask.has(StyleId::AnimationTimeline) {
        return None;
    }
    match style.get(StyleId::AnimationTimeline) {
        exact_kernel::RowValue::AnimationTimeline(t) => {
            if t.clock().is_some() {
                None
            } else if t.is_none() {
                Some("none")
            } else if t.anonymous().is_some() {
                Some("css")
            } else if t.0.is_some() {
                Some(if css_named { "css" } else { "name" })
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn has_clock(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::AnimationTimeline)
        && matches!(
            style.get(StyleId::AnimationTimeline),
            exact_kernel::RowValue::AnimationTimeline(t) if t.clock().is_some()
        )
}

pub(crate) fn anim_state_mark(style: &exact_kernel::StyleProps) -> Option<&'static str> {
    if !style.mask.has(StyleId::Animation) {
        return None;
    }
    match style.get(StyleId::Animation) {
        exact_kernel::RowValue::Animations(a)
            if !a.0.is_empty() && a.0.iter().any(|entry| entry.paused) =>
        {
            Some(if a.0.iter().any(|entry| !entry.paused) {
                "running"
            } else {
                "paused"
            })
        }
        _ => None,
    }
}

pub(crate) fn has_drag_timeline(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::DragTimeline)
        && matches!(
            style.get(StyleId::DragTimeline),
            exact_kernel::RowValue::DragTimeline(d) if d.name.is_some()
        )
}

pub(crate) fn has_scroll_timeline(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::ScrollTimelineName)
        && matches!(
            style.get(StyleId::ScrollTimelineName),
            exact_kernel::RowValue::TimelineName(n) if n.0.is_some()
        )
}

pub(crate) fn has_view_timeline(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::ViewTimelineName)
        && matches!(
            style.get(StyleId::ViewTimelineName),
            exact_kernel::RowValue::TimelineName(n) if n.0.is_some()
        )
}

pub(crate) fn has_layout_transition(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::LayoutTransition)
        && matches!(
            style.get(StyleId::LayoutTransition),
            exact_kernel::RowValue::Transitions(t) if crate::css::layout_transition_css(t).is_some()
        )
}

pub(crate) fn has_exit_animation(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::ExitAnimation)
        && matches!(
            style.get(StyleId::ExitAnimation),
            exact_kernel::RowValue::Animations(a) if !a.0.is_empty()
        )
}

pub(crate) fn has_fit(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::Fit)
        && matches!(
            style.get(StyleId::Fit),
            exact_kernel::RowValue::Enum(kind) if kind != "none"
        )
}

pub(crate) fn has_symbol_effect(style: &exact_kernel::StyleProps) -> bool {
    style.mask.has(StyleId::SymbolEffect)
        && matches!(
            style.get(StyleId::SymbolEffect),
            exact_kernel::RowValue::Enum(kind) if matches!(kind, "bounce" | "pulse" | "scale")
        )
}
