//! Paint facts carried by templates and bindings. Isolation is always decided
//! on the instance tree by paint.js, never on the flattened template tree.
use exact_kernel::{paint_order, NodeFacts, NodeType, PropId, SortedMap, StyleId, StyleProps};
use exact_plan::{BindingKind, BindingsRow, Plan};

/// The CSS value, with NaN for a value outside the row's grammar. Trims CSS
/// Syntax Level 3 §4.2 whitespace (`[\t\n\f\r ]`), matching `StyleValue::auto_i32`.
pub const Z_INDEX: &str = r#"v=>{
  if(v==null)return null;
  const t=typeof v==='string'?v.replace(/^[\t\n\f\r ]+|[\t\n\f\r ]+$/g,''):null;
  if(t==='')return null;
  if(t&&/^(auto|unset)$/i.test(t))return t.toLowerCase();
  const n=typeof v==='number'?v:t&&/^[+-]?\d+$/.test(t)?Number(t):NaN;
  return Number.isInteger(n)&&n>=-2147483648&&n<=2147483647?Math.max(-2147483645,Math.min(2147483645,n)):NaN;
}"#;

const MOTION: [StyleId; 4] = [
    StyleId::Transition,
    StyleId::Animation,
    StyleId::LayoutTransition,
    StyleId::ExitAnimation,
];

/// `motion-words.js`, its one placeholder filled.
pub(super) fn motion_words() -> String {
    include_str!("../motion-words.js").replace(
        "MAX_LINEAR_STOPS",
        &exact_motion::easing::MAX_LINEAR_STOPS.to_string(),
    )
}

/// The transition grammar, its paint policy and the last curve covering layout.
#[allow(clippy::field_reassign_with_default)]
pub(super) fn transitions(words: &str, sampler: &str) -> String {
    exact_motion::link_transitions();
    let properties: std::collections::BTreeMap<_, _> =
        exact_motion::Property::transitionable_properties()
            .flat_map(|p| [p.name(), p.css_name()])
            .chain(["all", "border-color"])
            .filter_map(|name| {
                let transition = exact_motion::Transitions::parse(name).ok()?;
                let mut style = StyleProps::default();
                style.transition = transition;
                style.mask.set(StyleId::Transition);
                Some((name, own(&style).policy))
            })
            .collect();
    include_str!("../transition-paint.js")
        .replace(
            "MAX_TRANSITIONS",
            &exact_motion::MAX_TRANSITIONS.to_string(),
        )
        .replace("WORDS", words)
        .replace("SAMPLER", sampler)
        .replace("LAYOUT_EXTENT", &exact_motion::LAYOUT_EXTENT.to_string())
        .replace("PROPERTIES", &serde_json::to_string(&properties).unwrap())
}

/// Lower the bound row before CSS rewrites the composed properties and springs.
pub(super) fn press_timing_map(
    parser: &str,
    sampler: &str,
    written: bool,
    diagnostic: Option<(&str, &str)>,
) -> String {
    let properties: std::collections::BTreeSet<_> = exact_web::css::PRESS_ROWS
        .into_iter()
        .map(|(_, p)| p.css_name())
        .collect();
    let (args, invalid) = match diagnostic {
        Some((say, view)) => (
            "(v,el)",
            format!("{{{say}(`view ${{{view}(el)}}: invalid press-transition value ${{JSON.stringify(v)}}; unset`);return {written}?'{{}}':null;}}"),
        ),
        None => ("v", format!("return {written}?'{{}}':null;")),
    };
    format!(
        r#"{args}=>{{
            const items={{}}, names={};
            const parsed=({parser})(v,false,(property,duration,delay,curve,spring,easing)=>{{
                const covered=property==null||property==='all'?names:names.filter(p=>p===property);
                if(!covered.length)return;
                let item;
                if(spring){{
                    const {{sample,coefficients}}={sampler};
                    const values=coefficients(spring), timing=values&&sample(values);
                    if(timing){{
                        const [seconds,curve]=timing;
                        item=[seconds*1000,delay*1000,curve];
                    }}
                }}else if(duration+delay>0){{
                    item=[duration*1000,delay*1000,easing(curve,true)];
                }}
                for(const name of covered)items[name]=item;
            }});
            if(!parsed){invalid}
            return parsed.held||({written}&&v!=null)?JSON.stringify(items):null;
        }}"#,
        serde_json::json!(properties)
    )
}

/// Validate a computed `:active transition` on a node with no press paint, journaling invalid values.
pub(super) fn press_timing_check(parser: &str, say: &str, view: &str) -> String {
    format!(
        "(v,el)=>{{if(v!=null&&!({parser})(v,false)){{{say}(`view ${{{view}(el)}}: invalid press-transition value ${{JSON.stringify(v)}}; unset`);}}return null;}}"
    )
}

fn animations(plan: &Plan, words: &str) -> String {
    let names: Vec<_> = plan
        .keyframes
        .iter()
        .filter(|k| {
            exact_motion::Keyframes::parse(plan.str(k.css))
                .is_ok_and(|f| exact_kernel::paint_order::keyframes_stack(&f))
        })
        .map(|k| plan.str(k.name))
        .collect();
    // Insert authored names last. A keyframes named MAX_ANIMATIONS must keep its name.
    include_str!("../animation-paint.js")
        .replace("MAX_ANIMATIONS", &exact_motion::MAX_ANIMATIONS.to_string())
        .replace("WORDS", words)
        .replace("NAMES", &serde_json::to_string(&names).unwrap())
}

fn composed_animation(words: &str) -> String {
    include_str!("../composed-animation.js").replace("WORDS", words)
}

#[derive(Clone, Copy)]
pub enum Parser {
    Transition,
    Animation,
    ComposedAnimation,
    PressTranslate,
}

impl Parser {
    pub(super) fn source(self, plan: &Plan, words: &str, sampler: &str) -> String {
        match self {
            Self::Transition => transitions(words, sampler),
            Self::Animation => animations(plan, words),
            Self::ComposedAnimation => composed_animation(words),
            Self::PressTranslate => unreachable!("pressTranslateParts is a runtime export"),
        }
    }

    pub fn emit(self, plan: &Plan, uses: &mut crate::code::Uses) -> String {
        if matches!(self, Self::PressTranslate) {
            return uses.rt("pressTranslateParts").to_string();
        }
        let words = uses.constant("$motionWords", motion_words);
        // (Only a transition's parser lowers a spring, for a layout row's text)
        let (name, sampler) = match self {
            Self::Transition => (
                "$parseTransition",
                uses.constant("$transitionSpring", crate::style::transition_spring),
            ),
            Self::Animation => ("$animationStacks", String::new()),
            Self::ComposedAnimation => ("$composeAnimation", String::new()),
            Self::PressTranslate => unreachable!(),
        };
        uses.constant(name, || self.source(plan, &words, &sampler))
    }
}

fn own(style: &StyleProps) -> paint_order::Own {
    paint_order::own_from(paint_order::Facts {
        style,
        props: &Default::default(),
        kind: NodeType::View,
        root: false,
        parent_display: None,
        beside_exclusion: false,
        holds_layout_transition: false,
    })
}

// The low bits match the server's paint summary. The higher bits are
// independent inputs: OR-ing a static fact and bound facts cannot clear a
// different row's contribution. paint.js reads this one compact vocabulary.
const POSITION: u32 = 1;
const STACK: u32 = 2;
const POLICY: u32 = 4;
const OUTSIDE: u32 = 8;
const ISOLATION: u32 = 64;
const ROOT: u32 = 128;
const LAYOUT: u32 = 256;
const ABSOLUTE: u32 = 512;
const WRAP: u32 = 1024;
const TEXT: u32 = 2048;
const FLEX: u32 = 4096;
const CONTROL: u32 = 8192;
const BUTTON: u32 = 16384;
const GLASS: u32 = 32768;
const DISABLED: u32 = 65536;
const DIM: u32 = 131072;

pub fn attributes(node: &NodeFacts<'_>, attrs: &mut SortedMap<String, String>) {
    let (bits, z) = facts(node);
    attrs.insert("data-exact-f".into(), bits.to_string());
    if bits & ISOLATION != 0 {
        attrs.insert("data-exact-own-isolation".into(), String::new());
    }
    if let Some(z) = z {
        attrs.insert("data-exact-zi".into(), z.to_string());
    }
}

/// Static paint-fact bitfield and clamped authored `z-index` for `node`,
/// computed from `kernel/src/paint_order.rs` as the one definition.
pub fn facts(node: &NodeFacts<'_>) -> (u32, Option<i32>) {
    let s = node.style;
    let mut authored = s.clone();
    for row in MOTION
        .into_iter()
        .chain([StyleId::ZIndex, StyleId::PressTranslate])
    {
        authored.mask.clear(row);
    }
    let mut policy = StyleProps::default();
    for row in MOTION
        .into_iter()
        .chain([StyleId::TintColor, StyleId::PressTranslate])
    {
        if s.mask.has(row) {
            policy.mask.set(row);
        }
    }
    policy.transition = s.transition.clone();
    policy.animation = s.animation.clone();
    let host = paint_order::own_from(paint_order::Facts {
        style: &policy,
        props: node.props,
        // A control's policy depends on three independently bound props.
        kind: if node.node_type == NodeType::Control {
            NodeType::View
        } else {
            node.node_type
        },
        root: node.is_root,
        parent_display: None,
        beside_exclusion: false,
        holds_layout_transition: false,
    });
    let button_style = node.props.str(PropId::ButtonStyle).unwrap_or("bordered");
    let mut bits = 0;
    for (bit, yes) in [
        (
            POSITION,
            node.is_root || s.position_type != exact_kernel::PositionType::Static,
        ),
        (STACK, own(&authored).stacks),
        (POLICY, host.policy),
        (OUTSIDE, host.outside),
        (ISOLATION, s.isolation == exact_kernel::Isolation::Isolate),
        (ROOT, node.is_root),
        (LAYOUT, s.mask.has(StyleId::LayoutTransition)),
        (ABSOLUTE, s.position_type.is_out_of_flow()),
        (WRAP, s.wrap_flow == exact_kernel::WrapFlow::Both),
        (TEXT, node.node_type == NodeType::Text),
        (
            FLEX,
            matches!(
                s.display,
                exact_kernel::Display::Flex | exact_kernel::Display::Grid
            ),
        ),
        (CONTROL, node.node_type == NodeType::Control),
        (
            BUTTON,
            node.node_type == NodeType::Control && node.props.str(PropId::Type) == Some("button"),
        ),
        (
            GLASS,
            node.node_type == NodeType::Control && button_style.ends_with("glass"),
        ),
        (
            DISABLED,
            node.node_type == NodeType::Control && node.props.bool(PropId::Disabled) == Some(true),
        ),
        (
            DIM,
            node.node_type == NodeType::Control && !matches!(button_style, "bordered" | "gray"),
        ),
    ] {
        if yes {
            bits |= bit;
        }
    }
    let z = s
        .z_index
        .filter(|_| s.mask.has(StyleId::ZIndex))
        .map(|z| z.clamp(-paint_order::Z_MAX, paint_order::Z_MAX));
    (bits, z)
}

/// Disjoint viewport-width intervals where a node's active `@media` rules
/// change its static paint facts (`data-exact-f` / `data-exact-zi`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPaint {
    pub has_z: bool,
    pub base_z: Option<i32>,
    pub entries: Vec<(String, u32, Option<i32>)>,
}

/// Active `@media` paint-fact overrides keyed by plan node index.
pub type MediaPaintMap = std::collections::BTreeMap<u32, MediaPaint>;

type WidthBound = Option<(f64, bool)>;

impl MediaPaint {
    /// Emit a `Pm(el, rules[, baseZi]);` statement updating `paint.js` facts
    /// on mount and whenever viewport width crosses a `@media` breakpoint.
    pub fn emit_js(&self, pm: &str, el: &str) -> String {
        use std::fmt::Write;
        let mut out = format!("{pm}({el},[");
        for (idx, (query, bits, z)) in self.entries.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let q = serde_json::to_string(query).unwrap();
            if self.has_z {
                let z = z.map_or_else(|| "null".to_string(), |v| v.to_string());
                let _ = write!(out, "[{q},{bits},{z}]");
            } else {
                let _ = write!(out, "[{q},{bits}]");
            }
        }
        out.push(']');
        if self.has_z {
            let z = self
                .base_z
                .map_or_else(|| "null".to_string(), |v| v.to_string());
            let _ = write!(out, ",{z}");
        }
        out.push_str(");");
        out
    }
}

/// Compute active `@media` paint-fact overrides for plan node `node_idx`.
/// Returns `None` when no `@media` rule changes stacking, isolation or paint
/// facts for this node.
pub fn media_facts(plan: &Plan, node_idx: usize, node: &NodeFacts<'_>) -> Option<MediaPaint> {
    if node.node_type.is_svg_element() || node.node_type.is_metadata() {
        return None;
    }
    let rows: Vec<_> = plan
        .media_for(exact_plan::NodesId(node_idx as u32))
        .iter()
        .filter(|m| m.state == exact_plan::MEDIA_STATE_BASE)
        .collect();
    if rows.is_empty() {
        return None;
    }
    let touches_paint = rows.iter().flat_map(|m| m.bindings.iter()).any(|b| {
        let b = plan.binding(b);
        binding_with_props(plan, node.node_type, &b, Some(&[]), |_| String::new()).is_some()
    });
    if !touches_paint {
        return None;
    }
    let (base_bits, base_z) = facts(node);
    if base_bits & OUTSIDE != 0 {
        return None;
    }
    let has_z = rows.iter().flat_map(|m| m.bindings.iter()).any(|b| {
        let b = plan.binding(b);
        b.kind == BindingKind::Style && b.id == StyleId::ZIndex as u16
    });
    let mut bounds: Vec<f64> = Vec::new();
    for m in &rows {
        if m.flags & exact_plan::MEDIA_HAS_MIN != 0 && m.min_px.is_finite() && m.min_px >= 0.0 {
            bounds.push(m.min_px);
        }
        if m.flags & exact_plan::MEDIA_HAS_MAX != 0 && m.max_px.is_finite() && m.max_px >= 0.0 {
            bounds.push(m.max_px);
        }
    }
    bounds.sort_by(f64::total_cmp);
    bounds.dedup();
    let mut pieces: Vec<(WidthBound, WidthBound, f64)> = Vec::new();
    if bounds.is_empty() {
        pieces.push((None, None, 0.0));
    } else {
        if bounds[0] > 0.0 {
            pieces.push((None, Some((bounds[0], false)), bounds[0] / 2.0));
        }
        for (j, &b) in bounds.iter().enumerate() {
            pieces.push((Some((b, true)), Some((b, true)), b));
            if let Some(&next) = bounds.get(j + 1) {
                pieces.push((Some((b, false)), Some((next, false)), (b + next) / 2.0));
            } else {
                pieces.push((Some((b, false)), None, b + 1.0));
            }
        }
    }
    let keyframes = exact_runner::bridge::keyframes(plan);
    let used_features: u16 = rows.iter().fold(0, |acc, m| acc | m.features);
    let hover_opts: &[(bool, u16)] = if used_features & exact_plan::MEDIA_FEAT_HOVER_MASK != 0 {
        &[
            (
                true,
                (exact_plan::MEDIA_HOVER_HOVER as u16) << exact_plan::MEDIA_FEAT_HOVER_SHIFT,
            ),
            (
                false,
                (exact_plan::MEDIA_HOVER_NONE as u16) << exact_plan::MEDIA_FEAT_HOVER_SHIFT,
            ),
        ]
    } else {
        &[(true, 0)]
    };
    let pointer_opts: &[(u8, u16)] = if used_features
        & (exact_plan::MEDIA_FEAT_POINTER_MASK
            | exact_plan::MEDIA_FEAT_NOT_POINTER_FINE
            | exact_plan::MEDIA_FEAT_NOT_POINTER_COARSE)
        != 0
    {
        &[
            (
                exact_plan::MEDIA_POINTER_FINE,
                (exact_plan::MEDIA_POINTER_FINE as u16) << exact_plan::MEDIA_FEAT_POINTER_SHIFT,
            ),
            (
                exact_plan::MEDIA_POINTER_COARSE,
                (exact_plan::MEDIA_POINTER_COARSE as u16) << exact_plan::MEDIA_FEAT_POINTER_SHIFT,
            ),
            (
                exact_plan::MEDIA_POINTER_NONE,
                (exact_plan::MEDIA_POINTER_NONE as u16) << exact_plan::MEDIA_FEAT_POINTER_SHIFT,
            ),
        ]
    } else {
        &[(exact_plan::MEDIA_POINTER_FINE, 0)]
    };
    let any_hover_opts: &[(bool, u16)] =
        if used_features & exact_plan::MEDIA_FEAT_ANY_HOVER_MASK != 0 {
            &[
                (
                    true,
                    (exact_plan::MEDIA_HOVER_HOVER as u16)
                        << exact_plan::MEDIA_FEAT_ANY_HOVER_SHIFT,
                ),
                (
                    false,
                    (exact_plan::MEDIA_HOVER_NONE as u16) << exact_plan::MEDIA_FEAT_ANY_HOVER_SHIFT,
                ),
            ]
        } else {
            &[(true, 0)]
        };
    let has_any_pointer = used_features
        & (exact_plan::MEDIA_FEAT_ANY_POINTER_FINE
            | exact_plan::MEDIA_FEAT_ANY_POINTER_COARSE
            | exact_plan::MEDIA_FEAT_ANY_POINTER_NONE)
        != 0;
    let any_pointer_opts: &[(bool, bool, u16)] = if has_any_pointer {
        &[
            (
                true,
                true,
                exact_plan::MEDIA_FEAT_ANY_POINTER_FINE | exact_plan::MEDIA_FEAT_ANY_POINTER_COARSE,
            ),
            (true, false, exact_plan::MEDIA_FEAT_ANY_POINTER_FINE),
            (false, true, exact_plan::MEDIA_FEAT_ANY_POINTER_COARSE),
            (false, false, exact_plan::MEDIA_FEAT_ANY_POINTER_NONE),
        ]
    } else {
        &[(true, false, 0)]
    };
    let reduced_opts: &[(bool, u16)] =
        if used_features & exact_plan::MEDIA_FEAT_REDUCED_MOTION_MASK != 0 {
            &[
                (
                    true,
                    (exact_plan::MEDIA_REDUCED_MOTION_REDUCE as u16)
                        << exact_plan::MEDIA_FEAT_REDUCED_MOTION_SHIFT,
                ),
                (
                    false,
                    (exact_plan::MEDIA_REDUCED_MOTION_NO_PREFERENCE as u16)
                        << exact_plan::MEDIA_FEAT_REDUCED_MOTION_SHIFT,
                ),
            ]
        } else {
            &[(false, 0)]
        };

    let mut entries = Vec::new();
    for &(hover, hf) in hover_opts {
        for &(pointer, pf) in pointer_opts {
            for &(any_hover, ahf) in any_hover_opts {
                for &(reduced_motion, rmf) in reduced_opts {
                    // When `any-pointer` is present, `(any-pointer:fine)` alone also matches a
                    // device with both fine and coarse pointers, so emit the `(fine && coarse)`
                    // guard first whenever either single-pointer branch differs from base.
                    let mut group_entries: Vec<(u16, WidthBound, WidthBound, u32, Option<i32>)> =
                        Vec::new();
                    let mut any_non_base = false;
                    for &(any_pointer_fine, any_pointer_coarse, apf) in any_pointer_opts {
                        let feat_bits = hf | pf | ahf | apf | rmf;
                        let feat_probe = exact_plan::MediaRow {
                            node: exact_plan::NodesId(0),
                            flags: exact_plan::MEDIA_HAS_MIN | exact_plan::MEDIA_MIN_INCLUSIVE,
                            min_px: 0.0,
                            max_px: 0.0,
                            features: feat_bits,
                            state: exact_plan::MEDIA_STATE_BASE,
                            bindings: exact_plan::BindingsRange { start: 0, len: 0 },
                        };
                        if !feat_probe.is_valid() {
                            continue;
                        }
                        let mut coalesced: Vec<(WidthBound, WidthBound, u32, Option<i32>)> =
                            Vec::new();
                        for &(lo, hi, sample) in &pieces {
                            let vp = exact_plan::MediaViewport {
                                width: sample,
                                hover,
                                pointer,
                                any_hover,
                                any_pointer_fine,
                                any_pointer_coarse,
                                reduced_motion,
                            };
                            let mut style = node.style.clone();
                            for m in rows.iter().filter(|m| m.matches_viewport(vp)) {
                                for b in m.bindings.iter().map(|b| plan.binding(b)) {
                                    let Some(v) = crate::style::literal(plan, plan.code(b.expr))
                                    else {
                                        continue;
                                    };
                                    if exact_runner::bridge::unsets(b.id, &v) {
                                        if let Some(id) = StyleId::from_bit(b.id as u32) {
                                            style.clear(exact_kernel::StyleMask::of(id));
                                        }
                                    } else {
                                        let _ = exact_runner::bridge::set_binding_style(
                                            &mut style, &b, &v, plan,
                                        );
                                    }
                                }
                            }
                            let _ = keyframes.resolve(&mut style.animation);
                            let _ = keyframes.resolve(&mut style.rare.exit_animation);
                            let merged = NodeFacts {
                                style: &style,
                                ..*node
                            };
                            let (bits, z) = facts(&merged);
                            if let Some(last) = coalesced.last_mut() {
                                if last.2 == bits && (!has_z || last.3 == z) {
                                    last.1 = hi;
                                    continue;
                                }
                            }
                            coalesced.push((lo, hi, bits, z));
                        }
                        for (lo, hi, bits, z) in coalesced {
                            let differs = bits != base_bits || (has_z && z != base_z);
                            if differs {
                                any_non_base = true;
                            }
                            if differs || (has_any_pointer && any_pointer_fine && any_pointer_coarse)
                            {
                                group_entries.push((feat_bits, lo, hi, bits, z));
                            }
                        }
                    }
                    if !any_non_base {
                        continue;
                    }
                    for (feat_bits, lo, hi, bits, z) in group_entries {
                        let (mut flags, mut min_px, mut max_px) = (0u8, 0.0, 0.0);
                        if let Some((px, inc)) = lo {
                            if px > 0.0 || !inc || hi.is_some() {
                                flags |= exact_plan::MEDIA_HAS_MIN;
                                if inc {
                                    flags |= exact_plan::MEDIA_MIN_INCLUSIVE;
                                }
                                min_px = px;
                            }
                        }
                        if let Some((px, inc)) = hi {
                            flags |= exact_plan::MEDIA_HAS_MAX;
                            if inc {
                                flags |= exact_plan::MEDIA_MAX_INCLUSIVE;
                            }
                            max_px = px;
                        }
                        if flags == 0 && feat_bits == 0 {
                            flags = exact_plan::MEDIA_HAS_MIN | exact_plan::MEDIA_MIN_INCLUSIVE;
                            min_px = 0.0;
                        }
                        let row = exact_plan::MediaRow {
                            node: exact_plan::NodesId(node_idx as u32),
                            flags,
                            min_px,
                            max_px,
                            features: feat_bits,
                            state: exact_plan::MEDIA_STATE_BASE,
                            bindings: exact_plan::BindingsRange { start: 0, len: 0 },
                        };
                        debug_assert!(row.is_valid(), "invalid media paint interval: {row:?}");
                        entries.push((row.to_css(), bits, z));
                    }
                }
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    Some(MediaPaint {
        has_z,
        base_z,
        entries,
    })
}

/// A pass is needed only when a non-root box can introduce a layer. Static
/// layers count: region arms and repeated copies still need instance decisions.
pub fn needed(plan: &Plan, parts: &[Option<exact_web::host::template::Parts>]) -> bool {
    parts.iter().enumerate().any(|(i, p)| {
        let Some(p) = p else { return false };
        let bits: u32 = p.props.get("data-exact-f").unwrap().parse().unwrap();
        if bits & OUTSIDE != 0 {
            return false;
        }
        (bits & ROOT == 0
            && (bits & (POSITION | STACK | POLICY | CONTROL | WRAP) != 0
                || p.props.contains_key("data-exact-zi")))
            || plan
                .nodes
                .get(i)
                .unwrap()
                .bindings
                .iter()
                .map(|b| plan.binding(b))
                .any(|b| {
                    crate::style::literal(plan, plan.code(b.expr)).is_none()
                        && binding_with_props(
                            plan,
                            NodeType::from_wire(plan.nodes.get(i).unwrap().node_type).unwrap(),
                            &b,
                            Some(&[]),
                            |_| String::new(),
                        )
                        .is_some()
                })
            || plan
                .media_for(exact_plan::NodesId(i as u32))
                .iter()
                .any(|m| {
                    m.bindings.iter().map(|b| plan.binding(b)).any(|b| {
                        binding_with_props(
                            plan,
                            NodeType::from_wire(plan.nodes.get(i).unwrap().node_type).unwrap(),
                            &b,
                            Some(&[]),
                            |_| String::new(),
                        )
                        .is_some()
                    })
                })
    })
}

/// The attribute and its value expression, with `v` the binding's value.
/// The tests are own_from's value tests, in the row's authored vocabulary.
#[cfg(test)]
pub fn binding(
    plan: &Plan,
    kind: NodeType,
    b: &BindingsRow,
    parser: impl FnMut(Parser) -> String,
) -> Option<(String, String)> {
    binding_with_props(plan, kind, b, None, parser)
}

#[allow(clippy::field_reassign_with_default)]
pub fn binding_with_props(
    plan: &Plan,
    kind: NodeType,
    b: &BindingsRow,
    props: Option<&[(String, String)]>,
    mut parser: impl FnMut(Parser) -> String,
) -> Option<(String, String)> {
    let bits = |value: String| Some((format!("data-exact-f-{}-{}", b.kind as u8, b.id), value));
    let flag = |bit: u32, test: &str| bits(format!("({test})?{bit}:0"));
    if b.kind == BindingKind::Prop {
        return match PropId::from_wire(b.id)? {
            PropId::Type if kind == NodeType::Control => flag(BUTTON, "v===\"button\""),
            PropId::ButtonStyle if kind == NodeType::Control => bits(format!(
                "(String(v??\"bordered\").endsWith(\"glass\")?{GLASS}:0)|(![\"bordered\",\"gray\"].includes(String(v??\"bordered\"))?{DIM}:0)")),
            PropId::Disabled if kind == NodeType::Control => flag(DISABLED, "v===true"),
            PropId::ImageSource if kind == NodeType::Image => flag(POLICY, "v!=null&&String(v).startsWith(\"symbol:\")"),
            PropId::BackgroundMaterial => flag(POLICY, "v!=null&&v!==\"none\""),
            PropId::NavigationPresentation => flag(POLICY, "v===\"modal\"||v===\"popover\""),
            PropId::SemanticTag => flag(OUTSIDE, "v===\"dialog\""),
            PropId::Popover => flag(OUTSIDE, "v!=null"),
            _ => None,
        };
    }
    let id = StyleId::from_bit(b.id as u32)?;
    let test = match id {
        StyleId::PositionType => return bits(format!(
            "v==null||v===\"static\"?0:{POSITION}|(v===\"sticky\"||v===\"fixed\"?{STACK}:0)|(v===\"absolute\"||v===\"fixed\"?{ABSOLUTE}:0)")),
        StyleId::Display => return flag(FLEX, "v===\"flex\"||v===\"grid\""),
        StyleId::ZIndex => return Some(("data-exact-zi".into(), format!("(z=>Number.isInteger(z)?z:null)(({Z_INDEX})(v))"))),
        StyleId::WrapFlow => return flag(WRAP, "v===\"both\""),
        StyleId::TintColor if kind == NodeType::Image => return flag(POLICY, "v!=null"),
        StyleId::Isolation => return flag(ISOLATION | STACK, "v===\"isolate\""),
        StyleId::LayoutTransition => return flag(LAYOUT | POLICY, &format!("({})(v,false)?.held", parser(Parser::Transition))),
        // Exits still resolve names and keyframes at build time.
        StyleId::ExitAnimation => {
            let values = crate::presence::exit_animations(plan, plan.code(b.expr), false);
            let table = serde_json::to_string(&values.held.keys().collect::<Vec<_>>()).unwrap();
            return flag(POLICY, &format!("typeof v===\"string\"&&{table}.includes(v)"));
        }
        StyleId::Transition => {
            return flag(POLICY, &format!("({})(v,false)?.stacks", parser(Parser::Transition)));
        }
        StyleId::Animation => {
            let stacks = parser(Parser::Animation);
            if crate::style::can_be(plan, plan.code(b.expr), &|s| {
                s.contains(exact_motion::animation::COMPOSED_SEP)
            }) {
                let compose = parser(Parser::ComposedAnimation);
                return flag(POLICY, &format!("({stacks})({compose}(v))"));
            }
            return flag(POLICY, &format!("({stacks})(v)"));
        }
        // A number token's name (LLP 1121 D7) stands for its value: one that
        // varies may be below 1; a name no token has is unset, 1.
        StyleId::Opacity | StyleId::PressScale => {
            let owned_props = (id == StyleId::PressScale
                && props.is_none()
                && plan.theme.iter().any(|r| r.kind == 2))
            .then(|| crate::modes::properties(plan));
            let active_props = (id == StyleId::PressScale)
                .then(|| props.or(owned_props.as_deref()))
                .flatten();
            let tokens: Vec<String> = plan
                .theme
                .iter()
                .filter(|r| r.kind == 2)
                .map(|r| {
                    let is_var = active_props.map_or(r.slices.len > 0, |p| {
                        p.iter().any(|(n, _)| n == plan.str(r.name))
                    });
                    let value = if is_var { "0" } else { plan.str(r.value).trim() };
                    format!("{}:{value}", serde_json::to_string(plan.str(r.name)).unwrap())
                })
                .collect();
            let test = if id == StyleId::PressScale {
                let tok = if tokens.is_empty() {
                    String::new()
                } else {
                    format!("const k={{{}}}[t];if(k!==undefined)return k!==1;", tokens.join(","))
                };
                format!(
                    "(()=>{{if(v==null)return false;const t=String(v).trim();if(!t||/^(?:unset|initial|inherit|revert|revert-layer)$/i.test(t))return false;{tok}const n=Number(t);return Number.isFinite(n)?n!==1:/^(?:var|calc)\\(/i.test(t)}})()"
                )
            } else if tokens.is_empty() {
                "v!=null&&Number(v)<1".to_string()
            } else {
                format!(
                    "v!=null&&(typeof v===\"string\"&&isNaN(v)?({{{}}}[v.trim()]??1)<1:Number(v)<1)",
                    tokens.join(",")
                )
            };
            return flag(STACK, &test);
        }
        StyleId::Perspective => "v!=null&&parseFloat(v)>0",
        StyleId::PressTranslate => return flag(POLICY, &format!("({})(v)!=null", parser(Parser::PressTranslate))),
        // A `rotate` row stacks at any angle, as the kernel counts it (paint_order.rs `own_from`): `none` is the
        // zero angle, which rows.rs writes as `0deg`.
        StyleId::Rotate => "v!=null",
        StyleId::Translate
        | StyleId::Scale
        | StyleId::Transform
        | StyleId::Filter
        | StyleId::BackdropFilter
        | StyleId::ClipPath
        | StyleId::MaskImage => "v!=null&&String(v).trim()!==\"none\"",
        StyleId::MixBlendMode => "v!=null&&v!==\"normal\"",
        _ => return None,
    };
    flag(STACK, test)
}

/// Specialize the mirror to the facts this plan can produce, including
/// bindings whose values are not known until a particular instance mounts.
pub fn runtime(plan: &Plan) -> String {
    let style = |id: StyleId| {
        plan.nodes
            .iter()
            .flat_map(|n| n.bindings.iter())
            .chain(plan.media.iter().flat_map(|m| m.bindings.iter()))
            .map(|b| plan.binding(b))
            .any(|b| b.kind == BindingKind::Style && b.id == id as u16)
    };
    let button = plan
        .nodes
        .iter()
        .any(|n| NodeType::from_wire(n.node_type) == Some(NodeType::Control));
    include_str!("../paint.js").replace(
        "const Z = true, FLOW = true, LAYOUT = true, BUTTON = true;",
        &format!(
            "const Z = {}, FLOW = {}, LAYOUT = {}, BUTTON = {button};",
            style(StyleId::ZIndex),
            style(StyleId::WrapFlow),
            style(StyleId::LayoutTransition)
        ),
    )
}

#[cfg(test)]
mod position_fixed_tests {
    #[test]
    fn position_fixed_emits_css_and_stacking_context_bits() {
        let plan = contract::compile(
            r#"component App
  state pinned = true
  view
    column
      row testId="hdr" position="fixed" top=0 left=0 right=0 height=56 z-index=10
        text "Pinned"
      box testId="dyn" position=(pinned ? "fixed" : "relative")
"#,
        )
        .unwrap();
        let emitted = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            emitted.css.contains("position:fixed") || emitted.js.contains("position:fixed"),
            "static position=fixed emits CSS declaration"
        );
        assert!(
            emitted.js.contains("\"fixed\""),
            "dynamic position=fixed binding emitted in JS: {}",
            emitted.js
        );
    }
}
