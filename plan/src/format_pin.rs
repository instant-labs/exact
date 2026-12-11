//! The plan format's pin: [`FORMAT_DIGEST`] as a literal, under the list of the
//! format's breaks.
//!
//! It is a unit test because the blocking gate (`scripts/gate.mjs`) runs this
//! crate's unit tests and no integration test. A change to `tables/format.json`
//! then fails the gate until its author pins the new digest here. The break's
//! entry in the list is asked for and not checked.

use crate::FORMAT_DIGEST;

/// Version 6 adds the header's `surface` (LLP 1101.003 D9), which every host
/// checks before it boots a plan; declared sources add the `fetches` and
/// `fetch_parts` tables (LLP 1162.001); the format slot, each strings table's
/// format data and the format locale a localized roster entry takes last come
/// with formatting by locale (LLP 1054.000.003 D6). `formatDate` also admits
/// day keys alongside epoch milliseconds. Every plan-reading host
/// needs a new binary, including Apple, web, Linux, Windows, Android and
/// terminal (LLP 1030 D3a). Executable instance expressions add `owner` and
/// `unsettled` to derives; those hosts must also rebuild for the new rows.
/// `formatDay` takes `"section"` (LLP 1168.000 D5), which a runner before it
/// does not print: every host rebuilds for it. `formatTime` takes
/// `"2-digit"`, `formatDate` `"month-day"` and `formatNumber` a `decimal`
/// digit count (expo/exact#491), and a table's format data gains their
/// fields: every host rebuilds for them. A child's requests add `owner` and
/// `late` to resources (LLP 1035.005.004 D1, D2), and its mutations add
/// `owner` and `then_args` to mutations (D6): every host rebuilds for them.
/// Child tasks add `owner` and captured `args` to timers (D6); every
/// plan-reading host needs a new binary for those rows.
/// Component member names share their qualifier in the string pool. Elements and
/// keyed loops carry local source steps. Every plan-reading host must rebuild
/// for these records (LLP 1029.000.002 D1).
/// A surface argument carries its declared type (`surface_args.ty`, LLP
/// 1056 D1), by which a TypeScript `draw` receives records by field name:
/// every plan-reading host rebuilds for it.
/// `EventKind::Swipe`, the platform's discrete swipe (LLP 1057.001 §8.2):
/// every plan-reading host rebuilds for it.
/// The `formatShortcut` roster entry also gates `Mod` on every reader (LLP 1021 §5.3).
/// `surface_args.color` names a Forma colour token on a GPU canvas (LLP 1009 D2a):
/// every plan-reading host rebuilds for it.
/// `EventKind::Pinch` and `EventKind::Pinchrelease` report a simultaneous touch
/// pinch alongside scrolling (LLP 1057.001 §4.1): every plan-reading host rebuilds for them.
/// `EventKind::Dragstart` and `EventKind::Dragend` are a drag's start and end at its
/// source (LLP 1094.000 D16): every plan-reading host rebuilds for them.
/// `Stdlib::ShareId` reads an acknowledged inbox share's identifier (LLP 1133.024 D3):
/// every plan-reading host rebuilds for it.
/// The `escapeHtml` and `cssValue` roster entries write data into a drag's
/// `html=` (LLP 1094.000 D19): every plan-reading host rebuilds for them.
/// `formatTime` takes `"iso"` (expo/exact#2289), printing locale-free 24-hour
/// ASCII `HH:MM:SS`: every plan-reading host rebuilds for it.
/// Route external-entry policy (`ExternalPolicy`, `routes.external`,
/// `routes.external_fallback`, header `routes_external` and
/// `routes_external_fallback`; LLP 1038 D2/D8, expo/exact#2250): every
/// plan-reading host rebuilds for it.
/// Width media rules (`media` table; LLP 1048.003 D3, expo/exact#2256):
/// every plan-reading host rebuilds for it.
/// The `-apple-system` stack member kind (`StackMemberKind`, last;
/// expo/exact#2626): every plan-reading host rebuilds for it.
/// `EventKind::Keyboardgeometrychange`, a change in the keyboard's resting overlap
/// (LLP 1039 D11, expo/exact#3279): every plan-reading host rebuilds for it.
/// Manifest document language (header `lang`; LLP 1069.000 D2, LLP 1115.000
/// D4.6, expo/exact#2794): every plan-reading host rebuilds for it.
/// The `fns` table (rows emitted on first call in callee-first lowering order)
/// and `CallFn` opcode (LLP 1005 §1, expo/exact#1110): every plan-reading host
/// rebuilds for them.
/// The `cbrt` and `atan2` roster entries (`Math.cbrt`, `Math.atan2`; LLP
/// 1017.003 §Refused, expo/exact#2786): every plan-reading host rebuilds for them.
/// Computed currency codes and fraction digit counts for `formatNumber` and
/// `toFixed` (LLP 1054.000.003 D7/D9, expo/exact#2786): values outside the 24
/// codes or whole numbers 0..=100 print `""` instead of trapping; every
/// plan-reading host rebuilds for it.
/// `mutations.then_reply` (LLP 1016.001 D2, expo/exact#3336) marks a handler
/// that receives the admitted reply. Every plan-reading host rebuilds for it.
/// `EventKind::Compositionstart` and `EventKind::Compositionend` bracket an
/// input method's composition session on a plain text field (LLP 1005,
/// expo/exact#2787): every plan-reading host rebuilds for them.
/// Computed `after` delays (`timers.computed_delay`, `timers.delay`; LLP
/// 1092 D8/D9, expo/exact#3336) evaluate a gated or keyed one-shot task's
/// delay on arming commits: every plan-reading host rebuilds for them.
/// The `foldAccents` roster entry (LLP 1017.003 §Refused, expo/exact#2786):
/// fixed NFD minus General_Category Mn accent fold with Hangul syllables kept;
/// every plan-reading host rebuilds for it.
/// `DragEvent.files` and `ClipboardEvent.files` deliver `Picked[]` instead of
/// `string[]` (LLP 1094.001 D1, LLP 1069.010, expo/exact#2790): every
/// plan-reading host rebuilds for them.
/// An `image`'s `load` hands its action an `ImageLoadEvent` (`handlers`; LLP
/// 1011 §2, expo/exact#2790), with which a runner before it calls the action
/// one argument short: every plan-reading host rebuilds for it.
/// `FocusEvent` gains a third field, `within` (LLP 1005, expo/exact#2782),
/// which a runner before it does not supply: every plan-reading host
/// rebuilds for it.
/// `formatDate` takes `"weekday"`, `"weekday-short"`, `"weekday-narrow"`,
/// `"month"` and `"month-short"` (LLP 1054.000.003 D2/D6.1, expo/exact#2786),
/// and a table's format data gains four fields: every plan-reading host
/// rebuilds for them.
/// The `sqrt` and `exp` roster entries (`Math.sqrt`, `Math.exp`; LLP 1017.003
/// §Refused, expo/exact#2786): every plan-reading host rebuilds for them.
/// `EventKind::Visiblerangechange` reports the half-open `[start, end)` row
/// range intersecting a virtualized list's viewport (LLP 1010,
/// expo/exact#3127): every plan-reading host rebuilds for it.
/// Cached per-instance child derives (`derives.cached`; LLP 1017.000,
/// expo/exact#2783) evaluate lazily once per instance and cache until an input
/// changes, with their own evaluation budget: every plan-reading host rebuilds
/// for it.
/// Input-capability, reduced-motion, and pseudo-state `@media` rules
/// (`media.features`, `media.state`): every plan-reading host rebuilds for them.
/// Resource priority role (`resources.role`: `0 = primary`, `1 = secondary`):
/// every plan-reading host rebuilds for it.
/// The digest covers all of `tables/format.json`, including comments.
#[test]
fn the_format_digest_is_pinned() {
    const PINNED: u64 = 0x7d8c_0ed6_6b6b_9fb2;
    assert_eq!(
        FORMAT_DIGEST, PINNED,
        "the plan format digest moved from {PINNED:#018x} to {FORMAT_DIGEST:#018x}: \
         if intended, name the break and the hosts that move, then pin the new digest"
    );
}
