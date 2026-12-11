//! Type and family tokens (LLP 1121 D3, D6; stage 6 C). A `type` is CSS
//! `font` syntax, `[style] [weight] size[/line-height] [family]`, and it
//! names only what it writes: `-exact-body/1.35 "InterVariable"` writes the
//! size, the leading and the family, and the text style's own weight
//! applies. A `family` is a font-family stack.

use crate::fold::{fail, FoldError, Named, Names};
use crate::measure::{num, Length};

/// A folded type token: the longhands it writes, each as its row reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    /// `italic`, when written (the kernel's `font-style` holds `normal`
    /// and `italic`).
    pub style: Option<String>,
    /// The weight, 1 to 1000, when written.
    pub weight: Option<u16>,
    /// The size: px, `rem`, `em`, a viewport unit, a platform text style, or a
    /// CSS length math expression (`calc()`, `min()`, `max()`, `clamp()`) over
    /// `px`, `rem`, and viewport units.
    pub size: Length,
    /// The line height as `line-height` reads it (a number, a length,
    /// `normal`), when written.
    pub leading: Option<String>,
    /// The family stack, when written ([`family`]'s form).
    pub family: Option<String>,
}

impl Type {
    /// The text the plan carries: the parts written, in `font`'s order.
    pub fn css(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        out.extend(self.style.clone());
        out.extend(self.weight.map(|w| w.to_string()));
        out.push(match &self.leading {
            Some(l) => format!("{}/{l}", self.size.css()),
            None => self.size.css(),
        });
        out.extend(self.family.clone());
        out.join(" ")
    }

    /// The longhands it writes, as `font`'s rows name them: `font-style`,
    /// `font-weight`, `font-size`, `line-height`, `font-family`.
    pub fn longhands(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.style.is_some() {
            out.push("font-style");
        }
        if self.weight.is_some() {
            out.push("font-weight");
        }
        out.push("font-size");
        if self.leading.is_some() {
            out.push("line-height");
        }
        if self.family.is_some() {
            out.push("font-family");
        }
        out
    }
}

/// Whether `word` is a text style's name a font size takes, by the
/// vocabulary's named lengths (not `-exact-hairline`).
fn text_style(word: &str, named: &dyn Fn(&str) -> bool) -> bool {
    named(word) && word != "-exact-hairline"
}

/// Fold a type token's value.
pub(crate) fn fold(
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Type, FoldError> {
    let text = text.trim();
    // Another type token's name: its value.
    if is_name(text) && !text_style(text, named) {
        return match names.named(text)? {
            Named::Type(t) => Ok(t),
            Named::Unknown => fail("forma-unknown-token", format!("`{text}` is no token")),
            _ => fail("forma-kind", format!("`{text}` is not a type token")),
        };
    }
    let (mut style, mut weight) = (None, None);
    let mut rest = text;
    let size_word = loop {
        let (word, tail) = split_token(rest);
        if word.is_empty() {
            return fail(
                "forma-kind",
                format!("`{text}`: a type token needs a size (px, `rem`, `em`, a text style, or `calc()`/`min()`/`max()`/`clamp()`)"),
            );
        }
        match word {
            "italic" if style.is_none() && weight.is_none() => style = Some(word.to_string()),
            "oblique" => {
                return fail("forma-kind", format!("`{text}`: `font-style` is `normal` or `italic` on every host; write `italic`"));
            }
            "bold" if weight.is_none() => weight = Some(700),
            "normal" => {
                return fail("forma-kind", format!("`{text}`: a type token writes only what it names, so `normal` says nothing; leave the style or weight out, or write the weight as a number"));
            }
            w if weight.is_none() && w.parse::<f64>().is_ok() => {
                let n: f64 = w.parse().unwrap_or_default();
                if !(1.0..=1000.0).contains(&n) || n.fract() != 0.0 {
                    return fail(
                        "forma-kind",
                        format!("`{w}`: a weight is a whole number from 1 to 1000"),
                    );
                }
                weight = Some(n as u16);
            }
            _ => break word,
        }
        rest = tail;
    };
    rest = split_token(rest).1;
    // The leading: `size/leading`, or `size / leading` (splitting `/` only outside parens).
    let (size_text, mut leading_text) = match split_slash_top(size_word) {
        (s, Some(l)) => (s, Some(l.to_string())),
        (s, None) => (s, None),
    };
    if leading_text.as_deref() == Some("") {
        let (word, tail) = split_token(rest);
        if word.is_empty() {
            return fail(
                "forma-kind",
                format!("`{text}`: `/` is followed by the line height"),
            );
        }
        leading_text = Some(word.to_string());
        rest = tail;
    } else if leading_text.is_none() {
        if let Some(after_slash) = rest.trim_start().strip_prefix('/') {
            let (word, tail) = split_token(after_slash);
            if word.is_empty() {
                return fail(
                    "forma-kind",
                    format!("`{text}`: `/` is followed by the line height"),
                );
            }
            leading_text = Some(word.to_string());
            rest = tail;
        }
    }
    let size = size(size_text, names, named)?;
    let leading = leading_text.map(|l| leading(&l, names)).transpose()?;
    let rest = rest.trim();
    let family = (!rest.is_empty())
        .then(|| family(rest, names))
        .transpose()?;
    Ok(Type {
        style,
        weight,
        size,
        leading,
        family,
    })
}

fn size(
    word: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Length, FoldError> {
    if text_style(word, named) {
        return Ok(Length::Named(word.to_string()));
    }
    if word.contains('(') {
        return crate::calc_length::fold_math(word, names, named, true, true);
    }
    if let Some(l) = dimension(word) {
        return l;
    }
    if named(word) {
        return fail(
            "forma-kind",
            format!("`{word}` is a named length no font size takes"),
        );
    }
    if is_name(word) {
        return match names.named(word)? {
            Named::Length(Length::Named(n)) if !text_style(&n, named) => fail(
                "forma-kind",
                format!("`{word}` is `{n}`, which no font size takes"),
            ),
            Named::Length(l @ Length::Base(_)) => fail(
                "forma-kind",
                format!(
                    "`{word}` is `{}`, over a base length, which no font size takes",
                    l.css()
                ),
            ),
            Named::Length(Length::Calc(ref c))
                if c.eval(crate::calc_length::DEFAULT_ROOT_PX)
                    .is_none_or(|v| v <= 0.0) =>
            {
                fail("forma-kind", format!("`{word}`: a size is positive"))
            }
            Named::Length(l) => Ok(l),
            Named::Unknown => fail(
                "forma-unknown-token",
                format!("`{word}` is no token or text style"),
            ),
            _ => fail("forma-kind", format!("`{word}` is not a length")),
        };
    }
    fail(
        "forma-kind",
        format!("`{word}`: a type token's size is px, `rem`, `em`, a text style, or `calc()`/`min()`/`max()`/`clamp()`"),
    )
}

/// `word` as px, `rem`, `em`, or a viewport unit; `None` when it is no dimension.
fn dimension(word: &str) -> Option<Result<Length, FoldError>> {
    for (unit, make) in [
        ("px", Length::Px as fn(f64) -> Length),
        ("rem", Length::Rem),
        ("em", Length::Em),
    ] {
        if let Some(n) = word.strip_suffix(unit).and_then(|n| n.parse::<f64>().ok()) {
            return Some(if n > 0.0 && n.is_finite() {
                Ok(make(n))
            } else {
                fail("forma-kind", format!("`{word}`: a size is positive"))
            });
        }
    }
    for vp in crate::calc_length::ViewportUnit::ALL {
        if let Some(n) = word
            .strip_suffix(vp.css())
            .and_then(|n| n.parse::<f64>().ok())
        {
            return Some(if n > 0.0 && n.is_finite() {
                Ok(Length::Calc(crate::calc_length::CalcLength::viewport(
                    vp, n,
                )))
            } else {
                fail("forma-kind", format!("`{word}`: a size is positive"))
            });
        }
    }
    None
}

fn leading(word: &str, names: &mut dyn Names) -> Result<String, FoldError> {
    if word == "normal" {
        return Ok(word.into());
    }
    if word.contains('(') {
        return crate::calc_length::fold_math(word, names, &|_| false, false, false)
            .map(|l| l.css());
    }
    if let Ok(n) = word.parse::<f64>() {
        return if n >= 0.0 && n.is_finite() {
            Ok(num(n))
        } else {
            fail(
                "forma-kind",
                format!("`{word}`: a line height is not negative"),
            )
        };
    }
    if let Some(l) = dimension(word) {
        return l.map(|l| l.css());
    }
    if is_name(word) {
        return match names.named(word)? {
            Named::Number(n) if n >= 0.0 => Ok(num(n)),
            Named::Length(l @ (Length::Px(_) | Length::Rem(_) | Length::Em(_))) => Ok(l.css()),
            Named::Length(ref l @ Length::Calc(ref c))
                if c.eval(crate::calc_length::DEFAULT_ROOT_PX)
                    .is_some_and(|v| v >= 0.0) =>
            {
                Ok(l.css())
            }
            Named::Unknown => fail("forma-unknown-token", format!("`{word}` is no token")),
            _ => fail("forma-kind", format!("`{word}` is no line height")),
        };
    }
    fail(
        "forma-kind",
        format!("`{word}`: a line height is a number, a length or `normal`"),
    )
}

/// Fold a family token's value, or a type token's family: a stack, its
/// members as CSS writes them (a quoted name, or identifiers), joined by
/// `, `; or another family token's name.
pub(crate) fn family(text: &str, names: &mut dyn Names) -> Result<String, FoldError> {
    let text = text.trim();
    // A family token's name (`textFace`, `family.text`): its stack. Another
    // one word is a family's name, unless the design names it otherwise.
    if is_name(text) {
        match names.named(text)? {
            Named::Family(f) => return Ok(f),
            Named::Unknown if text.contains('.') => {
                return fail("forma-unknown-token", format!("`{text}` is no token"))
            }
            Named::Unknown => {}
            _ => return fail("forma-kind", format!("`{text}` is not a family token")),
        }
    }
    family_names(text).map_err(|e| FoldError {
        id: "forma-kind",
        message: format!("`{text}`: {}", e.message),
    })?;
    Ok(split_commas(text)
        .into_iter()
        .map(|member| {
            let member = member.trim();
            if member.starts_with(['\'', '"']) {
                member.to_string()
            } else {
                exact_plan::css_family_name(member)
            }
        })
        .collect::<Vec<_>>()
        .join(", "))
}

/// Check a CSS family list and return its compiled stack names. A quoted
/// generic, or a quoted `-apple-system`, remains quoted so the compiler
/// treats it as a named family. An unquoted family is its identifiers
/// joined by single spaces.
pub fn family_names(value: &str) -> Result<Vec<String>, FoldError> {
    if value.contains('\\') {
        return fail(
            "lower-font-family-list",
            "CSS escapes in font-family are not implemented; use the actual family characters",
        );
    }
    let mut quote = None;
    let mut names = Vec::new();
    let mut start = 0;
    for (i, c) in value.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == ',' {
            names.push(&value[start..i]);
            start = i + 1;
        }
    }
    names.push(&value[start..]);
    if quote.is_some() || names.len() > 64 {
        return fail(
            "lower-font-family-list",
            "font-family expects at most 64 comma-separated CSS family names with balanced quotes",
        );
    }
    names
        .into_iter()
        .map(|name| {
            let name = name.trim();
            let quoted = name.starts_with(['\'', '"']);
            let name = if quoted
                && name.len() >= 2
                && name.ends_with(name.chars().next().unwrap())
                && !name[1..name.len() - 1].contains(name.chars().next().unwrap())
            {
                &name[1..name.len() - 1]
            } else if name.contains(['\'', '"']) {
                return fail(
                    "lower-font-family-list",
                    "a quoted CSS family name must occupy one whole list member",
                );
            } else {
                name
            };
            // Stack lowering strips boundary double quotes from compiled names.
            if name.starts_with('"') || name.ends_with('"') {
                return fail(
                    "lower-font-family-list",
                    "double quote characters at the start or end of a font-family name are not implemented",
                );
            }
            if name.is_empty() || name.contains([';', '{', '}']) {
                return fail(
                    "lower-font-family-list",
                    "font-family expects nonempty CSS family names separated by commas",
                );
            }
            if !quoted
                && ["cursive", "fantasy", "math", "emoji", "fangsong"]
                    .contains(&name.to_ascii_lowercase().as_str())
            {
                return fail(
                    "lower-font-family-generic",
                    format!("CSS generic family `{name}` has no native mapping in exact2; supported generics are system-ui, ui-sans-serif, sans-serif, ui-serif, serif, ui-monospace, monospace and ui-rounded"),
                );
            }
            if !quoted
                && ["inherit", "initial", "unset", "revert", "revert-layer"]
                    .contains(&name.to_ascii_lowercase().as_str())
            {
                return fail(
                    "lower-font-family-wide",
                    format!("CSS-wide font-family value `{name}` is not represented by plan stack ids; `inherit` alone takes the surrounding text's family, or name an explicit family list"),
                );
            }
            // The run-time rule (runner `runtime_family_members`) and the browser's.
            if !quoted && !exact_plan::is_css_family_name(name) {
                return fail(
                    "lower-font-family-list",
                    format!("unquoted font-family name `{name}` is not a sequence of CSS identifiers; quote it"),
                );
            }
            // `-apple-system`, WebKit's name for the system face, is a
            // keyword as the generics are: a family only when quoted.
            let generic = [
                "system-ui",
                "ui-sans-serif",
                "sans-serif",
                "ui-serif",
                "serif",
                "ui-monospace",
                "monospace",
                "ui-rounded",
                "-apple-system",
            ];
            Ok(
                if !generic.contains(&name.to_ascii_lowercase().as_str()) {
                    if quoted {
                        name.to_string()
                    } else {
                        exact_plan::css_family_name(name)
                    }
                } else if quoted {
                    format!("\"{name}\"")
                } else {
                    name.to_ascii_lowercase()
                },
            )
        })
        .collect()
}

/// The kind a value's text makes it, where it says (§3): CSS `font` syntax
/// with more than a size (a line height, a family, a style or a weight
/// before it) is a type; a stack with a quoted name or a comma, a family.
pub(crate) fn inferred(text: &str, named: &dyn Fn(&str) -> bool) -> Option<crate::Kind> {
    let text = text.trim();
    let mut words = Vec::new();
    let mut rest = text;
    while !rest.trim_start().is_empty() {
        let (word, tail) = split_token(rest);
        words.push(word);
        rest = tail;
    }
    if words.is_empty() {
        return None;
    }
    let sized = |w: &str| {
        let (s, _) = split_slash_top(w);
        named(s) || dimension(s).is_some() || is_math_call(s)
    };
    let at = words.iter().position(|w| sized(w));
    let before_ok = at.is_some_and(|i| {
        words[..i].iter().all(|w| {
            matches!(*w, "italic" | "oblique" | "bold" | "normal")
                || w.parse::<f64>().is_ok_and(|n| n > 0.0)
        })
    });
    // What follows the size and its line height is a family: no number, no
    // colour, no unquoted function call (a shadow's offsets and colour are not a type).
    let after_ok = at.is_some_and(|i| {
        let (_, has_leading) = split_slash_top(words[i]);
        let mut tail = &words[i + 1..];
        if has_leading.is_none() && tail.first() == Some(&"/") {
            tail = tail.get(2..).unwrap_or(&[]);
        } else if has_leading.is_none() && tail.first().is_some_and(|w| w.starts_with('/')) {
            tail = &tail[1..];
        } else if has_leading == Some("") {
            tail = tail.get(1..).unwrap_or(&[]);
        }
        tail.iter().all(|w| {
            !w.starts_with(|c: char| c.is_ascii_digit() || c == '#' || c == '-' || c == '.')
                && (w.starts_with(['"', '\'']) || !w.contains('('))
        })
    });
    if before_ok && after_ok && (words.len() > 1 || split_slash_top(words[0]).1.is_some()) {
        return Some(crate::Kind::Type);
    }
    (!text.contains('(') && (text.contains(['"', '\'']) || split_commas(text).len() > 1))
        .then_some(crate::Kind::Family)
}

/// Whether `s` is a single balanced `calc()`, `min()`, `max()` or `clamp()` call.
fn is_math_call(s: &str) -> bool {
    let Some(open) = s.find('(') else {
        return false;
    };
    let name = &s[..open];
    if !s.ends_with(')')
        || !["calc", "min", "max", "clamp"]
            .iter()
            .any(|f| name.eq_ignore_ascii_case(f))
    {
        return false;
    }
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && i + 1 != s.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// A token's or dial's name, or a keyword: one word with no unit or call.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && !text.contains([' ', '/', ',', '"', '\'', '(', ')'])
        && !text.starts_with(|c: char| c.is_ascii_digit() || c == '.')
}

/// The first top-level whitespace-separated token of `text` and what follows it,
/// keeping parenthesized calls and quoted strings intact.
fn split_token(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let (mut depth, mut quote, mut escaped) = (0usize, None, false);
    for (i, c) in text.char_indices() {
        if quote == Some('"') && std::mem::take(&mut escaped) {
            continue;
        }
        match (quote, c) {
            (Some('"'), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, c) if depth == 0 && c.is_whitespace() => return (&text[..i], &text[i..]),
            _ => {}
        }
    }
    (text, "")
}

/// Split `text` at the first `/` outside parentheses and quotes.
fn split_slash_top(text: &str) -> (&str, Option<&str>) {
    let (mut depth, mut quote, mut escaped) = (0usize, None, false);
    for (i, c) in text.char_indices() {
        if quote == Some('"') && std::mem::take(&mut escaped) {
            continue;
        }
        match (quote, c) {
            (Some('"'), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, '/') if depth == 0 => return (&text[..i], Some(&text[i + 1..])),
            _ => {}
        }
    }
    (text, None)
}

/// `text` split at its commas outside quotes.
fn split_commas(text: &str) -> Vec<&str> {
    let (mut out, mut start, mut quote) = (Vec::new(), 0, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct None_;
    impl Names for None_ {
        fn named(&mut self, _: &str) -> Result<Named, FoldError> {
            Ok(Named::Unknown)
        }
    }

    fn named(w: &str) -> bool {
        w.starts_with("-exact-")
    }

    #[test]
    fn a_type_names_only_what_it_writes() {
        let t = fold("-exact-body/1.35 \"InterVariable\"", &mut None_, &named).unwrap();
        assert_eq!(t.longhands(), ["font-size", "line-height", "font-family"]);
        assert_eq!(t.css(), "-exact-body/1.35 \"InterVariable\"");
        let t = fold(
            "italic 600 16px / 20px Inter,  sans-serif",
            &mut None_,
            &named,
        )
        .unwrap();
        assert_eq!(t.css(), "italic 600 16px/20px Inter, sans-serif");
        assert_eq!(t.longhands().len(), 5);
        assert_eq!(
            fold("bold 1.25rem", &mut None_, &named).unwrap().weight,
            Some(700)
        );
        for bad in ["normal 16px", "Inter", "1200 16px", "16px/x y"] {
            assert!(fold(bad, &mut None_, &named).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_type_accepts_math_sizes_and_infers_without_kind_annotation() {
        let t = fold(
            "max(23px, 1.3529rem)/1.2174 \"Some Family\"",
            &mut None_,
            &named,
        )
        .unwrap();
        assert_eq!(t.css(), "max(23px, 1.3529rem)/1.2174 \"Some Family\"");
        assert_eq!(t.longhands(), ["font-size", "line-height", "font-family"]);

        // Spaces around `/`, division inside `calc()`, and math leading.
        let spaced = fold(
            "600 max(23px, 1.3529rem) / max(28px, 1.65rem) Inter, sans-serif",
            &mut None_,
            &named,
        )
        .unwrap();
        assert_eq!(
            spaced.css(),
            "600 max(23px, 1.3529rem)/max(28px, 1.65rem) Inter, sans-serif"
        );
        let div = fold("calc((1rem + 2px) / 2)/1.4 \"Inter\"", &mut None_, &named).unwrap();
        assert_eq!(div.css(), "calc(0.5rem + 1px)/1.4 \"Inter\"");
        let capped = fold(
            "min(-exact-subheadline, 31px)/1.2 Inter",
            &mut None_,
            &named,
        )
        .unwrap();
        assert_eq!(capped.css(), "min(-exact-subheadline, 31px)/1.2 Inter");

        // Kind inference recognizes math type tokens without stealing lengths,
        // shadows, or colour functions.
        assert_eq!(
            inferred("max(23px, 1.3529rem)/1.2174 \"Some Family\"", &named),
            Some(crate::Kind::Type)
        );
        assert_eq!(
            inferred("600 clamp(14px, 1rem, 24px) Inter", &named),
            Some(crate::Kind::Type)
        );
        assert_eq!(inferred("max(23px, 1.3529rem)", &named), None);
        assert_eq!(
            inferred("0 calc(space.md) 4px rgba(0, 0, 0, 0.1)", &named),
            None
        );
        assert_eq!(inferred("0 calc(space.md) black", &named), None);
        assert_eq!(inferred("rgb(10, 20, 30)", &named), None);

        // Fluid viewport typography and bare viewport sizes/leadings.
        let fluid = fold(
            "700 clamp(24px, 1rem + 3vw, 64px)/1.1 \"Inter\"",
            &mut None_,
            &named,
        )
        .unwrap();
        assert_eq!(
            fluid.css(),
            "700 clamp(24px, 1rem + 3vw, 64px)/1.1 \"Inter\""
        );
        let vp_type = fold("600 4vw/5dvh Inter", &mut None_, &named).unwrap();
        assert_eq!(vp_type.css(), "600 4vw/5dvh Inter");
        assert_eq!(
            inferred("600 4vw/5dvh Inter", &named),
            Some(crate::Kind::Type)
        );
    }
}
