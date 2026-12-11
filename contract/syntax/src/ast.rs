//! The abstract syntax tree.
pub use crate::colours::{ColorProfileDecl, DesignSource, ThemeDecl};
pub use crate::tap::TapForm;
pub use crate::test_steps::{
    DragLeg, DuringOp, FetchCheck, LayoutOperand, StateComparison, StateOperand, Step, TestDecl,
    TicketAnswer,
};
use crate::Span;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
/// Identifier ranges that are distinct from their AST construct's diagnostic
/// span, and the names scoping replaced. Compiler tooling and diagnostics
/// consume these; they never enter an executable plan.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NameSpans {
    /// Declaration, local binding, or target name, keyed by its construct.
    pub names: BTreeMap<Span, Span>,
    /// Data source name in a resource or send, keyed by its construct.
    pub sources: BTreeMap<Span, Span>,
    /// The authored name scoping replaced with a program-unique name (module
    /// source, style declaration, or `class=` arm), keyed by its construct.
    pub written: BTreeMap<Span, String>,
    /// Authored view ranges for focused symbol lookups, keyed by control
    /// keyword, attribute name or positional expression span.
    pub view_ranges: BTreeMap<Span, (Span, Span)>,
    /// Authored margin values for diagnostics on windowed flow roots.
    pub margin_values: BTreeMap<Span, (Span, Box<str>)>,
    /// Style-row attribute spans whose literal text was rewritten from `var(...)`.
    pub var_rewritten: BTreeSet<Span>,
}
impl NameSpans {
    /// The exact identifier range, or the construct when it already names a token.
    pub fn name(&self, span: Span) -> Span {
        self.names.get(&span).copied().unwrap_or(span)
    }
}
/// A name a refused declaration or member declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hidden {
    /// The name, as written.
    pub name: String,
    /// The word that declared it (`fn`, `state`, `action`), or `use` for a
    /// name a refused `use` line imported.
    pub kind: String,
    /// The component whose member it named; `None` for a declaration.
    pub component: Option<String>,
    /// The first and last lines of that component, where alone its member's
    /// name is read; `None` for a declaration, and for a member of a
    /// component some of whose members are in another file.
    pub lines: Option<(u32, u32)>,
}

/// One source file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct File {
    /// Identifier ranges for navigation, and the names scoping replaced.
    pub names: NameSpans,
    /// The app's router declaration. @ref LLP 1038 D2/D3.
    pub routes: Option<RoutesDecl>,
    /// `use … from "…"` declarations, in order (LLP 1017 P8); resolved by
    /// the driver, which scopes each file's names (LLP 1091).
    pub uses: Vec<UseDecl>,
    /// `font "Name"` declarations, in order (LLP 1019 D1).
    pub fonts: Vec<FontDecl>,
    /// `sound "assets/…wav"` declarations, in order (LLP 1096 D1).
    pub sounds: Vec<SoundDecl>,
    /// `shape` declarations, in order. Each `enum` adds a shape of its own
    /// name and one for each variant, which [`crate::sums::elaborate`] fills
    /// once the files are merged.
    pub shapes: Vec<ShapeDecl>,
    /// `enum` declarations of quoted strings, in order (#2290).
    pub enums: Vec<EnumDecl>,
    /// `enum` declarations of variants, in order: tagged unions (sum types).
    pub sums: Vec<SumDecl>,
    /// `style` declarations, in order (LLP 1017 P6).
    pub styles: Vec<StyleDecl>,
    /// Named textarea decoration rows (LLP 1114.007).
    pub decorations: Vec<StyleDecl>,
    /// Loaded files' visible decoration aliases, by source identity.
    pub decoration_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// `atom` declarations: the inline atoms' source forms (LLP 1045.000 D3).
    pub atoms: Vec<StyleDecl>,
    /// Loaded files' visible atom aliases, by source identity.
    pub atom_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// `keyframes` declarations, in order (LLP 1055 D5): CSS `@keyframes`,
    /// scoped to their file as in CSS Modules (LLP 1091 D5).
    pub keyframes: Vec<KeyframesDecl>,
    /// `timeline` declarations, in order (LLP 1055.002 D1): clock timelines
    /// that `animation-timeline=Name` puts animations on.
    pub timelines: Vec<TimelineDecl>,
    /// `color-profile` declarations, in order (LLP 1100 D3).
    pub color_profiles: Vec<ColorProfileDecl>,
    /// The app's `theme` (LLP 1095 D4): the root file's only.
    pub theme: Option<ThemeDecl>,
    /// The app's design, `app.forma` (LLP 1121 D2), set by the driver.
    pub design: Option<DesignSource>,
    /// Whether default design discovery searched for `app.forma` beside the
    /// entry (`app.contract`), set by the driver.
    pub design_searched: bool,
    /// The designs of the packages the app's sources link (LLP 1121 D11),
    /// each `<name>.forma` beside its package's entry, set by the driver.
    pub package_designs: Vec<DesignSource>,
    /// The identities of the exported library components (LLP 1139 D0):
    /// each component a private package that ships a design declares in
    /// its entry, or re-exports there; set by the driver.
    pub library: Vec<String>,
    /// The names of the app's library packages (LLP 1139 D0): each linked
    /// package that is `"private": true` and ships a design; set by the
    /// driver.
    pub library_packages: Vec<String>,
    /// `fn` declarations, in order (LLP 1017 P5).
    pub fns: Vec<FnDecl>,
    /// `source` declarations (LLP 1162.001): the root file's only.
    pub sources: Vec<SourceDecl>,
    /// Native modules' sources and sends, read from packages (LLP 1133.001).
    pub modules: Vec<crate::ModuleDecl>,
    /// `test` declarations, in order (LLP 1017 P7) — normally in a file of
    /// their own beside the app, `app.test.contract`.
    pub tests: Vec<TestDecl>,
    /// Properties checked against test observations, never compiled.
    pub properties: Vec<PropertyDecl>,
    /// A test file's launch lines (`size`, `epoch`, `time-zone`, `locale`,
    /// `seed`, `before data`), which every test in the file opens with unless it names its
    /// own (habits F7, calendar F13).
    pub launch: Vec<Step>,
    /// `component` declarations, in order. The first is the root.
    pub components: Vec<Component>,
    /// A members file's `members Name` block (LLP 1091.002 D2): members of
    /// the component `Name`, which lists this file.
    pub members: Option<Component>,
    /// Refusals left to the loader (LLP 1091.002).
    pub deferred: Vec<crate::members::Deferred>,
}
impl Component {
    /// Whether a use's argument or a `provide` is `name` or `name(args)` for
    /// a `name` that `named` accepts: how the components this one uses come
    /// to call its actions.
    pub fn hands_on(&self, named: impl Fn(&str) -> bool) -> bool {
        let names = |e: &Expr| matches!(e, Expr::Ident(n, _) | Expr::Call(n, ..) if named(n));
        self.provides
            .iter()
            .chain(&self.exposes)
            .any(|p| names(&p.expr))
            || Node::walk(&self.view).any(
                |n| matches!(n, Node::Use { args, .. } if args.iter().any(|a| names(&a.value))),
            )
    }
}

impl File {
    /// For each component, whether it is the selected one or is placed by
    /// the view of one that is reached.
    pub fn component_tree(&self, root: usize) -> Vec<bool> {
        let components: BTreeMap<_, _> = self
            .components
            .iter()
            .enumerate()
            .map(|(i, c)| (c.name.as_str(), i))
            .collect();
        let mut reached = vec![false; self.components.len()];
        let mut next = vec![root];
        while let Some(i) = next.pop() {
            if std::mem::replace(&mut reached[i], true) {
                continue;
            }
            next.extend(
                Node::walk(&self.components[i].view).filter_map(|node| match node {
                    Node::Use { name, .. } => components.get(name.as_str()).copied(),
                    _ => None,
                }),
            );
        }
        reached
    }

    /// Keep the selected component and every component placed by its view.
    pub fn retain_component_tree(&mut self, root: usize) {
        let mut keep = self.component_tree(root).into_iter();
        self.components.retain(|_| keep.next().unwrap());
    }

    /// Describe an unknown component and the merged declarations in source order.
    /// Only refusal paths call this; valid uses allocate no diagnostic list.
    pub fn unknown_component_message(&self, name: &str) -> String {
        let names = self
            .components
            .iter()
            .map(|component| format!("`{}`", component.name))
            .collect::<Vec<_>>()
            .join(", ");
        let choices = if names.is_empty() {
            "no components are declared".to_owned()
        } else {
            format!("declared components: {names}")
        };
        format!("unknown component `{name}`; {choices}")
    }
}
/// `routes <slot>` with rows in declaration order. @ref LLP 1038 D2.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutesDecl {
    /// The root slot filled at launch.
    pub slot: String,
    /// Table-level policy fields (`external=`, `fallback=`; LLP 1038 D2).
    pub fields: Vec<Attr>,
    /// The table, flattened from indentation.
    pub rows: Vec<RouteDecl>,
    /// Where.
    pub span: Span,
}
/// One route line. Parent indices refer to earlier rows of the same table.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteDecl {
    /// Route name, or `notfound` for the fallback.
    pub name: String,
    /// Absolute pattern; empty for `notfound`.
    pub pattern: String,
    /// Enclosing route, if any.
    pub parent: Option<usize>,
    /// A tab root.
    pub tab: bool,
    /// The bare fallback line.
    pub notfound: bool,
    /// Policy fields after the pattern, `render=build activate=idle`, as
    /// written (LLP 1048.003 D5); lowering reads them.
    pub fields: Vec<Attr>,
    /// Where.
    pub span: Span,
}
/// A declared font family: its faces, each one file at a weight or a weight
/// range, and a style.
#[derive(Debug, Clone, PartialEq)]
pub struct FontDecl {
    /// The Contract alias; hosts bind this name to these bytes.
    pub name: String,
    /// Its faces.
    pub faces: Vec<FontFaceDecl>,
    /// Where.
    pub span: Span,
}
/// A declared sound (LLP 1096 D1): a WAV under the app's `assets/`, which
/// `playSound` and `playSounds` name by its path.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundDecl {
    /// App-relative WAV source, as `playSound` names it.
    pub source: String,
    /// Where.
    pub span: Span,
}
/// One face in a [`FontDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceDecl {
    /// CSS weights 1–1000, low and high, as `@font-face`'s `font-weight`
    /// descriptor: one weight is both. `None` is the descriptor's `auto`, the
    /// file's own range (`font "Name" = "path"`).
    pub weight: Option<[u16; 2]>,
    /// Italic, rather than normal.
    pub italic: bool,
    /// App-relative TTF, OTF or WOFF2 source.
    pub source: String,
    /// Where.
    pub span: Span,
}
/// A property in a test file (LLP 1148 D1).
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyDecl {
    /// Declaration location.
    pub span: Span,
    /// When this property is checked.
    pub kind: PropertyKind,
    /// Authored name; for `never refuses`, the action's name.
    pub name: String,
    /// Predicates in source order.
    pub lines: Vec<PropertyLine>,
    /// For `after` and `never refuses`, the expanded root's names of the
    /// action named: the name as written, until the app resolves a child's
    /// `Component.action` to the action of each of its instances.
    pub actions: Vec<String>,
}
/// The observations a property quantifies over.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyKind {
    /// Every printed configuration.
    Always,
    /// An input committing this handler, followed by its landing.
    After(String),
    /// A clock advance or an independent landing.
    Clock,
    /// Every attempted commit of the named action.
    NeverRefuses,
}
/// One predicate and its authored location.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyLine {
    /// Line location.
    pub span: Span,
    /// Parsed predicate.
    pub form: PropertyForm,
}
/// A property line's parsed form.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyForm {
    /// A whole root state or derive value.
    Hold {
        /// Bare root name.
        name: String,
        /// Test of its observation.
        test: PropertyTest,
    },
    /// Every changed root slot belongs to this set; empty means `writes none`.
    OnlyWrites(Vec<String>),
    /// A host command emitted by the step or pair.
    Command {
        /// Command name.
        name: String,
        /// Literal arguments in order.
        args: Vec<PropertyValue>,
    },
}
/// A literal in the property vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// A binary64 number.
    Number(f64),
    /// A string.
    String(String),
    /// A boolean.
    Bool(bool),
    /// An absent option.
    None,
    /// Any present option; admitted only in `in`.
    Some,
    /// An empty list.
    EmptyList,
}
/// A test of one value, optionally against its previous observation.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyTest {
    /// Exact printed value.
    Equal(PropertyValue),
    /// Exact previous printed value.
    Old,
    /// Previous number plus this number, in binary64.
    Add(f64),
    /// Previous number minus this number, in binary64.
    Subtract(f64),
    /// Negation of the previous boolean.
    NotOld,
    /// Membership by value or option kind.
    In(Vec<PropertyValue>),
    /// IEEE greater than or equal.
    AtLeast(f64),
    /// IEEE less than or equal.
    AtMost(f64),
    /// A finite integer.
    Whole,
    /// Once this value is seen, the next observation retains it.
    Stays(PropertyValue),
}
/// `fn name(param: type, …): type = expr` — a pure function written in
/// Contract: one expression over its parameters and the roster, expanded
/// inline wherever it is called (LLP 1017 P5). No recursion, no loops, no
/// state: the escape for a price string or a palette choice, not for a
/// traversal, which is the data crate's.
#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    /// The name.
    pub name: String,
    /// Typed parameters.
    pub params: Vec<Param>,
    /// The declared result type.
    pub ret: TypeExpr,
    /// The body, one expression.
    pub body: Expr,
    /// Where.
    pub span: Span,
}
/// `source name(param: type, …) as shape T` and its request's lines (LLP
/// 1162.001 D1): a source the runner answers with one HTTP request.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceDecl {
    /// The source's name, which a `resource` or a `send` calls.
    pub name: String,
    /// Typed parameters.
    pub params: Vec<Param>,
    /// The answer's shape.
    pub shape: TypeExpr,
    /// The request's lines, in order, as written; lowering reads them.
    pub lines: Vec<SourceLine>,
    /// Where.
    pub span: Span,
}
/// One line of a `source`: a key (`url`, `method`, `header`, `body`,
/// `graphql`, `pointer`) and its words, each a string literal's text or a
/// bare word.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceLine {
    /// The key.
    pub key: String,
    /// Its words.
    pub words: Vec<String>,
    /// Where.
    pub span: Span,
}
/// `use A, B as C from "./file.contract"` — declarations of another Contract
/// file, named one by one, each optionally renamed in this file (LLP 1017 P8,
/// LLP 1091 D1/D2); never anything else (`contract-no-imports`).
#[derive(Debug, Clone, PartialEq)]
pub struct UseDecl {
    /// The names, in order; at least one.
    pub names: Vec<UseName>,
    /// The file, relative to this one.
    pub path: String,
    /// Where.
    pub span: Span,
}
/// One name a `use` brings: `Card`, or `Card as UiCard`.
#[derive(Debug, Clone, PartialEq)]
pub struct UseName {
    /// The declaration's name in the used file.
    pub name: String,
    /// The name in this file, when `as` renames it.
    pub alias: Option<String>,
    /// The declaration's name as written.
    pub span: Span,
}
impl UseName {
    /// The name this file reads it by.
    pub fn local(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}
/// `style Name` with lines of `attr=literal` — a named set of style rows a
/// node applies with `class=Name`; its own attributes win (LLP 1017 P6).
#[derive(Debug, Clone, PartialEq)]
pub struct StyleDecl {
    /// The name.
    pub name: String,
    /// The rows, as attributes with literal values.
    pub attrs: Vec<Attr>,
    /// Where.
    pub span: Span,
}
/// `keyframes Name`: CSS `@keyframes` (LLP 1055 D5).
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframesDecl {
    /// The name `animation-name` refers to.
    pub name: String,
    /// The keyframes, in source order.
    pub frames: Vec<KeyframeDecl>,
    /// Where.
    pub span: Span,
}
/// `timeline Name`: a clock timeline (LLP 1055.002 D1). Every animation on
/// it starts in step with the others.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineDecl {
    /// The name `animation-timeline` refers to.
    pub name: String,
    /// Where.
    pub span: Span,
}
/// One line of a `keyframes` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeDecl {
    /// Selectors as percentages: `from` is 0, `to` is 100.
    pub selectors: Vec<f64>,
    /// The values, literal.
    pub attrs: Vec<Attr>,
    /// Where.
    pub span: Span,
}
/// `shape Name` with its fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeDecl {
    /// The name.
    pub name: String,
    /// Fields in declaration order.
    pub fields: Vec<Field>,
    /// Where it was declared.
    pub span: Span,
}
/// `enum Name` with its quoted string members in declaration order (#2290).
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    /// The name.
    pub name: String,
    /// Members in declaration order, each with its span.
    pub values: Vec<(String, Span)>,
    /// Where it was declared.
    pub span: Span,
}
/// `enum Name` with its variants: a value is one variant, holding that
/// variant's fields.
#[derive(Debug, Clone, PartialEq)]
pub struct SumDecl {
    /// The name, a shape's as the loader scopes it.
    pub name: String,
    /// Variants in declaration order.
    pub variants: Vec<Variant>,
    /// Where it was declared.
    pub span: Span,
    /// Whether [`crate::sums::elaborate`] has written it as shapes.
    pub elaborated: bool,
}
/// One variant of an `enum`: a capitalized name and its fields, none for a
/// variant that carries no data.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    /// The name, a shape's as the loader scopes it.
    pub name: String,
    /// The name as declared, which the enum's tag and field keep.
    pub declared: String,
    /// Fields in declaration order.
    pub fields: Vec<Field>,
    /// Where.
    pub span: Span,
}
/// One shape field.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: TypeExpr,
    /// Where.
    pub span: Span,
}
/// A written type: `number`, `string`, `bool`, a shape name, `option<T>`, `T[]`.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    /// A finite string vocabulary, `enum<"a", "b">`.
    Enum(Vec<String>, Span),
    /// A named type: a primitive or a shape.
    Named(String, Span),
    /// `option<T>`.
    Option(Box<TypeExpr>, Span),
    /// `T[]`.
    List(Box<TypeExpr>, Span),
}
impl TypeExpr {
    /// Whether this type carries a finite string vocabulary.
    pub fn contains_enum(&self) -> bool {
        match self {
            Self::Enum(..) => true,
            Self::Option(t, _) | Self::List(t, _) => t.contains_enum(),
            Self::Named(..) => false,
        }
    }
    /// Where it was written.
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Enum(_, s)
            | TypeExpr::Named(_, s)
            | TypeExpr::Option(_, s)
            | TypeExpr::List(_, s) => *s,
        }
    }
}
/// A component.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Component {
    /// The name.
    pub name: String,
    /// `props` (empty for the root).
    pub props: Vec<Param>,
    /// `inject` declarations: typed names a use site does not pass — the
    /// nearest enclosing component's `provide` section fills them (LLP 1017
    /// P4a, LLP 1035.005.000 D9).
    pub injects: Vec<Param>,
    /// The `provide` section (LLP 1035.005.000 D9): each binding fills the
    /// same-named `inject` of every component used in this component's view,
    /// unless a nearer component's section provides it too. A bare name is
    /// `name = name`; the span is the name's.
    pub provides: Vec<Binding>,
    /// Bindings listed under `slot` (LLP 1006 §2): same form as `provides`,
    /// reaching only the `inject`s of components in that use's fill.
    pub exposes: Vec<Binding>,
    /// Whether the component declares `slot`: the nodes indented under a use
    /// of it fill its `children` node (LLP 1017 P4b).
    pub slot: bool,
    /// `state` declarations.
    pub states: Vec<Binding>,
    /// The states that say `persist` (LLP 1116 D5), in declaration order.
    pub persist: Vec<Persist>,
    /// `derive` declarations.
    pub derives: Vec<Binding>,
    /// `resource` declarations.
    pub resources: Vec<ResourceDecl>,
    /// `mutation` declarations (LLP 1016).
    pub mutations: Vec<MutationDecl>,
    /// `action` declarations.
    pub actions: Vec<Action>,
    /// `task` declarations.
    pub tasks: Vec<Task>,
    /// `sequence` declarations (LLP 1125 D2), the root's only.
    pub sequences: Vec<crate::sequence::Sequence>,
    /// `tool` lines (LLP 1111 D2), the root's only.
    pub tools: Vec<crate::tool::Tool>,
    /// The view's top-level nodes.
    pub view: Vec<Node>,
    /// The `params` section and the component's identity (LLP 1121 D15).
    pub params: crate::params::Params,
    /// Its parts and the nodes named as them (LLP 1139 D2).
    pub anatomy: crate::anatomy::Anatomy,
    /// Its `members` lines (LLP 1091.002).
    pub members: crate::members::Members,
    /// Where.
    pub span: Span,
}
impl Component {
    /// Describe every required prop absent from a use, in declaration order.
    /// Called only after a missing argument is found; valid uses allocate nothing.
    pub fn missing_props_message(&self, args: &[Attr]) -> String {
        let missing = self
            .props
            .iter()
            .filter(|prop| !args.iter().any(|arg| arg.name == prop.name))
            .map(|prop| format!("`{}`", prop.name))
            .collect::<Vec<_>>()
            .join(", ");
        format!("`{}` needs {missing}", self.name)
    }
}
/// `state name = expr persist` (LLP 1116 D5): a root state the host keeps
/// across launches; the state's name, and where `persist` is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Persist {
    /// The state's name.
    pub name: String,
    /// Whether this value belongs to one window.
    pub window: bool,
    /// Where `persist` is written.
    pub span: Span,
}
impl Component {
    /// The state's storage declaration, when it has one.
    pub fn persistence(&self, name: &str) -> Option<&Persist> {
        self.persist.iter().find(|p| p.name == name)
    }

    /// Whether the state `name` says `persist`.
    pub fn persists(&self, name: &str) -> bool {
        self.persistence(name).is_some()
    }
}
/// `name = expr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// Name.
    pub name: String,
    /// Initializer or body.
    pub expr: Expr,
    /// Where.
    pub span: Span,
}
/// Priority role on a `resource` declaration (`role=primary` default, or `role=secondary`).
///
/// `primary` resources hold above-the-fold / LCP content. `secondary` resources
/// hold supplementary / non-LCP content whose images must not claim LCP hero priority.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ResourceRole {
    /// Primary / above-the-fold content (default when `role=` is omitted).
    #[default]
    Primary = 0,
    /// Secondary / supplementary content (non-LCP).
    Secondary = 1,
}
/// `resource name = source(args) [with context, …] as shape T [else source(args)] [role=primary|secondary]`,
/// or `resource name = source(args) for x in list [key=k] as shape T [role=primary|secondary]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceDecl {
    /// Name.
    pub name: String,
    /// The data source's name.
    pub source: String,
    /// Call arguments followed by request context expressions. Over a list,
    /// they read the element by [`ResourceEach::item`].
    pub args: Vec<Expr>,
    /// Number of call arguments when `with` is present; otherwise all
    /// arguments identify the answer. @ref LLP 1027.005 D6.
    pub identity: Option<usize>,
    /// The declared shape.
    pub shape: TypeExpr,
    /// `else source(args)` (LLP 1048.003 D6): what shows while the source
    /// hasn't answered.
    pub placeholder: Option<Placeholder>,
    /// `for x in list [key=k]`: one request for each element (LLP 1017.000
    /// P4c, amended 2026-11-04).
    pub each: Option<ResourceEach>,
    /// `transient` (LLP 1156.005 D4): its answer is never kept across
    /// launches.
    pub transient: bool,
    /// Keep this surface reader's last publication for launch.
    pub keep: bool,
    /// `when cond` (LLP 1161.002): asked only while `cond` holds.
    pub gate: Option<Expr>,
    /// Priority role (`role=primary` default, or `role=secondary`).
    pub role: ResourceRole,
    /// Where.
    pub span: Span,
}
/// A resource's `for x in list [key=k]`: the element's name, the list, and
/// the key that identifies an element's request, the element itself when
/// none is written.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceEach {
    /// The element's name, which the arguments and the key read.
    pub item: String,
    /// The list, read in the root's scope.
    pub list: Expr,
    /// `key=`.
    pub key: Option<Expr>,
    /// Where `for` is written.
    pub span: Span,
}
/// A resource's placeholder: a source call, as a resource's value is (a
/// record comes from a source), whose arguments are values — it reads no
/// state, so the build answers it once for every launch.
#[derive(Debug, Clone, PartialEq)]
pub struct Placeholder {
    /// The data source's name.
    pub source: String,
    /// Argument expressions.
    pub args: Vec<Expr>,
    /// Where.
    pub span: Span,
}
/// `mutation name as shape T` (LLP 1016): an `option<T>` slot, `none` at
/// boot, that a `send` fills from an action.
#[derive(Debug, Clone, PartialEq)]
pub struct MutationDecl {
    /// Name.
    pub name: String,
    /// The reply's shape, `T`.
    pub shape: TypeExpr,
    /// How its sends overlap: the newest wins, they wait their turn
    /// (`queue`), or they run together (`parallel`).
    pub mode: MutationMode,
    /// `refreshes a, b`: resources the runner re-asks, forced, when a send
    /// to this mutation runs and when its reply lands (LLP 1054.000.000 D1).
    pub refreshes: Vec<(String, Span)>,
    /// `then action`: run after each answer lands (LLP 1016.001), and where.
    pub then: Option<(String, Span)>,
    /// Where.
    pub span: Span,
}
/// How a mutation's sends overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MutationMode {
    /// A send forgets the one in flight: the newest wins (LLP 1016 §4).
    #[default]
    Newest,
    /// `queue`: one send in flight, later sends wait their turn in order
    /// (LLP 1092 D1, D2).
    Queue,
    /// `parallel`: every send is asked when it is made, and its reply
    /// lands whatever else is out (LLP 1161.000 D1, D2).
    Parallel,
}
/// A typed parameter (`props` entry or action parameter).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Name.
    pub name: String,
    /// Type, when written (action parameters may omit it).
    pub ty: Option<TypeExpr>,
    /// Where.
    pub span: Span,
}
/// `action name(params)` with a body of statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Name.
    pub name: String,
    /// Parameters.
    pub params: Vec<Param>,
    /// Statements.
    pub body: Vec<Stmt>,
    /// Where.
    pub span: Span,
}
/// One slot an action body assigns (`x = …`) or sends (`send m = …`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effect<'a> {
    /// The state or mutation.
    pub target: &'a str,
    /// The statement.
    pub span: Span,
    /// `send`, not an assignment.
    pub send: bool,
    /// The outermost call it is made through (the callee, the call's
    /// span), when a called action makes it (LLP 1089 D5).
    pub call: Option<(&'a str, Span)>,
}
impl Action {
    /// Every slot the body assigns or sends, through every branch of its
    /// `if`s and `match`es, in statement order with repeats. An action's
    /// effects are inferred, never declared (LLP 1035.005.000 D1).
    ///
    /// A call's are its callee's, through every call it makes in turn (LLP
    /// 1089 D5): the union is the plan's write allowlist, which the VM holds
    /// every store and send to.
    pub fn effects(&self) -> Vec<Effect<'_>> {
        let mut out = Vec::new();
        let mut stack = vec![(self.body.iter(), None)];
        while let Some((stmts, call)) = stack.last_mut() {
            let Some(stmt) = stmts.next() else {
                stack.pop();
                continue;
            };
            let call = *call;
            if stmts.as_slice().is_empty() {
                stack.pop();
            }
            match stmt {
                Stmt::Assign { target, span, .. }
                | Stmt::Forget { target, span }
                | Stmt::Send { target, span, .. } => out.push(Effect {
                    target,
                    span: *span,
                    send: matches!(stmt, Stmt::Send { .. }),
                    call,
                }),
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if !otherwise.is_empty() {
                        stack.push((otherwise.iter(), call));
                    }
                    if !then.is_empty() {
                        stack.push((then.iter(), call));
                    }
                }
                Stmt::Match { some, none, .. } => {
                    if !none.is_empty() {
                        stack.push((none.iter(), call));
                    }
                    if !some.1.is_empty() {
                        stack.push((some.1.iter(), call));
                    }
                }
                Stmt::Call {
                    action, body, span, ..
                } => {
                    if !body.is_empty() {
                        stack.push((body.iter(), call.or(Some((action, *span)))));
                    }
                }
                Stmt::Command { .. } | Stmt::Refresh { .. } | Stmt::Let { .. } => {}
            }
        }
        out
    }
}
/// A statement in an action body.
#[derive(Debug)]
pub enum Stmt {
    /// `let name = expr` (LLP 1035.005.000 D2): an immutable local, read by
    /// the statements after it in its block and the blocks nested there.
    Let {
        /// The local.
        name: String,
        /// Its value, evaluated once where the statement stands.
        expr: Expr,
        /// The name.
        span: Span,
    },
    /// `slot = expr`.
    Assign {
        /// The slot.
        target: String,
        /// The value.
        expr: Expr,
        /// Where.
        span: Span,
    },
    /// `forget slot` restores a persisted setting's initializer and removes its key (LLP 1018 D2).
    Forget {
        /// The persisted state.
        target: String,
        /// Where.
        span: Span,
    },
    /// `name(args)` — a command (capability call).
    Command {
        /// The capability.
        name: String,
        /// Arguments.
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// `send target = source(args)` — the mutation's request (LLP 1016).
    Send {
        /// The mutation.
        target: String,
        /// The data source.
        source: String,
        /// Arguments.
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// `refresh target` — re-request a resource with its current arguments.
    Refresh {
        /// The resource.
        target: String,
        /// Where.
        span: Span,
    },
    /// `if cond` … `else` … — a branch of statements (LLP 1017 P2).
    If {
        /// The condition, a bool.
        cond: Expr,
        /// When true.
        then: Vec<Stmt>,
        /// When false; may be empty.
        otherwise: Vec<Stmt>,
        /// Where.
        span: Span,
    },
    /// `match subject` with `case some(x)` and `case none` blocks of
    /// statements (LLP 1017 P2).
    Match {
        /// The option.
        subject: Expr,
        /// The bound name and the `some` block.
        some: (String, Vec<Stmt>),
        /// The `none` block.
        none: Vec<Stmt>,
        /// Where.
        span: Span,
    },
    /// A call of an action, expanded in place (LLP 1089 D2, D8): the
    /// callee's statements, run where the call stands in the caller's one
    /// commit, reading the state the action started with. The parser never
    /// makes one; expansion turns a `name(args)` statement naming an action
    /// of the same component, an `action` prop or an injected action into
    /// one ([`crate::inline::calls`]).
    Call {
        /// The callee: an action of the expanded root.
        action: String,
        /// The callee's whole argument list, in its parameters' order: a
        /// lifted callee's capture parameters, the arguments curried where
        /// the action was passed, then the call's own (the last
        /// `authored`).
        args: Vec<Expr>,
        /// The callee's statements, every name it binds renamed apart, its
        /// parameters first as `let`s of `args`. One block: its locals drop
        /// before the statement after the call.
        body: Vec<Stmt>,
        /// How many arguments the call itself writes.
        authored: usize,
        /// How many of the callee's own parameters were curried where it
        /// was passed (`close=dismiss("photo")`); 0 for a same-component call.
        curried: usize,
        /// The prop's or the `provide`'s binding (`go=move(id)`), for a
        /// prop or inject call.
        binding: Option<Span>,
        /// Where.
        span: Span,
    },
}

impl Stmt {
    /// The statement's span.
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::Forget { span, .. }
            | Stmt::Command { span, .. }
            | Stmt::Send { span, .. }
            | Stmt::Refresh { span, .. }
            | Stmt::If { span, .. }
            | Stmt::Match { span, .. }
            | Stmt::Call { span, .. } => *span,
        }
    }
}

/// `task name mount` (or `when cond [key=expr]`, or `key=expr`) with
/// `every(ms, action)`, `every(frame, action)`, `after(ms, action)` or keyed `change(action)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    /// Name.
    pub name: String,
    /// The timer or keyed change schedule.
    pub kind: TaskKind,
    /// `when cond`: the timer exists while `cond` holds (LLP 1092 D7);
    /// `None` for `mount` and for `key=` alone (`when true`).
    pub gate: Option<Expr>,
    /// `key=expr`: a new key restarts the timer or queues a change action, as a `for` key makes
    /// a new row (LLP 1092 D7).
    pub key: Option<Expr>,
    /// `(ms, action)` and the entry's span.
    pub timer: (Expr, String, Span),
    /// Whether the author wrote the delay as a literal (`after(250, …)`,
    /// `after("250", …)`), preserved across child-component substitution so a
    /// substituted numeric literal still lowers as a computed delay and an
    /// authored non-number literal keeps `type-timer`.
    pub literal_delay: bool,
    /// Named scheduling options, validated by lowering.
    pub options: Vec<(String, Expr, Span)>,
    /// Where.
    pub span: Span,
}

impl Task {
    /// Whether this task is an `after` under `when` or `key=`, whose delay
    /// expression may be computed at arming time (LLP 1092 D8).
    pub fn allows_computed_delay(&self) -> bool {
        self.kind == TaskKind::After && (self.gate.is_some() || self.key.is_some())
    }

    /// Whether this task lowers as a computed `after` delay rather than an
    /// authored literal (LLP 1092 D8).
    pub fn is_computed_delay(&self) -> bool {
        self.allows_computed_delay() && !self.literal_delay
    }
}

/// A task's schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// `every(ms, action)`: fires at boot+ms, then every ms.
    Every,
    /// `after(ms, action)`: fires once at boot+ms, then is spent.
    After,
    /// `every(frame, action)`: fires once per presented frame (LLP 1073);
    /// the timer's expression is a placeholder `0`.
    Frame,
    /// `change(action)`: once after activation or a changed key, without a delay.
    Change,
}

/// A view node.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// `tag positional attr=expr …` with children.
    Element {
        /// The tag.
        tag: String,
        /// Positional arguments (a `text` literal, for instance).
        positional: Vec<Expr>,
        /// Named attributes.
        attrs: Vec<Attr>,
        /// Children.
        children: Vec<Node>,
        /// Where.
        span: Span,
        /// The inliner's (LLP 1035.005 D3): the index into
        /// [`Expanded::instances`](crate::Expanded::instances) of the
        /// component instantiation this element was expanded in — the
        /// root's own elements are 0, a used component's are its use's;
        /// 0 as parsed. The development map and refusal diagnostics read it.
        instance: u32,
        /// The local source step, absent on a generated element, and the innermost
        /// `children` mount it was expanded under ([`Expanded::slots`](crate::Expanded::slots)).
        place: Option<(u32, Option<u32>)>,
        /// Lowering's (LLP 1075.003 §9.14): the tag of the arm a tab panel's
        /// children are lowered in, taken from the `if true` the inliner
        /// wrapped them in; `None` as parsed and as expanded.
        panel: Option<u32>,
    },
    /// `Name(arg=expr, …)`, with the nodes indented under it filling the
    /// component's `slot` (LLP 1017 P4b).
    Use {
        /// The component.
        name: String,
        /// Named arguments.
        args: Vec<Attr>,
        /// The slot's fill; empty when nothing is indented under the use.
        children: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `children` — where a `slot` component's use puts the nodes indented
    /// under it (LLP 1017 P4b).
    Children {
        /// Where.
        span: Span,
    },
    /// `if cond … else …`. `tag` is the inliner's, as on `Each`: its
    /// arms own the state of the children used in them; 0 as parsed.
    When {
        /// The inliner's tag.
        tag: u32,
        /// Condition.
        cond: Expr,
        /// Then-branch.
        then: Vec<Node>,
        /// Else-branch (possibly empty).
        otherwise: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `for x in list key=expr`, or `for x, i in list key=expr` binding
    /// the item's position too (LLP 1062 D8). `tag` is the inliner's: unique
    /// per region (`for`, `if`, `match`) in the expanded root, so a
    /// lifted slot can name the region that owns it before regions exist
    /// (LLP 1017 P4c); 0 as parsed.
    Each {
        /// The inliner's tag.
        tag: u32,
        /// The item variable.
        var: String,
        /// The position variable, a number from 0, when named.
        index: Option<String>,
        /// The list.
        list: Expr,
        /// The key expression (may name `var`).
        key: Expr,
        /// Body.
        body: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `match subject` with `case some(x)` and `case none` arms; `tag` as
    /// on `When`.
    Match {
        /// The inliner's tag.
        tag: u32,
        /// The subject.
        subject: Expr,
        /// The bound name and body of `case some(x)`.
        some: (String, Vec<Node>),
        /// The body of `case none`.
        none: Vec<Node>,
        /// Where.
        span: Span,
    },
}

impl Node {
    /// Where.
    pub fn span(&self) -> Span {
        match self {
            Node::Element { span, .. }
            | Node::Use { span, .. }
            | Node::Children { span }
            | Node::When { span, .. }
            | Node::Each { span, .. }
            | Node::Match { span, .. } => *span,
        }
    }
}

/// Whether `positional` is the word `document` in `scroll document`: the
/// view's scroll container is the page's (LLP 1048.003 D4). It is a word,
/// never a name in scope, so checking and lowering read it by spelling.
pub fn is_scroll_document(tag: &str, positional: &Expr) -> bool {
    tag == "scroll" && matches!(positional, Expr::Ident(word, _) if word == "document")
}

/// Whether `positional` is the word `switch` in `input type="checkbox"
/// switch`: HTML's boolean attribute, a checkbox drawn as a switch (LLP
/// 1069.001 D1). A word like `scroll document`, never a name in scope.
pub fn is_input_switch(tag: &str, positional: &Expr) -> bool {
    tag == "input" && matches!(positional, Expr::Ident(word, _) if word == "switch")
}

/// Whether `positional` is the word `multiple` in `input type="file"
/// multiple`: HTML's boolean attribute (LLP 1069.002 D1), a word like
/// `switch`, never a name in scope. `multiple=true` says the same.
pub fn is_input_multiple(tag: &str, positional: &Expr) -> bool {
    tag == "input" && matches!(positional, Expr::Ident(word, _) if word == "multiple")
}

/// The form control an `input` is, by its literal `type` (LLP 1069.001 D1):
/// `Some("checkbox")` for a checkbox (a switch is one too), whose `change`
/// and `input` carry a bool; `Some("radio")` for a radio, whose carry its
/// `value`; `Some("file")` for a file input (LLP 1069.002
/// D1), whose `change` carries a `Picked[]`; `Some("select")` for a
/// `select`, whose `change` and `input` carry the chosen option's value;
/// `None` for a text field or any other element.
pub fn input_control(tag: &str, attrs: &[Attr]) -> Option<&'static str> {
    if tag == "select" {
        return Some("select");
    }
    if tag != "input" {
        return None;
    }
    attrs
        .iter()
        .find(|a| a.name == "type")
        .and_then(|a| match &a.value {
            Expr::Str(t, _) => control_type(t),
            _ => None,
        })
}

/// [`input_control`], or `Some("field")` for a native text field, whose
/// `select` carries `InputEvent`. A textarea that can show Markdown is
/// `Some("markdown")`, and a plain textarea with `atoms` is `Some("atoms")`;
/// both carry `MarkdownSelection` on `select`, while plain textareas with
/// `atoms` keep plain-field `compositionstart` and `compositionend` admission
/// (LLP 1045 D6, LLP 1045.000 D3).
pub fn payload_control(tag: &str, attrs: &[Attr]) -> Option<&'static str> {
    match tag {
        "iframe" => Some("iframe"), // its `navigate=` is the guest's (LLP 1020.002 D2)
        "image" => Some("image"),   // its `load=` hands its natural size (LLP 1011 §2)
        "input" if input_control(tag, attrs).is_none() => Some("field"),
        "textarea" => Some(match attrs.iter().find(|a| a.name == "markup") {
            Some(a) if !matches!(&a.value, Expr::Str(m, _) if m == "none") => "markdown",
            _ if attrs.iter().any(|a| a.name == "atoms") => "atoms",
            _ => "field",
        }),
        _ => input_control(tag, attrs),
    }
}

/// Whether a [`payload_control`] edits text: a text field's or the
/// Markdown/atom editor's `input`, `selectionchange` and `beforeinput` carry
/// the field's `InputEvent`.
pub fn edits_text(control: Option<&str>) -> bool {
    matches!(control, Some("field" | "markdown" | "atoms"))
}

/// The control an `input`'s literal `type` names; `None` for a text field's
/// (`text`, `password`, `email`, …).
fn control_type(t: &str) -> Option<&'static str> {
    [
        "checkbox",
        "radio",
        "file",
        "range",
        "date",
        "time",
        "datetime-local",
    ]
    .into_iter()
    .find(|kind| t.eq_ignore_ascii_case(kind))
}

/// A non-text HTML `input` kind Exact has not admitted. HTML classifies the
/// `type` attribute ASCII-case-insensitively; return the authored spelling so
/// a refusal can name the value that would change the DOM's node kind.
pub fn unsupported_input_type(value: &Expr) -> Option<&str> {
    match value {
        Expr::Str(kind, _)
            if ["button", "submit", "reset", "image"]
                .into_iter()
                .any(|candidate| kind.eq_ignore_ascii_case(candidate)) =>
        {
            Some(kind)
        }
        Expr::Ternary(_, yes, no, _) => {
            unsupported_input_type(yes).or_else(|| unsupported_input_type(no))
        }
        Expr::Match { some, none, .. } => {
            unsupported_input_type(some).or_else(|| unsupported_input_type(none))
        }
        Expr::Let { body, .. } => unsupported_input_type(body),
        _ => None,
    }
}

/// Whether `value`, an `input`'s `type`, is a text field's whatever it
/// evaluates to: a text field's literal, or a choice between such literals
/// (`shown ? "text" : "password"`, a password's show and hide). The node is
/// a text field either way, so the choice can be made as the app runs, as
/// the attribute can be set on the web; any other expression could name a
/// control the compiler has to know (LLP 1069.001 D1). A `let` around the
/// choice (a prop read twice, evaluated once) is the same choice.
pub fn text_input_type(value: &Expr) -> bool {
    match value {
        Expr::Str(t, _) => control_type(t).is_none() && unsupported_input_type(value).is_none(),
        Expr::Ternary(_, a, b, _) => text_input_type(a) && text_input_type(b),
        Expr::Let { body, .. } => text_input_type(body),
        _ => false,
    }
}

pub use crate::part::{
    part_attr, BACKDROP_COLOR, PLACEHOLDER_COLOR, VIEW_TRANSITION_NEW, VIEW_TRANSITION_OLD,
};

/// `name=expr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    /// Name.
    pub name: String,
    /// Value.
    pub value: Expr,
    /// Where.
    pub span: Span,
    /// Whether the author wrote it (LLP 1115.000 D2): the parser's are; a
    /// row the compiler adds to an element (a sheet's, an implied one) is not.
    pub written: bool,
}

/// A binary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `and` / `&&`
    And,
    /// `or` / `||`
    Or,
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// `-`
    Neg,
    /// `not` / `!`
    Not,
}

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A number literal.
    Number(f64, Span),
    /// A string literal.
    Str(String, Span),
    /// A template string: literal and expression parts in order.
    Template(Vec<TemplatePart>, Span),
    /// `true` / `false`.
    Bool(bool, Span),
    /// `none`.
    None(Span),
    /// `[a, b, c]`: a list of its items, which unify as the arms of `?:`
    /// do (LLP 1088 §9.1). `[]`'s element type comes from where it is
    /// written (the other arm of a `match` or `?:`, a declared `T[]`,
    /// a write into the state it initializes).
    List(Vec<Expr>, Span),
    /// `some(expr)`.
    Some(Box<Expr>, Span),
    /// A name.
    Ident(String, Span),
    /// `expr.field`. Inlining a prop can put an entire record here.
    /// Share the receiver across copies until a rewrite changes it.
    Member(Arc<Expr>, String, Span),
    /// `name(args)`.
    Call(String, Vec<Expr>, Span),
    /// An authored named surface argument.
    NamedArg(String, Box<Expr>, Span),
    /// A unary operation.
    Unary(UnOp, Box<Expr>, Span),
    /// A binary operation.
    Binary(BinOp, Arc<Expr>, Arc<Expr>, Span),
    /// `cond ? a : b`.
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>, Span),
    /// `match subject { case some(x) => a, case none => b }`.
    Match {
        /// Subject.
        subject: Box<Expr>,
        /// Bound name in the `some` arm.
        var: String,
        /// `some` arm.
        some: Box<Expr>,
        /// `none` arm.
        none: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// `(item, index) => body`: a callback, only ever the second argument
    /// of `map`, `filter` or `sortBy` (LLP 1017.003 D1, LLP 1116.016 §5). Its
    /// zero to two parameters are the item and its index.
    Arrow {
        /// Parameter names, in order.
        params: Vec<String>,
        /// The one expression it returns.
        body: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// `value` evaluated once and bound to `name` in `body`. Compiler-only:
    /// no surface syntax spells it. Expansion introduces it so a child's
    /// derive read twice, or a `fn` call repeated, is computed and emitted
    /// once rather than copied into every place it is read.
    Let {
        /// The bound name.
        name: String,
        /// Evaluated first, once.
        value: Box<Expr>,
        /// Where `name` is in scope.
        body: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// `value` as the declared type it fills. Compiler-only: no surface
    /// syntax spells it. Expansion wraps a use's argument that holds a
    /// `none` or a `[]` in the prop's declared type, so `C(o=none)` for
    /// `o: option<number>` is an `option<number>` wherever the child reads it.
    Typed(Box<Expr>, TypeExpr, Span),
}

/// One part of a template string.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    /// Literal text.
    Text(String),
    /// `${expr}`.
    Expr(Expr),
}

impl Expr {
    /// A shape built in place, `Shape(key=value, …)`: a call whose arguments are all
    /// named, at least one of them. Observe's commands send its fields by name.
    pub fn constructs_shape(&self) -> bool {
        matches!(self, Expr::Call(_, args, _)
            if !args.is_empty() && args.iter().all(|a| matches!(a, Expr::NamedArg(..))))
    }

    /// Where.
    pub fn span(&self) -> Span {
        match self {
            Expr::Number(_, s)
            | Expr::Str(_, s)
            | Expr::Template(_, s)
            | Expr::Bool(_, s)
            | Expr::None(s)
            | Expr::List(_, s)
            | Expr::Some(_, s)
            | Expr::Ident(_, s)
            | Expr::Member(_, _, s)
            | Expr::Call(_, _, s)
            | Expr::NamedArg(_, _, s)
            | Expr::Unary(_, _, s)
            | Expr::Binary(_, _, _, s)
            | Expr::Ternary(_, _, _, s)
            | Expr::Match { span: s, .. }
            | Expr::Arrow { span: s, .. }
            | Expr::Let { span: s, .. }
            | Expr::Typed(_, _, s) => *s,
        }
    }
}

/// The one candidate a misspelled `name` most plausibly meant: the same
/// letters in another case, else one spelling edit away. `None` when no
/// candidate fits or two different ones do — a refusal never guesses.
pub fn suggestion<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    let unique = |fits: &dyn Fn(&str) -> bool| {
        let mut found = None;
        for candidate in candidates.clone() {
            if candidate != name && fits(candidate) {
                if found.is_some_and(|f| f != candidate) {
                    return Err(());
                }
                found = Some(candidate);
            }
        }
        Ok(found)
    };
    match unique(&|c| c.eq_ignore_ascii_case(name)) {
        Ok(Some(found)) => Some(found),
        Err(()) => None,
        Ok(None) => unique(&|c| one_spelling_edit(name.as_bytes(), c.as_bytes()))
            .ok()
            .flatten(),
    }
}

/// One ASCII insertion, deletion, substitution, or adjacent transposition.
pub fn one_spelling_edit(a: &[u8], b: &[u8]) -> bool {
    if !a.is_ascii()
        || !b.is_ascii()
        || a.len() > 64
        || b.len() > 64
        || a.len().abs_diff(b.len()) > 1
        || a == b
    {
        return false;
    }
    let i = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a[i..] == b[i + 1..],
        std::cmp::Ordering::Greater => a[i + 1..] == b[i..],
        std::cmp::Ordering::Equal => {
            a[i + 1..] == b[i + 1..]
                || (i + 1 < a.len()
                    && a[i] == b[i + 1]
                    && a[i + 1] == b[i]
                    && a[i + 2..] == b[i + 2..])
        }
    }
}
