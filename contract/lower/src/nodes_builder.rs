use super::*;

pub(crate) struct ElementStep<'n> {
    pub(crate) id: NodesId,
    pub(crate) children: std::borrow::Cow<'n, [Node]>,
    pub(crate) tag: &'n str,
    pub(crate) enters: bool,
    pub(crate) positioned: bool,
    pub(crate) button_context: Option<&'static str>,
    pub(crate) menu_parent: Option<menu_rows::Parent>,
    pub(crate) bounded: bool,
    /// Whether this element stacks its children top to bottom.
    pub(crate) stacks: bool,
    pub(crate) horizontal_flex: Option<bool>,
    pub(crate) nav_place: routes::NavPlace,
    pub(crate) bar_context: bool,
    /// How many element levels below this one a list's rows are (LLP 1121
    /// D8's `lower-state-target`): 1 a cell list's, 3 a grouped list's
    /// (its sections' group's); 0 none.
    pub(crate) rows: u8,
}

pub(crate) fn builder(places: Option<&contract_syntax::Expanded>) -> PlanBuilder {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, compiler_identity());
    let Some(ex) = places else { return b };
    for step in &ex.steps {
        use contract_syntax::inline::SourceKind;
        use exact_plan::PlaceKind;
        let (kind, name) = match &step.kind {
            SourceKind::Element(tag) => (PlaceKind::Element, tag.as_str()),
            SourceKind::Component(name) => (PlaceKind::Component, name.as_str()),
            SourceKind::Each(key) => (PlaceKind::Each, key.as_str()),
            SourceKind::Children => (PlaceKind::Children, ""),
        };
        b.place_step(
            step.outer.map(exact_plan::PlaceStepsId),
            kind,
            name,
            step.ordinal,
            step.shared_id,
        );
    }
    b
}
