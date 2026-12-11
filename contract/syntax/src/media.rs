//! Authored CSS media queries (`@media`) as Contract carries them
//! (LLP 1048.003 D3, reopened 2026-11-30, expo/exact#2256): viewport width
//! intervals, input-capability queries (`hover`, `pointer`, `not (pointer: ...)`,
//! `any-hover`, `any-pointer`), `prefers-reduced-motion`, and optional
//! pseudo-class state blocks (`:hover`, `:focus-visible`, `:active`).

/// Flag bit: the query has a lower width bound.
pub const MEDIA_HAS_MIN: u8 = 1 << 0;
/// Flag bit: the lower width bound is inclusive (`>=` / `min-width`).
pub const MEDIA_MIN_INCLUSIVE: u8 = 1 << 1;
/// Flag bit: the query has an upper width bound.
pub const MEDIA_HAS_MAX: u8 = 1 << 2;
/// Flag bit: the upper width bound is inclusive (`<=` / `max-width`).
pub const MEDIA_MAX_INCLUSIVE: u8 = 1 << 3;

/// Feature shift: primary `hover` capability (2-bit slot: `0` unset, `1` `hover`, `2` `none`).
pub const MEDIA_FEAT_HOVER_SHIFT: u16 = 0;
/// Feature mask: primary `hover` capability.
pub const MEDIA_FEAT_HOVER_MASK: u16 = 0b11 << MEDIA_FEAT_HOVER_SHIFT;
/// Slot value for `hover: hover` / `any-hover: hover`.
pub const MEDIA_HOVER_HOVER: u8 = 1;
/// Slot value for `hover: none` / `any-hover: none`.
pub const MEDIA_HOVER_NONE: u8 = 2;

/// Feature shift: primary `pointer` capability (2-bit slot: `0` unset, `1` `fine`, `2` `coarse`, `3` `none`).
pub const MEDIA_FEAT_POINTER_SHIFT: u16 = 2;
/// Feature mask: primary `pointer` capability.
pub const MEDIA_FEAT_POINTER_MASK: u16 = 0b11 << MEDIA_FEAT_POINTER_SHIFT;
/// Slot value for `pointer: fine`.
pub const MEDIA_POINTER_FINE: u8 = 1;
/// Slot value for `pointer: coarse`.
pub const MEDIA_POINTER_COARSE: u8 = 2;
/// Slot value for `pointer: none`.
pub const MEDIA_POINTER_NONE: u8 = 3;

/// Feature bit: negated `not (pointer: fine)`.
pub const MEDIA_FEAT_NOT_POINTER_FINE: u16 = 1 << 4;
/// Feature bit: negated `not (pointer: coarse)`.
pub const MEDIA_FEAT_NOT_POINTER_COARSE: u16 = 1 << 5;

/// Feature shift: `any-hover` capability (2-bit slot: `0` unset, `1` `hover`, `2` `none`).
pub const MEDIA_FEAT_ANY_HOVER_SHIFT: u16 = 6;
/// Feature mask: `any-hover` capability.
pub const MEDIA_FEAT_ANY_HOVER_MASK: u16 = 0b11 << MEDIA_FEAT_ANY_HOVER_SHIFT;

/// Feature bit: `(any-pointer: fine)`.
pub const MEDIA_FEAT_ANY_POINTER_FINE: u16 = 1 << 8;
/// Feature bit: `(any-pointer: coarse)`.
pub const MEDIA_FEAT_ANY_POINTER_COARSE: u16 = 1 << 9;
/// Feature bit: `(any-pointer: none)`.
pub const MEDIA_FEAT_ANY_POINTER_NONE: u16 = 1 << 10;

/// Feature shift: `prefers-reduced-motion` (2-bit slot: `0` unset, `1` `reduce`, `2` `no-preference`).
pub const MEDIA_FEAT_REDUCED_MOTION_SHIFT: u16 = 11;
/// Feature mask: `prefers-reduced-motion`.
pub const MEDIA_FEAT_REDUCED_MOTION_MASK: u16 = 0b11 << MEDIA_FEAT_REDUCED_MOTION_SHIFT;
/// Slot value for `prefers-reduced-motion: reduce`.
pub const MEDIA_REDUCED_MOTION_REDUCE: u8 = 1;
/// Slot value for `prefers-reduced-motion: no-preference`.
pub const MEDIA_REDUCED_MOTION_NO_PREFERENCE: u8 = 2;

/// Mask of every defined bit in [`MediaQuery::features`].
pub const MEDIA_FEAT_ALL_MASK: u16 = (1 << 13) - 1;

/// Pseudo-class state: base (no pseudo-class).
pub const MEDIA_STATE_BASE: u8 = 0;
/// Pseudo-class state: `:hover`.
pub const MEDIA_STATE_HOVER: u8 = 1;
/// Pseudo-class state: `:focus-visible`.
pub const MEDIA_STATE_FOCUS_VISIBLE: u8 = 2;
/// Pseudo-class state: `:active`.
pub const MEDIA_STATE_ACTIVE: u8 = 3;

/// One endpoint of a viewport-width media query, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidthBound {
    /// Threshold in CSS pixels (finite, non-negative).
    pub px: f64,
    /// `true` for `>=` / `<=`, `false` for `>` / `<`.
    pub inclusive: bool,
}

/// Normalized CSS `@media` query (width interval, capability/motion clauses,
/// and optional pseudo-state block).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaQuery {
    /// Lower viewport-width bound, if any.
    pub min: Option<WidthBound>,
    /// Upper viewport-width bound, if any.
    pub max: Option<WidthBound>,
    /// Compact feature bitfield (`MEDIA_FEAT_*`).
    pub features: u16,
    /// Optional pseudo-state inside `@media` (`MEDIA_STATE_*`).
    pub state: u8,
}

/// Backwards-compatible alias for [`MediaQuery`].
pub type WidthQuery = MediaQuery;

/// Whether `features` holds only defined, non-contradictory feature bits.
pub fn features_valid(features: u16) -> bool {
    if features & !MEDIA_FEAT_ALL_MASK != 0 {
        return false;
    }
    let hover = ((features & MEDIA_FEAT_HOVER_MASK) >> MEDIA_FEAT_HOVER_SHIFT) as u8;
    let pointer = ((features & MEDIA_FEAT_POINTER_MASK) >> MEDIA_FEAT_POINTER_SHIFT) as u8;
    let any_hover = ((features & MEDIA_FEAT_ANY_HOVER_MASK) >> MEDIA_FEAT_ANY_HOVER_SHIFT) as u8;
    let reduced_motion =
        ((features & MEDIA_FEAT_REDUCED_MOTION_MASK) >> MEDIA_FEAT_REDUCED_MOTION_SHIFT) as u8;
    if hover > MEDIA_HOVER_NONE
        || any_hover > MEDIA_HOVER_NONE
        || reduced_motion > MEDIA_REDUCED_MOTION_NO_PREFERENCE
    {
        return false;
    }
    if pointer == MEDIA_POINTER_FINE && (features & MEDIA_FEAT_NOT_POINTER_FINE != 0) {
        return false;
    }
    if pointer == MEDIA_POINTER_COARSE && (features & MEDIA_FEAT_NOT_POINTER_COARSE != 0) {
        return false;
    }
    if features & MEDIA_FEAT_ANY_POINTER_NONE != 0
        && (features & (MEDIA_FEAT_ANY_POINTER_FINE | MEDIA_FEAT_ANY_POINTER_COARSE) != 0
            || pointer == MEDIA_POINTER_FINE
            || pointer == MEDIA_POINTER_COARSE)
    {
        return false;
    }
    if hover == MEDIA_HOVER_HOVER && any_hover == MEDIA_HOVER_NONE {
        return false;
    }
    true
}

impl MediaQuery {
    /// An empty query before any clause is added.
    pub const fn empty() -> Self {
        Self {
            min: None,
            max: None,
            features: 0,
            state: MEDIA_STATE_BASE,
        }
    }

    /// Returns whether this query has at least one clause, valid feature/state
    /// encodings, finite non-negative width bounds, and a satisfiable condition.
    pub fn is_valid(&self) -> bool {
        if self.state > MEDIA_STATE_ACTIVE || !features_valid(self.features) {
            return false;
        }
        if self.min.is_none() && self.max.is_none() && self.features == 0 {
            return false;
        }
        if let Some(min) = self.min {
            if !min.px.is_finite() || min.px < 0.0 {
                return false;
            }
        }
        if let Some(max) = self.max {
            if !max.px.is_finite() || max.px < 0.0 {
                return false;
            }
            if max.px == 0.0 && !max.inclusive {
                return false;
            }
        }
        if let (Some(min), Some(max)) = (self.min, self.max) {
            if min.px > max.px {
                return false;
            }
            if min.px == max.px && !(min.inclusive && max.inclusive) {
                return false;
            }
        }
        true
    }

    /// Whether this query uses `hover` or `any-hover` (which restricts rules to paint-only properties).
    pub fn has_hover_feature(&self) -> bool {
        (self.features & (MEDIA_FEAT_HOVER_MASK | MEDIA_FEAT_ANY_HOVER_MASK)) != 0
    }

    /// CSS pseudo-class suffix for [`Self::state`] (`""`, `":hover"`, `":focus-visible"`, or `":active"`).
    pub fn state_pseudo(&self) -> &'static str {
        state_pseudo(self.state)
    }

    /// Parse a Contract state name inside `@media` (`"hover"`, `"focus-visible"`, `"active"`).
    pub fn state_from_name(name: &str) -> Option<u8> {
        match name {
            "hover" => Some(MEDIA_STATE_HOVER),
            "focus-visible" => Some(MEDIA_STATE_FOCUS_VISIBLE),
            "active" => Some(MEDIA_STATE_ACTIVE),
            _ => None,
        }
    }

    /// Intersect `self` with another lower bound.
    pub fn tighten_min(&mut self, bound: WidthBound) {
        self.min = Some(match self.min {
            None => bound,
            Some(cur) if bound.px > cur.px => bound,
            Some(cur) if bound.px < cur.px => cur,
            Some(cur) => WidthBound {
                px: cur.px,
                inclusive: cur.inclusive && bound.inclusive,
            },
        });
    }

    /// Intersect `self` with another upper bound.
    pub fn tighten_max(&mut self, bound: WidthBound) {
        self.max = Some(match self.max {
            None => bound,
            Some(cur) if bound.px < cur.px => bound,
            Some(cur) if bound.px > cur.px => cur,
            Some(cur) => WidthBound {
                px: cur.px,
                inclusive: cur.inclusive && bound.inclusive,
            },
        });
    }

    /// Set `(hover: hover|none)`. Returns `false` if this contradicts an earlier clause.
    pub fn set_hover(&mut self, value: u8) -> bool {
        let cur = ((self.features & MEDIA_FEAT_HOVER_MASK) >> MEDIA_FEAT_HOVER_SHIFT) as u8;
        if cur != 0 && cur != value {
            return false;
        }
        self.features = (self.features & !MEDIA_FEAT_HOVER_MASK)
            | ((u16::from(value) << MEDIA_FEAT_HOVER_SHIFT) & MEDIA_FEAT_HOVER_MASK);
        features_valid(self.features)
    }

    /// Set `(pointer: fine|coarse|none)`. Returns `false` if this contradicts an earlier clause.
    pub fn set_pointer(&mut self, value: u8) -> bool {
        let cur = ((self.features & MEDIA_FEAT_POINTER_MASK) >> MEDIA_FEAT_POINTER_SHIFT) as u8;
        if cur != 0 && cur != value {
            return false;
        }
        self.features = (self.features & !MEDIA_FEAT_POINTER_MASK)
            | ((u16::from(value) << MEDIA_FEAT_POINTER_SHIFT) & MEDIA_FEAT_POINTER_MASK);
        features_valid(self.features)
    }

    /// Set `not (pointer: fine)` (`fine == true`) or `not (pointer: coarse)` (`fine == false`).
    /// Returns `false` if this contradicts an earlier clause.
    pub fn set_not_pointer(&mut self, fine: bool) -> bool {
        self.features |= if fine {
            MEDIA_FEAT_NOT_POINTER_FINE
        } else {
            MEDIA_FEAT_NOT_POINTER_COARSE
        };
        features_valid(self.features)
    }

    /// Set `(any-hover: hover|none)`. Returns `false` if this contradicts an earlier clause.
    pub fn set_any_hover(&mut self, value: u8) -> bool {
        let cur = ((self.features & MEDIA_FEAT_ANY_HOVER_MASK) >> MEDIA_FEAT_ANY_HOVER_SHIFT) as u8;
        if cur != 0 && cur != value {
            return false;
        }
        self.features = (self.features & !MEDIA_FEAT_ANY_HOVER_MASK)
            | ((u16::from(value) << MEDIA_FEAT_ANY_HOVER_SHIFT) & MEDIA_FEAT_ANY_HOVER_MASK);
        features_valid(self.features)
    }

    /// Set one of `MEDIA_FEAT_ANY_POINTER_{FINE,COARSE,NONE}`. Returns `false` on contradiction.
    pub fn set_any_pointer(&mut self, bit: u16) -> bool {
        self.features |= bit;
        features_valid(self.features)
    }

    /// Set `(prefers-reduced-motion: reduce|no-preference)`. Returns `false` on contradiction.
    pub fn set_reduced_motion(&mut self, value: u8) -> bool {
        let cur = ((self.features & MEDIA_FEAT_REDUCED_MOTION_MASK)
            >> MEDIA_FEAT_REDUCED_MOTION_SHIFT) as u8;
        if cur != 0 && cur != value {
            return false;
        }
        self.features = (self.features & !MEDIA_FEAT_REDUCED_MOTION_MASK)
            | ((u16::from(value) << MEDIA_FEAT_REDUCED_MOTION_SHIFT)
                & MEDIA_FEAT_REDUCED_MOTION_MASK);
        features_valid(self.features)
    }

    /// Encode this query's width bounds as `(flags, min_px, max_px)`.
    pub fn to_flags(&self) -> (u8, f64, f64) {
        let mut flags = 0u8;
        let mut min_px = 0.0;
        let mut max_px = 0.0;
        if let Some(min) = self.min {
            flags |= MEDIA_HAS_MIN;
            if min.inclusive {
                flags |= MEDIA_MIN_INCLUSIVE;
            }
            min_px = min.px;
        }
        if let Some(max) = self.max {
            flags |= MEDIA_HAS_MAX;
            if max.inclusive {
                flags |= MEDIA_MAX_INCLUSIVE;
            }
            max_px = max.px;
        }
        (flags, min_px, max_px)
    }

    /// Encode this query for `Plan.media` as `(flags, features, state, min_px, max_px)`.
    pub fn to_wire(&self) -> (u8, u16, u8, f64, f64) {
        let (flags, min_px, max_px) = self.to_flags();
        (flags, self.features, self.state, min_px, max_px)
    }

    /// Decode width-only `(flags, min_px, max_px)`, returning `None` if invalid.
    pub fn from_flags(flags: u8, min_px: f64, max_px: f64) -> Option<Self> {
        Self::from_wire(flags, 0, MEDIA_STATE_BASE, min_px, max_px)
    }

    /// Decode `(flags, features, state, min_px, max_px)` from `Plan.media`, returning `None` if invalid.
    pub fn from_wire(
        flags: u8,
        features: u16,
        state: u8,
        min_px: f64,
        max_px: f64,
    ) -> Option<Self> {
        if flags & !(MEDIA_HAS_MIN | MEDIA_MIN_INCLUSIVE | MEDIA_HAS_MAX | MEDIA_MAX_INCLUSIVE) != 0
        {
            return None;
        }
        let min = (flags & MEDIA_HAS_MIN != 0).then_some(WidthBound {
            px: min_px,
            inclusive: flags & MEDIA_MIN_INCLUSIVE != 0,
        });
        let max = (flags & MEDIA_HAS_MAX != 0).then_some(WidthBound {
            px: max_px,
            inclusive: flags & MEDIA_MAX_INCLUSIVE != 0,
        });
        let q = Self {
            min,
            max,
            features,
            state,
        };
        q.is_valid().then_some(q)
    }

    /// Whether a viewport of `width` CSS pixels satisfies this query's width bounds.
    pub fn matches(&self, width: f64) -> bool {
        let min_ok = self.min.is_none_or(|min| {
            if min.inclusive {
                width >= min.px
            } else {
                width > min.px
            }
        });
        let max_ok = self.max.is_none_or(|max| {
            if max.inclusive {
                width <= max.px
            } else {
                width < max.px
            }
        });
        min_ok && max_ok
    }

    /// Canonical CSS media query condition (without the leading `@media ` or trailing pseudo-state).
    pub fn to_css(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        match (self.min, self.max) {
            (Some(min), Some(max)) if min.px == max.px && min.inclusive && max.inclusive => {
                parts.push(format!("(width:{}px)", fmt_px(min.px)));
            }
            _ => {
                if let Some(b) = self.min {
                    if b.inclusive {
                        parts.push(format!("(min-width:{}px)", fmt_px(b.px)));
                    } else {
                        parts.push(format!("(width > {}px)", fmt_px(b.px)));
                    }
                }
                if let Some(b) = self.max {
                    if b.inclusive {
                        parts.push(format!("(max-width:{}px)", fmt_px(b.px)));
                    } else {
                        parts.push(format!("(width < {}px)", fmt_px(b.px)));
                    }
                }
            }
        }
        match ((self.features & MEDIA_FEAT_HOVER_MASK) >> MEDIA_FEAT_HOVER_SHIFT) as u8 {
            MEDIA_HOVER_HOVER => parts.push("(hover:hover)".into()),
            MEDIA_HOVER_NONE => parts.push("(hover:none)".into()),
            _ => {}
        }
        match ((self.features & MEDIA_FEAT_POINTER_MASK) >> MEDIA_FEAT_POINTER_SHIFT) as u8 {
            MEDIA_POINTER_FINE => parts.push("(pointer:fine)".into()),
            MEDIA_POINTER_COARSE => parts.push("(pointer:coarse)".into()),
            MEDIA_POINTER_NONE => parts.push("(pointer:none)".into()),
            _ => {}
        }
        let not_fine = self.features & MEDIA_FEAT_NOT_POINTER_FINE != 0;
        let not_coarse = self.features & MEDIA_FEAT_NOT_POINTER_COARSE != 0;
        if not_fine {
            parts.push("not (pointer:fine)".into());
        }
        if not_coarse {
            parts.push("not (pointer:coarse)".into());
        }
        match ((self.features & MEDIA_FEAT_ANY_HOVER_MASK) >> MEDIA_FEAT_ANY_HOVER_SHIFT) as u8 {
            MEDIA_HOVER_HOVER => parts.push("(any-hover:hover)".into()),
            MEDIA_HOVER_NONE => parts.push("(any-hover:none)".into()),
            _ => {}
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_FINE != 0 {
            parts.push("(any-pointer:fine)".into());
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_COARSE != 0 {
            parts.push("(any-pointer:coarse)".into());
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_NONE != 0 {
            parts.push("(any-pointer:none)".into());
        }
        match ((self.features & MEDIA_FEAT_REDUCED_MOTION_MASK) >> MEDIA_FEAT_REDUCED_MOTION_SHIFT)
            as u8
        {
            MEDIA_REDUCED_MOTION_REDUCE => parts.push("(prefers-reduced-motion:reduce)".into()),
            MEDIA_REDUCED_MOTION_NO_PREFERENCE => {
                parts.push("(prefers-reduced-motion:no-preference)".into())
            }
            _ => {}
        }
        // In CSS Media Queries Level 4, `not (...)` is valid standalone, but
        // combined with `and` each operand must be `<media-in-parens>`.
        if parts.len() > 1 {
            for part in &mut parts {
                if part.starts_with("not ") {
                    *part = format!("({part})");
                }
            }
        }
        parts.join(" and ")
    }

    /// Canonical key carried inside `@media <key> <property>` attributes,
    /// appending ` :hover` / ` :focus-visible` / ` :active` when [`Self::state`] is non-base.
    pub fn canonical_key(&self) -> String {
        let css = self.to_css();
        match self.state_pseudo() {
            "" => css,
            pseudo => format!("{css} {pseudo}"),
        }
    }

    /// Parse a canonical condition produced by [`Self::to_css`] or [`Self::canonical_key`].
    pub fn parse_canonical(raw: &str) -> Option<Self> {
        let (cond, state) = split_state_suffix(raw);
        let mut q = Self {
            state,
            ..Self::empty()
        };
        for part in cond.split(" and ") {
            let trimmed = part.trim();
            if let Some(neg) = strip_negated_pointer(trimmed) {
                let ok = match neg {
                    "fine" => q.set_not_pointer(true),
                    "coarse" => q.set_not_pointer(false),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
                continue;
            }
            let inner = trimmed.strip_prefix('(')?.strip_suffix(')')?;
            if let Some(v) = inner.strip_prefix("min-width:") {
                let px = parse_px(v)?;
                q.tighten_min(WidthBound {
                    px,
                    inclusive: true,
                });
            } else if let Some(v) = inner.strip_prefix("max-width:") {
                let px = parse_px(v)?;
                q.tighten_max(WidthBound {
                    px,
                    inclusive: true,
                });
            } else if let Some(v) = inner.strip_prefix("width:") {
                let px = parse_px(v)?;
                q.tighten_min(WidthBound {
                    px,
                    inclusive: true,
                });
                q.tighten_max(WidthBound {
                    px,
                    inclusive: true,
                });
            } else if let Some(v) = inner.strip_prefix("width > ") {
                let px = parse_px(v)?;
                q.tighten_min(WidthBound {
                    px,
                    inclusive: false,
                });
            } else if let Some(v) = inner.strip_prefix("width < ") {
                let px = parse_px(v)?;
                q.tighten_max(WidthBound {
                    px,
                    inclusive: false,
                });
            } else if let Some(v) = inner.strip_prefix("hover:") {
                let ok = match v {
                    "hover" => q.set_hover(MEDIA_HOVER_HOVER),
                    "none" => q.set_hover(MEDIA_HOVER_NONE),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
            } else if let Some(v) = inner.strip_prefix("pointer:") {
                let ok = match v {
                    "fine" => q.set_pointer(MEDIA_POINTER_FINE),
                    "coarse" => q.set_pointer(MEDIA_POINTER_COARSE),
                    "none" => q.set_pointer(MEDIA_POINTER_NONE),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
            } else if let Some(v) = inner.strip_prefix("any-hover:") {
                let ok = match v {
                    "hover" => q.set_any_hover(MEDIA_HOVER_HOVER),
                    "none" => q.set_any_hover(MEDIA_HOVER_NONE),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
            } else if let Some(v) = inner.strip_prefix("any-pointer:") {
                let ok = match v {
                    "fine" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_FINE),
                    "coarse" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_COARSE),
                    "none" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_NONE),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
            } else if let Some(v) = inner.strip_prefix("prefers-reduced-motion:") {
                let ok = match v {
                    "reduce" => q.set_reduced_motion(MEDIA_REDUCED_MOTION_REDUCE),
                    "no-preference" => q.set_reduced_motion(MEDIA_REDUCED_MOTION_NO_PREFERENCE),
                    _ => return None,
                };
                if !ok {
                    return None;
                }
            } else {
                return None;
            }
        }
        q.is_valid().then_some(q)
    }
}

/// CSS pseudo-class suffix for a `MediaRow` / `MediaQuery` `state` code.
pub fn state_pseudo(state: u8) -> &'static str {
    match state {
        MEDIA_STATE_HOVER => ":hover",
        MEDIA_STATE_FOCUS_VISIBLE => ":focus-visible",
        MEDIA_STATE_ACTIVE => ":active",
        _ => "",
    }
}

fn split_state_suffix(raw: &str) -> (&str, u8) {
    if let Some(cond) = raw.strip_suffix(" :hover") {
        (cond, MEDIA_STATE_HOVER)
    } else if let Some(cond) = raw.strip_suffix(" :focus-visible") {
        (cond, MEDIA_STATE_FOCUS_VISIBLE)
    } else if let Some(cond) = raw.strip_suffix(" :active") {
        (cond, MEDIA_STATE_ACTIVE)
    } else {
        (raw, MEDIA_STATE_BASE)
    }
}

fn strip_negated_pointer(part: &str) -> Option<&str> {
    let body = part
        .strip_prefix("(not (pointer:")
        .and_then(|s| s.strip_suffix("))"))
        .or_else(|| {
            part.strip_prefix("not (pointer:")
                .and_then(|s| s.strip_suffix(')'))
        })?;
    Some(body)
}

/// Strip any trailing pseudo-state (` :hover`, ` :focus-visible`, ` :active`) from
/// a canonical `@media` query key.
pub fn media_condition(query_key: &str) -> &str {
    split_state_suffix(query_key).0
}

fn fmt_px(px: f64) -> String {
    let v = if px == 0.0 { 0.0 } else { px };
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn parse_px(s: &str) -> Option<f64> {
    let num = s.strip_suffix("px")?;
    let v: f64 = num.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

/// The attribute a `@media` block's row is carried as: `@media <canonical-query> <property>`,
/// a name no author can write as one.
pub fn media_attr(canonical_query: &str, property: &str) -> String {
    format!("@media {canonical_query} {property}")
}

/// A `@media` attribute split into its canonical query (without `@media `) and
/// its style property name; `None` for any other attribute.
pub fn media_of(attr: &str) -> Option<(&str, &str)> {
    let rest = attr.strip_prefix("@media ")?;
    let (query, property) = rest.rsplit_once(' ')?;
    (!query.is_empty() && !property.is_empty()).then_some((query, property))
}

/// The underlying attribute name after stripping any `:state ` or `@media <query> ` qualifier.
pub fn base_attr(attr: &str) -> &str {
    if let Some((_, row)) = crate::state::state_of(attr) {
        return row;
    }
    if let Some((_, row)) = media_of(attr) {
        return row;
    }
    attr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_does_not_match_a_width_bound() {
        let inclusivity = [None, Some(false), Some(true)];
        for min_inclusive in inclusivity {
            for max_inclusive in inclusivity {
                if min_inclusive.is_none() && max_inclusive.is_none() {
                    continue;
                }
                let query = MediaQuery {
                    min: min_inclusive.map(|inclusive| WidthBound {
                        px: 100.0,
                        inclusive,
                    }),
                    max: max_inclusive.map(|inclusive| WidthBound {
                        px: 200.0,
                        inclusive,
                    }),
                    features: 0,
                    state: MEDIA_STATE_BASE,
                };
                assert!(query.matches(150.0), "{query:?}");
                assert!(!query.matches(f64::NAN), "{query:?}");
                if let Some(min) = query.min {
                    let query = MediaQuery {
                        min: Some(WidthBound {
                            px: f64::NAN,
                            ..min
                        }),
                        ..query
                    };
                    assert!(!query.matches(150.0), "{query:?}");
                }
                if let Some(max) = query.max {
                    let query = MediaQuery {
                        max: Some(WidthBound {
                            px: f64::NAN,
                            ..max
                        }),
                        ..query
                    };
                    assert!(!query.matches(150.0), "{query:?}");
                }
            }
        }
    }

    #[test]
    fn width_query_round_trips_css_and_flags() {
        for q in [
            MediaQuery {
                min: Some(WidthBound {
                    px: 900.0,
                    inclusive: true,
                }),
                max: None,
                features: 0,
                state: MEDIA_STATE_BASE,
            },
            MediaQuery {
                min: None,
                max: Some(WidthBound {
                    px: 899.5,
                    inclusive: false,
                }),
                features: 0,
                state: MEDIA_STATE_BASE,
            },
            MediaQuery {
                min: Some(WidthBound {
                    px: 600.0,
                    inclusive: true,
                }),
                max: Some(WidthBound {
                    px: 1200.0,
                    inclusive: false,
                }),
                features: 0,
                state: MEDIA_STATE_BASE,
            },
            MediaQuery {
                min: Some(WidthBound {
                    px: 900.0,
                    inclusive: true,
                }),
                max: Some(WidthBound {
                    px: 900.0,
                    inclusive: true,
                }),
                features: 0,
                state: MEDIA_STATE_BASE,
            },
        ] {
            let css = q.to_css();
            assert_eq!(MediaQuery::parse_canonical(&css), Some(q), "{css}");
            let (f, lo, hi) = q.to_flags();
            assert_eq!(MediaQuery::from_flags(f, lo, hi), Some(q));
        }
        assert_eq!(
            media_of(&media_attr(
                "(min-width:600px) and (width < 1200px)",
                "grid-template-columns"
            )),
            Some((
                "(min-width:600px) and (width < 1200px)",
                "grid-template-columns"
            ))
        );
    }

    #[test]
    fn capability_and_motion_queries_round_trip_css_wire_and_states() {
        let cases = [
            "(hover:hover)",
            "(hover:none)",
            "(pointer:fine)",
            "(pointer:coarse)",
            "(pointer:none)",
            "not (pointer:fine)",
            "not (pointer:coarse)",
            "(any-hover:hover)",
            "(any-hover:none)",
            "(any-pointer:fine)",
            "(any-pointer:coarse)",
            "(any-pointer:none)",
            "(any-pointer:fine) and (any-pointer:coarse)",
            "(prefers-reduced-motion:reduce)",
            "(prefers-reduced-motion:no-preference)",
            "(min-width:900px) and (hover:hover)",
            "(min-width:600px) and (not (pointer:fine)) and (prefers-reduced-motion:reduce)",
            "(hover:hover) :hover",
            "(min-width:900px) and (pointer:fine) :focus-visible",
            "(prefers-reduced-motion:reduce) :active",
        ];
        for raw in cases {
            let q = MediaQuery::parse_canonical(raw).unwrap_or_else(|| panic!("parse {raw}"));
            assert!(q.is_valid(), "{raw}");
            assert_eq!(q.canonical_key(), raw, "{raw}");
            let (flags, features, state, lo, hi) = q.to_wire();
            assert_eq!(
                MediaQuery::from_wire(flags, features, state, lo, hi),
                Some(q),
                "{raw}"
            );
            let attr = media_attr(&q.canonical_key(), "background-color");
            assert_eq!(media_of(&attr), Some((raw, "background-color")));
            assert_eq!(base_attr(&attr), "background-color");
        }
    }

    #[test]
    fn contradictory_capability_queries_are_refused() {
        for bad in [
            "(hover:hover) and (hover:none)",
            "(pointer:fine) and (pointer:coarse)",
            "(pointer:fine) and (not (pointer:fine))",
            "(pointer:coarse) and (not (pointer:coarse))",
            "(any-hover:hover) and (any-hover:none)",
            "(any-pointer:fine) and (any-pointer:none)",
            "(any-pointer:coarse) and (any-pointer:none)",
            "(pointer:fine) and (any-pointer:none)",
            "(hover:hover) and (any-hover:none)",
            "(prefers-reduced-motion:reduce) and (prefers-reduced-motion:no-preference)",
        ] {
            assert_eq!(MediaQuery::parse_canonical(bad), None, "{bad}");
        }
        assert!(!features_valid(1 << 13));
        assert!(!features_valid(0b11 << MEDIA_FEAT_HOVER_SHIFT));
        assert!(!features_valid(0b11 << MEDIA_FEAT_ANY_HOVER_SHIFT));
        assert!(!features_valid(0b11 << MEDIA_FEAT_REDUCED_MOTION_SHIFT));
        assert!(MediaQuery::from_wire(0, 0, MEDIA_STATE_BASE, 0.0, 0.0).is_none());
        assert!(MediaQuery::from_wire(0, 1 << MEDIA_FEAT_HOVER_SHIFT, 4, 0.0, 0.0).is_none());
    }
}
