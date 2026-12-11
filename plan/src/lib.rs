//! The plan format.
//!
//! @ref LLP 1004 D2 (one table authority) / D3 (the refusal tuple)
//! @ref LLP 0485 (the flat plan; research)
//!
//! A plan is the compiled form of a Contract program: relational tables
//! (slots, derives, resources, actions, timers, nodes, bindings, handlers,
//! regions) plus three pools (strings, bytecode, data). Nothing walks it; the
//! runner indexes into it. Everything about its shape is declared once in
//! `tables/format.json` and generated here by `build.rs`:
//!
//! - the row structs and the [`Plan`] container ([`generated`]);
//! - the canonical encoder and the validating decoder — **loading is a
//!   validation pass, never trusted indexing** (0485 §3.4): every index, range,
//!   and code reference is checked before a decoded plan is returned;
//! - the expression VM's [`Opcode`] set and the [`Stdlib`] roster;
//! - [`FORMAT_DIGEST`], which every encoded plan carries and every reader
//!   compares.
//!
//! This crate depends on nothing and declares no kernel vocabulary: plan rows
//! carry the kernel's ordinals as numbers, and `exact-kernel` gives them
//! meaning in the compiler and the runner.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod drag_accept;
mod drag_html;
mod drag_name;
mod font_generic;
pub use font_generic::css_family_name;
mod http_url;
mod mutation;
pub use drag_html::{
    canonical_html, css_number, css_value, escape_html, read_piece,
    resolve_roles as resolve_html_roles, Around, Canonical, Hole as HtmlHole, Part as HtmlPart,
    Roles as HtmlRoles,
};
pub use drag_name::{decode_drag_entries, drag_name_refusal, offered_drag_name, DRAG_NAMES_MARK};
pub use http_url::{has_http_scheme, http_url_refusal};
pub mod asm;
pub mod builder;
pub mod bytes;
mod entry;
mod error;
mod fns;
pub mod media;
pub mod pool;
pub use error::{CodeError, PlanError};
pub use fns::{MAX_FN_DEPTH, MAX_FN_ENTRIES};

/// Default `ResourcesRow.role`: primary / above-the-fold content.
pub const RESOURCE_ROLE_PRIMARY: u8 = 0;
/// `ResourcesRow.role` for supplementary / non-LCP content (`role=secondary`).
pub const RESOURCE_ROLE_SECONDARY: u8 = 1;
pub use media::{
    MediaViewport, MEDIA_FEAT_ALL_MASK, MEDIA_FEAT_ANY_HOVER_MASK, MEDIA_FEAT_ANY_HOVER_SHIFT,
    MEDIA_FEAT_ANY_POINTER_COARSE, MEDIA_FEAT_ANY_POINTER_FINE, MEDIA_FEAT_ANY_POINTER_NONE,
    MEDIA_FEAT_HOVER_MASK, MEDIA_FEAT_HOVER_SHIFT, MEDIA_FEAT_NOT_POINTER_COARSE,
    MEDIA_FEAT_NOT_POINTER_FINE, MEDIA_FEAT_POINTER_MASK, MEDIA_FEAT_POINTER_SHIFT,
    MEDIA_FEAT_REDUCED_MOTION_MASK, MEDIA_FEAT_REDUCED_MOTION_SHIFT, MEDIA_HAS_MAX, MEDIA_HAS_MIN,
    MEDIA_HOVER_HOVER, MEDIA_HOVER_NONE, MEDIA_MAX_INCLUSIVE, MEDIA_MIN_INCLUSIVE,
    MEDIA_POINTER_COARSE, MEDIA_POINTER_FINE, MEDIA_POINTER_NONE,
    MEDIA_REDUCED_MOTION_NO_PREFERENCE, MEDIA_REDUCED_MOTION_REDUCE, MEDIA_STATE_ACTIVE,
    MEDIA_STATE_BASE, MEDIA_STATE_FOCUS_VISIBLE, MEDIA_STATE_HOVER,
};
mod sources;
pub use sources::{data_module_source, is_geometry_source};
mod unsettled;
pub use entry::entry_identifier;
/// ActivityKit's ordered placement identities (LLP 1126.001 WP8).
pub const ACTIVITY_PLACEMENTS: [&str; 8] = [
    "lockScreen",
    "compactLeading",
    "compactTrailing",
    "minimal",
    "expanded.leading",
    "expanded.trailing",
    "expanded.center",
    "expanded.bottom",
];
/// `haptic(kind)`'s kinds, a sequence step's too (LLP 1077 D14): the
/// presses `-exact-press-haptic` takes (`PressHaptic` in the kernel's schema),
/// `impact` (`impact-medium`'s), and the outcomes, which an action plays and a
/// press does not, since at touch-down nothing has succeeded yet.
pub const HAPTIC_KINDS: [&str; 10] = [
    "selection",
    "impact",
    "impact-light",
    "impact-medium",
    "impact-heavy",
    "impact-soft",
    "impact-rigid",
    "success",
    "warning",
    "error",
];

pub mod shared;
pub mod shortcut;
pub mod strings;
pub mod surface_arguments;
pub mod value;

/// Generated from `tables/format.json`.
#[allow(missing_docs, clippy::all)]
pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/format.rs"));
}

pub use generated::*;

#[cfg(test)]
mod format_pin;

/// The stack id a host binds to its own font (the control font on Apple).
/// No plan or runtime font stack has this id.
pub const HOST_FONT_STACK: u16 = u16::MAX;

impl ParamsRow {
    /// An action call appends `@c` and a serial to the caller's parameter to keep
    /// it distinct from the callee's bindings (LLP 1089 D8). Tool schemas and
    /// diagnostics use the name in the declaration.
    pub fn declared_name<'a>(&self, plan: &'a Plan) -> &'a str {
        let key = plan.str(self.name);
        match key.split_once("@c") {
            Some((name, serial)) if !name.is_empty() && serial.parse::<u32>().is_ok() => name,
            _ => key,
        }
    }
}

impl SlotsRow {
    /// The state name to show in a diagnostic. Component uses add a namespace after the name.
    pub fn declared_name<'a>(&self, plan: &'a Plan) -> &'a str {
        let key = plan.str(self.name);
        match key.split_once('#') {
            Some((name, _)) if !name.is_empty() => name,
            _ => key,
        }
    }

    /// Whether a host restores this slot at boot.
    pub fn is_persisted(&self) -> bool {
        self.persist != PersistScope::None
    }
}
pub use shared::{HeapStr, InlineStr, Items, Str};
pub use value::Value;

/// Interned string index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StrId(pub u32);

/// An `icons` row's `path` (LLP 1121 stage 14 C2, round 2): an interned
/// string on the wire, as any `str` field (format.json and its digest are
/// unchanged), but no [`StrId`], so `plan.str()` and the string pool don't
/// take it. An even-odd icon's path starts `evenodd:`, which only
/// `exact_kernel::Icon` strips; its one method (below) is the one way
/// out, called by `exact_runner::icon_of` alone (a guard test holds that).
///
/// Every way a row's path could be read as a string fails to compile (C2
/// round 2's bypasses). A sibling field reads as written:
///
/// ```
/// fn read(plan: &exact_plan::Plan) {
///     let rows = &plan.icons;
///     for glyph in rows {
///         let _ = plan.str(glyph.sf);
///     }
/// }
/// ```
///
/// Through a binding the table hands out:
///
/// ```compile_fail
/// fn read(plan: &exact_plan::Plan) {
///     let rows = &plan.icons;
///     for glyph in rows {
///         let _ = plan.str(glyph.path);
///     }
/// }
/// ```
///
/// Parenthesised:
///
/// ```compile_fail
/// fn read(plan: &exact_plan::Plan, row: &exact_plan::IconsRow) {
///     let _ = plan.str((row).path);
/// }
/// ```
///
/// Destructured, its id taken out:
///
/// ```compile_fail
/// fn read(plan: &exact_plan::Plan, row: &exact_plan::IconsRow) {
///     let exact_plan::IconsRow { path, .. } = row.clone();
///     let _ = plan.strings.get(path.0 as usize);
/// }
/// ```
///
/// Nor by printing it:
///
/// ```
/// let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
/// b.icon("icon.a", "", "0 0 24 24", "M0 0h1Z", "icons/a.svg");
/// let plan = b.finish().unwrap();
/// assert_eq!(format!("{:?}", plan.icons[0].path), "IconPathId(..)");
/// ```
///
/// Nor hashed or ordered (no `Hash`, `Ord`: they would hand its index to a
/// hasher or a comparison; C2, the last gaps):
///
/// ```compile_fail
/// use std::hash::{Hash, Hasher};
/// fn index(row: &exact_plan::IconsRow) -> u64 {
///     let mut h = std::collections::hash_map::DefaultHasher::new();
///     row.path.hash(&mut h);
///     h.finish()
/// }
/// ```
///
/// ```compile_fail
/// fn order(a: &exact_plan::IconsRow, b: &exact_plan::IconsRow) -> bool {
///     a.path < b.path
/// }
/// ```
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IconPathId(pub(crate) u32);

/// Its index stays inside: a debug print shows none (C2 round 3).
impl std::fmt::Debug for IconPathId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IconPathId(..)")
    }
}

impl IconPathId {
    /// The path's string id, for `exact_runner::icon_of` to hand
    /// `exact_kernel::Icon::of_row`, the one reader of the marker. Call it
    /// nowhere else.
    pub fn raw_for_icon(self) -> StrId {
        StrId(self.0)
    }
}

/// A bytecode range in the code pool.
/// Ordered by offset, then length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Code {
    offset: u32,
    len: u32,
}

impl Code {
    /// The encoded length in bytes.
    pub const fn wire_len(self) -> usize {
        self.len as usize
    }
}

/// A byte range in the data pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Bytes {
    /// Byte offset.
    pub offset: u32,
    /// Byte length.
    pub len: u32,
}

/// How deeply sites may nest: nodes inside nodes and region arms.
/// Fits within the 8 MiB owner-thread stack (`exact_runner::OWNER_STACK_BYTES`)
/// across native hosts and the 2 MiB compiler test stack.
pub const MAX_SITE_DEPTH: usize = 256;

/// Prefixes of event records that installed binaries can dispatch (LLP 1005 §3, LLP 1021).
pub const EVENT_RECORD_PREFIXES: [(&str, usize); 2] = [("MouseEvent", 6), ("PointerEvent", 13)];

// Older readers already refuse this version word before decoding the tables.
const EVENT_RECORD_FIELDS_FLAG: u32 = 1 << 31;
const _: () = assert!(FORMAT_VERSION < EVENT_RECORD_FIELDS_FLAG);

impl Plan {
    fn wire_version(&self) -> u32 {
        if self.needs_extended_event_records() {
            FORMAT_VERSION | EVENT_RECORD_FIELDS_FLAG
        } else {
            FORMAT_VERSION
        }
    }

    /// Whether an event record in the plan needs a binary that knows its appended fields.
    pub fn needs_extended_event_records(&self) -> bool {
        self.types.iter().any(|ty| {
            EVENT_RECORD_PREFIXES
                .iter()
                .any(|&(name, len)| ty.fields.len as usize > len && self.str(ty.name) == name)
        })
    }

    /// The length of a handler's event record when it takes the installed binary's prefix.
    pub fn event_record_prefix(&self, handler: &HandlersRow) -> Option<usize> {
        let (name, len) = match handler.event {
            EventKind::Press => EVENT_RECORD_PREFIXES[0],
            EventKind::Pointerdown
            | EventKind::Pointermove
            | EventKind::Pointerup
            | EventKind::Pointercancel
            | EventKind::Contextmenu => EVENT_RECORD_PREFIXES[1],
            _ => return None,
        };
        let param = self
            .action(handler.action)
            .params
            .iter()
            .nth(handler.args.len as usize)?;
        let ty = self.type_(self.param(param).ty);
        (ty.fields.len as usize == len && self.str(ty.name) == name).then_some(len)
    }

    /// This plan's bytes through the decoder of its own surface's hosts
    /// (LLP 1101.003 D9): how a tool that reads a plan of either surface, a
    /// type generator, checks one a caller built.
    pub fn redecode(&self) -> Result<Plan, PlanError> {
        let bytes = self.encode();
        match self.surface.as_str() {
            "terminal" => Plan::decode_terminal(&bytes),
            _ => Plan::decode(&bytes),
        }
    }

    fn validate_place_steps(&self) -> Result<(), PlanError> {
        let bad = |table, index: usize, field| PlanError::BadReference {
            table,
            row: index as u32,
            field,
        };
        for (i, step) in self.place_steps.iter().enumerate() {
            if let Some(outer) = step.outer {
                if outer.0 as usize >= i
                    || !matches!(
                        self.place_steps[outer.0 as usize].kind,
                        PlaceKind::Component | PlaceKind::Children
                    )
                {
                    return Err(bad("place_steps", i, "outer"));
                }
            }
            if step.shared_id && step.kind != PlaceKind::Element {
                return Err(bad("place_steps", i, "shared_id"));
            }
            let named = step.kind != PlaceKind::Children;
            if named == self.str(step.name).is_empty() {
                return Err(bad("place_steps", i, "name"));
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if node
                .place
                .is_some_and(|id| self.place_steps[id.0 as usize].kind != PlaceKind::Element)
            {
                return Err(bad("nodes", i, "place"));
            }
        }
        for (i, region) in self.regions.iter().enumerate() {
            if region.place.is_some_and(|id| {
                region.kind != RegionKind::Each
                    || self.place_steps[id.0 as usize].kind != PlaceKind::Each
            }) {
                return Err(bad("regions", i, "place"));
            }
        }
        Ok(())
    }

    /// Check `self.strings` against [`crate::bytes::MAX_COUNT`], classifying an
    /// over-limit entry by what names it in the plan (cold error path only).
    pub(crate) fn validate_strings(&self) -> Result<(), PlanError> {
        let Some((id, count)) = self.strings.first_over_limit()? else {
            return Ok(());
        };
        debug_assert!(id < crate::bytes::MAX_COUNT);
        let sid = StrId(id as u32);
        let text = &self.strings[id];
        let table = self.over_limit_string_table(sid, text);
        Err(PlanError::BadCount { table, count })
    }

    fn over_limit_string_table(&self, id: StrId, text: &str) -> &'static str {
        let is_resource = self.resources.iter().any(|r| r.name == id);
        let is_member = is_resource
            || self.slots.iter().any(|r| r.name == id)
            || self.derives.iter().any(|r| r.name == id)
            || self.actions.iter().any(|r| r.name == id)
            || self.mutations.iter().any(|r| r.name == id)
            || self.timers.iter().any(|r| r.name == id);
        if is_member {
            let generated = crate::pool::is_qualified(text)
                || text.starts_with("@argument:")
                || text.ends_with("#else")
                || (is_resource && text.contains('@'));
            return if generated {
                "member_name"
            } else {
                "declaration_name"
            };
        }
        let is_declaration = self.types.iter().any(|r| r.name == id)
            || self.fields.iter().any(|r| r.name == id)
            || self.params.iter().any(|r| r.name == id)
            || self.sources.iter().any(|r| r.name == id)
            || self.routes.iter().any(|r| r.name == id)
            || self.sequences.iter().any(|r| r.name == id)
            || self.place_steps.iter().any(|r| r.name == id)
            || self.surfaces.iter().any(|r| r.name == id)
            || self.surface_args.iter().any(|r| r.name == id)
            || self.tools.iter().any(|r| r.name == id)
            || self.families.iter().any(|r| r.name == id)
            || self.keyframes.iter().any(|r| r.name == id)
            || self.profiles.iter().any(|r| r.name == id)
            || self.axes.iter().any(|r| r.name == id)
            || self.icons.iter().any(|r| r.name == id)
            || self.hatches.iter().any(|r| r.word == id)
            || self.theme.iter().any(|r| r.name == id)
            || self.locales.iter().any(|r| r.name == id);
        if is_declaration {
            "declaration_name"
        } else {
            "string"
        }
    }

    /// The rules the row codecs cannot express: region topology and timer
    /// progress. Called by the generated `validate`, so every loaded or built
    /// plan has passed it.
    pub fn validate_semantics(&self) -> Result<(), PlanError> {
        self.validate_fns()?;
        self.validate_unsettled()?;
        self.validate_place_steps()?;
        let activity = !self.activity_slots.is_empty();
        if self.snapshot_entry.is_empty() {
            if self.snapshot_refresh.is_some() || activity {
                return Err(PlanError::WrongEntry);
            }
        } else if self.snapshot_refresh.is_some() == activity {
            return Err(PlanError::WrongEntry);
        }
        if activity {
            if self.activity_slots.len() != ACTIVITY_PLACEMENTS.len() {
                return Err(PlanError::WrongEntry);
            }
            let roots: Vec<_> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.parent == Some(NodesId(0)) && n.arm.is_none())
                .map(|(i, _)| i as u32)
                .collect();
            for (i, slot) in self.activity_slots.iter().enumerate() {
                if self.str(slot.name) != ACTIVITY_PLACEMENTS[i]
                    || roots.get(i) != Some(&slot.root.0)
                {
                    return Err(PlanError::WrongEntry);
                }
            }
            if roots.len() != ACTIVITY_PLACEMENTS.len()
                || !self.slots.iter().any(|s| {
                    self.str(s.name) == "snapshot_state"
                        && s.owner.is_none()
                        && self.type_(s.ty).kind == TypeKind::Record
                })
            {
                return Err(PlanError::WrongEntry);
            }
        }
        // @ref LLP 1038 D2 — declaration order and the one root router slot.
        let mut notfound = false;
        for (i, route) in self.routes.iter().enumerate() {
            let bad = |field| PlanError::BadReference {
                table: "routes",
                row: i as u32,
                field,
            };
            if route.parent.is_some_and(|parent| parent.0 as usize >= i) {
                return Err(bad("parent"));
            }
            if route.notfound && notfound {
                return Err(bad("notfound"));
            }
            notfound |= route.notfound;
            // @ref LLP 1048.000 D2 — a pages source's arguments are a list.
            let listed = matches!(
                Value::from_bytes(self.bytes(route.pages_args)),
                Ok(Value::List(_))
            );
            if self.str(route.pages).is_empty() != (route.pages_args.len == 0)
                || (route.pages_args.len > 0 && !listed)
            {
                return Err(bad("pages_args"));
            }
            // EXACT: a route's listed links are strings.
            let links = Value::from_bytes(self.bytes(route.links));
            if route.links.len > 0
                && !matches!(&links, Ok(Value::List(values)) if values.iter().all(|v| v.as_str().is_some()))
            {
                return Err(bad("links"));
            }
        }
        if let Some(id) = self.router {
            let slot = self.slot(id);
            if self.type_(slot.ty).kind != TypeKind::Record || slot.owner.is_some() || slot.late {
                return Err(PlanError::BadReference {
                    table: "header",
                    row: 0,
                    field: "router",
                });
            }
        }
        // A late slot is a root slot: an owned one is its instance's. A
        // persisted one is an authored root slot of a small setting (LLP
        // 1116 D5).
        for (i, slot) in self.slots.iter().enumerate() {
            let here = Some(SlotsId(i as u32));
            if slot.late && (slot.owner.is_some() || self.locale == here) {
                return Err(PlanError::BadReference {
                    table: "slots",
                    row: i as u32,
                    field: "late",
                });
            }
            if slot.is_persisted()
                && (slot.owner.is_some()
                    || slot.late
                    || self.locale == here
                    || self.router == here
                    || !self.persistable(slot.ty))
            {
                return Err(PlanError::BadReference {
                    table: "slots",
                    row: i as u32,
                    field: "persist",
                });
            }
        }
        // @ref LLP 1048.003 D6 — a placeholder row is another row of the
        // same type with no placeholder of its own.
        for (i, resource) in self.resources.iter().enumerate() {
            let Some(p) = resource.placeholder else {
                continue;
            };
            let row = &self.resources[p.0 as usize];
            if p.0 as usize == i || row.ty != resource.ty || row.placeholder.is_some() {
                return Err(PlanError::BadReference {
                    table: "resources",
                    row: i as u32,
                    field: "placeholder",
                });
            }
        }
        // @ref LLP 1038 D5 — compiled data and its argument list form one cache entry.
        for (i, resource) in self.resources.iter().enumerate() {
            // @ref LLP 1027.005 D6 — the identity is the remaining prefix.
            if u32::from(resource.context) > resource.args.len {
                return Err(PlanError::BadReference {
                    table: "resources",
                    row: i as u32,
                    field: "context",
                });
            }
            let valid = if resource.initial.len == 0 {
                resource.initial_args.len == 0
            } else {
                matches!(Value::from_bytes(self.bytes(resource.initial_args)), Ok(Value::List(args)) if args.len() == resource.args.len as usize)
            };
            if !valid {
                return Err(PlanError::BadReference {
                    table: "resources",
                    row: i as u32,
                    field: "initial_args",
                });
            }
            // @ref LLP 1017.000 P4c — over a list: its list and key, a list
            // type, and nothing compiled, placed or kept for it.
            let list = self.types.get(resource.ty.0 as usize);
            if resource.each.len != 0
                && (resource.each.len != 2
                    || !list.is_some_and(|t| t.kind == TypeKind::List && t.elem.is_some())
                    || resource.initial.len != 0
                    || resource.placeholder.is_some()
                    || resource.context != 0)
            {
                return Err(PlanError::BadReference {
                    table: "resources",
                    row: i as u32,
                    field: "each",
                });
            }
        }
        for (i, surface) in self.surfaces.iter().enumerate() {
            let expected = if surface.args.len != 0
                && self
                    .str(self.surface_arg(surface.args.iter().next().unwrap()).name)
                    .is_empty()
            {
                SurfaceArgsMode::Positional
            } else {
                SurfaceArgsMode::Named
            };
            if surface.mode != expected {
                return Err(PlanError::BadReference {
                    table: "surfaces",
                    row: i as u32,
                    field: "mode",
                });
            }
            // A surface's argument names are few: a scan, not a tree's code.
            let mut names: Vec<&str> = Vec::new();
            let mut positional = false;
            for id in surface.args.iter() {
                let arg = self.surface_arg(id);
                if arg
                    .color
                    .is_some_and(|t| self.theme.get(t.0 as usize).is_none_or(|row| row.kind != 0))
                {
                    return Err(PlanError::BadReference {
                        table: "surface_args",
                        row: id.0,
                        field: "color",
                    });
                }
                let name = self.str(arg.name);
                positional |= name.is_empty();
                let repeated = !name.is_empty() && names.contains(&name);
                if !name.is_empty() && !repeated {
                    names.push(name);
                }
                if repeated || (positional && !names.is_empty()) {
                    return Err(PlanError::BadReference {
                        table: "surfaces",
                        row: i as u32,
                        field: "args",
                    });
                }
            }
        }
        for (i, r) in self.regions.iter().enumerate() {
            let want = match r.kind {
                RegionKind::When | RegionKind::Match => 2,
                RegionKind::Each => 1,
            };
            if r.arms.len != want {
                return Err(PlanError::RegionArms {
                    region: i as u32,
                    kind: r.kind,
                    arms: r.arms.len,
                });
            }
            for a in r.arms.iter() {
                if self.arm(a).region.0 as usize != i {
                    return Err(PlanError::ArmOwner { arm: a.0 });
                }
            }
        }
        for (i, t) in self.timers.iter().enumerate() {
            if t.computed_delay
                && (!t.once || t.frame || t.change || (!t.gated && !t.keyed) || t.interval_ms != 0)
            {
                return Err(PlanError::TimerDelay { timer: i as u32 });
            }
            if t.change
                && (!t.keyed
                    || !t.once
                    || t.frame
                    || t.interval_ms != 0
                    || t.wait != 0
                    || t.max_ms != 0
                    || t.tolerance_ms != 0)
            {
                return Err(PlanError::TimerWait { timer: i as u32 });
            }
            if (t.tolerance_ms != 0 && (t.wait != 0 || t.frame))
                || t.wait > 5
                || (t.wait != 0 && t.frame)
                || (t.max_ms != 0 && (t.wait < 3 || t.wait == 5))
            {
                return Err(PlanError::TimerWait { timer: i as u32 });
            }
            if t.frame && (t.interval_ms != 0 || t.once) {
                return Err(PlanError::FrameTimer { timer: i as u32 });
            }
            if !t.frame && !t.change && !t.computed_delay && t.interval_ms == 0 {
                return Err(PlanError::ZeroInterval { timer: i as u32 });
            }
        }
        self.validate_mutations()?;
        for (i, face) in self.faces.iter().enumerate() {
            if !is_portable_asset_path(self.str(face.source)) {
                return Err(PlanError::FaceSource { face: i as u32 });
            }
            if !(1..=1000).contains(&face.weight)
                || !(face.weight..=1000).contains(&face.weight_max)
            {
                return Err(PlanError::FaceWeight {
                    face: i as u32,
                    weight: face.weight,
                });
            }
            if face.stretch_min == 0 || face.stretch_max < face.stretch_min {
                return Err(PlanError::FaceStretch { face: i as u32 });
            }
        }
        for (i, family) in self.families.iter().enumerate() {
            // A family's faces are few: a scan, not a hash table's code.
            let mut coordinates = Vec::new();
            for face_id in family.faces.iter() {
                let face = self.face(face_id);
                let coordinate = (
                    face.weight,
                    face.weight_max,
                    face.stretch_min,
                    face.stretch_max,
                    face.italic,
                );
                if coordinates.contains(&coordinate) {
                    return Err(PlanError::DuplicateFace {
                        family: i as u32,
                        face: face_id.0,
                        weight: face.weight,
                        italic: face.italic,
                    });
                }
                coordinates.push(coordinate);
            }
        }
        if self.stacks.len() > usize::from(HOST_FONT_STACK) {
            return Err(PlanError::TooManyStacks(self.stacks.len()));
        }
        for (i, stack) in self.stacks.iter().enumerate() {
            if !(1..=64).contains(&stack.members.len) {
                return Err(PlanError::StackMembers {
                    stack: i as u32,
                    members: stack.members.len,
                });
            }
        }
        for (i, member) in self.stack_members.iter().enumerate() {
            // A family member names its family; every other kind is a generic.
            if (member.kind == StackMemberKind::Family) != member.family.is_some() {
                return Err(PlanError::StackMember { member: i as u32 });
            }
        }
        let builtins = [
            StackMemberKind::SystemUi,
            StackMemberKind::UiSansSerif,
            StackMemberKind::SansSerif,
            StackMemberKind::UiSerif,
            StackMemberKind::Serif,
            StackMemberKind::UiMonospace,
            StackMemberKind::Monospace,
            StackMemberKind::UiRounded,
        ];
        if self.stacks.len() < builtins.len()
            || builtins.iter().enumerate().any(|(i, kind)| {
                let stack = &self.stacks[i];
                let member = &self.stack_members[stack.members.start as usize];
                member.kind != *kind || member.family.is_some()
            })
        {
            return Err(PlanError::GenericStacks);
        }
        // @ref LLP 1121 D8 — looks by node, then state, one a state a node
        // (hosts binary-search by node).
        if let Some(i) = self
            .looks
            .windows(2)
            .position(|pair| (pair[0].node.0, pair[0].state) >= (pair[1].node.0, pair[1].state))
        {
            return Err(PlanError::BadReference {
                table: "looks",
                row: i as u32 + 1,
                field: "node",
            });
        }
        // A look is `:hover` (1) or `:focus-visible` (2): `:active` (0) lowers
        // to the press paint (LLP 1121 D8 as amended 2026-10-18).
        if let Some(i) = self.looks.iter().position(|l| !(1..=2).contains(&l.state)) {
            return Err(PlanError::BadReference {
                table: "looks",
                row: i as u32,
                field: "state",
            });
        }
        for (i, row) in self.resources.iter().enumerate() {
            if row.role > RESOURCE_ROLE_SECONDARY {
                return Err(PlanError::BadReference {
                    table: "resources",
                    row: i as u32,
                    field: "role",
                });
            }
        }
        // @ref LLP 1048.003 D3 — media rules by node (preserving source cascade order within one node).
        if let Some(i) = self
            .media
            .windows(2)
            .position(|pair| pair[0].node.0 > pair[1].node.0)
        {
            return Err(PlanError::BadReference {
                table: "media",
                row: i as u32 + 1,
                field: "node",
            });
        }
        for (i, row) in self.media.iter().enumerate() {
            if row.state > MEDIA_STATE_ACTIVE {
                return Err(PlanError::BadReference {
                    table: "media",
                    row: i as u32,
                    field: "state",
                });
            }
            if !media::features_valid(row.features) {
                return Err(PlanError::BadReference {
                    table: "media",
                    row: i as u32,
                    field: "features",
                });
            }
            if !row.is_valid() {
                return Err(PlanError::BadReference {
                    table: "media",
                    row: i as u32,
                    field: "flags",
                });
            }
            if row
                .bindings
                .iter()
                .any(|b| self.binding(b).kind != BindingKind::Style)
            {
                return Err(PlanError::BadReference {
                    table: "media",
                    row: i as u32,
                    field: "bindings",
                });
            }
        }
        self.validate_texts()?;
        self.validate_site_depth()?;
        self.validate_acyclic_types()
    }

    /// Every node and region sits at most [`MAX_SITE_DEPTH`] levels below
    /// the root, following node parents and arm regions (no recursion here).
    /// A site with a parent is in its parent's arm, so a walk out through
    /// arms (`frame_cut`) follows these same edges and ends too.
    fn validate_site_depth(&self) -> Result<(), PlanError> {
        let sites = self.nodes.iter().map(|n| ("nodes", n.parent, n.arm));
        let sites = sites.zip(0..).chain(
            self.regions
                .iter()
                .map(|r| ("regions", r.parent, r.arm))
                .zip(0..),
        );
        for ((table, parent, arm), row) in sites {
            if parent.is_some_and(|p| self.node(p).arm != arm) {
                return Err(PlanError::BadReference {
                    table,
                    row,
                    field: "arm",
                });
            }
        }
        // Sites: nodes first, then regions. 0 = unknown, u32::MAX = on the path.
        let first_region = self.nodes.len();
        let mut depth = vec![0u32; first_region + self.regions.len()];
        let up = |site: usize| -> Option<usize> {
            let (parent, arm) = match site.checked_sub(first_region) {
                None => {
                    let node = self.node(NodesId(site as u32));
                    (node.parent, node.arm)
                }
                Some(r) => (self.regions[r].parent, self.regions[r].arm),
            };
            match (parent, arm) {
                (Some(node), _) => Some(node.0 as usize),
                (None, Some(arm)) => Some(first_region + self.arm(arm).region.0 as usize),
                (None, None) => None,
            }
        };
        let refuse = |site: usize, measured: Option<usize>| match site.checked_sub(first_region) {
            None => PlanError::SiteTooDeep {
                table: "nodes",
                row: site as u32,
                depth: measured,
            },
            Some(r) => PlanError::SiteTooDeep {
                table: "regions",
                row: r as u32,
                depth: measured,
            },
        };
        let mut path = Vec::new();
        let mut deepest: Option<(usize, usize)> = None;
        for start in 0..depth.len() {
            let mut site = Some(start);
            while let Some(s) = site.filter(|s| depth[*s] == 0) {
                depth[s] = u32::MAX;
                path.push(s);
                site = up(s);
            }
            let mut below = match site {
                None => 0u32,
                Some(s) if depth[s] == u32::MAX => return Err(refuse(s, None)),
                Some(s) => depth[s],
            };
            while let Some(s) = path.pop() {
                debug_assert!(below < u32::MAX - 1);
                below += 1;
                depth[s] = below;
                if below as usize > MAX_SITE_DEPTH
                    && deepest.is_none_or(|(_, max)| below as usize > max)
                {
                    deepest = Some((s, below as usize));
                }
            }
        }
        if let Some((site, measured)) = deepest {
            return Err(refuse(site, Some(measured)));
        }
        Ok(())
    }

    /// No type reaches itself through an element or a field.
    fn validate_acyclic_types(&self) -> Result<(), PlanError> {
        // 0 unvisited, 1 on the path, 2 done; an explicit stack of (type, next edge).
        let mut state = vec![0u8; self.types.len()];
        for start in 0..self.types.len() {
            if state[start] != 0 {
                continue;
            }
            let mut stack = vec![(start, 0usize)];
            state[start] = 1;
            while let Some((ty, edge)) = stack.last_mut() {
                let row = &self.types[*ty];
                let edges = row.elem.map_or(0, |_| 1) + row.fields.len as usize;
                if *edge == edges {
                    state[*ty] = 2;
                    stack.pop();
                    continue;
                }
                let next = match (row.elem, *edge) {
                    (Some(elem), 0) => elem.0 as usize,
                    (elem, e) => {
                        let field = row.fields.start as usize + e - usize::from(elem.is_some());
                        self.fields[field].ty.0 as usize
                    }
                };
                *edge += 1;
                match state[next] {
                    0 => {
                        state[next] = 1;
                        stack.push((next, 0));
                    }
                    1 => return Err(PlanError::TypeCycle { ty: next as u32 }),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Whether a slot of type `ty` may be persisted (LLP 1116 D5): a number,
    /// string or bool, or an option or list of one.
    pub fn persistable(&self, ty: TypesId) -> bool {
        let scalar = |t: TypesId| {
            matches!(
                self.type_(t).kind,
                TypeKind::Number | TypeKind::String | TypeKind::Bool
            )
        };
        let t = self.type_(ty);
        scalar(ty)
            || (matches!(t.kind, TypeKind::Option | TypeKind::List) && t.elem.is_some_and(scalar))
    }

    /// The region whose instance frame holds an owned slot's value: its
    /// owning arm's region. `None` for a root slot.
    pub fn owner_region(&self, slot: &SlotsRow) -> Option<RegionsId> {
        slot.owner.map(|arm| self.arm(arm).region)
    }

    /// This plan without its resources' compiled values (`initial` and
    /// `initial_args`), the data pool rebuilt to hold only what its other
    /// rows still name. Used where the full plan structure is kept without
    /// the bake's cached answers; data module binding uses [`Self::for_data_bind`].
    pub fn without_compiled_values(&self) -> Plan {
        let mut plan = self.clone();
        for row in &mut plan.resources {
            row.initial = Bytes::default();
            row.initial_args = Bytes::default();
        }
        let mut data = Vec::new();
        let mut moved = std::collections::HashMap::new();
        plan.each_bytes_mut(&mut |b: &mut Bytes| {
            if b.len == 0 {
                *b = Bytes::default();
                return;
            }
            let offset = *moved.entry((b.offset, b.len)).or_insert_with(|| {
                let at = data.len() as u32;
                data.extend_from_slice(&self.data[b.offset as usize..(b.offset + b.len) as usize]);
                at
            });
            b.offset = offset;
        });
        plan.data = std::borrow::Cow::Owned(data);
        plan
    }

    /// This plan reduced to what a running GUI app's data module binds with:
    /// app identity, source signatures (`sources`, `source_params`), only the
    /// `types` and `fields` reachable from those signatures, and the string
    /// pool rebuilt from only the names those tables reference. Drops all UI
    /// tables, UI-only types/enums, bytecode, data pools, and UI strings so
    /// op 1 bind requests stay within the 16 MiB logic ABI message limit.
    pub fn for_data_bind(&self) -> Plan {
        let mut reachable = vec![false; self.types.len()];
        let mut stack: Vec<TypesId> = Vec::new();
        for src in &self.sources {
            stack.push(src.ty);
            for p in src.params.iter() {
                stack.push(self.source_params[p.0 as usize].ty);
            }
        }
        while let Some(id) = stack.pop() {
            let i = id.0 as usize;
            if i >= self.types.len() || reachable[i] {
                continue;
            }
            reachable[i] = true;
            let row = &self.types[i];
            if let Some(elem) = row.elem {
                stack.push(elem);
            }
            for f in row.fields.iter() {
                stack.push(self.fields[f.0 as usize].ty);
            }
        }
        let mut remap = vec![None; self.types.len()];
        let mut next = 0u32;
        for (i, &keep) in reachable.iter().enumerate() {
            if keep {
                remap[i] = Some(TypesId(next));
                next += 1;
            }
        }
        let map_ty = |id: TypesId| remap[id.0 as usize].expect("reachable type");
        let mut names =
            builder::PlanBuilder::new(self.kernel_schema_digest, self.compiler_identity);
        let mut fields = Vec::new();
        let mut types = Vec::with_capacity(next as usize);
        for (i, row) in self.types.iter().enumerate() {
            if !reachable[i] {
                continue;
            }
            let start = fields.len() as u32;
            for f in row.fields.iter() {
                let field = &self.fields[f.0 as usize];
                fields.push(FieldsRow {
                    name: names.str(self.str(field.name)),
                    ty: map_ty(field.ty),
                });
            }
            types.push(TypesRow {
                kind: row.kind,
                elem: row.elem.map(map_ty),
                fields: if row.fields.len == 0 {
                    FieldsRange::default()
                } else {
                    FieldsRange {
                        start,
                        len: row.fields.len,
                    }
                },
                name: names.str(self.str(row.name)),
            });
        }
        let mut source_params = Vec::new();
        let mut sources = Vec::with_capacity(self.sources.len());
        for row in &self.sources {
            let start = source_params.len() as u32;
            for p in row.params.iter() {
                source_params.push(SourceParamsRow {
                    ty: map_ty(self.source_params[p.0 as usize].ty),
                });
            }
            sources.push(SourcesRow {
                name: names.str(self.str(row.name)),
                params: if row.params.len == 0 {
                    SourceParamsRange::default()
                } else {
                    SourceParamsRange {
                        start,
                        len: row.params.len,
                    }
                },
                ty: map_ty(row.ty),
            });
        }
        let base = names.finish().expect("valid plan with interned names");
        Plan {
            app_id: self.app_id.clone(),
            snapshot_entry: self.snapshot_entry.clone(),
            surface: self.surface.clone(),
            snapshot_refresh: self.snapshot_refresh,
            sources,
            source_params,
            types,
            fields,
            ..base
        }
    }
}

/// Whether a plan asset source is a portable local relative path.
///
/// Paths use `/`-separated non-empty segments. Schemes, authorities, roots,
/// queries, fragments, parent/current traversal, URL escapes, backslashes,
/// and control characters are refused before any host resolves the source.
pub fn is_portable_asset_path(source: &str) -> bool {
    if source.is_empty()
        || source.starts_with('/')
        || source.contains([':', '?', '#', '%', '\\'])
        || source.bytes().any(|byte| byte < b' ' || byte == 0x7f)
    {
        return false;
    }
    source
        .split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// Whether `entry` names a file the app ships that a drag may carry (LLP
/// 1094.000 D2): `assets/` and a path every host opens, portable by
/// [`is_portable_asset_path`] and, as Apple's asset resolver reads a name,
/// printable ASCII of at most 128 bytes after the prefix.
pub fn is_shipped_drag_file(entry: &str) -> bool {
    entry.strip_prefix("assets/").is_some_and(|rest| {
        is_portable_asset_path(rest)
            && rest.len() <= 128
            && rest.bytes().all(|b| (b' '..0x7f).contains(&b))
    })
}

/// Whether `member`, one unquoted member of a `font-family` list, is a
/// family name as CSS parses it (CSS Fonts 4 §2.1 `<custom-ident>+`): CSS
/// identifiers separated by whitespace. A lone identifier may not be a
/// CSS-wide keyword or `default`, and a complete generic family may not
/// begin a longer name. Chrome, Firefox and WebKit agree on each case
/// (`CSS.supports("font-family", …)`, 2026-10-12); compiled literals and
/// run-time strings are checked by this one rule.
pub fn is_css_family_name(member: &str) -> bool {
    const SPACE: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];
    let start = |c: char| c.is_ascii_alphabetic() || c == '_' || !c.is_ascii();
    let escape =
        |rest: &str| rest.starts_with('\\') && !rest[1..].starts_with(['\n', '\r', '\x0c']);
    let mut idents = Vec::new();
    let mut rest = member.trim_matches(SPACE);
    while !rest.is_empty() {
        let mut chars = rest.chars();
        let first = chars.next().unwrap();
        let second = chars.as_str();
        let begins = if first == '-' {
            second.starts_with('-') || second.starts_with(start) || escape(second)
        } else {
            start(first) || escape(rest)
        };
        if !begins {
            return false;
        }
        let mut i = 0;
        while i < rest.len() {
            let tail = &rest[i..];
            if escape(tail) {
                // `\` then up to six hex digits and one whitespace, or any
                // one other character; at the end, U+FFFD.
                let hex = tail[1..]
                    .bytes()
                    .take(6)
                    .take_while(u8::is_ascii_hexdigit)
                    .count();
                i += 1 + match hex {
                    0 => tail[1..].chars().next().map_or(0, char::len_utf8),
                    n => n + usize::from(tail[1 + n..].starts_with(SPACE)),
                };
                continue;
            }
            let c = tail.chars().next().unwrap();
            if start(c) || c.is_ascii_digit() || c == '-' {
                i += c.len_utf8();
            } else if SPACE.contains(&c) {
                break;
            } else {
                return false;
            }
        }
        idents.push(&rest[..i]);
        rest = rest[i..].trim_start_matches(SPACE);
    }
    let is = |ident: &str, words: &[&str]| words.iter().any(|w| ident.eq_ignore_ascii_case(w));
    match idents.as_slice() {
        [] => false,
        [one] => !is(
            one,
            &[
                "inherit",
                "initial",
                "unset",
                "revert",
                "revert-layer",
                "default",
            ],
        ),
        [first, ..] => !is(
            first,
            &[
                "serif",
                "sans-serif",
                "cursive",
                "fantasy",
                "monospace",
                "system-ui",
                "math",
            ],
        ),
    }
}

/// Sources answered by the runner, with a result shape selected by each reader.
pub const RUNNER_OWNED_SOURCES: &[&str] = &[
    "exactDelivery",
    "exactViewport",
    "exactPage",
    "exactSurface",
    "exactCanvasPerformance",
    "exactTime",
    "exactTransport",
    "exactMIDI",
    "exactActivities",
    "startActivity",
    "updateActivity",
    "endActivity",
];

/// Whether the runner answers `name` ([`RUNNER_OWNED_SOURCES`]).
pub fn runner_owned_source(name: &str) -> bool {
    RUNNER_OWNED_SOURCES.contains(&name)
}

impl Plan {
    /// Whether a data source that names `app_id` is this plan's app: the
    /// identity gate (LLP 1023 D5). Unnamed (empty, either side) matches
    /// anything, so fixtures and stand-ins stay bootable.
    pub fn is_app(&self, app_id: &str) -> bool {
        self.app_id.is_empty() || app_id.is_empty() || self.app_id == app_id
    }

    /// The bit a platform holds in a `hatches` row's mask (LLP
    /// 1075.003.000.001 §4.3), in the order the manifest's names are listed.
    pub fn hatch_platform_bit(platform: &str) -> u16 {
        ["ios", "tvos", "macos", "web", "linux", "windows", "android"]
            .iter()
            .position(|p| *p == platform)
            .map_or(0, |i| 1 << i)
    }

    /// Declare a hatch word and the platforms that handle it, after
    /// lowering: the row comes from `app.json`, not from Contract.
    pub fn add_hatch(&mut self, word: &str, platforms: u16) {
        let word = self.intern(word);
        self.hatches.push(HatchesRow { word, platforms });
    }

    /// Each used extension's interface identity, including event-only packages.
    pub fn package_extensions(&self) -> std::collections::BTreeMap<&str, &str> {
        self.modules
            .iter()
            .map(|m| (m.extension, m.package))
            .chain(self.views.iter().map(|v| (v.extension, v.package)))
            .chain(self.module_events.iter().map(|e| (e.extension, e.package)))
            .map(|(extension, package)| (self.str(extension), self.str(package)))
            .collect()
    }

    /// Declare a package's view, after lowering: the row comes from the
    /// package's `exact.json`, not from Contract (LLP 1133.001 D1).
    pub fn add_view(
        &mut self,
        tag: &str,
        interface: (&str, &str),
        displayed: bool,
        binds: &[&str],
        agent: &str,
    ) {
        let row = ViewsRow {
            tag: self.intern(tag),
            extension: self.intern(interface.0),
            package: self.intern(interface.1),
            displayed,
            binds: self.intern(&binds.join(" ")),
            agent: self.intern(agent),
        };
        self.views.push(row);
    }

    /// Replace module row `i`'s declared substitute, after lowering: the
    /// bake adds what `app.json` says the platform would show (LLP 1133.023
    /// §10).
    pub fn set_module_substitute(&mut self, i: usize, json: &str) {
        let id = self.intern(json);
        self.modules[i].substitute = id;
    }

    /// Set tool row `i`'s face, the manifest's `intents` face for it as a
    /// JSON object (LLP 1133.023 D8), after lowering.
    pub fn set_tool_face(&mut self, i: usize, json: &str) {
        let id = self.intern(json);
        self.tools[i].face = id;
    }

    /// Add a `controls` row after lowering (LLP 1126.004 D1): the app pass
    /// reads it from `app.json` with its derived effects and digest.
    pub fn add_control(
        &mut self,
        kind: &str,
        tool: Option<ToolsId>,
        url: &str,
        effects: &str,
        digest: &str,
    ) {
        let row = ControlsRow {
            kind: self.intern(kind),
            tool,
            url: self.intern(url),
            effects: self.intern(effects),
            digest: self.intern(digest),
        };
        self.controls.push(row);
    }

    /// The package view row of `tag`, if a package serves it.
    pub fn view_named(&self, tag: &str) -> Option<&ViewsRow> {
        self.views.iter().find(|v| self.str(v.tag) == tag)
    }

    fn intern(&mut self, text: &str) -> StrId {
        let found = self.strings.iter().position(|s| s == text);
        match found {
            Some(i) => StrId(i as u32),
            None => {
                let id = StrId(self.strings.len() as u32);
                self.strings.push(text);
                id
            }
        }
    }

    /// A resource over a list's list and key codes (LLP 1017.000 P4c,
    /// amended 2026-11-04); `None` for a resource of one request.
    pub fn resource_each(&self, r: &ResourcesRow) -> Option<(Code, Code)> {
        let mut each = r.each.iter().map(|a| self.arg(a).expr);
        Some((each.next()?, each.next()?))
    }

    /// Data sources owned by application executors, excluding runner, native-module and HTTP fetch rows.
    pub fn application_source_rows(&self) -> impl Iterator<Item = &SourcesRow> {
        self.sources.iter().filter(|row| {
            let name = self.str(row.name);
            data_module_source(name)
                && self.module_named(name).is_none()
                && self.fetch_named(name).is_none()
        })
    }

    /// The declared row of source `name`, when the runner answers it with
    /// one HTTP request (LLP 1162.001).
    pub fn fetch_named(&self, name: &str) -> Option<&FetchesRow> {
        self.fetches
            .iter()
            .find(|f| self.str(self.sources[f.source.0 as usize].name) == name)
    }

    /// A declared source's parts in `range`, each as `(name, value)`.
    pub fn fetch_parts(&self, range: FetchPartsRange) -> impl Iterator<Item = (&str, &str)> {
        let start = range.start as usize;
        self.fetch_parts[start..start + range.len as usize]
            .iter()
            .map(|p| (self.str(p.name), self.str(p.value)))
    }

    /// The native module row of source `name`, when a module answers it
    /// rather than the app's data (LLP 1133.002 D13).
    pub fn module_named(&self, name: &str) -> Option<&ModulesRow> {
        self.modules
            .iter()
            .find(|m| self.str(self.sources[m.source.0 as usize].name) == name)
    }

    /// Whether `platform`'s module handles `word`, as the plan says it: true
    /// for a plan that lists no words at all (one baked before the row, or an
    /// app that declares none), since then only the module can say.
    pub fn handles_hatch(&self, word: &str, platform: &str) -> bool {
        if self.hatches.is_empty() {
            return true;
        }
        let bit = Self::hatch_platform_bit(platform);
        self.hatches
            .iter()
            .any(|row| self.str(row.word) == word && row.platforms & bit != 0)
    }
}

#[cfg(test)]
mod drag_file_tests {
    use super::is_shipped_drag_file;

    /// The cases `host/web-js/drag.test.mjs` holds its port to (LLP 1094.000 D2).
    #[test]
    fn a_shipped_drag_file_is_a_portable_printable_path_under_assets() {
        let long = format!("assets/{}", "a".repeat(128));
        for ok in [
            "assets/1016.jpg",
            "assets/apple/1016-thumb.jpg",
            long.as_str(),
        ] {
            assert!(is_shipped_drag_file(ok), "{ok}");
        }
        let longer = format!("assets/{}", "a".repeat(129));
        for no in [
            "assets/",
            "assets/../x.jpg",
            "assets/./x.jpg",
            "assets//x.jpg",
            "assets/a?.jpg",
            "assets/é.jpg",
            longer.as_str(),
            "img/x.jpg",
            "app:/data/x.pdf",
        ] {
            assert!(!is_shipped_drag_file(no), "{no}");
        }
    }

    #[test]
    fn validate_strings_distinguishes_generated_members_declarations_and_literals() {
        use crate::{builder::PlanBuilder, bytes::MAX_COUNT, value::Value, PlanError, TypeKind};
        let over = MAX_COUNT + 1;
        let hex = "0123456789abcdef".repeat(4);
        let qualified = format!("{}#{hex}", "a".repeat(MAX_COUNT - 64));
        assert_eq!(qualified.len(), over);

        let mut b = PlanBuilder::new(0, 0);
        let ty = b.primitive(TypeKind::Number);
        let init = b.constant(&Value::Number(0.0));
        b.slot(&qualified, ty, init);
        assert_eq!(
            b.finish(),
            Err(PlanError::BadCount {
                table: "member_name",
                count: over,
            })
        );

        let mut b = PlanBuilder::new(0, 0);
        let ty = b.primitive(TypeKind::Number);
        let init = b.constant(&Value::Number(0.0));
        b.slot(&"a".repeat(over), ty, init);
        assert_eq!(
            b.finish(),
            Err(PlanError::BadCount {
                table: "declaration_name",
                count: over,
            })
        );

        // A literal string that happens to end in `#<64-hex>` stays `"string"`.
        let mut b = PlanBuilder::new(0, 0);
        let _ = b.str(&qualified);
        assert_eq!(
            b.finish(),
            Err(PlanError::BadCount {
                table: "string",
                count: over,
            })
        );
    }
}
