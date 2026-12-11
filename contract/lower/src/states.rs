//! State parts (LLP 1121 D8, stage 8 A): a node's or its class's
//! `:disabled`, `:checked`, `:active`, `:hover` and `:focus-visible`
//! blocks, carried as attributes named for the state and the row
//! (`:disabled background-color`, `contract_syntax::state`).
//!
//! - A runner-known state (`:disabled`, `:checked`) folds into the rows an
//!   author can write today: per longhand, `disabled ? D : (checked ? C : B)`,
//!   where B is the base the class and the node compose (a `border-color` its
//!   four sides, a side a `border` writes its component), so a state row
//!   overrides each side the base wrote, longhand or not.
//! - `:active` lowers to the press paint (LLP 1061 D7, D8 as amended
//!   2026-10-18, 2026-12-05): its `background-color`, `color`, `translate`,
//!   `-exact-press-scale` and `transition` (the press going in) to the node's
//!   press rows, its `opacity` to the press's absolute target
//!   (`-exact-press-opacity-to`, lowering's alone), each row keeping its
//!   `:active` span; the host's one press shows them.
//! - `:hover` and `:focus-visible` are recorded for the hosts to apply on
//!   their own tracking: their rows by longhand ([`Folded::looks`]).
//! - Hover and focus looks are literal; active targets may compute.
//! - Paint rows only. List rows and native buttons admit `:active`; `select`
//!   admits `:hover` and `:focus-visible`; `appearance="none"` controls admit
//!   all states; other native controls keep their platform states.

use super::*;
use contract_syntax::state::{state_attr, state_of};
use contract_syntax::BinOp;

/// The rows a runner-known state takes, as written (a `border-color` is its
/// sides', a `text-decoration` its four longhands).
const RUNNER_ROWS: [&str; 11] = [
    "background-color",
    "color",
    "border-color",
    "opacity",
    "box-shadow",
    "-exact-tint-color",
    "text-decoration",
    "text-decoration-line",
    "text-decoration-style",
    "text-decoration-color",
    "text-decoration-thickness",
];

/// Author-facing rows admitted in a host-known state (`:hover` or
/// `:focus-visible`), derived from `kernel/tables/schema.json` through
/// [`exact_kernel::look_rows_for`] so the compiler keeps no second table
/// (LLP 1121 D8).
fn host_rows(state: &str) -> Vec<&'static str> {
    use exact_kernel::{StyleId::*, LOOK_FOCUS_VISIBLE, LOOK_HOVER};
    let kind = match state {
        "hover" => LOOK_HOVER,
        "focus-visible" => LOOK_FOCUS_VISIBLE,
        _ => return Vec::new(),
    };
    let mask = exact_kernel::look_rows_for(kind);
    let mut out = Vec::new();
    let mut push = |name: &'static str| {
        if !out.contains(&name) {
            out.push(name);
        }
    };
    for id in exact_kernel::StyleId::ALL {
        if !mask.has(id) {
            continue;
        }
        match id {
            BackgroundColor => push("background-color"),
            Opacity => push("opacity"),
            BorderColorTop | BorderColorRight | BorderColorBottom | BorderColorLeft => {
                push("border-color");
            }
            BoxShadow => push("box-shadow"),
            Scale => push("scale"),
            TextColor => push("color"),
            TextDecorationLine => {
                push("text-decoration");
                push("text-decoration-line");
            }
            TextDecorationStyle => push("text-decoration-style"),
            TextDecorationColor => push("text-decoration-color"),
            TextDecorationThickness => push("text-decoration-thickness"),
            OutlineStyle | OutlineWidth | OutlineColor => push("outline"),
            OutlineOffset => push("outline-offset"),
            other => unreachable!(
                "schema look row `{}` has no state-part attribute mapping",
                other.name()
            ),
        }
    }
    out
}

/// The rows `:active` takes, and the press paint's row each lowers to: the
/// press's colour reaches the subtree, so `color` is one (LLP 1061 D7).
const ACTIVE_ROWS: [(&str, &[exact_kernel::StyleId]); 6] = [
    (
        "background-color",
        &[exact_kernel::StyleId::PressBackgroundColor],
    ),
    (
        "translate",
        &[
            exact_kernel::StyleId::PressTranslate,
            exact_kernel::StyleId::PressTranslatePercent,
        ],
    ),
    ("color", &[exact_kernel::StyleId::PressColor]),
    ("opacity", &[exact_kernel::StyleId::PressOpacityTo]),
    ("-exact-press-scale", &[exact_kernel::StyleId::PressScale]),
    ("transition", &[exact_kernel::StyleId::PressTransition]),
];

/// Nodes whose platform state handling restricts authored parts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StateTarget {
    NativeControl,
    NativeSelect,
    NativeButton,
    ListRow,
    TextRun,
}

/// Whether `attrs` (a class's then the node's, `@media` rows among them)
/// make `appearance` a literal `"none"` at every viewport width (LLP 1069.001
/// D6): at each width the last matching `@media` row's, else the last plain
/// one's, as the cascade has it. A component's typed prop passes a literal.
pub(crate) fn bare_appearance(attrs: &[Attr]) -> bool {
    use contract_syntax::media::{media_of, WidthQuery};
    let media = |a: &Attr| {
        let (query, prop) = media_of(&a.name)?;
        (prop == "appearance").then(|| WidthQuery::parse_canonical(query))?
    };
    // The winner changes only at a bound, so each bound and the widths
    // either side of it decide every width.
    let bounds = attrs.iter().filter_map(media).flat_map(|q| [q.min, q.max]);
    let widths = bounds
        .flatten()
        .flat_map(|b| [b.px.next_down().max(0.0), b.px, b.px.next_up()]);
    widths.chain([0.0]).all(|w| {
        let winner = (attrs.iter().rev())
            .find(|a| media(a).is_some_and(|q| q.matches(w)))
            .or_else(|| attrs.iter().rfind(|a| a.name == "appearance"));
        winner.is_some_and(|a| {
            matches!(crate::controls::without_ascriptions(&a.value), Expr::Str(v, _) if v == "none")
        })
    })
}

impl StateTarget {
    /// Why `self` refuses `state`: `(why, class_fix, escape)`, or `None`
    /// when admitted. A list's row keeps its non-press states for its cell
    /// whatever it is, so that refusal comes first: `appearance="none"`
    /// would not admit them.
    fn refused(self, state: &str, row: bool) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            _ if row && state != "active" => Some((
                "a list's row: its non-press states are the cell's",
                "give the row a style without non-press state parts, or ",
                match self.refused(state, false) {
                    Some(_) => "make a box the row and put the element inside it, with `appearance=\"none\"`",
                    None => "make a box the row and put the styled element inside it",
                },
            )),
            Self::NativeControl => Some((
                "a native control: its states are the platform's",
                "give it a style without state parts, ",
                "set `appearance=\"none\"`, style it with `accent-color`, or wrap it in a box",
            )),
            Self::NativeSelect if !matches!(state, "hover" | "focus-visible") => Some((
                "a native control: only `:hover` and `:focus-visible` apply to its box",
                "give it a style without that state part, ",
                "set `appearance=\"none\"` or wrap it in a box",
            )),
            Self::NativeButton if state != "active" => Some((
                "a native button: its non-press states are the platform's",
                "give it a style without non-press state parts, ",
                "set `appearance=\"none\"` or wrap it in a box",
            )),
            Self::TextRun if matches!(state, "active" | "hover" | "focus-visible") => Some((
                "a run inside a paragraph: its press, hover and focus are its paragraph's",
                "",
                "put the state part on the paragraph or make the run a box",
            )),
            _ => None,
        }
    }
}

/// The rows a written active part supplies, including before button admission.
pub(crate) fn active_target(row: &str) -> Option<tags::AttrTarget> {
    let (_, rows) = ACTIVE_ROWS.iter().find(|(name, _)| *name == row)?;
    Some(tags::AttrTarget::Styles(rows))
}

/// Target for a state-qualified attribute whose rows differ from the bare
/// attribute's (`:active` press paint rows, and `:focus-visible` `outline` /
/// `outline-offset`).
pub(crate) fn state_target(name: &str) -> Option<tags::AttrTarget> {
    match state_of(name)? {
        ("active", row) => active_target(row),
        ("focus-visible", "outline") => Some(tags::AttrTarget::Shorthand),
        ("focus-visible", "outline-offset") => Some(tags::AttrTarget::Styles(&[
            exact_kernel::StyleId::OutlineOffset,
        ])),
        _ => None,
    }
}

/// On a bare node, `outline` and `outline-style` admit only `none` (and clears
/// per `StyleValue::text_unsets`, LLP 1104 D6); authored focus rings
/// (`<width> solid <color>`) belong in `:focus-visible`.
pub(crate) fn refuse_bare_outline(
    a: &Attr,
    rows: &[StyleId],
    value: &str,
    span: Span,
) -> Result<(), LowerError> {
    if rows.contains(&StyleId::OutlineStyle) && a.name != ":focus-visible outline" {
        if exact_kernel::style::StyleValue::text_unsets(value, StyleId::OutlineStyle) {
            return Ok(());
        }
        let trimmed = value.trim();
        if !trimmed.eq_ignore_ascii_case("none") {
            return err(
                "lower-attr-value",
                format!(
                    "`{}=\"{value}\"`: on an element itself, `outline` and `outline-style` accept only `none` (LLP 1104 D6); write an authored focus ring inside `:focus-visible` (e.g. `outline = \"2px solid AccentColor\"`)",
                    a.name
                ),
                span,
            );
        }
    }
    Ok(())
}

/// The attribute name to resolve style rows for: keeps state qualifiers that
/// [`state_target`] maps differently, and strips any other `:state` or `@media` qualifier.
pub fn row_name(name: &str) -> &str {
    if state_target(name).is_some() {
        name
    } else if let Some((query, row)) = contract_syntax::media::media_of(name) {
        if query.ends_with(" :focus-visible") {
            match row {
                "outline" => ":focus-visible outline",
                "outline-offset" => ":focus-visible outline-offset",
                _ => row,
            }
        } else {
            row
        }
    } else {
        contract_syntax::media::base_attr(name)
    }
}

/// The attributes `:checked` reads: the node is checked while any of them holds.
pub(crate) const CHECKED_READS: [&str; 4] =
    ["checked", "aria-checked", "aria-selected", "aria-pressed"];

/// A state attribute's literal as the condition it is: an ARIA boolean's
/// `"true"`/`"false"` its bool, and `aria-checked`/`aria-pressed` checked only
/// as `"true"` (`"mixed"`, like any other word, does not match `:checked`).
fn condition_literal(name: &str, value: Expr) -> Expr {
    let value = match tags::attr(name) {
        Some(tags::AttrTarget::Prop(prop)) => {
            values::aria_bool_literal(name, prop, &value).unwrap_or(value)
        }
        _ => value,
    };
    match (name, value) {
        ("aria-checked" | "aria-pressed", Expr::Str(s, span)) => Expr::Bool(s == "true", span),
        (_, value) => value,
    }
}

/// The conditions the runner-known `state` (`disabled` or `checked`) reads on
/// a node whose own attributes are `attrs`, one for each attribute it reads
/// that the node writes: the literal it is (`Some`), or `None` where it is
/// computed. The state holds while any of them does. `None` for a state the
/// host tracks.
fn conditions<'a>(
    state: &str,
    attrs: &'a [Attr],
) -> Option<impl Iterator<Item = Option<bool>> + 'a> {
    let reads: &'static [&'static str] = match state {
        "disabled" => &["disabled"],
        "checked" => &CHECKED_READS,
        _ => return None,
    };
    Some(reads.iter().filter_map(|&name| {
        let a = attrs.iter().rev().find(|a| a.name == name)?;
        Some(match condition_literal(name, a.value.clone()) {
            Expr::Bool(holds, _) => Some(holds),
            _ => None,
        })
    }))
}

/// Whether the runner-known `state` (`disabled` or `checked`) can hold on a
/// node whose own attributes are `attrs`: some attribute the state reads is
/// written, and not as a literal `false`. A state that cannot hold folds to
/// the base, so its part's rows never show. Any other state is the host's to
/// track, and may hold.
pub fn may_hold(state: &str, attrs: &[Attr]) -> bool {
    conditions(state, attrs).is_none_or(|mut c| c.any(|holds| holds != Some(false)))
}

/// Whether the runner-known `state` (`disabled` or `checked`) holds on a node
/// whose own attributes are `attrs` whatever its data: some attribute the
/// state reads is written as a literal that holds. Each longhand its part
/// writes then always shows over what it folds over (`disabled ? D :
/// (checked ? C : B)`), which never does. A state the host tracks never
/// always holds.
pub fn always_holds(state: &str, attrs: &[Attr]) -> bool {
    conditions(state, attrs).is_some_and(|mut c| c.any(|holds| holds == Some(true)))
}

pub(crate) fn transition_shorthand_hint(state: &str, row: &str) -> Option<&'static str> {
    (state == "active"
        && matches!(
            row,
            "transition-property"
                | "transition-duration"
                | "transition-timing-function"
                | "transition-delay"
                | "transition-behavior"
        ))
    .then_some("; write the `transition` shorthand in `:active`")
}

/// The press's absolute opacity, lowering's row for `:active`'s `opacity`
/// (never an author's: `lower-unknown-attr`).
pub const PRESS_OPACITY_TO: &str = "-exact-press-opacity-to";

/// The four sides' colour rows, top, right, bottom, left.
const SIDES: [&str; 4] = [
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
];

/// The four text-decoration longhands, in [`shorthands::rows`] order.
const DECORATIONS: [&str; 4] = [
    "text-decoration-line",
    "text-decoration-style",
    "text-decoration-color",
    "text-decoration-thickness",
];

/// A node's attributes with its state parts folded.
pub(crate) struct Folded {
    /// The base rows, then each runner-known state's folded longhand.
    pub attrs: Vec<Attr>,
    /// Each host-known state's rows by longhand, the class's then the
    /// node's, in the order written: `(state, rows)`.
    pub looks: Vec<(String, Vec<Attr>)>,
    /// The author's own disabled look: a `:disabled` part, or what the
    /// heuristic reads in the base (never a fold's own rows).
    pub disabled_look: bool,
    /// How many of `attrs` are the sheet's and class's base rows.
    pub class_len: usize,
    /// How many of `attrs` are base rows; each after is a fold's, and
    /// `by_class` says whether its class wrote it.
    pub base_len: usize,
    /// Where `:active`'s press paint rows start in `attrs` (the last).
    pub pressed: usize,
    pub by_class: Vec<bool>,
    /// Each fold's sources, parallel to `by_class`, for the map.
    pub folds: Vec<Fold>,
    /// Whether each folded `:disabled`/`:checked` row (`base_len..pressed`)
    /// has an absent base arm and must keep an earlier implied row underneath.
    pub fallbacks: Vec<bool>,
}

/// Where a folded row's value comes from (LLP 1122's queue item (2)):
/// the base's attribute that wrote B, where an author wrote it (its span
/// and name as written; none for what the node takes unwritten, `none`, a
/// metric the compiler writes), and each `:disabled` or `:checked` part
/// folded over it, at its row.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fold {
    pub(crate) base: Option<(Span, String)>,
    pub(crate) parts: Vec<(&'static str, Span)>,
}

/// Whether a row `name` (as written) is one `state` takes, a side's colour
/// as `border-color`.
fn admitted(name: &str, state: &str) -> bool {
    let name = if SIDES.contains(&name) {
        "border-color"
    } else {
        name
    };
    match state {
        "disabled" | "checked" => RUNNER_ROWS.contains(&name),
        "active" => ACTIVE_ROWS.iter().any(|(r, _)| *r == name),
        _ => host_rows(state).contains(&name),
    }
}

/// Why `state` refuses `row` (its row as written, its span the part's): a
/// row it takes none of, or, with `values`, a host-known state's computed
/// value; what the fold refuses and the element lint says alike (the lint,
/// before a component's params are put in, without `values`).
pub(crate) fn refusal(state: &str, row: &Attr, values: bool) -> Option<LowerError> {
    let host = !matches!(state, "disabled" | "checked");
    if !admitted(&row.name, state) {
        let rows: Vec<&str> = match state {
            "disabled" | "checked" => RUNNER_ROWS.to_vec(),
            "active" => ACTIVE_ROWS.iter().map(|(r, _)| *r).collect(),
            _ => host_rows(state),
        };
        let why = match (state, row.name.as_str()) {
            (state, "outline" | "outline-offset") if state != "focus-visible" => {
                " and `outline` and `outline-offset` belong to `:focus-visible` only; use `border-color` or `box-shadow` in other states (LLP 1104 D6, LLP 1121 D8)".to_string()
            }
            ("active", "border-color" | "box-shadow") => {
                " and is the host's press, whose paint draws no border or shadow yet (LLP 1061 D7)"
                    .to_string()
            }
            (_, "-exact-press-scale") => " and a press scale is `:active`'s".to_string(),
            ("active", name) => format!(
                " and is the host's press (LLP 1061 D7){}",
                transition_shorthand_hint(state, name).unwrap_or_default()
            ),
            _ => String::new(),
        };
        return Some(LowerError {
            id: "lower-state-row",
            message: format!(
                "`{}` in `:{state}`: a state part takes supported paint rows only, so a state never lays out{why}; `:{state}` takes {}",
                row.name,
                rows.iter().map(|r| format!("`{r}`")).collect::<Vec<_>>().join(", ")
            ),
            span: row.span,
        });
    }
    // A look's colour stands in for the node's own, which its subtree takes,
    // so `inherit` and `currentcolor` say nothing there; `:active` refuses
    // them too.
    let look = host && state != "active";
    if look && row.name == "color" {
        if let Expr::Str(value, span) = &row.value {
            if ["inherit", "currentcolor"].contains(&value.trim().to_ascii_lowercase().as_str()) {
                return Some(LowerError {
                    id: "lower-attr-value",
                    message: format!("`:{state} color=\"{value}\"`: a look's colour stands in for the node's own, so it names a colour or a token's name; write the value"),
                    span: *span,
                });
            }
        }
    }
    if values && look && !matches!(row.value, Expr::Str(..) | Expr::Number(..) | Expr::Bool(..)) {
        return Some(LowerError {
            id: "lower-state-literal",
            message: format!("`{}` in `:{state}` is computed: the host applies its state on its own, with no round trip to the runner, so its rows are literals (a token's name is one)", row.name),
            span: row.value.span(),
        });
    }
    None
}

/// The row a state part's `row` is checked as: `:active`'s press paint row
/// for its colours and scale (not inherited, as the fold lowers them), its
/// `opacity` as `opacity` (the press's absolute target, checked alike),
/// `:focus-visible`'s `outline` and `outline-offset` as their state-qualified
/// names, and any other state's row itself.
pub(crate) fn checked_as(state: &str, row: &str) -> String {
    if (state == "active" && row != "opacity")
        || (state == "focus-visible" && matches!(row, "outline" | "outline-offset"))
    {
        contract_syntax::state::state_attr(&format!(":{state}"), row)
    } else {
        row.to_string()
    }
}

/// `row`'s value split into its longhands: `border-color` into its four sides,
/// `text-decoration` into its four longhands, anything else itself.
fn longhands(row: &Attr) -> Result<Vec<(String, Expr)>, LowerError> {
    if row.name == "border-color" {
        let sides = shorthands::sides("border-color", &row.value)?
            .unwrap_or_else(|| vec![row.value.clone(); 4]);
        return Ok(SIDES
            .iter()
            .zip(sides)
            .map(|(s, v)| (s.to_string(), v))
            .collect());
    }
    if row.name == "text-decoration" {
        let mut out = Vec::with_capacity(DECORATIONS.len());
        for (i, name) in DECORATIONS.iter().enumerate() {
            out.push((
                (*name).to_string(),
                shorthands::component(&row.value, "text-decoration", i)?,
            ));
        }
        return Ok(out);
    }
    Ok(vec![(row.name.clone(), row.value.clone())])
}

/// The authored base's value for longhand `l`: the last written attribute of
/// `base` that writes it, a shorthand's part for it (`border-color`,
/// `border`, `border-top` …, `text-decoration`), with that attribute's index;
/// `None` where no authored row writes it (leaving any implied sheet or tag row underneath).
fn base_of(base: &[Attr], l: &str) -> Result<Option<(Expr, usize)>, LowerError> {
    let mut out = None;
    for (i, a) in base.iter().enumerate() {
        if !a.written {
            continue;
        }
        if a.name == l {
            out = Some((a.value.clone(), i));
            continue;
        }
        if let Some(part) = DECORATIONS.iter().position(|d| *d == l) {
            if a.name == "text-decoration" {
                out = Some((shorthands::component(&a.value, "text-decoration", part)?, i));
            }
            continue;
        }
        let Some(side) = SIDES.iter().position(|s| *s == l) else {
            continue;
        };
        let edge = ["border-top", "border-right", "border-bottom", "border-left"][side];
        match a.name.as_str() {
            "border-color" => {
                let sides = shorthands::sides("border-color", &a.value)?;
                out = Some((
                    sides.map_or_else(|| a.value.clone(), |s| s[side].clone()),
                    i,
                ));
            }
            "border" | "border-top" | "border-right" | "border-bottom" | "border-left"
                if a.name == "border" || a.name == edge =>
            {
                use exact_kernel::StyleId::*;
                let colour = [
                    BorderColorTop,
                    BorderColorRight,
                    BorderColorBottom,
                    BorderColorLeft,
                ][side];
                if let Some(index) = shorthands::rows(&a.name).iter().position(|r| *r == colour) {
                    out = Some((shorthands::component(&a.value, &a.name, index)?, i));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// `value` with each arm that is no value (`none`, a conditional class's
/// side without the row) taken by `under`: a state that does not write a
/// row in some arm leaves the base's. Where `under` reads the name a
/// `match`'s `some` arm binds, it is bound once beside the `match` under a
/// name no source spells, so the arm's own binding hides it not.
fn over(value: Expr, under: &Expr) -> Expr {
    match value {
        Expr::None(_) => under.clone(),
        Expr::Ternary(c, a, b, span) => Expr::Ternary(
            c,
            Box::new(over(*a, under)),
            Box::new(over(*b, under)),
            span,
        ),
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => {
            let mut reads = Vec::new();
            crate::disabled_look::free_reads(under, &mut Vec::new(), &mut reads);
            if reads.contains(&var) {
                let base = Expr::Ident(BASE.into(), span);
                return Expr::Let {
                    name: BASE.into(),
                    value: Box::new(under.clone()),
                    body: Box::new(Expr::Match {
                        subject,
                        var,
                        some: Box::new(over(*some, &base)),
                        none: Box::new(over(*none, &base)),
                        span,
                    }),
                    span,
                };
            }
            Expr::Match {
                subject,
                var,
                some: Box::new(over(*some, under)),
                none: Box::new(over(*none, under)),
                span,
            }
        }
        other => other,
    }
}

/// The name a state's base is bound to where a `match` arm would hide it.
const BASE: &str = "$state-base";

/// Whether `e` is a choice with no value somewhere in it.
fn unset_in(e: &Expr) -> bool {
    match e {
        Expr::None(_) => true,
        Expr::Ternary(_, a, b, _) => unset_in(a) || unset_in(b),
        Expr::Match { some, none, .. } => unset_in(some) || unset_in(none),
        _ => false,
    }
}

/// `value` as the cases it chooses between, each with the condition beside
/// `condition` that picks it, in order; false where a `match` holds an arm
/// with no value, which no chain can say.
fn cases(
    value: &Expr,
    condition: Option<Expr>,
    span: Span,
    out: &mut Vec<(Option<Expr>, Expr)>,
) -> bool {
    let and = |a: &Option<Expr>, b: Expr| match a {
        Some(a) => Expr::Binary(BinOp::And, a.clone().into(), b.into(), span),
        None => b,
    };
    match value {
        Expr::None(_) => true,
        Expr::Ternary(c, a, b, _) => {
            let not = Expr::Unary(contract_syntax::UnOp::Not, c.clone(), span);
            cases(a, Some(and(&condition, (**c).clone())), span, out)
                && cases(b, Some(and(&condition, not)), span, out)
        }
        e if unset_in(e) => false,
        e => {
            out.push((condition, e.clone()));
            true
        }
    }
}

/// `condition ? value : under`, a state's row over its base, written as a
/// node's row may be: an arm of `value` that is no value is `under`'s, and
/// where `under` is none too the choice is a chain whose last arm alone is
/// none (`busy && on ? 0.5 : none`), the one place a row takes no value.
fn choose(condition: Expr, value: Expr, under: Expr, span: Span) -> Result<Expr, LowerError> {
    if !matches!(under, Expr::None(_)) || !unset_in(&value) {
        return Ok(Expr::Ternary(
            Box::new(condition),
            Box::new(over(value, &under)),
            Box::new(under),
            span,
        ));
    }
    let mut chosen = Vec::new();
    if !cases(&value, Some(condition), span, &mut chosen) {
        return err(
            "lower-state-row",
            "a state's row chooses no value in a `match` arm, and the node writes no base row for it to keep: write the row on the node too, or give each arm a value",
            value.span(),
        );
    }
    Ok(chosen
        .into_iter()
        .rev()
        .fold(under, |rest, (c, v)| match c {
            Some(c) => Expr::Ternary(Box::new(c), Box::new(v), Box::new(rest), span),
            None => v,
        }))
}

impl<'a> Lowerer<'a> {
    /// Authored `(class_spelling, style_name)` when `row_span` comes from a `style`.
    fn class_state_origin(
        &self,
        class_expr: Option<&Expr>,
        row_span: Span,
    ) -> Option<(&'a str, &'a str)> {
        let style = self
            .file
            .styles
            .iter()
            .find(|s| s.attrs.iter().any(|a| a.span == row_span))?;
        let name =
            |s: Span, fb: &'a str| self.file.names.written.get(&s).map_or(fb, String::as_str);
        let declared = name(style.span, &style.name);
        let folded = class_expr.map(contract_syntax::class::fold_expr);
        let written = folded
            .as_ref()
            .and_then(|e| {
                contract_syntax::class::style_names(e)
                    .into_iter()
                    .find(|(n, _)| *n == style.name)
                    .map(|(_, s)| name(s, declared))
            })
            .unwrap_or(declared);
        debug_assert!(!written.is_empty() && !declared.is_empty());
        Some((written, declared))
    }

    /// Fold `expanded`'s state parts; `None` when it has none. `target` is
    /// which states the platform alone handles (all on other native controls,
    /// non-hover/focus states on a native `select`, non-press states on a
    /// native button and on any list's row, host states on a nested text run);
    /// `class_len` how many of `expanded` are its sheet's and class's, and
    /// `class_spans` the source spans that came from `class=`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fold_states(
        &mut self,
        expanded: &[Attr],
        target: Option<(StateTarget, &str, Span, Option<&Expr>)>,
        class_meta: &crate::class::ClassMeta,
        class_len: usize,
        class_spans: &std::collections::BTreeSet<Span>,
        scope: &Scope,
    ) -> Result<Option<Folded>, LowerError> {
        // Each part's row, and whether its class wrote it (by span, so
        // earlier rewrites that shift `class_len` keep attribution intact).
        let parts: Vec<(&str, Attr, bool)> = expanded
            .iter()
            .filter_map(|a| {
                let (state, row) = state_of(&a.name)?;
                let row = Attr {
                    name: row.to_string(),
                    ..a.clone()
                };
                Some((state, row, class_spans.contains(&a.span)))
            })
            .collect();
        let Some((_, first, _)) = parts.first() else {
            return Ok(None);
        };
        if let Some((target, tag, element_span, class_expr)) = target {
            debug_assert!(!tag.is_empty());
            if let Some((state, row, from_class, (why, class_fix, escape))) =
                parts.iter().find_map(|(s, r, c)| {
                    let refused = target.refused(s, self.row_depth == 1);
                    refused.map(|info| (*s, r, *c, info))
                })
            {
                let line = element_span.line;
                if let Some((written, declared)) = from_class
                    .then(|| self.class_state_origin(class_expr, row.span))
                    .flatten()
                {
                    let rline = row.span.line;
                    let from = if row.span.source_id == element_span.source_id {
                        format!("`style {written}` (line {rline})")
                    } else if written == declared {
                        format!("imported `style {written}` (line {rline})")
                    } else {
                        format!("imported class `{written}` (`style {declared}`, line {rline})")
                    };
                    return err(
                        "lower-state-target",
                        format!("`{tag}` (line {line}) takes `:{state}` from {from}, and `{tag}` is {why} (LLP 1121 D8); {class_fix}{escape}"),
                        element_span,
                    );
                }
                return err(
                    "lower-state-target",
                    format!("`:{state}` on `{tag}` (line {line}): `{tag}` is {why} (LLP 1121 D8); {escape}"),
                    row.span,
                );
            }
        }
        let base: Vec<Attr> = expanded
            .iter()
            .filter(|a| state_of(&a.name).is_none())
            .cloned()
            .collect();
        for (state, row, _) in &parts {
            if row.name == "border-color" {
                shorthands::computed_list(self, scope, &row.name, &row.value)?;
            }
            if let Some(mut e) = refusal(state, row, true) {
                if e.id == "lower-state-literal" && row.written {
                    let attr = state_attr(&format!(":{state}"), &row.name);
                    if let Some(&winner) = class_meta.choices.get(&(attr.clone(), row.span)) {
                        debug_assert!(matches!(*state, "hover" | "focus-visible"));
                        debug_assert!(matches!(row.value, Expr::Ternary(..)));
                        let o = row.value.span();
                        let key = (o.source_id, o.line, o.col, attr);
                        let span = *self.state_class_spans.entry(key).or_insert(winner);
                        e = LowerError {
                            id: "lower-state-class",
                            message: format!("`{}` in `:{state}` differs across the arms of a conditional `class=`: the host applies a hover or focus look on its own with no computed value, so one node has one look per state. Give every arm the same look, or choose between two elements with `if`/`else`", row.name),
                            span,
                        };
                    }
                }
                return Err(e);
            }
        }
        // `:active` is the press D7's pressed paint shows on (theme2's 05:28
        // ruling (3)): the same paint said twice is refused, naming both.
        for (state, row, _) in parts.iter().filter(|(s, ..)| *s == "active") {
            let paint = match row.name.as_str() {
                "opacity" => "-exact-press-opacity",
                "-exact-press-scale" => "-exact-press-scale",
                _ => continue,
            };
            if base.iter().any(|a| a.name == paint) {
                return err(
                    "lower-state-press-paint",
                    format!("`{}` in `:{state}` and `{paint}` both say the press's look: keep one spelling (LLP 1121 D8, LLP 1061 D7)", row.name),
                    row.span,
                );
            }
        }
        // The conditions, from what the node writes; a state it never
        // writes never holds (`lower-state-dead`, a lint).
        let written = |name: &str| {
            base.iter()
                .rev()
                .find(|a| a.name == name)
                .map(|a| a.value.clone())
        };
        let span = first.span;
        let disabled = written("disabled");
        let mut checked: Option<Expr> = None;
        if parts.iter().any(|(s, ..)| *s == "checked") {
            for name in CHECKED_READS {
                let Some(v) = written(name) else { continue };
                let v = condition_literal(name, v);
                let v = match (name, crate::controls::without_ascriptions(&v)) {
                    (_, Expr::Bool(..)) => v,
                    ("aria-checked" | "aria-selected" | "aria-pressed", Expr::None(sp)) => {
                        Expr::Bool(false, *sp)
                    }
                    ("aria-checked" | "aria-selected" | "aria-pressed", _) => {
                        match expr::probe_type(self, &v, scope)? {
                            Ty::Bool => v,
                            Ty::Option(inner) if matches!(*inner, Ty::Bool | Ty::Unknown) => {
                                let sp = v.span();
                                Expr::Binary(
                                    BinOp::Eq,
                                    v.into(),
                                    Expr::Some(Expr::Bool(true, sp).into(), sp).into(),
                                    sp,
                                )
                            }
                            _ if matches!(name, "aria-checked" | "aria-pressed") => Expr::Binary(
                                BinOp::Eq,
                                v.clone().into(),
                                Expr::Str("true".into(), v.span()).into(),
                                v.span(),
                            ),
                            _ => v,
                        }
                    }
                    _ => v,
                };
                checked = Some(match checked {
                    Some(c) => Expr::Binary(BinOp::Or, c.into(), v.into(), span),
                    None => v,
                });
            }
        }
        // Each folded longhand: its value, where, written, whether its class
        // wrote every state row in it, its sources, and whether its base may
        // evaluate to `none` over an implied row.
        let mut folded: Vec<(String, Expr, Span, bool, bool, Fold, bool)> = Vec::new();
        let mut looks: Vec<(String, Vec<Attr>)> = Vec::new();
        for (state, row, _) in &parts {
            if !matches!(*state, "disabled" | "checked" | "active") {
                let rows = match looks.iter_mut().find(|(s, _)| s == state) {
                    Some((_, rows)) => rows,
                    None => {
                        looks.push((state.to_string(), Vec::new()));
                        &mut looks.last_mut().expect("just pushed").1
                    }
                };
                for (l, v) in longhands(row)? {
                    let name = checked_as(state, &l);
                    rows.retain(|r| r.name != name);
                    rows.push(Attr {
                        name,
                        value: v,
                        ..row.clone()
                    });
                }
            }
        }
        // `:checked` under `:disabled`: each state's rows in their order,
        // the class's then the node's.
        for state in ["checked", "disabled"] {
            let condition = match state {
                "disabled" => disabled.clone(),
                _ => checked.clone(),
            };
            let Some(condition) = condition else { continue };
            for (_, row, class) in parts.iter().filter(|(s, ..)| *s == state) {
                for (l, v) in longhands(row)? {
                    let (under, by_class, mut fold, fallback) =
                        match folded.iter().rposition(|(n, ..)| *n == l) {
                            Some(i) => {
                                let f = folded.remove(i);
                                (f.1, f.4 && *class, f.5, f.6)
                            }
                            // The authored base's, else `none` so any earlier
                            // implied row (a link's colour, a grouped sheet)
                            // stays underneath with `written = false`.
                            None => match base_of(&base, &l)? {
                                Some((value, i)) => {
                                    let a = &base[i];
                                    let fold = Fold {
                                        base: Some((a.span, a.name.clone())),
                                        parts: Vec::new(),
                                    };
                                    let fallback =
                                        class_meta.fallbacks.contains(&(a.name.clone(), a.span));
                                    (value, *class, fold, fallback)
                                }
                                None => (Expr::None(row.span), *class, Fold::default(), true),
                            },
                        };
                    // (Two parts of one state each stay: a later one with a
                    // `none` arm, or over fewer sides, leaves the earlier's.)
                    fold.parts.push((state, row.span));
                    let value = choose(condition.clone(), v, under, row.span)?;
                    folded.push((l, value, row.span, row.written, by_class, fold, fallback));
                }
            }
        }
        let disabled_look = parts.iter().any(|(s, ..)| *s == "disabled");
        let base_styled = disabled_look::styled(&base);
        let class_len = expanded[..class_len.min(expanded.len())]
            .iter()
            .filter(|a| state_of(&a.name).is_none())
            .count();
        let mut attrs = base;
        let base_len = attrs.len();
        let (mut by_class, mut folds, mut fallbacks) = (Vec::new(), Vec::new(), Vec::new());
        for (name, value, span, written, class, fold, fallback) in folded {
            attrs.push(Attr {
                name,
                value,
                span,
                written,
            });
            by_class.push(class);
            folds.push(fold);
            fallbacks.push(fallback);
        }
        // `:active`'s rows as the press paint's, the class's then the
        // node's (the node's wins), each at its `:active` row's span.
        let pressed = attrs.len();
        for (_, row, class) in parts.iter().filter(|(s, ..)| *s == "active") {
            let name = contract_syntax::state::state_attr(":active", &row.name);
            if let Some(at) = (pressed..attrs.len()).find(|i| attrs[*i].name == name) {
                attrs.remove(at);
                by_class.remove(at - base_len);
            }
            attrs.push(Attr {
                name,
                ..row.clone()
            });
            by_class.push(*class);
        }
        Ok(Some(Folded {
            attrs,
            looks,
            disabled_look: disabled_look || base_styled,
            class_len,
            base_len,
            pressed,
            by_class,
            folds,
            fallbacks,
        }))
    }
}
