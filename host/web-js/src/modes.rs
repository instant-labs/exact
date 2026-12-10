//! @ref LLP 1121 D7 — the app's modes on the JS target, which keeps no kernel
//! at run time, so the browser picks each token's slice:
//!
//! - a token that varies by an app axis is an unregistered custom property,
//!   `--x-<name>` (`--x-s<n>` for a synthetic one), which a row names as
//!   `var()`; its value is substituted where a row uses it, so `light-dark()`
//!   and a role inside resolve at the using element;
//! - the page has one rule per full tuple, `[data-x-modes="axis=value,…"]`,
//!   declaring every such token; the root's rule is also `:root`'s, so the
//!   first paint has the default tuple's values;
//! - a boundary (a node with `-exact-mode`, `color-scheme`, or, when a varying
//!   token names the accent, `accent-color`, whose rule then declares it in
//!   the element's own accent) is `data-x-b`, holding the inherited colour
//!   rows it sets itself as bits (an accent alone, all); a literal pin is
//!   `data-x-pin`. The runtime (`modes.js`) gives each its full tuple and
//!   writes every inherited colour row it does not set again, from the text
//!   of the nearest ancestor's row when that row read a token: each class
//!   says, per such row, the text's index or that it read none.
//!
//! The rows are the template kernel's, projected twice: once as the plan
//! says, and once with each varying token bound to a sentinel no row of the
//! first projection writes (a colour, a length or a number, by its kind:
//! `measures.rs`), which is then each token's `var()`.
//!
//! A development build (`--dev-reload`, LLP 1121 stage 4) makes every token
//! that overrides no role a property, varying or not, so the live table can
//! set any of them in place ([`every`], [`design`]); a release build folds
//! the others inline, as before, byte for byte.

use exact_kernel::style::sides::Pair;
use exact_kernel::style::theme::Kind;
use exact_kernel::StyleId;
use exact_plan::{BindingKind, Plan};
use exact_runner::bridge;
use exact_web::host::template::Parts;
use std::fmt::Write as _;

/// The inherited colour rows a boundary writes again, by bit, and each
/// one's CSS property (`modes.js`'s `CH`). `SymbolPalette` is no CSS here.
pub const CHANNELS: [(StyleId, &str); 7] = [
    (StyleId::TextColor, "color"),
    (StyleId::CaretColor, "caret-color"),
    (StyleId::Fill, "fill"),
    (StyleId::Stroke, "stroke"),
    (StyleId::AccentColor, "accent-color"),
    (StyleId::TextShadow, "text-shadow"),
    (StyleId::TextStrokeColor, "-webkit-text-stroke-color"),
];

thread_local! {
    /// A development build's: every token a property ([`every`]).
    static EVERY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Make every token that overrides no role a property while the returned
/// guard lives (a development build, LLP 1121 stage 4); restored after.
pub fn every(on: bool) -> impl Drop {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            EVERY.with(|e| e.set(self.0));
        }
    }
    Restore(EVERY.with(|e| e.replace(on)))
}

/// [`every`] for an emit of `plan`, the base scale's names asked once
/// beside it (`base_scale::keep`).
pub fn every_for(plan: &Plan, on: bool) -> (impl Drop, crate::base_scale::Kept) {
    (every(on), crate::base_scale::keep(plan))
}

pub(crate) fn every_token() -> bool {
    EVERY.with(std::cell::Cell::get)
}

/// Whether `plan` carries the built-in read-only `contrast` host trait (LLP 1121 D5).
pub fn has_contrast(plan: &Plan) -> bool {
    plan.axes
        .last()
        .is_some_and(|a| plan.str(a.name) == "contrast")
}

/// Whether `plan` has modes on the web: app axes, `when contrast=more:`, or a
/// theme and a `color-scheme` boundary, whose inherited token colours are
/// written again; in a development build, any theme.
pub fn active(plan: &Plan) -> bool {
    every_token() && !plan.theme.is_empty()
        || !plan.axes.is_empty()
        || !plan.theme.is_empty()
            && plan
                .bindings
                .iter()
                .any(|b| b.kind == BindingKind::Style && b.id == StyleId::ColorScheme as u16)
}

/// Whether `plan` needs the JS modes runtime (`modes.js`): app axes, a
/// `color-scheme` boundary (or `accent-color` with `contrast=more`), or a
/// development build. A release plan with only `when contrast=more:` runs as
/// pure CSS `@media (prefers-contrast: more)` with zero JS.
pub fn runtime(plan: &Plan) -> bool {
    every_token() && !plan.theme.is_empty()
        || plan.axes.iter().any(|a| plan.str(a.name) != "contrast")
        || !plan.theme.is_empty()
            && plan.bindings.iter().any(|b| {
                b.kind == BindingKind::Style
                    && (b.id == StyleId::ColorScheme as u16
                        || has_contrast(plan) && b.id == StyleId::AccentColor as u16)
            })
}

/// Each token that varies by an app axis, by its theme row's name, and its
/// custom property: its name with each character no identifier takes as
/// `-`, or `s<n>` for a synthetic token, `-<n>` added until it is unique.
/// In a development build every token, and a role override (not the tint's,
/// which rows keep as the role) as its role's sheet property (LLP 1121
/// stage 5), so a row naming the role reads the property a live edit sets.
pub fn properties(plan: &Plan) -> Vec<(String, String)> {
    use exact_kernel::style::roles;
    let mut out: Vec<(String, String)> = Vec::new();
    // A number token a font weight names stays inline (`measures`).
    let inline = crate::measures::inline_tokens(plan);
    for (i, row) in plan.theme.iter().enumerate() {
        let role = roles::role(plan.str(row.role));
        // A type or family token is a property a row it writes
        // (`measures::type_properties`).
        if crate::measures::kind(row).is_none_or(|k| matches!(k, Kind::Type | Kind::Family))
            || row.slices.len == 0 && !every_token()
            || role.is_some_and(roles::tint)
            || inline.iter().any(|(n, _)| n == plan.str(row.name))
        {
            continue;
        }
        let name = plan.str(row.name);
        if let Some(role) = role.and_then(roles::role_of) {
            out.push((name.to_string(), roles::theme_property(role)));
            continue;
        }
        let mut prop = match name.contains('(') {
            true => format!("--x-s{i}"),
            false => format!(
                "--x-{}",
                name.chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '-'
                    })
                    .collect::<String>()
            ),
        };
        let base = prop.clone();
        let mut n = i;
        while out.iter().any(|(_, p)| *p == prop) {
            prop = format!("{base}-{n}");
            n += 1;
        }
        out.push((name.to_string(), prop));
    }
    out
}

/// A plan's modes as the build writes them.
pub struct Modes {
    /// Each varying token: its name, its property and its sentinel's texts
    /// (the value first, then the CSS it writes).
    tokens: Vec<(String, String, Vec<String>)>,
    /// Each varying token's kind, as [`Modes::project`] found it: a shadow's
    /// sentinel marks the whole declaration it writes.
    kinds: Vec<Kind>,
    /// The varying tokens whose value names the accent in some tuple, by
    /// property: an element with its own `accent-color` declares them again.
    accent: Vec<String>,
    /// What the rows read from a token write, by index: a class's channel.
    pub texts: Vec<String>,
    /// Where each text is in `texts`.
    text_at: std::collections::HashMap<String, usize>,
    /// Each type or family token's property a row it writes:
    /// `(name, row, property)` (`measures::type_properties`).
    types: Vec<(String, StyleId, String)>,
    /// Mode-varying text-style fill properties for type tokens
    /// (`measures::type_style_properties`).
    type_styles: Vec<(String, StyleId, String)>,
}

impl Modes {
    /// `None` when `plan` has no modes ([`active`]).
    pub fn new(plan: &Plan) -> Option<Modes> {
        if !active(plan) {
            return None;
        }
        let tokens = properties(plan)
            .into_iter()
            .map(|(name, prop)| (name, prop, Default::default()))
            .collect();
        let every = every_token();
        let mut modes = Modes {
            tokens,
            kinds: Vec::new(),
            accent: Vec::new(),
            texts: Vec::new(),
            text_at: Default::default(),
            types: crate::measures::type_properties(plan, every),
            type_styles: crate::measures::type_style_properties(plan, every),
        };
        modes.accent = rules(plan, &properties(plan)).1;
        Some(modes)
    }

    /// The tree's parts (`style::project`) with every varying token a
    /// `var()`, each inherited colour row's channel in its CSS, and the
    /// boundaries' attributes.
    pub fn project(
        &mut self,
        plan: &Plan,
        sites: &crate::emit::Sites,
        warnings: &mut Vec<String>,
    ) -> Result<
        (
            Vec<Option<Parts>>,
            crate::paint::MediaPaintMap,
            crate::emit::svg_refs::RepeatedSvg,
        ),
        String,
    > {
        crate::measures::refuse_inline(plan)?;
        let (mut parts, mut media_paint, mut repeated_svg) =
            crate::style::project_with_media(plan, sites, warnings)?;
        if !self.tokens.is_empty() {
            let plain = written(&parts);
            let kinds: Vec<Kind> = self
                .tokens
                .iter()
                .map(|(name, ..)| {
                    plan.theme
                        .iter()
                        .find(|r| plan.str(r.name) == name)
                        .and_then(crate::measures::kind)
                        .unwrap_or(Kind::Color)
                })
                .collect();
            let forms = |k: u32, i: usize| match kinds[i] {
                Kind::Color => sentinel((0xe1 + k) & 0xff, i).to_vec(),
                kind => crate::measures::sentinel(kind, k, i),
            };
            // An offset whose sentinels the plain projection never writes,
            // and none of which writes another's.
            let k = (0..=0xffu32)
                .find(|k| {
                    let all: Vec<Vec<String>> =
                        (0..self.tokens.len()).map(|i| forms(*k, i)).collect();
                    all.iter().enumerate().all(|(i, f)| {
                        f.iter().all(|form| {
                            !plain.contains(form.as_str())
                                && all.iter().enumerate().all(|(j, g)| {
                                    i == j || g.iter().all(|other| !other.contains(form.as_str()))
                                })
                        })
                    })
                })
                .ok_or("no sentinel is free of the app's own values")?;
            for (i, (name, _, f)) in self.tokens.iter_mut().enumerate() {
                *f = forms(k, i);
                bridge::edit_token(plan, name, &f[0], &[]);
            }
            self.kinds = kinds;
            // The variant's own warnings are the first projection's again, but a form the browser has no
            // counterpart for that only this mode's tokens set is warned for here (LLP 1123 D17)
            let mut more = Vec::new();
            let projected = crate::style::project_with_media(plan, sites, &mut more);
            warnings.extend(
                more.into_iter()
                    .filter(|w| crate::style::owner_rows::is_use(w)),
            );
            // The plan's own tokens again (an edit is the runner's, D13).
            let _ = bridge::role_overrides(plan);
            let (p, mp, rsvg) = projected?;
            parts = p;
            media_paint = mp;
            repeated_svg = rsvg;
            for p in parts.iter_mut().flatten() {
                p.css = self.substitute(&p.css);
                for (_, look) in &mut p.looks {
                    *look = self.substitute(look);
                }
                for (_, decls) in &mut p.media {
                    *decls = self.substitute(decls);
                }
                p.props.retain(|_, v| {
                    *v = self.substitute(v);
                    true
                });
            }
        }
        let mut uses = Vec::new();
        for (i, node) in plan.nodes.iter().enumerate() {
            if let Some(p) = parts[i].as_mut() {
                self.type_rows(plan, &node, p);
                self.math_rows_in(plan, node.bindings.iter(), &mut p.css, &mut uses)?;
                for (m, (_, decls)) in plan
                    .media_for(exact_plan::NodesId(i as u32))
                    .iter()
                    .zip(&mut p.media)
                {
                    self.type_rows_in(plan, m.bindings.iter(), decls);
                    self.math_rows_in(plan, m.bindings.iter(), decls, &mut uses)?;
                }
                let at = plan.looks.partition_point(|l| (l.node.0 as usize) < i);
                for l in plan.looks[at..]
                    .iter()
                    .take_while(|l| l.node.0 as usize == i)
                {
                    if let Some((_, decls)) = p.looks.iter_mut().find(|(s, _)| *s == l.state) {
                        self.math_rows_in(plan, l.bindings.iter(), decls, &mut uses)?;
                    }
                }
                // A form with no browser counterpart whose value reads a token warns whatever a mode resolves it to
                warnings.extend(
                    (uses.drain(..)).filter_map(|id| crate::style::owner_rows::warning(i, id)),
                );
                if runtime(plan) {
                    self.boundary(plan, &node, p);
                }
            }
        }
        Ok((parts, media_paint, repeated_svg))
    }

    /// A node's static rows that name a type or family token the page
    /// declares, each written as its part's `var()`. No sentinel marks a
    /// part (a style is `normal` or `italic`, a weight a whole number, a
    /// family a stack the plan declares), so the declaration a row writes
    /// is found by its property: a token reaches a text with no element
    /// children only (`forma-inherited-axis`), whose own rows these are.
    fn type_rows(&self, plan: &Plan, node: &exact_plan::NodesRow, p: &mut Parts) {
        self.type_rows_in(plan, node.bindings.iter(), &mut p.css);
    }

    fn type_rows_in(
        &self,
        plan: &Plan,
        bindings: impl Iterator<Item = exact_plan::BindingsId>,
        target: &mut String,
    ) {
        if self.types.is_empty() {
            return;
        }
        let rows: Vec<_> = bindings
            .map(|b| plan.binding(b))
            .filter(|b| b.kind == BindingKind::Style)
            .collect();
        for (id, css, _) in crate::measures::TYPE_ROWS {
            // The row that wins: the last of its id, as the projection
            // applies them (a node's own `font-weight=400` after `font`).
            let Some(b) = rows.iter().rev().find(|b| b.id == id as u16) else {
                continue;
            };
            let Some(text) = crate::style::literal(plan, plan.code(b.expr)) else {
                continue;
            };
            let Some(name) = text.as_str().map(str::trim) else {
                continue;
            };
            let Some((.., prop)) = self.types.iter().find(|(n, i, _)| n == name && *i == id) else {
                continue;
            };
            if let Some((_, _, at)) = spans(target).into_iter().rev().find(|(n, ..)| *n == css) {
                target.replace_range(at, &format!("var({prop})"));
            }
        }
        // A static `font` / `font-size` naming a type token whose text style
        // varies across modes fills its unwritten weight and leading from the
        // mode's fill properties rather than tuple 0's style.
        if !self.type_styles.is_empty() {
            if let Some(size_name) = rows
                .iter()
                .rev()
                .find(|b| b.id == StyleId::FontSize as u16)
                .and_then(|b| crate::style::literal(plan, plan.code(b.expr)))
                .and_then(|v| v.as_str().map(|s| s.trim().to_string()))
            {
                for (id, css) in exact_web::css::text_style::ROWS {
                    let Some((.., prop)) = self
                        .type_styles
                        .iter()
                        .find(|(n, i, _)| *n == size_name && *i == id)
                    else {
                        continue;
                    };
                    let has_explicit = rows.iter().any(|b| {
                        b.id == id as u16
                            && crate::style::literal(plan, plan.code(b.expr))
                                .and_then(|v| v.as_str().map(|s| s.trim() != size_name))
                                .unwrap_or(true)
                    });
                    if has_explicit {
                        continue;
                    }
                    if let Some((_, value, at)) =
                        spans(target).into_iter().rev().find(|(n, ..)| *n == css)
                    {
                        let replacement = if value.starts_with("var(") && value.ends_with(')') {
                            if let Some(comma) = value.find(',') {
                                format!("{},var({prop}))", &value[..comma])
                            } else {
                                format!("var({prop})")
                            }
                        } else {
                            format!("var({prop})")
                        };
                        target.replace_range(at, &replacement);
                    } else {
                        target.push_str(&format!("{css}:var({prop});"));
                    }
                }
            }
        }
    }

    /// A node's static rows whose value is `calc()`, `min()`, `max()` or
    /// `clamp()` over a token the page declares (`calc(space-2 * -1)`):
    /// the kernel folded the token's sentinel into its arithmetic, so the
    /// declaration is written again from the literal, each such token its
    /// `var()` and any other length token its CSS, for the browser's
    /// `calc()` to evaluate. Each form with no browser counterpart whose value
    /// reads such a token goes to `uses`.
    fn math_rows_in(
        &self,
        plan: &Plan,
        bindings: impl Iterator<Item = exact_plan::BindingsId>,
        target: &mut String,
        uses: &mut Vec<StyleId>,
    ) -> Result<(), String> {
        let rows: Vec<_> = (bindings.map(|b| plan.binding(b)))
            .filter(|b| b.kind == BindingKind::Style)
            .collect();
        for (at, b) in rows.iter().enumerate() {
            // A row's declaration holds its last binding, as the projection
            // and an `@media` rule apply them in order.
            if rows[at + 1..].iter().any(|later| later.id == b.id) {
                continue;
            }
            let Some(text) = crate::style::literal(plan, plan.code(b.expr)) else {
                continue;
            };
            let Some(text) = text.as_str().map(str::trim) else {
                continue;
            };
            let mut declared = false;
            let Some(css) = exact_kernel::style::theme::math_with(text, |word| {
                if let Some((_, prop, _)) = self.tokens.iter().find(|(n, ..)| n == word) {
                    declared = true;
                    return Some(format!("var({prop})"));
                }
                let row = plan.theme.iter().find(|r| plan.str(r.name) == word)?;
                (crate::measures::kind(row) == Some(Kind::Length)).then(|| {
                    crate::measures::css(Kind::Length, crate::measures::value_at(plan, row, 0))
                })
            }) else {
                continue;
            };
            if !declared {
                continue;
            }
            let Some(id) = StyleId::from_bit(u32::from(b.id)) else {
                continue;
            };
            // A form the browser has no counterpart for writes no declaration to hold the token, and is warned for
            // (LLP 1123 D17)
            if crate::style::owner_rows::unwritten(id) {
                uses.push(id);
                continue;
            }
            let prop = crate::style::css_property(id);
            // A side of a pair named logically is declared by its logical
            // name (`exact_web::css::inline_side`).
            let logical = Pair::of(id).map(|_| exact_web::css::logical_side(id));
            let Some((.., at)) =
                (spans(target).into_iter().rev()).find(|(n, ..)| *n == prop || Some(*n) == logical)
            else {
                return Err(format!("`{prop}=\"{text}\"`: the JS target writes no `{prop}` declaration to hold it; write the token's value, or a token for the whole expression in the design"));
            };
            target.replace_range(at, &css);
        }
        Ok(())
    }

    /// `text` with each sentinel its token's `var()`.
    fn substitute(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (i, (_, prop, forms)) in self.tokens.iter().enumerate() {
            // A shadow's: each declaration whose value holds its marker.
            if matches!(self.kinds.get(i), Some(Kind::BoxShadow | Kind::TextShadow)) {
                let marker = forms[1].as_str();
                let mut next = String::new();
                for (name, value) in declarations(&out) {
                    let value = if value.contains(marker) {
                        format!("var({prop})")
                    } else {
                        value.to_string()
                    };
                    let _ = write!(next, "{name}:{value};");
                }
                if out.contains(marker) {
                    out = next;
                }
                continue;
            }
            for form in forms {
                if out.contains(form.as_str()) {
                    out = out.replace(form.as_str(), &format!("var({prop})"));
                }
            }
        }
        out
    }

    /// A node's channels, and its boundary attributes when it is one.
    fn boundary(&mut self, plan: &Plan, node: &exact_plan::NodesRow, p: &mut Parts) {
        let rows: Vec<_> = node
            .bindings
            .iter()
            .map(|b| plan.binding(b))
            .filter(|b| b.kind == BindingKind::Style)
            .collect();
        let has = |id: StyleId| rows.iter().find(|b| b.id == id as u16);
        // The rows its CSS sets: a bound one is the runtime's to say (`Sx`).
        let mut own = 0u32;
        let mut channels = String::new();
        for (j, (id, prop)) in CHANNELS.iter().enumerate() {
            // A clear sets no row: the one around reaches through it.
            let Some(value) = declaration(&p.css, prop)
                .filter(|v| {
                    !(v.eq_ignore_ascii_case("unset")
                        || v.eq_ignore_ascii_case("inherit")
                        || *id == StyleId::TextColor && v.eq_ignore_ascii_case("currentcolor"))
                })
                .map(str::to_string)
            else {
                continue;
            };
            own |= 1 << j;
            // What the literal read: a token, or none (a host's own colour).
            let named = has(*id).is_some_and(|b| {
                crate::style::literal(plan, plan.code(b.expr)).is_some_and(|v| {
                    exact_kernel::style::theme::take_named();
                    let mut scratch = exact_kernel::StyleProps::default();
                    let ok = bridge::set_binding_style(&mut scratch, b, &v, plan).is_ok();
                    exact_kernel::style::theme::take_named() != 0 && ok
                })
            });
            let at = match named {
                true => self.text(&format!("{prop}:{value}")) as i64,
                false => -1,
            };
            let _ = write!(channels, "--xi{j}:{at};");
        }
        p.css.push_str(&channels);
        let pin = has(StyleId::Mode);
        let boundary = pin.is_some() || has(StyleId::ColorScheme).is_some();
        // An accent that is a token naming the accent: on a boundary, which
        // declares the token itself, `--exact-accent` would name itself (as
        // css.rs leaves `var(--exact-accent, AccentColor)` out), so the one
        // around stands; elsewhere it reads the token from above.
        let named = declaration(&p.css, "accent-color").and_then(|v| {
            self.accent
                .iter()
                .find(|a| v.contains(&format!("var({a})")))
                .cloned()
        });
        let names_accent = named.is_some();
        if let Some(prop) = named.filter(|_| boundary) {
            if let Some(v) = declaration(&p.css, "--exact-accent").map(str::to_string) {
                p.css = p.css.replace(&format!("--exact-accent:{v};"), "");
            }
            p.props.insert("data-x-accent".into(), prop);
        }
        let accent =
            !self.accent.is_empty() && has(StyleId::AccentColor).is_some() && !names_accent;
        // An accent alone declares the tokens again and writes no row: an
        // inherited colour is the one its parent computed, as the kernel's.
        if boundary {
            p.props.insert("data-x-b".into(), own.to_string());
        } else if accent {
            p.props
                .insert("data-x-b".into(), ((1 << CHANNELS.len()) - 1).to_string());
        }
        if let Some(text) = pin.and_then(|b| crate::style::literal(plan, plan.code(b.expr))) {
            if let Some(text) = text.as_str() {
                p.props.insert("data-x-pin".into(), text.to_string());
            }
        }
    }

    /// The index of `text` in [`Modes::texts`].
    fn text(&mut self, text: &str) -> usize {
        match self.text_at.get(text) {
            Some(i) => *i,
            None => {
                self.texts.push(text.to_string());
                self.text_at.insert(text.to_string(), self.texts.len() - 1);
                self.texts.len() - 1
            }
        }
    }

    /// The page's CSS for its modes.
    pub fn css(&self, plan: &Plan) -> String {
        rules(plan, &properties(plan)).0
    }

    /// The module's call that installs the runtime (`modes.js`), each class
    /// named by its content-addressed class name (`c_<hash>` / `ci_<hash>`):
    /// the axes, each class's channels, the texts, each class's properties that
    /// name a token, the properties of the tokens that name the accent, and
    /// each varying token's name by its property (`layout <id>`).
    pub fn js(&self, plan: &Plan, classes: &[(String, String)]) -> String {
        let axes: Vec<String> = plan
            .axes
            .iter()
            .filter(|a| plan.str(a.name) != "contrast")
            .map(|a| {
                let values: Vec<&str> = plan.str(a.values).split('|').collect();
                format!(
                    "[{},{}]",
                    json(plan.str(a.name)),
                    serde_json::to_string(&values).unwrap()
                )
            })
            .collect();
        // Each class's declarations that name a varying token, which a
        // page rendered ahead wrote inline as their default tuple's values.
        let (mut channels, mut vars) = (Vec::new(), Vec::new());
        for (name, c) in classes {
            let mut each = Vec::new();
            for j in 0..CHANNELS.len() {
                let tag = format!("--xi{j}:");
                if let Some(at) = c.find(&tag) {
                    let rest = &c[at + tag.len()..];
                    each.push(format!(
                        "{j}:{}",
                        &rest[..rest.find(';').unwrap_or(rest.len())]
                    ));
                }
            }
            if !each.is_empty() {
                channels.push(format!("{name}:{{{}}}", each.join(",")));
            }
            // A development build's role overrides read their sheet
            // property too (LLP 1121 stage 5): a page rendered ahead drops
            // its baked value for it, as for a token's.
            let named: Vec<&str> = declarations(c)
                .into_iter()
                .filter(|(_, value)| {
                    value.contains("var(--x-") || every_token() && value.contains("var(--exact-")
                })
                .map(|(name, _)| name)
                .collect();
            if !named.is_empty() {
                vars.push(format!("{name}:{}", serde_json::to_string(&named).unwrap()));
            }
        }
        // A development build's design and structure digests, for the live
        // table's base and the batches its page takes.
        let design = match every_token() {
            true => format!(
                ",{},{}",
                json(&exact_runner::design::digest(
                    &exact_runner::design::tokens(plan)
                )),
                json(&exact_runner::design::shape(plan))
            ),
            false => String::new(),
        };
        // A companion property beside a declared colour token that carries an
        // out-of-range relative colour in some tuple, so `layout <id>` names
        // the token for a bound `color-mix()` operand too (LLP 1095 D10).
        let mix_props = mix_properties(plan, &properties(plan));
        format!(
            "$modes([{}],{{{}}},{},{{{}}},{},{{{}}}{design});",
            axes.join(","),
            channels.join(","),
            serde_json::to_string(&self.texts).unwrap(),
            vars.join(","),
            serde_json::to_string(&self.accent).unwrap(),
            self.tokens
                .iter()
                .map(|(name, prop, _)| (name, prop))
                .chain(mix_props.iter().map(|(name, prop)| (name, prop)))
                .chain(self.types.iter().map(|(name, _, prop)| (name, prop)))
                .map(|(name, prop)| format!("{}:{}", json(prop), json(name)))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

/// The page's tuple rules for the varying tokens `props` (name, property),
/// and the properties of those whose value names the accent in some tuple.
/// A boundary whose own accent is one (`data-x-accent`) declares
/// `--exact-accent` in each tuple where that token is a colour of its own.
fn rules(plan: &Plan, props: &[(String, String)]) -> (String, Vec<String>) {
    let contrast = has_contrast(plan);
    let axes: Vec<(&str, Vec<&str>)> = plan
        .axes
        .iter()
        .filter(|a| plan.str(a.name) != "contrast")
        .map(|a| (plan.str(a.name), plan.str(a.values).split('|').collect()))
        .collect();
    let _profiles = exact_kernel::style::profiled::declarations(
        plan.profiles
            .iter()
            .map(|row| (plan.str(row.name), plan.str(row.src), plan.str(row.intent))),
    );
    let (mut css, mut accent) = (String::new(), Vec::new());
    if axes.is_empty() && !contrast && !every_token() {
        return (css, accent);
    }
    let type_props = crate::measures::type_properties(plan, every_token());
    let type_style_props = crate::measures::type_style_properties(plan, every_token());
    let mix_props = mix_properties(plan, props);
    let app_tuples: u32 = axes.iter().map(|(_, v)| v.len() as u32).product();
    let mut texts = Vec::new();
    let mut contrast_css = String::new();
    let mut contrast_texts = Vec::new();
    for app_tuple in 0..app_tuples {
        let t0 = if contrast { app_tuple * 2 } else { app_tuple };
        let table0 = bridge::theme_table_at(plan, t0);
        let sel_attr = format!("[data-x-modes=\"{}\"]", key(&axes, app_tuple));
        let selector = if axes.is_empty() && !every_token() {
            ":root".to_string()
        } else if app_tuple == 0 {
            format!(":root,{sel_attr}")
        } else {
            sel_attr.clone()
        };
        let _ = write!(css, "{selector}{{");
        let mut normal_props = Vec::new();
        for (name, prop) in props {
            let Some(entry) = table0.iter().find(|e| *e.name == **name && !e.role) else {
                continue;
            };
            let text = css_of(entry);
            if text.contains("--exact-accent") && !accent.contains(prop) {
                accent.push(prop.clone());
            }
            let _ = write!(css, "{prop}:{text};");
            if contrast {
                normal_props.push((name.as_str(), prop.as_str(), text.clone()));
            }
            texts.push((sel_attr.clone(), prop.clone(), text));
        }
        let mut normal_mix = Vec::new();
        for (name, mix_prop) in &mix_props {
            let Some(entry) = table0.iter().find(|e| *e.name == **name && !e.role) else {
                continue;
            };
            let text = mix_css_of(entry);
            let _ = write!(css, "{mix_prop}:{text};");
            if contrast {
                normal_mix.push((name.as_str(), mix_prop.as_str(), text));
            }
        }
        let mut normal_types = Vec::new();
        for (name, id, prop) in &type_props {
            if let Some(text) = type_part_at(plan, name, *id, t0) {
                let _ = write!(css, "{prop}:{text};");
                if contrast {
                    normal_types.push((name.as_str(), *id, prop.as_str(), text));
                }
            }
        }
        let mut normal_type_styles = Vec::new();
        for (name, id, prop) in &type_style_props {
            if let Some(text) = crate::measures::style_fill_at(plan, name, *id, t0) {
                let _ = write!(css, "{prop}:{text};");
                if contrast {
                    normal_type_styles.push((name.as_str(), *id, prop.as_str(), text));
                }
            }
        }
        css.push('}');
        if contrast {
            let t1 = t0 + 1;
            let table1 = bridge::theme_table_at(plan, t1);
            let mut more = String::new();
            for (name, prop, text0) in &normal_props {
                let Some(entry) = table1.iter().find(|e| *e.name == **name && !e.role) else {
                    continue;
                };
                let text1 = css_of(entry);
                if text1.contains("--exact-accent") && !accent.iter().any(|p| p == prop) {
                    accent.push((*prop).to_string());
                }
                if text1 != *text0 || every_token() {
                    let _ = write!(more, "{prop}:{text1};");
                }
                contrast_texts.push((sel_attr.clone(), (*prop).to_string(), text0.clone(), text1));
            }
            for (name, mix_prop, text0) in &normal_mix {
                let Some(entry) = table1.iter().find(|e| *e.name == **name && !e.role) else {
                    continue;
                };
                let text1 = mix_css_of(entry);
                if text1 != *text0 || every_token() {
                    let _ = write!(more, "{mix_prop}:{text1};");
                }
            }
            for (name, id, prop, text0) in &normal_types {
                if let Some(text1) = type_part_at(plan, name, *id, t1) {
                    if text1 != *text0 || every_token() {
                        let _ = write!(more, "{prop}:{text1};");
                    }
                }
            }
            for (name, id, prop, text0) in &normal_type_styles {
                if let Some(text1) = crate::measures::style_fill_at(plan, name, *id, t1) {
                    if text1 != *text0 || every_token() {
                        let _ = write!(more, "{prop}:{text1};");
                    }
                }
            }
            if !more.is_empty() {
                let _ = write!(contrast_css, "{selector}{{{more}}}");
            }
        }
    }
    let write_accent = |out: &mut String, selector: &str, prop: &str, text: &str| {
        let _ = write!(
            out,
            "{selector}[data-x-accent=\"{prop}\"]{{--exact-accent:{text}}}"
        );
        if text.trim() != "AccentColor" {
            let _ = write!(
                out,
                "{selector}[data-x-accent=\"{prop}\"]{{--exact-accent-said:var(--exact-accent)}}"
            );
        } else {
            let _ = write!(
                out,
                "{selector}[data-x-accent=\"{prop}\"]{{--exact-accent-said:var(--exact-accent-design)}}"
            );
        }
    };
    for (selector, prop, text) in texts {
        if accent.contains(&prop) && !text.contains("--exact-accent") {
            write_accent(&mut css, &selector, &prop, &text);
        }
    }
    for (selector, prop, text0, text1) in contrast_texts {
        if accent.contains(&prop)
            && !text1.contains("--exact-accent")
            && (text1 != text0 || every_token())
        {
            write_accent(&mut contrast_css, &selector, &prop, &text1);
        }
    }
    if !contrast_css.is_empty() {
        let _ = write!(css, "@media (prefers-contrast: more){{{contrast_css}}}");
    }
    (css, accent)
}

/// Type or family token `name`'s part for row `id` in app tuple `tuple`, as
/// the page's rules declare it (`measures::part_css`).
fn type_part_at(plan: &Plan, name: &str, id: StyleId, tuple: u32) -> Option<String> {
    let row = plan.theme.iter().find(|r| plan.str(r.name) == name)?;
    let kind = crate::measures::kind(row)?;
    crate::measures::part_css(plan, kind, id, crate::measures::value_at(plan, row, tuple))
}

/// A token's text as the page's rules declare it: a colour's CSS, a length's
/// or number's (`measures::css`).
fn css_of(entry: &exact_kernel::style::theme::Entry) -> String {
    if entry.kind != Kind::Color {
        return crate::measures::css(entry.kind, &entry.value);
    }
    let value = &*entry.value;
    let colour = exact_kernel::ColorValue::parse_light_dark(value)
        .or_else(|| exact_kernel::Color::parse(value).map(exact_kernel::ColorValue::Fixed));
    let mut text = String::new();
    match colour {
        Some(c) => match written_colour(value, c) {
            Some(written) => text.push_str(written),
            None => exact_kernel::gradient::color_css(&mut text, c),
        },
        None => text.push_str("transparent"),
    }
    text
}

/// A legacy colour token's text when the build carried it as the function
/// it was read from, its bytes not its value (`exact_forma::Half::Written`:
/// an `hsl()` hue, an alpha between two bytes): the page writes it as is,
/// so a `color-mix()` the browser makes reads what the build's fold read
/// (LLP 1095 D10). `None` for any other colour, which is the kernel's CSS.
pub(crate) fn written_colour(text: &str, colour: exact_kernel::ColorValue) -> Option<&str> {
    use exact_kernel::ColorValue::{Fixed, LightDark};
    let halves = text.trim_start();
    let halves = halves.strip_prefix("light-dark(").unwrap_or(halves);
    (matches!(colour, Fixed(_) | LightDark(..)) && halves.contains('(')).then_some(text)
}

/// A colour token's text for a web run-time `color-mix()` operand when the plan
/// carries a relative colour past CSS's parse clamps (for example `oklab(1.4 0 0)`
/// from `oklab(from white 1.4 0 0)`): `color(srgb-linear …)` is unclamped in
/// CSS Color 4 §10.2, so the browser mixes the same colour
/// `exact_color::parse_unclamped` reads in the build's fold and the native
/// runner (LLP 1095 D10). `None` when CSS already reads `text` unclamped.
pub(crate) fn unclamped_mix_css(text: &str) -> Option<String> {
    let half = |part: &str| -> Option<String> {
        let exact_color::Parsed::Wide(unclamped) = exact_color::parse_unclamped(part)? else {
            return None;
        };
        let exact_color::Parsed::Wide(clamped) = exact_color::parse(part)? else {
            return None;
        };
        if unclamped == clamped {
            return None;
        }
        let linear = unclamped.linear_srgb();
        if !linear.iter().all(|c| c.is_finite()) {
            return None;
        }
        let mut out =
            exact_color::Wide::new(exact_color::Space::SrgbLinear, linear, unclamped.alpha);
        out.missing[3] = unclamped.missing[3];
        Some(out.css())
    };
    let trimmed = text.trim();
    if let Some((light, dark)) = exact_color::light_dark(trimmed) {
        let (l, d) = (half(light), half(dark));
        if l.is_none() && d.is_none() {
            return None;
        }
        let keep = |raw: &str| {
            let raw = raw.trim();
            match exact_kernel::ColorValue::parse_light_dark(raw)
                .or_else(|| exact_kernel::Color::parse(raw).map(exact_kernel::ColorValue::Fixed))
            {
                Some(c) => match written_colour(raw, c) {
                    Some(w) => w.to_string(),
                    None => {
                        let mut css = String::new();
                        exact_kernel::gradient::color_css(&mut css, c);
                        css
                    }
                },
                None => raw.to_string(),
            }
        };
        return Some(format!(
            "light-dark({}, {})",
            l.unwrap_or_else(|| keep(light)),
            d.unwrap_or_else(|| keep(dark))
        ));
    }
    half(trimmed)
}

/// Companion custom properties (`(token_name, mix_prop)`) for declared colour
/// tokens in `props` that carry an out-of-range relative colour in at least one
/// tuple: ordinary rows read `prop` (clamped as CSS paints it), while run-time
/// `color-mix()` operands read `mix_prop` (unclamped `color(srgb-linear …)`).
pub(crate) fn mix_properties(plan: &Plan, props: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, prop) in props {
        let Some(row) = plan.theme.iter().find(|r| plan.str(r.name) == name) else {
            continue;
        };
        if crate::measures::kind(row) != Some(Kind::Color) {
            continue;
        }
        let needs_mix = unclamped_mix_css(plan.str(row.value)).is_some()
            || plan.theme_slices[row.slices.start as usize..][..row.slices.len as usize]
                .iter()
                .any(|s| unclamped_mix_css(plan.str(s.value)).is_some());
        if !needs_mix {
            continue;
        }
        let base = match prop.strip_prefix("--x-") {
            Some(rest) => format!("--xm-{rest}"),
            None => format!("--xm-{}", prop.trim_start_matches('-')),
        };
        let mut mix_prop = base.clone();
        let mut n = 0usize;
        while props.iter().any(|(_, p)| *p == mix_prop) || out.iter().any(|(_, p)| *p == mix_prop) {
            mix_prop = format!("{base}-{n}");
            n += 1;
        }
        out.push((name.clone(), mix_prop));
    }
    out
}

/// A colour entry's CSS for its companion `color-mix()` property: unclamped
/// `color(srgb-linear …)` when out of range, else [`css_of`].
fn mix_css_of(entry: &exact_kernel::style::theme::Entry) -> String {
    unclamped_mix_css(&entry.value).unwrap_or_else(|| css_of(entry))
}

/// The same CSS source a painted row reads for this colour in the canvas's tuple.
pub(super) fn surface_color(plan: &Plan, id: exact_plan::ThemeId) -> String {
    let row = &plan.theme[id.0 as usize];
    let name = plan.str(row.name);
    if let Some(role) = exact_kernel::style::roles::role(plan.str(row.role)) {
        let mut css = String::new();
        exact_kernel::gradient::color_css(&mut css, exact_kernel::ColorValue::Role(role));
        return css;
    }
    if let Some((_, property)) = properties(plan).into_iter().find(|(n, _)| n == name) {
        return format!("var({property})");
    }
    let table = bridge::theme_table_at(plan, 0);
    css_of(
        table
            .iter()
            .find(|e| e.name.as_ref() == name)
            .expect("checked colour token"),
    )
}

/// A development build's design for the live table (LLP 1121 stage 4): the
/// plan's structure and design digests and each token's wire text, and for
/// each token the page declares, its property and its CSS per full tuple, as
/// [`rules`] writes them. The dev loop sends the changed ones as a batch.
pub fn design(plan: &Plan) -> serde_json::Value {
    use exact_runner::design;
    let tokens = design::tokens(plan);
    let token_rows = if tokens.is_empty() {
        Vec::new()
    } else {
        rows(plan, &Declared::of(plan), None)
    };
    serde_json::json!({
        "structure": structure(plan),
        "shape": design::shape(plan),
        "digest": design::digest(&tokens),
        "tokens": token_rows,
    })
}

/// The plan's structure as the dev loop keeps a build by it: the plan's,
/// and the base names the sheet declares (`base_scale::named`), so an edit
/// that comes to name one the sheet lacks (`card.pad: space.md` to
/// `space.lg`) rebuilds, never batches a `var()` nothing declares (B2 round
/// 1, Astra 2). A plan that names none keeps the plan's alone.
pub fn structure(plan: &Plan) -> String {
    structure_of(plan, plan)
}

/// [`structure`] of `values`, a patched copy of `plan` (a scrub's frame,
/// `design-serve`): the plan's own, as patching appends to its pool, and the
/// base names the patched values may read.
pub fn structure_of(plan: &Plan, values: &Plan) -> String {
    let mut structure = exact_runner::design::structure(plan);
    let bases = crate::base_scale::named(values).join(" ");
    if !bases.is_empty() {
        structure = format!("{structure} {bases}");
    }
    let mix = mix_properties(values, &properties(values));
    if !mix.is_empty() {
        structure.push_str(" mix:");
        for (i, (_, prop)) in mix.iter().enumerate() {
            if i > 0 {
                structure.push(',');
            }
            structure.push_str(prop);
        }
    }
    structure
}

/// What [`rows`] reads of a plan besides its design values: which token
/// each property declares, which a type token's rows write, which are
/// written inline. A plan whose values alone changed keeps it.
pub struct Declared {
    props: Vec<(String, String)>,
    mix_props: Vec<(String, String)>,
    types: Vec<(String, StyleId, String)>,
    type_styles: Vec<(String, StyleId, String)>,
    inline: Vec<(String, String)>,
}

impl Declared {
    pub fn of(plan: &Plan) -> Declared {
        let props = properties(plan);
        let mix_props = mix_properties(plan, &props);
        let every = every_token();
        Declared {
            props,
            mix_props,
            types: crate::measures::type_properties(plan, every),
            type_styles: crate::measures::type_style_properties(plan, every),
            inline: crate::measures::inline_tokens(plan),
        }
    }
}

/// The design rows of `plan`'s tokens, as [`design`] gives them: every one,
/// or those `only` names.
pub fn rows(plan: &Plan, declared: &Declared, only: Option<&[String]>) -> Vec<serde_json::Value> {
    use exact_runner::design;
    // The app's profiles, as `rules` reads a profile colour.
    let _profiles = exact_kernel::style::profiled::declarations(
        plan.profiles
            .iter()
            .map(|row| (plan.str(row.name), plan.str(row.src), plan.str(row.intent))),
    );
    let tokens = design::tokens(plan);
    let Declared {
        props,
        mix_props,
        types,
        type_styles,
        inline,
    } = declared;
    let tables: Vec<_> = (0..bridge::tuples(plan))
        .map(|tuple| bridge::theme_table_at(plan, tuple))
        .collect();
    tokens
        .iter()
        .filter(|t| only.is_none_or(|only| only.contains(&t.name)))
        .map(|t| {
            let mut row = serde_json::json!({"name": t.name, "value": t.value, "slices": t.slices});
            let mut parts: Vec<serde_json::Value> = types
                .iter()
                .filter(|(n, ..)| *n == t.name)
                .map(|(name, id, prop)| {
                    let css: Vec<String> = (0..bridge::tuples(plan))
                        .map(|tuple| type_part_at(plan, name, *id, tuple).unwrap_or_default())
                        .collect();
                    serde_json::json!({"prop": prop, "css": css})
                })
                .collect();
            parts.extend(type_styles.iter().filter(|(n, ..)| *n == t.name).map(
                |(name, id, prop)| {
                    let css: Vec<String> = (0..bridge::tuples(plan))
                        .map(|tuple| {
                            crate::measures::style_fill_at(plan, name, *id, tuple)
                                .unwrap_or_default()
                        })
                        .collect();
                    serde_json::json!({"prop": prop, "css": css})
                },
            ));
            if !parts.is_empty() {
                // A type token's rows, each its property (stage 6 C's
                // follow-up): the page sets each in every tuple's rule.
                row["parts"] = parts.into();
            } else if let Some((_, prop)) = props.iter().find(|(n, _)| *n == t.name) {
                let css: Vec<String> = tables
                    .iter()
                    .map(|table| {
                        table
                            .iter()
                            .find(|e| *e.name == *t.name && !e.role)
                            .map_or_else(|| "transparent".to_string(), css_of)
                    })
                    .collect();
                // Which tuples name the accent: the build writes a companion
                // rule where one does not, and lists the token as one that
                // names it where any does (`rules`); a change is a rebuild.
                let accent: Vec<bool> = css.iter().map(|c| c.contains("--exact-accent")).collect();
                row["prop"] = prop.clone().into();
                row["css"] = css.into();
                row["accent"] = accent.into();
                if let Some((_, mix_prop)) = mix_props.iter().find(|(n, _)| *n == t.name) {
                    let mix_css: Vec<String> = tables
                        .iter()
                        .map(|table| {
                            table
                                .iter()
                                .find(|e| *e.name == *t.name && !e.role)
                                .map_or_else(|| "transparent".to_string(), mix_css_of)
                        })
                        .collect();
                    row["mixProp"] = mix_prop.clone().into();
                    row["mixCss"] = mix_css.into();
                }
            } else if let Some((_, writer)) = inline.iter().find(|(n, _)| *n == t.name) {
                // Written inline: a change builds (`measures`), and what
                // writes it says why (a scrub's refusal names it).
                row["inline"] = true.into();
                row["writer"] = writer.clone().into();
            } else if let Some(prop) = tint_property(plan, &t.name) {
                // The tint's override: its property in the theme's own
                // `:root` rule (`root`), which rows read as the role and an
                // authored `accent-color` redeclares below (LLP 1121 stage
                // 5); a tuple's rule would mask an authored one above it.
                row["prop"] = prop.into();
                row["css"] = vec![css_of(&exact_kernel::style::theme::Entry {
                    name: t.name.as_str().into(),
                    value: t.value.as_str().into(),
                    role: false,
                    kind: Kind::Color,
                    varies: false,
                })]
                .into();
                row["root"] = true.into();
            }
            row
        })
        .collect()
}

/// The sheet property of the tint's override `name` (`AccentColor`), if it
/// is one: [`properties`] leaves it out, as rows keep the tint as the role.
fn tint_property(plan: &Plan, name: &str) -> Option<String> {
    use exact_kernel::style::roles;
    let row = plan.theme.iter().find(|r| plan.str(r.name) == name)?;
    let id = roles::role(plan.str(row.role)).filter(|id| roles::tint(*id))?;
    roles::role_of(id).map(roles::theme_property)
}

/// The varying tokens whose value names the accent in some tuple, by
/// property (rows.rs: a boundary's bound accent naming one).
pub fn accent_properties(plan: &Plan) -> Vec<String> {
    rules(plan, &properties(plan)).1
}

/// A full tuple's key: every axis as `axis=value`, as declared, by commas.
fn key(axes: &[(&str, Vec<&str>)], tuple: u32) -> String {
    let mut rest = tuple;
    let mut pins = vec![String::new(); axes.len()];
    for (i, (name, values)) in axes.iter().enumerate().rev() {
        pins[i] = format!("{name}={}", values[rest as usize % values.len()]);
        rest /= values.len() as u32;
    }
    pins.join(",")
}

/// Token `i`'s sentinel: an opaque colour with red `red`, its index in green
/// and blue, as the kernel writes a colour and as the web host's CSS does
/// (`exact_web::css::rgba`).
fn sentinel(red: u32, i: usize) -> [String; 2] {
    [
        format!("#{red:02x}{i:04x}ff"),
        format!("rgba({red},{},{},1)", i >> 8, i & 0xff),
    ]
}

/// Everything the parts write, to look for a sentinel in.
fn written(parts: &[Option<Parts>]) -> String {
    let mut out = String::new();
    for p in parts.iter().flatten() {
        out.push_str(&p.css);
        for v in p.props.values() {
            out.push_str(v);
        }
        for (_, look) in &p.looks {
            out.push_str(look);
        }
        for (_, decls) in &p.media {
            out.push_str(decls);
        }
    }
    out
}

/// The value of `css`'s top-level declaration of `prop`, the last one.
pub(crate) fn declaration<'a>(css: &'a str, prop: &str) -> Option<&'a str> {
    declarations(css)
        .into_iter()
        .rev()
        .find(|(name, _)| *name == prop)
        .map(|(_, value)| value)
}

/// `css`'s top-level declarations, `(property, value)`, in order.
pub(crate) fn declarations(css: &str) -> Vec<(&str, &str)> {
    spans(css)
        .into_iter()
        .map(|(name, value, _)| (name, value))
        .collect()
}

/// `css`'s top-level declarations with each value's byte range; a `;` in
/// parentheses or a quoted string (a family `"A;B"`) ends none.
fn spans(css: &str) -> Vec<(&str, &str, std::ops::Range<usize>)> {
    let (mut depth, mut quote, mut escaped) = (0i32, None, false);
    let mut start = 0;
    let mut out = Vec::new();
    for (i, c) in css.char_indices() {
        if let Some(q) = quote {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                c if c == q => quote = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' if depth == 0 => {
                if let Some(colon) = css[start..i].find(':') {
                    let (name, raw) = (&css[start..start + colon], &css[start + colon + 1..i]);
                    let lead = raw.len() - raw.trim_start().len();
                    let from = start + colon + 1 + lead;
                    let value = raw.trim();
                    out.push((name.trim(), value, from..from + value.len()));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}
