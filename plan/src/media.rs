//! Media rule helpers on [`MediaRow`] and [`Plan`] (LLP 1048.003 D3).
use crate::{MediaRow, NodesId, Plan};

/// Flag bit: the query has a lower width bound.
pub const MEDIA_HAS_MIN: u8 = 1 << 0;
/// Flag bit: the lower width bound is inclusive (`>=` / `min-width`).
pub const MEDIA_MIN_INCLUSIVE: u8 = 1 << 1;
/// Flag bit: the query has an upper width bound.
pub const MEDIA_HAS_MAX: u8 = 1 << 2;
/// Flag bit: the upper width bound is inclusive (`<=` / `max-width`).
pub const MEDIA_MAX_INCLUSIVE: u8 = 1 << 3;

const MEDIA_ALL_FLAGS: u8 =
    MEDIA_HAS_MIN | MEDIA_MIN_INCLUSIVE | MEDIA_HAS_MAX | MEDIA_MAX_INCLUSIVE;

/// Feature shift: primary `hover` capability (`0` unset, `1` `hover`, `2` `none`).
pub const MEDIA_FEAT_HOVER_SHIFT: u16 = 0;
/// Feature mask: primary `hover` capability.
pub const MEDIA_FEAT_HOVER_MASK: u16 = 0b11 << MEDIA_FEAT_HOVER_SHIFT;
/// Slot value for `hover: hover` / `any-hover: hover`.
pub const MEDIA_HOVER_HOVER: u8 = 1;
/// Slot value for `hover: none` / `any-hover: none`.
pub const MEDIA_HOVER_NONE: u8 = 2;

/// Feature shift: primary `pointer` capability (`0` unset, `1` `fine`, `2` `coarse`, `3` `none`).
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

/// Feature shift: `any-hover` capability (`0` unset, `1` `hover`, `2` `none`).
pub const MEDIA_FEAT_ANY_HOVER_SHIFT: u16 = 6;
/// Feature mask: `any-hover` capability.
pub const MEDIA_FEAT_ANY_HOVER_MASK: u16 = 0b11 << MEDIA_FEAT_ANY_HOVER_SHIFT;

/// Feature bit: `(any-pointer: fine)`.
pub const MEDIA_FEAT_ANY_POINTER_FINE: u16 = 1 << 8;
/// Feature bit: `(any-pointer: coarse)`.
pub const MEDIA_FEAT_ANY_POINTER_COARSE: u16 = 1 << 9;
/// Feature bit: `(any-pointer: none)`.
pub const MEDIA_FEAT_ANY_POINTER_NONE: u16 = 1 << 10;

/// Feature shift: `prefers-reduced-motion` (`0` unset, `1` `reduce`, `2` `no-preference`).
pub const MEDIA_FEAT_REDUCED_MOTION_SHIFT: u16 = 11;
/// Feature mask: `prefers-reduced-motion`.
pub const MEDIA_FEAT_REDUCED_MOTION_MASK: u16 = 0b11 << MEDIA_FEAT_REDUCED_MOTION_SHIFT;
/// Slot value for `prefers-reduced-motion: reduce`.
pub const MEDIA_REDUCED_MOTION_REDUCE: u8 = 1;
/// Slot value for `prefers-reduced-motion: no-preference`.
pub const MEDIA_REDUCED_MOTION_NO_PREFERENCE: u8 = 2;

/// Mask of every defined bit in [`MediaRow::features`].
pub const MEDIA_FEAT_ALL_MASK: u16 = (1 << 13) - 1;

/// Pseudo-class state: base (no pseudo-class).
pub const MEDIA_STATE_BASE: u8 = 0;
/// Pseudo-class state: `:hover`.
pub const MEDIA_STATE_HOVER: u8 = 1;
/// Pseudo-class state: `:focus-visible`.
pub const MEDIA_STATE_FOCUS_VISIBLE: u8 = 2;
/// Pseudo-class state: `:active`.
pub const MEDIA_STATE_ACTIVE: u8 = 3;

/// Viewport facts evaluated against a [`MediaRow`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaViewport {
    /// Layout viewport width in CSS pixels.
    pub width: f64,
    /// Primary `hover` capability (`true` for `hover`, `false` for `none`).
    pub hover: bool,
    /// Primary `pointer` accuracy (`MEDIA_POINTER_FINE`, `MEDIA_POINTER_COARSE`, or `MEDIA_POINTER_NONE`).
    pub pointer: u8,
    /// Whether any input device supports `hover`.
    pub any_hover: bool,
    /// Whether any input device has a `fine` pointer.
    pub any_pointer_fine: bool,
    /// Whether any input device has a `coarse` pointer.
    pub any_pointer_coarse: bool,
    /// Whether `prefers-reduced-motion: reduce` is active.
    pub reduced_motion: bool,
}

impl MediaViewport {
    /// Desktop defaults (`pointer: fine`, `hover: hover`, no reduced motion) at `width`.
    pub const fn desktop(width: f64) -> Self {
        Self {
            width,
            hover: true,
            pointer: MEDIA_POINTER_FINE,
            any_hover: true,
            any_pointer_fine: true,
            any_pointer_coarse: false,
            reduced_motion: false,
        }
    }
}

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

impl MediaRow {
    /// Whether this row's flags, bounds, feature bits, and state describe a valid, satisfiable rule.
    pub fn is_valid(&self) -> bool {
        if self.flags & !MEDIA_ALL_FLAGS != 0 {
            return false;
        }
        if self.state > MEDIA_STATE_ACTIVE || !features_valid(self.features) {
            return false;
        }
        let has_min = self.flags & MEDIA_HAS_MIN != 0;
        let has_max = self.flags & MEDIA_HAS_MAX != 0;
        if !has_min && !has_max && self.features == 0 {
            return false;
        }
        if !self.min_px.is_finite() || !self.max_px.is_finite() {
            return false;
        }
        if has_min && self.min_px < 0.0 {
            return false;
        }
        if has_max {
            if self.max_px < 0.0 {
                return false;
            }
            if self.max_px == 0.0 && (self.flags & MEDIA_MAX_INCLUSIVE == 0) {
                return false;
            }
        }
        if has_min && has_max {
            if self.min_px > self.max_px {
                return false;
            }
            if self.min_px == self.max_px
                && ((self.flags & MEDIA_MIN_INCLUSIVE == 0)
                    || (self.flags & MEDIA_MAX_INCLUSIVE == 0))
            {
                return false;
            }
        }
        true
    }

    /// CSS pseudo-class suffix for [`Self::state`] (`""`, `":hover"`, `":focus-visible"`, or `":active"`).
    pub fn state_pseudo(&self) -> &'static str {
        match self.state {
            MEDIA_STATE_HOVER => ":hover",
            MEDIA_STATE_FOCUS_VISIBLE => ":focus-visible",
            MEDIA_STATE_ACTIVE => ":active",
            _ => "",
        }
    }

    /// Whether a viewport of `width` CSS pixels satisfies this rule's width bounds.
    pub fn matches(&self, width: f64) -> bool {
        let min_ok = self.flags & MEDIA_HAS_MIN == 0
            || if self.flags & MEDIA_MIN_INCLUSIVE != 0 {
                width >= self.min_px
            } else {
                width > self.min_px
            };
        let max_ok = self.flags & MEDIA_HAS_MAX == 0
            || if self.flags & MEDIA_MAX_INCLUSIVE != 0 {
                width <= self.max_px
            } else {
                width < self.max_px
            };
        min_ok && max_ok
    }

    /// Whether `vp` satisfies both this rule's width bounds and its capability / reduced-motion clauses.
    pub fn matches_viewport(&self, vp: MediaViewport) -> bool {
        if !self.matches(vp.width) {
            return false;
        }
        if self.features == 0 {
            return true;
        }
        let hover = ((self.features & MEDIA_FEAT_HOVER_MASK) >> MEDIA_FEAT_HOVER_SHIFT) as u8;
        match hover {
            MEDIA_HOVER_HOVER if !vp.hover => return false,
            MEDIA_HOVER_NONE if vp.hover => return false,
            _ => {}
        }
        let pointer = ((self.features & MEDIA_FEAT_POINTER_MASK) >> MEDIA_FEAT_POINTER_SHIFT) as u8;
        if pointer != 0 && vp.pointer != pointer {
            return false;
        }
        if self.features & MEDIA_FEAT_NOT_POINTER_FINE != 0 && vp.pointer == MEDIA_POINTER_FINE {
            return false;
        }
        if self.features & MEDIA_FEAT_NOT_POINTER_COARSE != 0 && vp.pointer == MEDIA_POINTER_COARSE
        {
            return false;
        }
        let any_hover =
            ((self.features & MEDIA_FEAT_ANY_HOVER_MASK) >> MEDIA_FEAT_ANY_HOVER_SHIFT) as u8;
        match any_hover {
            MEDIA_HOVER_HOVER if !vp.any_hover => return false,
            MEDIA_HOVER_NONE if vp.any_hover => return false,
            _ => {}
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_FINE != 0 && !vp.any_pointer_fine {
            return false;
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_COARSE != 0 && !vp.any_pointer_coarse {
            return false;
        }
        if self.features & MEDIA_FEAT_ANY_POINTER_NONE != 0
            && (vp.any_pointer_fine || vp.any_pointer_coarse)
        {
            return false;
        }
        let reduced_motion = ((self.features & MEDIA_FEAT_REDUCED_MOTION_MASK)
            >> MEDIA_FEAT_REDUCED_MOTION_SHIFT) as u8;
        match reduced_motion {
            MEDIA_REDUCED_MOTION_REDUCE if !vp.reduced_motion => return false,
            MEDIA_REDUCED_MOTION_NO_PREFERENCE if vp.reduced_motion => return false,
            _ => {}
        }
        true
    }

    /// Canonical CSS media condition (without leading `@media `).
    pub fn to_css(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let has_min = self.flags & MEDIA_HAS_MIN != 0;
        let min_inc = self.flags & MEDIA_MIN_INCLUSIVE != 0;
        let has_max = self.flags & MEDIA_HAS_MAX != 0;
        let max_inc = self.flags & MEDIA_MAX_INCLUSIVE != 0;
        if has_min && has_max && self.min_px == self.max_px && min_inc && max_inc {
            parts.push(format!("(width:{}px)", fmt_px(self.min_px)));
        } else {
            if has_min {
                if min_inc {
                    parts.push(format!("(min-width:{}px)", fmt_px(self.min_px)));
                } else {
                    parts.push(format!("(width > {}px)", fmt_px(self.min_px)));
                }
            }
            if has_max {
                if max_inc {
                    parts.push(format!("(max-width:{}px)", fmt_px(self.max_px)));
                } else {
                    parts.push(format!("(width < {}px)", fmt_px(self.max_px)));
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
        if self.features & MEDIA_FEAT_NOT_POINTER_FINE != 0 {
            parts.push("not (pointer:fine)".into());
        }
        if self.features & MEDIA_FEAT_NOT_POINTER_COARSE != 0 {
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
        if parts.len() > 1 {
            for part in &mut parts {
                if part.starts_with("not ") {
                    *part = format!("({part})");
                }
            }
        }
        parts.join(" and ")
    }
}

fn fmt_px(px: f64) -> String {
    let v = if px == 0.0 { 0.0 } else { px };
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

impl Plan {
    /// Media rules attached to `node`, in source cascade order.
    pub fn media_for(&self, node: NodesId) -> &[MediaRow] {
        let start = self.media.partition_point(|m| m.node.0 < node.0);
        let len = self.media[start..]
            .iter()
            .take_while(|m| m.node == node)
            .count();
        &self.media[start..start + len]
    }

    /// Whether any base-state width media rule in this plan changes match state between `old_width` and `new_width`.
    pub fn media_matches_differ(&self, old_width: f64, new_width: f64) -> bool {
        self.media
            .iter()
            .any(|m| m.state == MEDIA_STATE_BASE && m.matches(old_width) != m.matches(new_width))
    }

    /// Whether any base-state media rule in this plan changes match state between `old` and `new`.
    pub fn media_matches_differ_viewport(&self, old: MediaViewport, new: MediaViewport) -> bool {
        self.media.iter().any(|m| {
            m.state == MEDIA_STATE_BASE && m.matches_viewport(old) != m.matches_viewport(new)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_does_not_match_a_width_bound() {
        for bounds in [MEDIA_HAS_MIN, MEDIA_HAS_MAX, MEDIA_HAS_MIN | MEDIA_HAS_MAX] {
            for inclusivity in [
                0,
                MEDIA_MIN_INCLUSIVE,
                MEDIA_MAX_INCLUSIVE,
                MEDIA_MIN_INCLUSIVE | MEDIA_MAX_INCLUSIVE,
            ] {
                let mut rule = MediaRow {
                    node: NodesId(0),
                    flags: bounds | inclusivity,
                    min_px: 100.0,
                    max_px: 200.0,
                    features: 0,
                    state: MEDIA_STATE_BASE,
                    bindings: crate::BindingsRange { start: 0, len: 0 },
                };
                assert!(rule.matches(150.0));
                assert!(!rule.matches(f64::NAN), "flags={:#06b}", rule.flags);
                rule.min_px = f64::NAN;
                assert_eq!(rule.matches(150.0), bounds & MEDIA_HAS_MIN == 0);
                rule.min_px = 100.0;
                rule.max_px = f64::NAN;
                assert_eq!(rule.matches(150.0), bounds & MEDIA_HAS_MAX == 0);
            }
        }
    }

    #[test]
    fn capability_and_motion_rows_validate_match_and_format_css() {
        let desktop = MediaViewport::desktop(1024.0);
        let touch_reduced = MediaViewport {
            width: 390.0,
            hover: false,
            pointer: MEDIA_POINTER_COARSE,
            any_hover: false,
            any_pointer_fine: false,
            any_pointer_coarse: true,
            reduced_motion: true,
        };
        let row = MediaRow {
            node: NodesId(0),
            flags: MEDIA_HAS_MIN | MEDIA_MIN_INCLUSIVE,
            min_px: 900.0,
            max_px: 0.0,
            features: (u16::from(MEDIA_HOVER_HOVER) << MEDIA_FEAT_HOVER_SHIFT)
                | (u16::from(MEDIA_POINTER_FINE) << MEDIA_FEAT_POINTER_SHIFT),
            state: MEDIA_STATE_HOVER,
            bindings: crate::BindingsRange { start: 0, len: 0 },
        };
        assert!(row.is_valid());
        assert_eq!(
            row.to_css(),
            "(min-width:900px) and (hover:hover) and (pointer:fine)"
        );
        assert_eq!(row.state_pseudo(), ":hover");
        assert!(row.matches_viewport(desktop));
        assert!(!row.matches_viewport(touch_reduced));

        let neg = MediaRow {
            node: NodesId(0),
            flags: 0,
            min_px: 0.0,
            max_px: 0.0,
            features: MEDIA_FEAT_NOT_POINTER_FINE
                | (u16::from(MEDIA_REDUCED_MOTION_REDUCE) << MEDIA_FEAT_REDUCED_MOTION_SHIFT),
            state: MEDIA_STATE_BASE,
            bindings: crate::BindingsRange { start: 0, len: 0 },
        };
        assert!(neg.is_valid());
        assert_eq!(
            neg.to_css(),
            "(not (pointer:fine)) and (prefers-reduced-motion:reduce)"
        );
        assert!(!neg.matches_viewport(desktop));
        assert!(neg.matches_viewport(touch_reduced));

        let bad_empty = MediaRow {
            node: NodesId(0),
            flags: 0,
            min_px: 0.0,
            max_px: 0.0,
            features: 0,
            state: MEDIA_STATE_BASE,
            bindings: crate::BindingsRange { start: 0, len: 0 },
        };
        assert!(!bad_empty.is_valid());
    }
}
