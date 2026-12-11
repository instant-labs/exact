//! Length and number tokens (LLP 1121 D3, stage 6): a length is px, one
//! `rem` or `em`, or one named length (a text style, `-exact-hairline`);
//! `calc()`, `min()`, `max()` and `clamp()` over px and numbers fold to px,
//! and over base names the design leaves unset to a [`Residual`] (D11,
//! stage 12 B2). A number is a number, or such a function over numbers.

use crate::calc_length::{CalcLength, ViewportUnit, MAX_CALC_DEPTH, MAX_CALC_VALUES};
use crate::css::Item;
use crate::fold::{fail, FoldError, Folded, Named, Names};
use crate::residual::Residual;
use crate::residual::MAX_RESIDUAL_ATOMS;

/// Why `em` or a non-base named length inside a math function is refused.
const EM_IN_CALC: &str = "`em` is not supported inside `calc()`, `min()`, `max()` or `clamp()`; write `rem`, `px`, or a viewport unit";

/// A token's kind (D3), as the IR and the plan name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A colour.
    Color,
    /// A length.
    Length,
    /// A number.
    Number,
    /// A `box-shadow` row's value (stage 6 D).
    BoxShadow,
    /// A `text-shadow` row's value (stage 6 D).
    TextShadow,
    /// A time in a `transition` or `animation` (stage 6 E).
    Duration,
    /// An easing in a `transition` or `animation` (stage 6 E).
    Easing,
    /// CSS `font` syntax on `font` (stage 6 C).
    Type,
    /// A font-family stack on `font-family` (stage 6 C).
    Family,
}

impl Kind {
    /// The name the grammar, the IR and the plan write.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Color => "color",
            Kind::Length => "length",
            Kind::Number => "number",
            Kind::BoxShadow => "box-shadow",
            Kind::TextShadow => "text-shadow",
            Kind::Duration => "duration",
            Kind::Easing => "easing",
            Kind::Type => "type",
            Kind::Family => "family",
        }
    }

    /// The kind a grammar name names, of those built.
    pub fn parse(name: &str) -> Option<Kind> {
        match name {
            "color" => Some(Kind::Color),
            "length" => Some(Kind::Length),
            "number" => Some(Kind::Number),
            "box-shadow" => Some(Kind::BoxShadow),
            "text-shadow" => Some(Kind::TextShadow),
            "duration" => Some(Kind::Duration),
            "easing" => Some(Kind::Easing),
            "type" => Some(Kind::Type),
            "family" => Some(Kind::Family),
            _ => None,
        }
    }
}

/// A folded length, in the form the kernel reads back.
#[derive(Debug, Clone, PartialEq)]
pub enum Length {
    /// Pixels: a `px` value, or a function folded to px.
    Px(f64),
    /// Root font sizes.
    Rem(f64),
    /// The element's font sizes.
    Em(f64),
    /// A named length as written: a text style (`-exact-body`) or
    /// `-exact-hairline`, which the kernel's relative side table reads, or
    /// a base name the design leaves unset (stage 11 B).
    Named(String),
    /// An expression over base names the design leaves unset, each host's
    /// in its column (D11, stage 12 B2).
    Base(Residual),
    /// A CSS length math expression (`calc()`, `min()`, `max()`, `clamp()`)
    /// or viewport-percentage length over `px`, `rem`, and viewport units.
    Calc(crate::calc_length::CalcLength),
    /// `min(<text style>, <px>)` on a type token (matching `Unit::TextStyleAtMost`).
    Capped(String, f64),
}

impl Length {
    /// The text the plan carries.
    pub fn css(&self) -> String {
        match self {
            Length::Px(n) => format!("{}px", num(*n)),
            Length::Rem(n) => format!("{}rem", num(*n)),
            Length::Em(n) => format!("{}em", num(*n)),
            Length::Named(n) => n.clone(),
            Length::Base(r) => r.css(),
            Length::Calc(c) => c.css(),
            Length::Capped(style, cap) => format!("min({style}, {}px)", num(*cap)),
        }
    }
}

/// A folded token value, of any kind built.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A colour.
    Color(Folded),
    /// A length.
    Length(Length),
    /// A number.
    Number(f64),
    /// A shadow row's value.
    Shadow(crate::shadow::Shadows),
    /// A duration, in milliseconds.
    Duration(f64),
    /// An easing, as written.
    Easing(String),
    /// A type token's longhands.
    Type(crate::typeface::Type),
    /// A family stack.
    Family(String),
}

impl Value {
    /// Its kind.
    pub fn kind(&self) -> Kind {
        match self {
            Value::Color(_) => Kind::Color,
            Value::Length(_) => Kind::Length,
            Value::Number(_) => Kind::Number,
            Value::Shadow(s) if s.text => Kind::TextShadow,
            Value::Shadow(_) => Kind::BoxShadow,
            Value::Duration(_) => Kind::Duration,
            Value::Easing(_) => Kind::Easing,
            Value::Type(_) => Kind::Type,
            Value::Family(_) => Kind::Family,
        }
    }

    /// The text the plan carries, which the kernel parses to the form.
    pub fn css(&self) -> String {
        match self {
            Value::Color(f) => f.css(),
            Value::Length(l) => l.css(),
            Value::Number(n) => num(*n),
            Value::Shadow(s) => s.css(),
            Value::Duration(ms) => format!("{}ms", num(*ms)),
            Value::Easing(e) => e.clone(),
            Value::Type(t) => t.css(),
            Value::Family(f) => f.clone(),
        }
    }

    /// The colour, when it is one.
    pub fn color(&self) -> Option<&Folded> {
        match self {
            Value::Color(f) => Some(f),
            _ => None,
        }
    }
}

impl crate::Checked {
    /// Each tuple's text as the plan carries it: the default's when its
    /// value is the default's however written (`rgb(0 136 255 / 0.5)` and
    /// `rgb(0 136 255 / 50%)`, each carried as written), so a token whose
    /// tuples differ only so does not vary.
    pub fn carried(&self) -> Vec<String> {
        let Some(default) = self.values.first() else {
            return Vec::new();
        };
        let text = default.css();
        (self.values.iter())
            .map(|v| match v == default || v.css() == text {
                true => text.clone(),
                false => v.css(),
            })
            .collect()
    }
}

/// A number as CSS writes it: its shortest decimal, with no exponent, and
/// `-0` as `0`.
pub(crate) fn num(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    exact_num::Shortest(n).to_string()
}

/// The kind a value's text makes it, where the text says (§3: "a kind is
/// inferred from the value where it can be"): a dimension, a named length
/// or a function over dimensions is a length, a number or a function over
/// numbers a number; `None` otherwise (a colour, or a name to follow).
pub(crate) fn inferred(items: &[Item], named: &dyn Fn(&str) -> bool) -> Option<Kind> {
    // A named length, a base name the design leaves unset among them, is
    // a dimension too.
    fn dims(items: &[Item], named: &dyn Fn(&str) -> bool) -> bool {
        items.iter().any(|i| match i {
            Item::Dim(..) => true,
            Item::Ident(name) => named(name),
            Item::Func(_, args, _) => args.iter().any(|a| dims(a, named)),
            _ => false,
        })
    }
    match items {
        [Item::Dim(_, unit)]
            if matches!(unit.as_str(), "px" | "rem" | "em")
                || ViewportUnit::parse(unit).is_some() =>
        {
            Some(Kind::Length)
        }
        [Item::Number(_)] => Some(Kind::Number),
        [Item::Ident(name)] if named(name) => Some(Kind::Length),
        [Item::Func(f, args, _)] if matches!(f.as_str(), "calc" | "min" | "max" | "clamp") => {
            Some(if args.iter().any(|a| dims(a, named)) {
                Kind::Length
            } else {
                Kind::Number
            })
        }
        _ => None,
    }
}

/// Fold a whole value as a length.
pub(crate) fn length(
    items: &[Item],
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Length, FoldError> {
    let [one] = items else {
        return fail("forma-kind", "a length is one value");
    };
    match one {
        Item::Dim(n, unit) => match unit.as_str() {
            "px" => Ok(Length::Px(*n)),
            "rem" => Ok(Length::Rem(*n)),
            "em" => Ok(Length::Em(*n)),
            other => match ViewportUnit::parse(other) {
                Some(vp) => Ok(if *n == 0.0 {
                    Length::Px(0.0)
                } else {
                    Length::Calc(CalcLength::viewport(vp, *n))
                }),
                None => fail(
                    "forma-kind",
                    format!(
                        "`{}{other}`: a length is px, `rem`, `em`, a viewport unit (`vw`, `vh`, `svw`, `svh`, `lvw`, `lvh`, `dvw`, `dvh`, `vmin`, `vmax`) or a named length",
                        num(*n)
                    ),
                ),
            },
        },
        Item::Number(n) if *n == 0.0 => Ok(Length::Px(0.0)),
        Item::Number(n) => fail(
            "forma-kind",
            format!(
                "`{}` is a number; a length says its unit (`{}px`)",
                num(*n),
                num(*n)
            ),
        ),
        Item::Ident(name) if named(name) => Ok(Length::Named(name.clone())),
        Item::Ident(name) => match names.named(name)? {
            Named::Length(l) => Ok(l),
            Named::Number(_) => fail("forma-kind", format!("`{name}` is a number, not a length")),
            Named::Shadow(_) => fail(
                "forma-kind",
                format!("`{name}` is a shadow token, not a length"),
            ),
            Named::Duration(_) | Named::Easing(_) => {
                fail("forma-kind", format!("`{name}` is a motion token"))
            }
            Named::Type(_) | Named::Family(_) => {
                fail("forma-kind", format!("`{name}` is a type token"))
            }
            Named::Color(_) | Named::Role(_) => {
                fail("forma-kind", format!("`{name}` is a colour, not a length"))
            }
            Named::Unknown => fail(
                "forma-unknown-token",
                format!("`{name}` is no token, dial or named length"),
            ),
        },
        Item::Func(f, args, text) if matches!(f.as_str(), "calc" | "min" | "max" | "clamp") => {
            match func(f, args, text, names)? {
                Quantity::Px(n) => Ok(Length::Px(n)),
                // `calc(space.md)` is the alias.
                Quantity::Base(r) => Ok(match r.bare() {
                    Some(name) => Length::Named(name.to_string()),
                    None => Length::Base(r),
                }),
                Quantity::Calc(c) => {
                    if c.value_count() > MAX_CALC_VALUES {
                        return fail(
                            "forma-length-size",
                            format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
                        );
                    }
                    if c.css_depth() > MAX_CALC_DEPTH {
                        return fail(
                            "forma-value-depth",
                            format!("`{text}` nests deeper than {MAX_CALC_DEPTH} functions"),
                        );
                    }
                    if let Some(px) = c.as_px() {
                        Ok(Length::Px(px))
                    } else if let Some(rem) = c.as_rem() {
                        Ok(Length::Rem(rem))
                    } else {
                        Ok(Length::Calc(c))
                    }
                }
                Quantity::Number(_) => fail(
                    "forma-kind",
                    format!("`{text}` is a number; a length's function folds to a length"),
                ),
            }
        }
        Item::Func(f, _, _) if f == "var" => fail(
            "forma-var",
            "a token is named bare (`space.row`), not through `var()` (LLP 1121 D3)",
        ),
        Item::Func(_, _, text) => fail("forma-kind", format!("`{text}` is not a length")),
        Item::Percent(n) => fail(
            "forma-kind",
            format!(
                "`{}%`: a length token is px, `rem`, `em` or a named length, not a percentage",
                num(*n)
            ),
        ),
        _ => fail("forma-kind", "not a length"),
    }
}

/// Fold a whole value as a number.
pub(crate) fn number(items: &[Item], names: &mut dyn Names) -> Result<f64, FoldError> {
    let [one] = items else {
        return fail("forma-kind", "a number is one value");
    };
    match one {
        Item::Number(n) => Ok(*n),
        Item::Ident(name) => match names.named(name)? {
            Named::Number(n) => Ok(n),
            Named::Length(_) => fail("forma-kind", format!("`{name}` is a length, not a number")),
            Named::Shadow(_) => fail(
                "forma-kind",
                format!("`{name}` is a shadow token, not a number"),
            ),
            Named::Duration(_) | Named::Easing(_) => {
                fail("forma-kind", format!("`{name}` is a motion token"))
            }
            Named::Type(_) | Named::Family(_) => {
                fail("forma-kind", format!("`{name}` is a type token"))
            }
            Named::Color(_) | Named::Role(_) => {
                fail("forma-kind", format!("`{name}` is a colour, not a number"))
            }
            Named::Unknown => fail(
                "forma-unknown-token",
                format!("`{name}` is no token or dial"),
            ),
        },
        Item::Func(f, args, text) if matches!(f.as_str(), "calc" | "min" | "max" | "clamp") => {
            match func(f, args, text, names)? {
                Quantity::Number(n) => Ok(n),
                Quantity::Px(_) | Quantity::Base(_) | Quantity::Calc(_) => {
                    fail("forma-kind", format!("`{text}` is a length, not a number"))
                }
            }
        }
        Item::Percent(n) => fail(
            "forma-kind",
            format!(
                "`{}%`: a number token is a number (`{}`)",
                num(*n),
                num(*n / 100.0)
            ),
        ),
        Item::Dim(n, unit) => fail(
            "forma-kind",
            format!("`{}{unit}` is a length, not a number", num(*n)),
        ),
        _ => fail("forma-kind", "not a number"),
    }
}

/// A function's operand: px, a plain number, a length over base names
/// the design leaves unset, or a symbolic `px`/`rem`/viewport calculation.
#[derive(Debug, Clone, PartialEq)]
enum Quantity {
    Px(f64),
    Number(f64),
    Base(Residual),
    Calc(CalcLength),
}

impl Quantity {
    fn length(&self) -> bool {
        !matches!(self, Quantity::Number(_))
    }

    /// A length as a residual, px as one with no base.
    fn residual(self) -> Option<Residual> {
        match self {
            Quantity::Px(n) => Some(Residual::px(n)),
            Quantity::Base(r) => Some(r),
            Quantity::Number(_) | Quantity::Calc(_) => None,
        }
    }

    /// A `px` or symbolic `rem`/viewport length as a [`CalcLength`].
    fn calc(self) -> Option<CalcLength> {
        match self {
            Quantity::Px(n) => Some(CalcLength::px(n)),
            Quantity::Calc(c) => Some(c),
            Quantity::Number(_) | Quantity::Base(_) => None,
        }
    }
}

/// A residual as a quantity: px when no base is left in it.
fn based(r: Residual) -> Quantity {
    match r.constant() {
        Some(n) => Quantity::Px(n),
        None => Quantity::Base(r),
    }
}

/// A [`CalcLength`] as a quantity: px when no `rem`, viewport unit, or comparison term remains.
fn calc_qty(c: CalcLength) -> Quantity {
    match c.as_px() {
        Some(n) => Quantity::Px(n),
        None => Quantity::Calc(c),
    }
}

fn func(
    f: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Quantity, FoldError> {
    // A level of the fold, counted with the tokens it follows (`bound`).
    let Some(_level) = crate::bound::deeper() else {
        let (id, why) = crate::bound::too_deep();
        return fail(id, why);
    };
    // Bounded as it is made: each argument (a sum, bounded term by term),
    // the arguments together before any pick or clamp copies them, and the
    // result. A nest of functions, a chain of tokens naming one another, or
    // a sum of many such tokens never builds one past the bound.
    let mut each = Vec::with_capacity(args.len());
    let mut atoms = 0;
    let mut calc_values = 0;
    for a in args {
        let q = sum(a, text, names)?;
        match &q {
            Quantity::Base(r) => {
                atoms += r.atoms();
                if atoms > MAX_RESIDUAL_ATOMS {
                    return too_large();
                }
            }
            Quantity::Calc(c) => {
                calc_values += c.value_count();
                if calc_values > MAX_CALC_VALUES {
                    return fail(
                        "forma-length-size",
                        format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
                    );
                }
            }
            _ => {}
        }
        each.push(q);
    }
    bounded(func_of(f, each, text)?, text)
}

/// `q`, or the refusal when it exceeds the residual or calc bounds.
fn bounded(q: Quantity, text: &str) -> Result<Quantity, FoldError> {
    match &q {
        Quantity::Base(r) if r.atoms() > MAX_RESIDUAL_ATOMS => too_large(),
        Quantity::Calc(c) if c.value_count() > MAX_CALC_VALUES => fail(
            "forma-length-size",
            format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
        ),
        Quantity::Calc(c) if c.css_depth() > MAX_CALC_DEPTH => fail(
            "forma-value-depth",
            format!("`{text}` nests deeper than {MAX_CALC_DEPTH} functions"),
        ),
        _ => Ok(q),
    }
}

/// A length over base names past [`MAX_RESIDUAL_ATOMS`], said without its
/// size: it is refused as it passes the bound, before it is all built.
fn too_large() -> Result<Quantity, FoldError> {
    fail(
        "forma-length-size",
        format!(
            "this length over base names expands to more than {MAX_RESIDUAL_ATOMS} terms: the tokens it names name others more than once"
        ),
    )
}

fn func_of(f: &str, mut each: Vec<Quantity>, text: &str) -> Result<Quantity, FoldError> {
    if each.is_empty() {
        return fail("forma-syntax", format!("`{text}` is empty"));
    }
    let lengths = each.iter().filter(|q| q.length()).count();
    if lengths != 0 && lengths != each.len() {
        return fail(
            "forma-kind",
            format!("`{text}` mixes a length and a number"),
        );
    }
    let residual = each.iter().any(|q| matches!(q, Quantity::Base(_)));
    let symbolic = each.iter().any(|q| matches!(q, Quantity::Calc(_)));
    if residual && symbolic {
        return fail(
            "forma-kind",
            format!("`{text}` mixes an unset base length with `rem` or a viewport unit"),
        );
    }
    let v = |q: &Quantity| match q {
        Quantity::Px(n) | Quantity::Number(n) => *n,
        Quantity::Base(_) | Quantity::Calc(_) => f64::NAN,
    };
    let pick = |pick: fn(f64, f64) -> f64| -> Quantity {
        let n = each[1..].iter().fold(v(&each[0]), |m, q| pick(m, v(q)));
        with(&each[0], n)
    };
    match (f, each.len()) {
        // `calc()`, or a group in one: `(2px + 3px)`.
        ("calc" | "", 1) => Ok(each.pop().expect("one")),
        ("calc", _) => fail(
            "forma-syntax",
            format!("`{text}`: `calc()` takes one expression"),
        ),
        ("min" | "max", _) if residual => Ok(based(Residual::pick(
            each.into_iter().filter_map(Quantity::residual).collect(),
            f == "max",
        ))),
        ("min" | "max", _) if symbolic => Ok(calc_qty(CalcLength::pick(
            each.into_iter().filter_map(Quantity::calc).collect(),
            f == "max",
        ))),
        ("min", _) => Ok(pick(f64::min)),
        ("max", _) => Ok(pick(f64::max)),
        ("clamp", 3) if residual => {
            let mut r = each.into_iter().filter_map(Quantity::residual);
            let (Some(lo), Some(mid), Some(hi)) = (r.next(), r.next(), r.next()) else {
                unreachable!("three lengths")
            };
            Ok(Quantity::Base(Residual::clamp(lo, mid, hi)))
        }
        ("clamp", 3) if symbolic => {
            let mut c = each.into_iter().filter_map(Quantity::calc);
            let (Some(lo), Some(mid), Some(hi)) = (c.next(), c.next(), c.next()) else {
                unreachable!("three lengths")
            };
            Ok(calc_qty(CalcLength::clamp(lo, mid, hi)))
        }
        ("clamp", 3) => {
            let (lo, mid, hi) = (v(&each[0]), v(&each[1]), v(&each[2]));
            Ok(with(&each[0], mid.min(hi).max(lo)))
        }
        ("clamp", _) => fail(
            "forma-syntax",
            format!("`{text}`: `clamp()` takes three values"),
        ),
        _ => fail("forma-kind", format!("`{text}` is not folded")),
    }
}

fn with(q: &Quantity, n: f64) -> Quantity {
    match q {
        Quantity::Number(_) => Quantity::Number(n),
        _ => Quantity::Px(n),
    }
}

/// `a + b - c …`, each term a product.
fn sum(items: &[Item], text: &str, names: &mut dyn Names) -> Result<Quantity, FoldError> {
    let mut terms = items.split(|i| matches!(i, Item::Op('+' | '-'))).peekable();
    let ops: Vec<char> = items
        .iter()
        .filter_map(|i| match i {
            Item::Op(c @ ('+' | '-')) => Some(*c),
            _ => None,
        })
        .collect();
    let first = product(terms.next().unwrap_or(&[]), text, names)?;
    let mut out = first;
    for (op, term) in ops.into_iter().zip(terms) {
        let t = product(term, text, names)?;
        let sign = if op == '+' { 1.0 } else { -1.0 };
        out = match (out, t) {
            (Quantity::Px(a), Quantity::Px(b)) => {
                Quantity::Px(if op == '+' { a + b } else { a - b })
            }
            (Quantity::Number(a), Quantity::Number(b)) => {
                Quantity::Number(if op == '+' { a + b } else { a - b })
            }
            (Quantity::Base(_), Quantity::Calc(_)) | (Quantity::Calc(_), Quantity::Base(_)) => {
                return fail(
                    "forma-kind",
                    format!("`{text}` mixes an unset base length with `rem` or a viewport unit"),
                );
            }
            (a @ Quantity::Calc(_), b) | (a, b @ Quantity::Calc(_)) if a.length() && b.length() => {
                let (Some(a), Some(b)) = (a.calc(), b.calc()) else {
                    unreachable!("two lengths")
                };
                bounded(calc_qty(a.plus(b, sign)), text)?
            }
            (a, b) if a.length() && b.length() => {
                let (Some(a), Some(b)) = (a.residual(), b.residual()) else {
                    unreachable!("two lengths")
                };
                // Bounded term by term: a sum of many such lengths stops
                // as it passes the bound.
                bounded(based(a.plus(b, sign)), text)?
            }
            _ => return fail("forma-kind", format!("`{text}` adds a length and a number")),
        };
    }
    finite(out, text)
}

/// `q`, or the refusal when it doesn't fold to a finite value.
fn finite(q: Quantity, text: &str) -> Result<Quantity, FoldError> {
    let finite = match &q {
        Quantity::Px(n) | Quantity::Number(n) => n.is_finite(),
        Quantity::Base(r) => r.finite(),
        Quantity::Calc(c) => c.finite(),
    };
    match finite {
        true => Ok(q),
        false => fail(
            "forma-kind",
            format!("`{text}` does not fold to a finite value"),
        ),
    }
}

/// `a * b / c …`: at most one side of each a length.
fn product(items: &[Item], text: &str, names: &mut dyn Names) -> Result<Quantity, FoldError> {
    let mut out: Option<Quantity> = None;
    // The operator before the next operand; none before the first, and one
    // between each two.
    let mut op: Option<char> = None;
    for item in items {
        match item {
            Item::Op('*') | Item::Slash if out.is_some() && op.is_none() => {
                op = Some(if matches!(item, Item::Slash) {
                    '/'
                } else {
                    '*'
                });
                continue;
            }
            Item::Op('*') | Item::Slash => {
                return fail("forma-syntax", format!("`{text}`: an operand is missing"))
            }
            _ if out.is_some() && op.is_none() => {
                return fail(
                    "forma-syntax",
                    format!("`{text}`: two operands need an operator between them"),
                )
            }
            _ => {}
        }
        let op = op.take().unwrap_or('*');
        let q = operand(item, text, names)?;
        out = Some(match out {
            None => q,
            Some(a) => match (a, q, op) {
                (Quantity::Number(a), Quantity::Number(b), '*') => Quantity::Number(a * b),
                (Quantity::Number(a), Quantity::Number(b), _) => Quantity::Number(a / b),
                (Quantity::Px(a), Quantity::Number(b), '*')
                | (Quantity::Number(b), Quantity::Px(a), '*') => Quantity::Px(a * b),
                (Quantity::Px(a), Quantity::Number(b), _) => Quantity::Px(a / b),
                (Quantity::Base(r), Quantity::Number(b), '*')
                | (Quantity::Number(b), Quantity::Base(r), '*') => based(r.times(b)),
                (Quantity::Base(r), Quantity::Number(b), _) => based(r.over(b)),
                (Quantity::Calc(c), Quantity::Number(b), '*')
                | (Quantity::Number(b), Quantity::Calc(c), '*') => calc_qty(c.times(b)),
                (Quantity::Calc(c), Quantity::Number(b), _) => calc_qty(c.over(b)),
                (Quantity::Number(_), Quantity::Base(_) | Quantity::Calc(_), _) => {
                    return fail(
                        "forma-kind",
                        format!("`{text}`: a number over a length is no length"),
                    )
                }
                // A length times or over a length is no length.
                _ => {
                    return fail(
                        "forma-kind",
                        format!("`{text}`: a length times or over a length is no length"),
                    )
                }
            },
        });
        // Each step finite: `x / 0 * 0` is refused, as in px.
        if let Some(q) = out.take() {
            out = Some(finite(q, text)?);
        }
    }
    if op.is_some() {
        return fail("forma-syntax", format!("`{text}`: an operand is missing"));
    }
    match out {
        Some(q) => finite(q, text),
        None => fail("forma-syntax", format!("`{text}`: an operand is missing")),
    }
}

fn operand(item: &Item, text: &str, names: &mut dyn Names) -> Result<Quantity, FoldError> {
    match item {
        Item::Number(n) => Ok(Quantity::Number(*n)),
        Item::Dim(n, unit) if unit == "px" => Ok(Quantity::Px(*n)),
        Item::Dim(n, unit) if unit == "rem" => Ok(calc_qty(CalcLength::rem(*n))),
        Item::Dim(n, unit) if ViewportUnit::parse(unit).is_some() => {
            let vp = ViewportUnit::parse(unit).expect("checked");
            Ok(calc_qty(CalcLength::viewport(vp, *n)))
        }
        Item::Dim(_, unit) if unit == "em" => fail("forma-kind", format!("`{text}`: {EM_IN_CALC}")),
        Item::Dim(n, unit) => fail(
            "forma-kind",
            format!(
                "`{}{unit}` in `{text}`: a length math operand uses `px`, `rem`, or a viewport unit",
                num(*n)
            ),
        ),
        Item::Func(f, args, inner)
            if matches!(f.as_str(), "calc" | "min" | "max" | "clamp" | "") =>
        {
            func(f, args, inner, names)
        }
        // A base name the design leaves unset: kept, each host's.
        Item::Ident(name) if names.base(name) => Ok(Quantity::Base(Residual::base(name))),
        Item::Ident(name) => match names.named(name)? {
            Named::Number(n) => Ok(Quantity::Number(n)),
            Named::Length(Length::Px(n)) => Ok(Quantity::Px(n)),
            Named::Length(Length::Rem(r)) => Ok(calc_qty(CalcLength::rem(r))),
            Named::Length(Length::Calc(c)) => Ok(calc_qty(c)),
            // A token over base names, an alias of one among them: inlined.
            Named::Length(Length::Named(n)) if names.base(&n) => {
                Ok(Quantity::Base(Residual::base(&n)))
            }
            Named::Length(Length::Base(r)) => {
                // Its base names are read here too, whatever folding leaves.
                for b in r.bases() {
                    names.base(b);
                }
                Ok(Quantity::Base(r))
            }
            Named::Length(Length::Em(_)) => {
                fail("forma-kind", format!("`{name}` in `{text}`: {EM_IN_CALC}"))
            }
            Named::Length(_) => fail(
                "forma-kind",
                format!("`{name}` in `{text}`: a named length cannot be used inside `calc()`, `min()`, `max()` or `clamp()`"),
            ),
            Named::Shadow(_) => fail(
                "forma-kind",
                format!("`{name}` is a shadow token, in `{text}`"),
            ),
            Named::Duration(_) | Named::Easing(_) => {
                fail("forma-kind", format!("`{name}` is a motion token"))
            }
            Named::Type(_) | Named::Family(_) => {
                fail("forma-kind", format!("`{name}` is a type token"))
            }
            Named::Color(_) | Named::Role(_) => {
                fail("forma-kind", format!("`{name}` is a colour, in `{text}`"))
            }
            Named::Unknown => fail(
                "forma-unknown-token",
                format!("`{name}` in `{text}` is no token or dial"),
            ),
        },
        Item::Percent(_) => fail(
            "forma-kind",
            format!("`{text}`: a percentage has no px at build"),
        ),
        _ => fail("forma-syntax", format!("`{text}` is not a calculation")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mock;
    impl Names for Mock {
        fn named(&mut self, name: &str) -> Result<Named, FoldError> {
            Ok(match name {
                "space.rem" => Named::Length(Length::Rem(1.0)),
                "hero.vw" => {
                    Named::Length(Length::Calc(CalcLength::viewport(ViewportUnit::Vw, 4.0)))
                }
                "bad.em" => Named::Length(Length::Em(1.5)),
                _ => Named::Unknown,
            })
        }
    }

    #[test]
    fn infers_and_folds_viewport_units_rem_and_clamp_lengths() {
        for unit in [
            "vw", "vh", "svw", "svh", "lvw", "lvh", "dvw", "dvh", "vmin", "vmax",
        ] {
            let src = format!("50{unit}");
            let items = crate::css::parse(&src).unwrap();
            assert_eq!(inferred(&items, &|_| false), Some(Kind::Length), "{src}");
            let folded = length(&items, &mut Mock, &|_| false).unwrap();
            assert_eq!(folded.css(), src, "{src}");
        }

        for (src, expected) in [
            ("0vw", "0px"),
            ("calc(100vw - 32px)", "calc(100vw - 32px)"),
            (
                "clamp(16px, 2vw + 1rem, 48px)",
                "clamp(16px, 1rem + 2vw, 48px)",
            ),
            ("calc(space.rem + 4px)", "calc(1rem + 4px)"),
            ("clamp(16px, hero.vw, 64px)", "clamp(16px, 4vw, 64px)"),
            ("min(100svw, 1200px)", "min(100svw, 1200px)"),
        ] {
            let items = crate::css::parse(src).unwrap();
            assert_eq!(inferred(&items, &|_| false), Some(Kind::Length), "{src}");
            let folded = length(&items, &mut Mock, &|_| false).unwrap();
            assert_eq!(folded.css(), expected, "{src}");
        }
    }

    #[test]
    fn refuses_em_in_calc_invalid_clamp_and_viewport_in_shadow() {
        for bad in [
            "calc(1em + 4px)",
            "calc(bad.em + 4px)",
            "clamp(16px, 2vw)",
            "clamp(16px, 2vw, 32px, 48px)",
            "calc(2vw * 3vw)",
            "calc(10px / 2vw)",
        ] {
            let items = crate::css::parse(bad).unwrap();
            assert!(
                length(&items, &mut Mock, &|_| false).is_err(),
                "{bad} should be refused"
            );
        }
        // Shadows still refuse bare viewport units and calc/clamp over viewport units.
        for bad_shadow in [
            "0 2vw 4px #000000",
            "0 clamp(2px, 1vw, 8px) 4px #000000",
            "0 hero.vw 4px #000000",
        ] {
            assert!(
                crate::shadow::fold(bad_shadow, false, &mut Mock).is_err(),
                "{bad_shadow} should be refused in shadow"
            );
        }
    }
}
