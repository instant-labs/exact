//! Lowering: the typed, analyzed AST → a plan.
//!
//! @ref LLP 1004 D2 (tables and bytecode, byte-identically, in the kernel's
//! vocabulary) / D4 (a `resource` names a source and its arguments) / D6
//! (the corpus compares canonical bytes)
//!
//! Input: the type-checked expansion, where every component use is replaced by the used
//! component's view with its props substituted by the use's argument
//! expressions and its bound names renamed apart, so the plan has one
//! component and no prop table — a child component is a view over its props
//! (LLP 1004 D3 as scoped by analysis). **Tables**: shapes, slots, derives,
//! resources, actions, timers, then the view as nodes, regions, arms,
//! bindings, and handlers through the tag/attribute table ([`tags`]).
//! **Code**: every expression through one assembler ([`expr`]).
//!
//! Row order is source order everywhere, so two compilations of one source
//! are byte-identical.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod alert_parts;
mod alert_role;
pub mod anatomy;
mod anchor_inset;
mod animation_targets;
mod aspect_fit;
mod atoms;
mod box_transform;
mod bundled;
pub use bundled::{image_svg_paths, image_svg_paths_from_view};
mod buttons;
mod cells;
mod class;
mod collection;
mod color_profile;
mod contain;
mod control_roles;
pub mod controls;
pub mod dataset;
mod decorations;
mod defer;
mod disabled_look;
mod disclosure;
mod edits;
mod error;
pub mod expr;
mod fetches;
mod fields;
mod font_axes;
mod fonts;
pub mod formats;
mod frames;
mod grouped;
mod handlers;
mod headings;
mod icon_svg;
pub mod icons;
mod identity;
pub mod inputs;
mod intersect;
mod keyframes;
mod lint;
mod live_time;
mod logical_sides;
mod lower_cache;
mod media;
mod media_rules;
mod menu_rows;
mod menus;
mod metrics;
mod module_sources;
pub mod motion;
mod native;
mod native_typed;
mod nodes;
mod overflow;
mod overscan;
mod panels;
pub mod params;
pub mod platform_reach;
mod popover_surface;
mod prose;
mod provenance;
mod prune;
mod resource_args;
mod roles;
mod root_names;
mod route_parts;
mod routes;
mod row_look;
mod scale;
mod scroll_bounds;
mod shape_types;
mod sharing;
mod shorthands;
mod sites;
mod sounds;
mod spelling;
pub mod states;
mod stmts;
mod strings;
mod style_hosts;
pub mod style_names;
mod surface;
mod svg;
mod svg_attrs;
mod swipe_rows;
mod symbols;
mod tables;
pub mod tags;
mod theme;
mod timers;
mod tips;
mod tools;
mod transfer;
mod transform_drag;
mod type_tokens;
mod values;
pub mod var_tokens;
pub mod warning_rank;
pub use shorthands::style_values;
pub use theme::{is_declared_token, length_token_values, with_lint_scope};
pub mod vocab;
mod warnings;
mod zero_size;
mod zoom;

pub use dataset::{data_words, hatch_words};
pub(crate) use error::{err, err_one};
pub use error::{DistinctSet, LowerError};
pub use fields::Profile;
pub use icons::Roots;
pub use identity::compiler_identity;
pub use lint::{lint, lint_unused};
use lint::{unknown_attr, unknown_tag};
pub use native::{is_module_tag, module_tags, CONTROL_PROPS};
pub use native_typed::{DeclaredView, DeclaredViews, EVENT_MARKER};
pub use sites::{ButtonSite, Declared, NodeSite, Origin, Sites, SourceOutput, Written};
pub use states::PRESS_OPACITY_TO;
pub use swipe_rows::expand_row_deletes;
pub use theme::{names_tokens_outside_views, vocab as forma_vocab};
pub use values::TemplateFolder;

pub use theme::packages::{
    join_package_designs, package_band_line, package_line, package_references, package_unband,
    with_package_designs, BASE_SCALE,
};
/// What a design is checked against (LLP 1121 D2): the schema's roles.
pub use theme::retained::{
    before_view, first_refusal, offer_design_scan, retention_only, take_design_scan,
    with_design_scan, DesignScan,
};
pub use theme::{retention, rows, synthetic_candidates};
pub use warnings::{warnings, WarningSelection, MAX_WARNINGS};

use contract_analyze::Analysis;
use contract_syntax::{Attr, Expr, File, FnDecl, Node, Owner, Span};
use contract_types::{Checked, EventRecordFields, Scope, Ty, Types};
use exact_kernel::{NodeType, StyleId};
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{
    ArmsId, BindingKind, BindingsRow, Code, EventKind, NodesId, Plan, RegionKind, StacksId,
    TypeKind, TypesId, Value,
};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// A test's file or directory, removed when dropped (on a panic too).
#[cfg(test)]
pub(crate) struct TestPath(pub std::path::PathBuf);

#[cfg(test)]
impl Drop for TestPath {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.0).is_err() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// A row the compiler implies, which no author wrote (LLP 1115.000 D2): a
/// tag's fixed row, a heading's style, a sheet's row, one derived from
/// another. Whether a row is written is said where it is emitted, never
/// worked out afterwards: an attribute's row takes [`Attr::written`].
pub(crate) const IMPLIED: bool = false;

/// A style row, `written` when its author wrote it on this node.
pub(crate) fn style_row(id: StyleId, expr: Code, written: bool) -> BindingsRow {
    let (kind, id) = (BindingKind::Style, id as u16);
    BindingsRow {
        kind,
        id,
        expr,
        written,
    }
}

/// A prop row, `written` as a style row is.
pub(crate) fn prop_row(id: exact_kernel::PropId, expr: Code, written: bool) -> BindingsRow {
    let (kind, id) = (BindingKind::Prop, id as u16);
    BindingsRow {
        kind,
        id,
        expr,
        written,
    }
}

pub(crate) struct Lowerer<'a> {
    pub b: PlanBuilder,
    window_margin_themes: std::cell::OnceCell<Vec<exact_kernel::style::theme::Table>>,
    margin_values:
        &'a std::collections::BTreeMap<contract_syntax::Span, (contract_syntax::Span, Box<str>)>,
    source_places: Option<&'a contract_syntax::Expanded>,
    /// The app's theme, resolved (LLP 1095 D4).
    pub theme: Vec<theme::ThemeEntry>,
    var_tokens: &'a var_tokens::FileTokens<'a>,
    sites: Option<Sites>,
    text_styles: Option<&'a mut warnings::TextStyles>,
    pub types: &'a Types,
    sharing: sharing::Sharing,
    pub root: &'a contract_syntax::Component,
    file: &'a File,
    checked: &'a Checked<'a>,
    whole_literals: std::cell::OnceCell<theme::WholeLiterals<'a>>,
    picture_ids: std::cell::OnceCell<stmts::PictureIds<'a>>,
    pub canvas_targets: std::collections::BTreeSet<String>,
    pub ty_ids: BTreeMap<String, TypesId>,
    event_fields: EventRecordFields,
    used_event_fields: EventRecordFields,
    pub slots: Vec<exact_plan::SlotsId>,
    pub derives: Vec<exact_plan::DerivesId>,
    pub resources: Vec<exact_plan::ResourcesId>,
    pub mutations: Vec<exact_plan::MutationsId>,
    /// Each mutation's `option<T>` slot, by mutation index.
    pub mutation_slots: Vec<exact_plan::SlotsId>,
    /// The root's states (`Ok`) and mutations (`Err`) by name ([`root_names`]).
    pub(crate) slot_names: std::collections::HashMap<&'a str, Result<usize, usize>>,
    /// The root's actions by name, to the first declaration's index.
    pub(crate) action_names: std::collections::HashMap<&'a str, usize>,
    /// The root's mutations by name, to the first declaration's index.
    pub(crate) mutation_names: std::collections::HashMap<&'a str, usize>,
    pub actions: Vec<exact_plan::ActionsId>,
    /// The file's `style` declarations, by name (LLP 1017 P6).
    pub styles: BTreeMap<String, Vec<Attr>>,
    /// Literal decoration rows and the aliases visible to each source file.
    pub decorations: BTreeMap<String, serde_json::Value>,
    pub decoration_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// The `atom` declarations by name, and the aliases each source file sees (LLP 1045.000 D3).
    pub(crate) atoms: BTreeMap<String, atoms::Declared>,
    pub atom_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// The `keyframes` declarations, by name, with what each animates (LLP 1055 D5).
    pub keyframes: BTreeMap<String, exact_motion::Keyframes>,
    /// The file's `fn` declarations, by name, expanded inline at each call
    /// (LLP 1017 P5), each with its body's repeated calls bound once.
    pub fns: BTreeMap<&'a str, (&'a FnDecl, &'a Expr)>,
    /// The arm each region arm lowered to, by the inliner's tag and arm
    /// index, with the scope in force inside it: what a lifted child state
    /// owned by that arm is initialized in (LLP 1017 P4c).
    pub arm_scopes: BTreeMap<(u32, u8), (exact_plan::ArmsId, Scope)>,
    /// The arms that own a lifted declaration (`prune::declaration_arms`).
    declaration_arms: HashSet<(u32, u8)>,
    /// Every generic and declared family name to its stack id.
    pub font_stacks: BTreeMap<String, StacksId>,
    /// Declared families, for the literal weight/style synthesis diagnostic.
    declared_fonts: BTreeMap<String, DeclaredFont>,
    /// Each font file whose faces' weights `declare_fonts` read from it, as
    /// it was then (the design server's write check, `theme::rows`).
    font_files: Vec<theme::rows::FontFile>,
    /// Shared `Plan.fns` lowering cache and structural bounds (LLP 1005 §§1, 4).
    pub fn_lowering: expr::FnLowering<'a>,
    panel_action: Option<exact_plan::ActionsId>,
    /// Tags' fixed row values already built (`Lowerer::fixed`).
    fixed: BTreeMap<(bool, &'static str), Code>,
    /// Refusals so far: an element or attribute that fails is recorded, its siblings lowered anyway.
    errors: Vec<LowerError>,
    /// The locale slot, once a `t` call made it (LLP 1060 D4).
    locale: Option<exact_plan::SlotsId>,
    /// The format locale's slot, once the first localized formatter's call
    /// decided it: `Some(None)` when no table formats otherwise than `en`
    /// (LLP 1054.000.003 D6).
    format: Option<Option<exact_plan::SlotsId>>,
    /// Every key a `t` call names, the only ones baked.
    texts_used: std::collections::BTreeSet<String>,
    /// The surface the plan is for: a terminal entry's block link is not tinted.
    profile: Profile,
    /// Each native button named as a part with the `control` group (LLP
    /// 1139 D6), by its node's span: one lowering draws as a bare box is
    /// refused where it is lowered, in its instance's context.
    pub(crate) control_parts: Vec<anatomy::ControlPart>,
    /// Each library `button` with a control's role, refused where it is drawn
    /// as a bare box (LLP 1139 D6).
    pub(crate) library_buttons: Vec<LowerError>,
    /// Each node named as a part, by its span, with the part's name: the
    /// source map's (LLP 1139 D5).
    pub(crate) part_names: Vec<(Span, String)>,
    /// Each element of an exported library component's own view, by its
    /// span, with the component's identity: the source map's (LLP 1139 D5).
    pub(crate) library_nodes: Vec<(Span, String)>,
    /// How many `svg` elements enclose the node being lowered: `text`
    /// inside one is SVG text, outside a box (LLP 1055.000 D11).
    pub(crate) svg_depth: u32,
    /// The node's parent is a `div` (`view`, `column`, `row`) in a `dl`: one of its groups.
    pub(crate) in_dl_group: bool,
    /// The element whose attributes are lowered has element children, which
    /// inherit its text rows (stage 6 C: no type token that varies there).
    pub(crate) element_children: bool,
    pub(crate) aria_numbers: std::cell::OnceCell<roles::AuthoredNumbers>,
    /// How many element levels below the node being lowered a list's rows
    /// are: 1 says it is one (LLP 1121 D8, `ElementStep::rows`).
    pub(crate) row_depth: u8,
    /// Whether the enclosing element contains its exclusions (LLP 1043.000).
    parent_positioned: bool,
    /// The element whose children are being lowered, through any region arms between (an arm's root has no plan
    /// parent): the node a site is placed under, as a page's tree has it (`NodeSite::parent`, stage 15 D3).
    site_parent: Option<u32>,
    parent_bounded_column: bool,
    parent_stacks: bool,
    parent_horizontal_flex: Option<bool>,
    /// Where a native button may not be, from the nearest ancestor that says.
    pub(crate) button_context: Option<&'static str>,
    pub(crate) guards: Vec<Expr>,
    /// Enclosing view `match`/`for` bindings (`Some(subject)` for `match some(x)`, `None` for `for`).
    pub(crate) view_bindings: Vec<(String, Option<Expr>)>,
    /// Committed-router provenance of each enclosing region frame, matching `Scope`'s region depth.
    pub(crate) region_origins: Vec<routes::RegionOrigin>,
    /// Memoized `alertdialog` role evaluation for root `state`s/`derive`s and state assigners.
    pub(crate) role_cache: alert_role::RoleCache<'a>,
    /// Which menu container, if any, supplies the element being lowered as a row.
    menu_parent: Option<menu_rows::Parent>,
    /// Where the element being lowered sits relative to a navigation root.
    nav_place: routes::NavPlace,
    /// Whether the element being lowered is inside a navigation bar or toolbar (not a popover/dialog/menu inside it).
    bar_context: bool,
    host_transforms: std::collections::BTreeSet<(Span, u32)>,
    /// First displayed style span per conditional-class state refusal site.
    state_class_spans: BTreeMap<(u32, u32, u32, String), Span>,
    /// Synthetic token fold refusals (`(span, id, backticked subject)`) already
    /// reported in `declare_theme`, so literal-word fallback does not repeat them.
    pub(crate) refused_synthetic: Vec<(Span, &'static str, String)>,
}

#[derive(Debug, Clone, PartialEq)]
struct DeclaredFont {
    stack: StacksId,
    /// Each face's heaviest weight (a variable face's range reaches it) and whether it is italic.
    faces: Vec<(u16, bool)>,
}

#[derive(Debug, Clone)]
struct FontUse {
    font: DeclaredFont,
    /// `None` when `font-style` computes and the compiler cannot inspect it.
    italic: Option<bool>,
}

/// At most this many distinct refusals from one lowering.
pub const MAX_REFUSALS: usize = 20;

/// Lower a checked file to a plan.
pub fn lower(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    asset_root: Option<&Path>,
) -> Result<Plan, LowerError> {
    let roots = Roots::same(asset_root);
    lower_all(checked, _analysis, roots, false, Profile::Web, None)
        .map(|(plan, _)| plan)
        .map_err(|mut all| all.swap_remove(0))
}

/// Lower every element and attribute, reporting up to [`MAX_REFUSALS`] independent refusals.
/// `mapped` requests development source sites. Collected warnings use the plan's control
/// appearance decisions. Every row's grammar is linked (LLP 1053.000 §2).
pub fn lower_all(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    roots: Roots<'_>,
    output: impl Into<SourceOutput>,
    profile: Profile,
    warned: Option<(&WarningSelection, &mut Vec<LowerError>)>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    exact_kernel::style::link_all();
    let output = output.into();
    if output == SourceOutput::Mapped && checked.expanded.instances.is_empty() {
        return Err(vec![LowerError {
            id: "lower-source-sites",
            message: "mapped lowering needs source provenance from `check_all(file, true)`".into(),
            span: checked.expanded.root.span,
        }]);
    }
    let mut var_tokens = var_tokens::FileTokens::new(checked.file);
    let (carried, fallbacks, var_refusals) = var_tokens::carry(checked, &mut var_tokens);
    let carried_checked = carried.as_ref().map(|c| c.as_checked(checked.file));
    let checked = carried_checked.as_ref().unwrap_or(checked);
    let pruned = prune::prune_checked(checked);
    let lifted = panels::lift_checked(checked, pruned);
    let checked = lifted.as_ref().unwrap_or(checked);
    let (mut asset_errors, mut notes) = roots
        .assets
        .filter(|_| !theme::retained::stops_at_retention())
        .map(|root| {
            let checking = contract_checking::Checking::new(checked);
            bundled::check(&checking.expanded(), root)
        })
        .unwrap_or_default();
    asset_errors.extend(var_refusals);
    asset_errors.extend(tags::id_refusals(checked));
    asset_errors.extend(menus::duplicate_dialog_ids(checked));
    let mut text_styles = warnings::TextStyles::new();
    let lower = |text_styles: &mut warnings::TextStyles, fields: &mut EventRecordFields| {
        lower_with_sites(
            checked,
            &var_tokens,
            roots,
            output,
            profile,
            warned.as_ref().map(|_| text_styles),
            fields,
        )
    };
    // The first pass preserves the installed plan's pools. Replay lowering
    // only when emitted reads or placeholder values need an expanded record.
    let mut fields = EventRecordFields::default();
    let result = match lower(&mut text_styles, &mut fields) {
        Ok(Some(plan)) => Ok(plan),
        Ok(None) => {
            text_styles.clear();
            lower(&mut text_styles, &mut fields)
                .map(|plan| plan.expect("record shapes cannot change which fields lowering uses"))
        }
        Err(errors) => Err(errors),
    };
    asset_errors.extend(routes::placed(checked, &mut notes));
    if let Some((selection, out)) = warned {
        notes.extend(var_tokens::fallback_warning(&fallbacks));
        // Lowering's refusals hold the placement warning (`warnings::with_text_styles`)
        out.extend(warnings::with_text_styles(
            checked,
            &var_tokens,
            &text_styles,
            result.is_err(),
            notes,
            selection,
        ));
    }
    asset_errors.extend(warnings::header_bar::refused(checked, profile));
    let result = match result {
        Ok(built) if asset_errors.is_empty() => Ok(built),
        Ok(_) => Err(asset_errors),
        Err(errors) => {
            asset_errors.extend(errors);
            Err(asset_errors)
        }
    };
    result.map_err(|all| {
        let mut errors = theme::shown_distinct(all, MAX_REFUSALS);
        values::name_template_holes(checked, &mut errors);
        errors
    })
}

type Lowered = (Plan, Option<Sites>);

fn lower_with_sites(
    checked: &Checked<'_>,
    var_tokens: &var_tokens::FileTokens<'_>,
    roots: Roots<'_>,
    output: SourceOutput,
    profile: Profile,
    text_styles: Option<&mut warnings::TextStyles>,
    event_fields: &mut EventRecordFields,
) -> Result<Option<Lowered>, Vec<LowerError>> {
    // Warnings can run even if lowering stops before the design is read.
    control_roles::unlowered();
    let Checked {
        file,
        types,
        expanded: ex,
    } = checked;
    let root = &ex.root;
    let is_fn = |name: &str| file.fns.iter().any(|f| f.name == name);
    let shared: Vec<Expr> = file
        .fns
        .iter()
        .map(|f| contract_syntax::share_calls(&f.body, &is_fn))
        .collect();
    let source_places = (output != SourceOutput::Comparison).then_some(ex);
    let mut l = Lowerer {
        b: nodes::builder(source_places),
        window_margin_themes: std::cell::OnceCell::new(),
        margin_values: &checked.file.names.margin_values,
        source_places,
        theme: Vec::new(),
        var_tokens,
        sites: (output == SourceOutput::Mapped).then(|| Sites::declared(ex)),
        text_styles,
        types,
        sharing: sharing::Sharing::new(ex),
        root,
        file,
        checked,
        whole_literals: Default::default(),
        picture_ids: Default::default(),
        canvas_targets: file
            .components
            .iter()
            .flat_map(|c| stmts::canvas_targets(&c.view))
            .collect(),
        ty_ids: BTreeMap::new(),
        event_fields: *event_fields,
        used_event_fields: EventRecordFields::default(),
        slots: Vec::new(),
        derives: Vec::new(),
        resources: Vec::new(),
        mutations: Vec::new(),
        mutation_slots: Vec::new(),
        slot_names: root_names::slots(root),
        action_names: root_names::first(root.actions.iter().map(|a| a.name.as_str())),
        mutation_names: root_names::first(root.mutations.iter().map(|m| m.name.as_str())),
        actions: Vec::new(),
        styles: BTreeMap::new(),
        decorations: BTreeMap::new(),
        decoration_scopes: file.decoration_scopes.clone(),
        atoms: BTreeMap::new(),
        atom_scopes: file.atom_scopes.clone(),
        keyframes: BTreeMap::new(),
        fns: file
            .fns
            .iter()
            .zip(&shared)
            .map(|(f, body)| (f.name.as_str(), (f, body)))
            .collect(),
        fn_lowering: expr::FnLowering::default(),
        svg_depth: 0,
        in_dl_group: false,
        element_children: false,
        aria_numbers: Default::default(),
        row_depth: 0,
        parent_positioned: true,
        site_parent: None,
        parent_bounded_column: false,
        parent_stacks: true,
        parent_horizontal_flex: Some(false),
        button_context: None,
        guards: Vec::new(),
        view_bindings: Vec::new(),
        region_origins: Vec::new(),
        role_cache: alert_role::RoleCache::default(),
        menu_parent: None,
        nav_place: Default::default(),
        bar_context: false,
        host_transforms: Default::default(),
        state_class_spans: BTreeMap::new(),
        refused_synthetic: Vec::new(),
        arm_scopes: BTreeMap::new(),
        declaration_arms: prune::declaration_arms(ex),
        font_stacks: BTreeMap::new(),
        declared_fonts: BTreeMap::new(),
        font_files: Vec::new(),
        panel_action: None,
        fixed: BTreeMap::new(),
        errors: Vec::new(),
        locale: None,
        format: None,
        texts_used: Default::default(),
        profile,
        control_parts: Vec::new(),
        library_buttons: Vec::new(),
        part_names: Vec::new(),
        library_nodes: Vec::new(),
    };
    // A refusal that stops lowering is said after those collected before it
    // (a refused token, then a statement no plan can hold), never in their place.
    match lower_body(&mut l, checked, roots) {
        Ok(()) if l.used_event_fields != *event_fields => {
            *event_fields = l.used_event_fields;
            Ok(None)
        }
        Ok(()) => {
            let mut plan = l.b.finish().map_err(|e| error::plan_error(e, root.span))?;
            // LLP 1101.003 D9: the plan says which medium it was written for.
            plan.surface = match profile {
                Profile::Terminal => "terminal",
                // The watch runs the GUI's runner and kernel.
                Profile::Web | Profile::Watch => "gui",
            }
            .into();
            Ok(Some((plan, l.sites)))
        }
        Err(fatal) => {
            let mut all = l.errors;
            all.extend(fatal);
            handlers::swipe::supersede(&mut all);
            Err(all)
        }
    }
}

/// [`lower_with_sites`]'s declarations, bodies and view into `l`, for its
/// plan: a refusal of its own as `Err`, those collected left in `l.errors`
/// (an empty `Err` when only those stop it).
fn lower_body(
    l: &mut Lowerer<'_>,
    checked: &Checked<'_>,
    roots: Roots<'_>,
) -> Result<(), Vec<LowerError>> {
    let Checked {
        file,
        types,
        expanded: ex,
    } = checked;
    let root = &ex.root;
    let root_types = &types.components[0];
    let params = params::tokens(file);
    theme::set_shown(params.clone());
    l.declare_fonts(file, roots)?;
    l.declare_sounds(file, roots)?;
    // Bound before any style is parsed, the profiles first: an entry may be
    // a profile's colour.
    let _profiles = l.declare_color_profiles(file);
    let _theme = l.declare_theme(
        file,
        root,
        names_tokens_outside_views(file, root_types),
        roots,
        params,
    );
    let _style_cache = lower_cache::scope();
    // The design server's build: what it reads is known (`retention_only`).
    if theme::retained::stops_at_retention() {
        return Err(Vec::new());
    }
    if theme::retained::stops_at_refusal() && !l.errors.is_empty() {
        return Err(Vec::new());
    }
    // @ref LLP 1084.000 D1 — each row's chevron, found once the app's icons are declared; its refusals
    // join the rest
    l.errors
        .extend(disclosure::find_row_disclosures(l, checked));
    l.declare_decorations(file)?;
    l.declare_atoms(file)?;
    l.declare_styles(file);
    {
        let mut refusals = error::Refusals::new();
        lint::action_targets(checked, &mut refusals);
        transform_drag::check_view(checked, &mut refusals);
        l.errors.extend(refusals.into_vec());
    }
    l.check_anatomy(file);
    l.errors.extend(provenance::check(checked));
    let refused = l.declare_keyframes(file);
    l.errors.extend(refused);
    l.declare_shapes(file)?;
    // Ids for every declaration before any body, so bodies may reference any
    // of them; each starts with the one placeholder body its own replaces.
    let placeholder = l.b.constant(&Value::Unit);
    for (i, s) in root.states.iter().enumerate() {
        let ty = l.ty_id(&root_types.slots[i])?;
        let id = l.b.slot(&s.name, ty, placeholder);
        if let Some(persist) = root.persistence(&s.name) {
            let scope = if persist.window {
                exact_plan::PersistScope::Window
            } else {
                exact_plan::PersistScope::App
            };
            l.b.set_slot_persist(id, scope);
        }
        l.slots.push(id);
    }
    l.declare_routes(file);
    for (i, d) in root.derives.iter().enumerate() {
        let ty = l.ty_id(&root_types.derives[i])?;
        let id = l.b.derive(&d.name, ty, placeholder);
        l.derives.push(id);
    }
    for (i, r) in root.resources.iter().enumerate() {
        let ty = l.ty_id(&root_types.resources[i])?;
        let id = l.b.resource(&r.name, &r.source, &[], ty, None);
        if r.transient {
            l.b.set_resource_transient(id);
        }
        l.resources.push(id);
    }
    l.declare_module_sources(file, root_types, &root.view)?;
    // A mutation is a slot of `option<T>`, `none` at boot, plus its row.
    for (i, m) in root.mutations.iter().enumerate() {
        let t = l.ty_id(&root_types.mutations[i])?;
        let ot = l.b.option(t);
        let init = l.b.constant(&Value::Option(None));
        let slot = l.b.slot(&m.name, ot, init);
        let id = l.b.mutation(&m.name, slot, t);
        l.mutation_slots.push(slot);
        l.mutations.push(id);
        // @ref LLP 1054.000.000 D1 — the type check named only resources.
        let refreshes: Vec<_> = m
            .refreshes
            .iter()
            .map(|(name, _)| {
                l.resources[root.resources.iter().position(|r| &r.name == name).unwrap()]
            })
            .collect();
        if !refreshes.is_empty() {
            l.b.mutation_refreshes(id, &refreshes);
        }
    }
    for (i, a) in root.actions.iter().enumerate() {
        let params: Vec<(String, TypesId)> = a
            .params
            .iter()
            .enumerate()
            .map(|(pi, p)| Ok((p.name.clone(), l.ty_id(&root_types.actions[i][pi])?)))
            .collect::<Result<_, LowerError>>()?;
        let params_ref: Vec<(&str, TypesId)> =
            params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        // @ref LLP 1035.005.000 D1 — the VM's allowlist is exactly what the
        // body assigns or sends through every branch, in slot order.
        let mut writes: Vec<_> = a.effects().iter().map(|e| l.slot_named(e.target)).collect();
        writes.sort_unstable_by_key(|slot| slot.0);
        writes.dedup();
        let id = l.b.action(&a.name, &params_ref, &writes, placeholder);
        l.actions.push(id);
    }
    // Bodies.
    let scope = types.component_scope(root, root_types);
    l.sharing.root_scope = scope.clone();
    for (i, s) in root.states.iter().enumerate() {
        if ex.owners[i] == Owner::Root && !(i == 0 && file.routes.is_some()) {
            let code = l.expr_code(&s.expr, &scope, 0)?;
            l.b.set_slot_init(l.slots[i], code);
        }
    }
    if let Some(launch) = file.routes.as_ref().and_then(routes::launch) {
        let code = l.expr_code(&launch.value, &scope, 0)?;
        l.b.set_slot_init(l.slots[0], code);
    }
    for (i, d) in root.derives.iter().enumerate() {
        let code = l.expr_code(&d.expr, &scope, 0)?;
        l.b.set_derive_body(l.derives[i], code);
    }
    l.resource_args(root, &ex.resource_owners, &scope)?;
    // @ref LLP 1048.003 D6 — a declared placeholder is a row of its own,
    // after every authored row; its arguments read no state.
    for (i, r) in root.resources.iter().enumerate() {
        let Some(p) = &r.placeholder else { continue };
        // @ref LLP 1054.000.002 D3 — `empty(…)` rides the resource's row.
        if p.source == contract_types::placeholder::EMPTY {
            let value = contract_types::placeholder::materialize(
                &root_types.resources[i],
                &p.args,
                &l.types.shapes,
                &r.name,
                p.span,
                Some((l.event_fields, &mut l.used_event_fields)),
            )
            .map_err(|errors| LowerError {
                id: errors[0].id,
                message: errors[0].message.clone(),
                span: errors[0].span,
            })?;
            l.b.set_resource_placeholder_value(l.resources[i], &value);
            continue;
        }
        let ty = l.ty_id(&root_types.resources[i])?;
        let mut args = Vec::new();
        for a in &p.args {
            args.push(l.expr_code(a, &Scope::default(), 0)?);
        }
        let row =
            l.b.resource(&format!("{}#else", r.name), &p.source, &[], ty, None);
        let range = l.b.args(&args);
        l.b.set_resource_args(row, range);
        l.b.set_resource_placeholder(l.resources[i], row);
    }
    l.lower_actions(ex, root_types, &scope, false)?;
    for (i, m) in root.mutations.iter().enumerate() {
        let mode = match m.mode {
            contract_syntax::MutationMode::Newest => exact_plan::MutationMode::Newest,
            contract_syntax::MutationMode::Queue => exact_plan::MutationMode::Queue,
            contract_syntax::MutationMode::Parallel => exact_plan::MutationMode::Parallel,
        };
        l.b.set_mutation_mode(l.mutations[i], mode);
        if let Some((name, _)) = &m.then {
            let ai = l.action_names[name.as_str()];
            let captures = ex.mutation_then_args[i].len();
            let params = root.actions[ai].params.len();
            debug_assert!(params == captures || params == captures + 1);
            l.b.set_mutation_then(l.mutations[i], l.actions[ai], params > captures);
        }
    }
    // Each module event the root hears, and the action it runs (LLP 1133.004 D6).
    for m in &file.modules {
        let Some(name) = &m.handler else { continue };
        let Some(&i) = l.action_names.get(name.as_str()) else {
            continue;
        };
        l.b.module_event(
            (&m.extension, &m.package),
            &m.declared,
            l.actions[i],
            &m.raised,
            m.hold,
            m.budget,
        );
    }
    l.tools(file)?;
    l.sequences(&root.sequences, &scope)?;
    // The view, inlined (by `expand`, above).
    let view = &root.view;
    if view.is_empty() {
        return Err(err_one(
            "lower-one-root",
            "the view is empty: the root view is exactly one node",
            root.span,
        ));
    }
    if view.len() != 1 {
        // LLP 1116.018: a message that names no edit lets a repair regroup
        // the screen and drop what does not fit; this one keeps every node.
        let names: Vec<String> = view
            .iter()
            .map(|n| match n {
                Node::Element { tag, .. } => format!("`{tag}`"),
                Node::Use { name, .. } => format!("`{name}`"),
                _ => "a region".into(),
            })
            .collect();
        return Err(err_one(
            "lower-one-root",
            format!(
                "wrap the view's {} top-level nodes ({}) in one `column` to stack them, or one `row` to put them side by side, each node unchanged under it: the root view is exactly one node",
                view.len(),
                names.join(", ")
            ),
            view.get(1).map_or(root.span, Node::span),
        ));
    }
    if !matches!(view[0], Node::Element { .. }) {
        return Err(err_one(
            "lower-root-region",
            "the root of a view is a node; an `if`, `for`, or `match` cannot be the root (LLP 1010 §1: a keyed root could not reorder) — put it inside a `column` or a `main`",
            view[0].span(),
        ));
    }
    if theme::retained::stops_before_view() {
        return Err(Vec::new());
    }
    l.host_transforms = tags::host_transform_recipients(l, view);
    l.nodes(view, None, None, &scope, 0, None)?;
    l.lower_actions(ex, root_types, &scope, true)?;
    if !l.errors.is_empty() {
        // Row slots name regions a refused element may not have lowered.
        return Err(Vec::new());
    }
    l.owned_resource_args(root, ex, &scope)?;
    l.owned_mutations(root, ex, &scope)?;
    l.timers(&root.tasks, ex, &scope)?;
    // Child state (LLP 1017 P4c): each lifted state is initialized where its
    // instance is created — in its owning arm's scope, now that the arms
    // exist, or, for a use outside every region, at the boot render.
    for (i, owner) in ex.owners.iter().enumerate() {
        l.sharing.instance = ex.state_instances[i];
        let state = &root.states[i];
        match *owner {
            Owner::Root => {}
            Owner::Instance => {
                let init = l.expr_code(&state.expr, &scope, 0)?;
                l.b.set_slot_init(l.slots[i], init);
                l.b.set_slot_late(l.slots[i]);
            }
            Owner::Arm { tag, arm } => {
                let (id, arm_scope) =
                    l.arm_scopes
                        .get(&(tag, arm))
                        .cloned()
                        .ok_or_else(|| LowerError {
                            id: "lower-row-slot",
                            message: format!(
                                "child state `{}` names a region that was not lowered",
                                state.name
                            ),
                            span: state.span,
                        })?;
                l.sharing.arm = Some(id);
                let init = l.expr_code(&state.expr, &arm_scope, 0)?;
                l.sharing.arm = None;
                l.b.set_slot_init(l.slots[i], init);
                l.b.set_slot_owner(l.slots[i], id);
            }
        }
    }
    l.bake_texts()?;
    // A refusal said after the elements' (none yet): never a plan beside it.
    if !l.errors.is_empty() {
        return Err(Vec::new());
    }
    // @ref LLP 1121 D10 — the icons a computed source may name.
    for icon in icons::kept() {
        l.b.icon(&icon.name, &icon.sf, &icon.view_box, &icon.path, &icon.svg);
    }
    Ok(())
}

impl<'a> Lowerer<'a> {
    /// The plan type id for a checked type.
    pub(crate) fn ty_id(&mut self, t: &Ty) -> Result<TypesId, LowerError> {
        Ok(match t {
            Ty::Number => self.b.primitive(TypeKind::Number),
            Ty::String => self.b.primitive(TypeKind::String),
            Ty::Enum(e) => {
                if let Some(name) = &e.name {
                    if let Some(id) = self.ty_ids.get(name) {
                        return Ok(*id);
                    }
                    let id = self.b.named_string_enum(name, &e.values);
                    self.ty_ids.insert(name.clone(), id);
                    id
                } else {
                    self.b.string_enum(&e.values)
                }
            }
            Ty::Bool => self.b.primitive(TypeKind::Bool),
            Ty::Unit => self.b.primitive(TypeKind::Unit),
            Ty::Option(inner) => {
                let e = self.ty_id(inner)?;
                self.b.option(e)
            }
            Ty::List(inner) => {
                let e = self.ty_id(inner)?;
                self.b.list(e)
            }
            Ty::Record(name) => {
                if let Some(id) = self.ty_ids.get(name) {
                    return Ok(*id);
                }
                let fields = self
                    .types
                    .shapes
                    .map
                    .get(name)
                    .map_or(&[][..], Vec::as_slice);
                let fields = self.event_fields.select(name, fields).to_vec();
                let mut resolved = Vec::new();
                for (fname, fty) in &fields {
                    resolved.push((fname.clone(), self.ty_id(fty)?));
                }
                let refs: Vec<(&str, TypesId)> =
                    resolved.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                let id = self.b.record(name, &refs);
                self.ty_ids.insert(name.clone(), id);
                id
            }
            Ty::Action(_) | Ty::Unknown => {
                return err(
                    "lower-unlowerable-type",
                    format!("`{t}` has no plan type"),
                    Span::default(),
                )
            }
        })
    }

    pub(crate) fn expr_code(
        &mut self,
        e: &Expr,
        scope: &Scope,
        locals: u16,
    ) -> Result<Code, LowerError> {
        self.typed_code(e, scope, locals).map(|(code, _)| code)
    }

    /// A code body and the type of the value it leaves.
    pub(crate) fn typed_code(
        &mut self,
        e: &Expr,
        scope: &Scope,
        locals: u16,
    ) -> Result<(Code, Ty), LowerError> {
        let mut asm = Asm::new();
        let mut locals = locals;
        let ty = expr::compile(self, &mut asm, e, scope, &mut locals)?;
        Ok((self.b.code(asm), ty))
    }

    /// Lower sibling nodes under (`parent`, `arm`); `parent_tag` is the
    /// nearest enclosing element's tag (a region does not change it).
    #[allow(clippy::too_many_arguments)]
    fn node(
        &mut self,
        n: &Node,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        match n {
            Node::Element { panel, span, .. } => {
                let step = self
                    .prepare_element(n, parent, arm, order, scope, locals, parent_tag)
                    .map_err(|e| native::name_the_fix(n, e))?;
                self.lower_element_children(
                    step,
                    panel.map(|tag| (tag, *span)),
                    arm,
                    scope,
                    locals,
                    parent_tag,
                )
            }
            Node::Use { name, span, .. } => err(
                "lower-uninlined-use",
                format!("component `{name}` was not inlined"),
                *span,
            ),
            Node::Children { span } => err(
                "lower-uninlined-use",
                "`children` is inlined away before lowering",
                *span,
            ),
            Node::When {
                tag,
                cond,
                then,
                otherwise,
                ..
            } => self.lower_when(
                *tag,
                cond,
                parent,
                arm,
                order,
                scope,
                locals,
                |l, arm, inner, index| {
                    let children = [then, otherwise][index];
                    l.nodes(children, None, Some(arm), inner, locals, parent_tag)
                },
            ),
            Node::Each {
                tag,
                var,
                index,
                list,
                key,
                body,
                ..
            } => {
                let (subject, list_ty) = self.typed_code(list, scope, locals)?;
                let mut inner = scope.clone();
                inner.push_each_of(var, index.as_deref(), list_ty);
                let key = self.expr_code(key, &inner, locals)?;
                let (region, arms) =
                    self.b
                        .region(RegionKind::Each, parent, arm, order, subject, key, 1);
                if let Some(&step) = self.source_places.and_then(|ex| ex.each_steps.get(tag)) {
                    self.b
                        .set_region_place(region, exact_plan::PlaceStepsId(step));
                }
                if let Some(sites) = &mut self.sites {
                    sites.region(*tag);
                }
                let origin = self.list_item_origin(list, scope);
                self.arm_scopes.insert((*tag, 0), (arms[0], inner.clone()));
                self.under_region_origin(origin, |l| {
                    l.under_view_binding(var, None, |l| {
                        let shadow = |l: &mut Self| {
                            l.under_repeat(n.scoped_child_lists()[0].1, |l| {
                                l.nodes(body, None, Some(arms[0]), &inner, locals, parent_tag)
                            })
                        };
                        match index.as_deref() {
                            Some(idx) => l.under_view_binding(idx, None, shadow),
                            None => shadow(l),
                        }
                    })
                })
            }
            Node::Match {
                tag,
                subject,
                some: (name, body),
                none,
                ..
            } => {
                let (code, subject_ty) = self.typed_code(subject, scope, locals)?;
                let unit = self.b.constant(&Value::Unit);
                let (_r, arms) =
                    self.b
                        .region(RegionKind::Match, parent, arm, order, code, unit, 2);
                if let Some(sites) = &mut self.sites {
                    sites.region(*tag);
                }
                let mut inner = scope.clone();
                inner.push_some_of(name, subject_ty);
                let origin = self.option_item_origin(subject, scope);
                self.arm_scopes.insert((*tag, 0), (arms[0], inner.clone()));
                self.under_region_origin(origin, |l| {
                    l.under_view_binding(name, Some(subject), |l| {
                        l.under_bindings(n.scoped_child_lists()[0].1, |l| {
                            l.nodes(body, None, Some(arms[0]), &inner, locals, parent_tag)
                        })
                    })
                })?;
                let mut none_scope = scope.clone();
                none_scope.push_none();
                self.arm_scopes
                    .insert((*tag, 1), (arms[1], none_scope.clone()));
                self.under_region_origin(routes::RegionOrigin::None, |l| {
                    l.nodes(none, None, Some(arms[1]), &none_scope, locals, parent_tag)
                })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn attr(
        &mut self,
        tag: &str,
        control: Option<&str>,
        a: &Attr,
        scope: &Scope,
        locals: u16,
        bindings: &mut Vec<BindingsRow>,
        handlers: &mut Vec<(EventKind, exact_plan::ActionsId, Vec<Code>)>,
        surface: &mut Option<exact_plan::SurfacesId>,
        font: &[FontUse],
        whole: bool,
    ) -> Result<(), LowerError> {
        match a.name.as_str() {
            "decorations" => return self.bind_decorations(tag, a, scope, locals, bindings),
            "atoms" => return self.bind_atoms(a, scope, locals, bindings),
            "atomFaces" => return self.bind_atom_faces(a, scope, locals, bindings),
            "keep-mounted" => return self.bind_keep_mounted(a, scope, locals, bindings),
            _ => {}
        }
        if let Some((row, css)) = anchor_inset::row(a) {
            bindings.push(style_row(row, self.b.constant(&Value::str(css)), true));
            return Ok(());
        }
        if let Some(pair) = logical_sides::pair(&a.name) {
            let marked = self.b.constant(&Value::str("logical"));
            bindings.push(style_row(pair.rows()[2], marked, a.written));
        }
        let Some(mut target) = handlers::swipe::attr_valued(tag, a) else {
            return Err(unknown_attr(tag, a));
        };
        // A reset that writes no row (`tags::attr_valued`).
        if matches!(target, tags::AttrTarget::Styles([])) {
            return Ok(());
        }
        crate::var_tokens::carried(a, self.var_tokens)?;
        // @ref LLP 1021 §5.3, LLP 1133.025 D11 item 4 — stable menu ids,
        // never localized titles.
        if a.name == "-exact-menu" {
            menus::check_menu_placement(tag, a)?;
        }
        // HTML's global `title` on any element but `head`: advisory text, the
        // platform's tooltip (studio diary R24); `head`'s is the document's.
        if a.name == "title" && tag != "head" {
            target = tags::AttrTarget::Prop(exact_kernel::PropId::Title);
        }
        // @ref LLP 1024 D1 — `load` and `message` are a module's too.
        let module = native::is_module_tag(tag) && a.name != "sandbox";
        if (tag != "iframe"
            && matches!(a.name.as_str(), "sandbox" | "load" | "message")
            && !(tag == "canvas" && a.name == "message")
            && !(tag == "image" && a.name == "load")
            && !module)
            || (!matches!(tag, "iframe" | "video" | "audio") && a.name == "src")
        {
            // HTML's `img src`: an `image`'s source is its argument.
            if tag == "image" && a.name == "src" {
                return err(
                    "lower-attr-tag",
                    "write the source as the image's first argument, `image url`: an `image` takes no `src`",
                    a.span,
                );
            }
            return err(
                "lower-attr-tag",
                format!(
                    "`{}` belongs to {}, not `{tag}`",
                    a.name,
                    match a.name.as_str() {
                        "message" => "`iframe` or `canvas`",
                        "load" => "`iframe`, `image` or a native module",
                        _ => "`iframe`",
                    }
                ),
                a.span,
            );
        }
        // An SVG element's own attribute (a filter primitive's `mode`, `in`,
        // `values`…) does nothing on a box: refused by name rather than kept
        // as a prop no host reads (feed F19: CSS `order` once landed here).
        let svg_tag = svg::is_element(tag) || matches!(tag, "svg" | "text" | "tspan");
        if !svg_tag && !module && svg::svg_only_prop(&a.name) {
            return err(
                "lower-attr-tag",
                format!(
                    "`{}` is an SVG element's attribute; it does nothing on `{tag}`{}",
                    a.name,
                    lint::react_native(&a.name).unwrap_or_default()
                ),
                a.span,
            );
        }
        if let Some(why) = shorthands::text_box_trim_refusal(&a.name, tag, module)
            .or_else(|| fields::part_refusal(&a.name, tag, control))
        {
            return err("lower-attr-tag", why, a.span);
        }
        if a.name == "alt" && tag != "image" {
            return err(
                "lower-attr-tag",
                format!("`alt` belongs to `image`, not `{tag}`; another element's accessible name is `aria-label`"),
                a.span,
            );
        }
        if a.name == "selected-image" {
            if tag != "image" {
                return err(
                    "lower-attr-tag",
                    format!("`selected-image` belongs to `image`, not `{tag}`: it is the picture a tab bar draws for that image while its tab is selected"),
                    a.span,
                );
            }
            // A tab's selected picture is a bundled raster the platform decodes
            // as an image, so a symbol, an SVG or a remote URL names none.
            if let Some(error) = bundled::selected_image_refusal(&a.name, &a.value) {
                return Err(error);
            }
        }
        if a.name == "decoding" && tag != "image" {
            return err(
                "lower-attr-tag",
                format!("`decoding` belongs to `image`, not `{tag}`"),
                a.span,
            );
        }
        if !svg_tag && !module && a.name == "mask" {
            return err(
                "lower-attr-tag",
                "`mask` masks SVG elements so far; a box takes `mask-image` (a gradient)",
                a.span,
            );
        }
        // @ref LLP 1048.003 D1 — a document's metadata, and nothing else.
        let head_field =
            tags::HEAD_FIELDS.contains(&a.name.as_str()) && !(a.name == "title" && tag != "head");
        if head_field != (tag == "head") {
            return err(
                "lower-attr-tag",
                if head_field {
                    format!("`{}` belongs to `head`, not `{tag}`", a.name)
                } else {
                    format!(
                        "`head` takes only {}; `{}` is not one",
                        tags::HEAD_FIELDS.join(", "),
                        a.name
                    )
                },
                a.span,
            );
        }
        if a.name == "document" && tag != "scroll" {
            return err(
                "lower-attr-tag",
                format!("`document` belongs to `scroll`, not `{tag}`"),
                a.span,
            );
        }
        // The page's HTTP status, known at compile time: a not-found view's
        // 404 or 410, or a view of failed data's 503 (LLP 1048.003 D1, LLP
        // 1048.000 D11).
        if a.name == "status"
            && !matches!(a.value, Expr::Number(n, _) if n == 404.0 || n == 410.0 || n == 503.0)
        {
            return err(
                "lower-attr-value",
                "`status` is 404, 410 or 503, as a literal: the page answers with it",
                a.span,
            );
        }
        // A page names each of its other languages once: a literal `languages` that names one twice (in any case) is
        // refused, and a computed one keeps the first (runner/src/head.rs `Head::languages`).
        if a.name == "languages" && tag == "head" {
            if let Expr::Str(text, _) = &a.value {
                let words: Vec<&str> = text
                    .split(|c: char| c.is_ascii_whitespace())
                    .filter(|word| !word.is_empty())
                    .collect();
                let mut seen: Vec<&str> = Vec::new();
                for pair in words.chunks_exact(2) {
                    if seen.iter().any(|language| language.eq_ignore_ascii_case(pair[0])) {
                        return err(
                            "lower-attr-value",
                            format!("`languages` names `{}` twice: each language has one URL", pair[0]),
                            a.span,
                        );
                    }
                    seen.push(pair[0]);
                }
            }
        }
        // @ref LLP 1064 D6 — a native field shows its value as typed.
        if a.name == "text-transform" && matches!(tag, "input" | "textarea") {
            return err(
                "lower-attr-tag",
                format!("`text-transform` does not apply to `{tag}`: a field shows what was typed on every host (the web's form controls reset it too); transform the value instead"),
                a.span,
            );
        }
        if !matches!(tag, "text" | "input" | "textarea") && a.name == "selectionchange" {
            return err(
                "lower-attr-tag",
                format!("`selectionchange` belongs to `text`: it reports the part of the reader's text selection inside one paragraph, not `{tag}`"),
                a.span,
            );
        }
        // @ref LLP 1045 D3 — `none` or `markdown`, styling a `text`'s or a
        // `textarea`'s own string; another word did nothing (notes #1).
        if a.name == "markup" {
            if !matches!(tag, "text" | "textarea") {
                let message = format!("`markup` belongs to `text` (the reader) or `textarea` (the editor), not `{tag}`");
                return err("lower-attr-tag", message, a.span);
            }
            if matches!(&a.value, Expr::Str(s, _) if s != "markdown" && s != "none") {
                return err(
                    "lower-attr-value",
                    "`markup` is \"markdown\" or \"none\"",
                    a.span,
                );
            }
        }
        match target {
            tags::AttrTarget::Shorthand => {
                self.bind_shorthand(a, scope, locals, font, bindings, whole)?
            }
            tags::AttrTarget::Flex => self.bind_flex(a, scope, locals, font, bindings, whole)?,
            tags::AttrTarget::Styles(rows) => {
                let fallback = values::fallback_tokens(a, rows)?;
                let unchanged_fallback = matches!(fallback, std::borrow::Cow::Borrowed(_));
                let a = &*fallback;
                if rows == [StyleId::FontFamily] {
                    if self.family_token(a, scope, locals, bindings)? {
                        return Ok(());
                    }
                    let stacks = self.family_stacks(&a.value)?;
                    let (code, ty) = self.typed_code(&stacks, scope, locals)?;
                    // Validated literal choices contain stack ids or string clears.
                    let literal = Self::literal_family_arms(&a.value);
                    if !ty.is_string()
                        && !(literal && matches!(ty, Ty::Number | Ty::Unknown))
                        && !matches!(ty, Ty::Option(ref inner) if inner.is_string())
                    {
                        return err("lower-attr-type", "`font-family` needs a string", a.span);
                    }
                    self.enum_family_bundled(&ty, a.span)?;
                    bindings.push(style_row(StyleId::FontFamily, code, a.written));
                    return Ok(());
                }
                // CSS's one-to-four-value box shorthands: a binding a side.
                if values::four_sided(rows) {
                    let authored_ok =
                        whole && unchanged_fallback && a.written && !a.name.starts_with("::");
                    if self.bind_four_sided(a, rows, scope, locals, font, bindings, authored_ok)? {
                        return Ok(());
                    }
                }
                // @ref LLP 1121 D3 — a duration or easing token is written into its `transition` or
                // `animation` before the codec reads it (the loader wrote a literal's in; this is an
                // expansion's), and a length token into grid tracks.
                let motion_written = rows
                    .iter()
                    .any(|r| {
                        matches!(
                            r,
                            StyleId::Transition
                                | StyleId::PressTransition
                                | StyleId::Animation
                                | StyleId::ExitAnimation
                                | StyleId::ViewTransitionNew
                                | StyleId::ViewTransitionOld
                                | StyleId::LayoutTransition
                        )
                    })
                    .then(|| {
                        crate::motion::attrs(
                            std::slice::from_ref(a),
                            &crate::theme::motion_tokens(),
                        )
                    })
                    .flatten();
                let grid_written = motion_written
                    .is_none()
                    .then(|| values::grid_tokens(a, rows).map(|g| vec![g]))
                    .flatten();
                let authored_map = grid_written
                    .as_ref()
                    .map(|_| theme::authored_literals_in(&a.value));
                let orig = a;
                let a = motion_written
                    .as_ref()
                    .or(grid_written.as_ref())
                    .map_or(a, |m| &m[0]);
                let (code, ty) = self.typed_code(&a.value, scope, locals)?;
                let pressed = (rows.contains(&StyleId::PressTranslate)
                    && !matches!(a.value, Expr::Str(..)))
                .then(|| crate::lint::press_translation_arms(a, self.root, scope));
                let authored_ok = whole
                    && unchanged_fallback
                    && motion_written.is_none()
                    && pressed.is_none()
                    && orig.written
                    && !orig.name.starts_with("::");
                let mut errs = Vec::new();
                values::check_style_all(
                    pressed.as_ref().unwrap_or(a),
                    rows,
                    &ty,
                    font,
                    scope,
                    &self.types.shapes,
                    authored_map.as_ref(),
                    &|s, raw| authored_ok && self.is_authored_literal(s, raw),
                    &mut errs,
                );
                if !errs.is_empty() {
                    self.errors.extend(errs);
                    return Ok(());
                }
                for &row in rows {
                    bindings.push(style_row(row, code, a.written));
                }
            }
            tags::AttrTarget::InvertedBoolProp(prop) => {
                // `not value`, compiled from the value itself.
                let (mut asm, mut depth) = (Asm::new(), locals);
                let ty = expr::compile(self, &mut asm, &a.value, scope, &mut depth)?;
                asm.simple(exact_plan::Opcode::Not);
                let code = self.b.code(asm);
                values::check_prop_value(&a.name, &a.value, a.span, prop, &ty)?;
                bindings.push(prop_row(prop, code, a.written));
            }
            tags::AttrTarget::Prop(prop) => {
                let glass;
                values::check_numeric_prop(a, prop, scope, &self.types.shapes)?;
                let aria_bool = values::aria_bool_literal(&a.name, prop, &a.value);
                let value = if prop == exact_kernel::PropId::GlassGroup {
                    glass = values::glass_group(&a.value)?;
                    &glass
                } else if prop == exact_kernel::PropId::IntersectMargin {
                    glass = crate::intersect::margin(&a.value, a.span)?;
                    &glass
                } else if let Some(text) = values::split_literal(prop, &a.value) {
                    glass = text;
                    &glass
                // @ref LLP 1116.007 D3.1 — a symbol by another spelling is its role.
                } else if let Some(role) = matches!(
                    prop,
                    exact_kernel::PropId::ImageSource | exact_kernel::PropId::TipImage
                )
                .then(|| symbols::roles(&a.value))
                .flatten()
                {
                    glass = role;
                    &glass
                } else if tag == "input" && prop == exact_kernel::PropId::Type {
                    glass = controls::fold_input_type_expr(&a.value);
                    &glass
                } else {
                    aria_bool.as_ref().unwrap_or(&a.value)
                };
                let (mut asm, mut depth) = (Asm::new(), locals);
                let mut ty = expr::compile(self, &mut asm, value, scope, &mut depth)?;
                // @ref LLP 1125 D8 — `midiinputs=[…]` as the prop carries it, joined by newlines.
                if prop == exact_kernel::PropId::MidiInputs
                    && matches!(&ty, Ty::List(t) if matches!(**t, Ty::String | Ty::Enum(_) | Ty::Unknown))
                {
                    asm.str(self.b.str("\n"));
                    asm.call(exact_plan::Stdlib::Join);
                    ty = Ty::String;
                }
                self.lower_transfer_prop(
                    prop, value, a.span, scope, locals, &mut asm, &mut depth, &mut ty,
                )?;
                values::check_prop_value(&a.name, value, a.span, prop, &ty)?;
                // ARIA's word-valued states; a bool is written as `true`/`false` (options stay typed for the bridge).
                if values::aria_words(prop).is_some_and(|(_, w)| values::aria_takes_bool(w))
                    && ty == Ty::Bool
                {
                    asm.call(exact_plan::Stdlib::ToString);
                }
                // An enumerated attribute whose IDL attribute is a bool takes
                // one, as its words (shop diary F7).
                if let (Ty::Bool, Some((yes, no))) = (&ty, values::bool_words(prop)) {
                    let word = |w: &str| Box::new(Expr::Str(w.into(), a.span));
                    let words = Expr::Ternary(Box::new(value.clone()), word(yes), word(no), a.span);
                    (asm, depth) = (Asm::new(), locals);
                    expr::compile(self, &mut asm, &words, scope, &mut depth)?;
                }
                let code = self.b.code(asm);
                bindings.push(prop_row(prop, code, a.written));
            }
            tags::AttrTarget::Surface => {
                *surface = Some(self.lower_surface_attr(tag, a, scope, locals)?);
            }
            tags::AttrTarget::Handler(event) => {
                self.handler(tag, event, control, a, scope, locals, handlers)?;
            }
            tags::AttrTarget::MediaMetadata => self.media_metadata(a, scope, locals, bindings)?,
            tags::AttrTarget::DataTransfer => self.data_transfer(a, scope, locals, bindings)?,
        }
        Ok(())
    }
}
