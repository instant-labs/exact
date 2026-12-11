use crate::generated::BindingsRow;
use std::hash::Hasher;

/// One face of a declared family, as [`PlanBuilder::font_family`] takes it:
/// `@font-face`'s descriptors (LLP 1019 D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face<'a> {
    /// App-relative TTF/OTF source.
    pub source: &'a str,
    /// CSS weights, low and high; one weight is both.
    pub weight: [u16; 2],
    /// Widths in tenths of a percent, low and high; `[1000, 1000]` is normal.
    pub stretch: [u16; 2],
    /// Italic, rather than normal.
    pub italic: bool,
}

/// One lowered `@media` rule attached to a node (`Plan.media`).
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRule {
    /// Width bound flags (`MEDIA_HAS_MIN`, etc.).
    pub flags: u8,
    /// Input-capability and reduced-motion feature bits (`MEDIA_FEAT_*`).
    pub features: u16,
    /// Pseudo-class state (`MEDIA_STATE_BASE`, `MEDIA_STATE_HOVER`, etc.).
    pub state: u8,
    /// Lower width bound in CSS pixels (0 when unset).
    pub min_px: f64,
    /// Upper width bound in CSS pixels (0 when unset).
    pub max_px: f64,
    /// Literal style bindings applied when this rule matches.
    pub bindings: Vec<BindingsRow>,
}

/// Input row accepted by [`PlanBuilder::set_media`].
pub trait IntoMediaRule {
    /// Width bound flags (`MEDIA_*`).
    fn flags(&self) -> u8;
    /// Feature bits (`MEDIA_FEAT_*`).
    fn features(&self) -> u16;
    /// Pseudo-class state (`MEDIA_STATE_*`).
    fn state(&self) -> u8;
    /// Lower width bound in CSS pixels.
    fn min_px(&self) -> f64;
    /// Upper width bound in CSS pixels.
    fn max_px(&self) -> f64;
    /// Lowered style bindings.
    fn bindings(&self) -> &[BindingsRow];
}

impl IntoMediaRule for MediaRule {
    fn flags(&self) -> u8 {
        self.flags
    }
    fn features(&self) -> u16 {
        self.features
    }
    fn state(&self) -> u8 {
        self.state
    }
    fn min_px(&self) -> f64 {
        self.min_px
    }
    fn max_px(&self) -> f64 {
        self.max_px
    }
    fn bindings(&self) -> &[BindingsRow] {
        &self.bindings
    }
}

impl IntoMediaRule for (u8, f64, f64, Vec<BindingsRow>) {
    fn flags(&self) -> u8 {
        self.0
    }
    fn features(&self) -> u16 {
        0
    }
    fn state(&self) -> u8 {
        crate::media::MEDIA_STATE_BASE
    }
    fn min_px(&self) -> f64 {
        self.1
    }
    fn max_px(&self) -> f64 {
        self.2
    }
    fn bindings(&self) -> &[BindingsRow] {
        &self.3
    }
}

/// A multiply-rotate hash for the pools' dedup tables: code bodies this
/// builder assembled and the plan's own strings, so no key is adversarial
/// and SipHash's cost buys nothing.
#[derive(Default)]
pub(crate) struct BodyHasher(u64);

impl Hasher for BodyHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        let mut tail = [0u8; 8];
        tail[..rest.len()].copy_from_slice(rest);
        self.mix(u64::from_le_bytes(tail) ^ (bytes.len() as u64) << 56);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl BodyHasher {
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
