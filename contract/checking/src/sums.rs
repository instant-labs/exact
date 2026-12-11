//! The checker's rules for enums ([`contract_syntax::sums`]): their values
//! are read only through a `match`, a `match` takes one, and no enum crosses
//! the data seam.

const SYNC: &str = "enum Sync\n  Local\n  Loading\n    session: string\n  Synced\n    session: string\n    saving: bool\n\n";

fn checked(src: &str) -> Result<(), &'static str> {
    let root = if src.contains("component App") {
        String::new()
    } else {
        app("")
    };
    let mut file = contract_syntax::parse(&format!("{SYNC}{src}{root}")).expect("parses");
    contract_syntax::sums::elaborate(&mut file).map_err(|e| e.id)?;
    contract_types::check(&file, |_| false)
        .map(|_| ())
        .map_err(|e| e.id)
}

fn app(members: &str) -> String {
    format!("component App\n  state sync: Sync = Local\n{members}  view\n    text \"x\"\n")
}

#[test]
fn a_case_binds_its_variants_data_and_nothing_else() {
    checked("fn f(s: Sync): string = match s { case Local => \"\", case Loading(l) => l.session, case Synced(x) => x.saving ? \"saving\" : x.session }\n").unwrap();
    assert_eq!(
        checked("fn f(s: Sync): string = match s { case Local => \"\", case Loading(l) => l.saving ? \"a\" : \"b\", case Synced => \"\" }\n"),
        Err("type-unknown-field")
    );
}

#[test]
fn an_enums_own_fields_are_read_only_through_a_match() {
    assert_eq!(
        checked("fn f(s: Sync): string = s.Loading.session\n"),
        Err("type-sum-field")
    );
    assert_eq!(
        checked("fn f(s: Sync): string = s.tag\n"),
        Err("type-sum-field")
    );
    assert_eq!(
        checked(&app("  derive shown = sync.tag\n")),
        Err("type-sum-field")
    );
}

#[test]
fn an_enum_match_takes_a_value_of_its_enum() {
    assert_eq!(
        checked("fn f(s: string): string = match s { case Local => \"a\", case Loading => \"b\", case Synced => \"c\" }\n"),
        Err("type-match-subject")
    );
    checked(&app("  state n = \"\"\n  action go\n    match sync\n      case Loading(l)\n        n = l.session\n      case Local\n        sync = Loading(session=\"a\")\n      case Synced(s)\n        sync = Synced(s, saving=true)\n")).unwrap();
}

/// EXACT: upstream's value `match` (586ade92b) checks beside an enum's, and takes no enum: its `case` is a literal.
#[test]
fn a_value_match_checks_beside_an_enum_match() {
    checked("fn f(s: Sync): number = match s { case Local => 0, case Loading => 1, case Synced => 2 }\nfn g(t: string): number = match t { case \"one\" => 1, else => 0 }\n").unwrap();
    assert_eq!(
        checked("fn f(s: Sync): number = match s { case \"Local\" => 0, else => 1 }\n"),
        Err("type-match-subject")
    );
}

#[test]
fn values_of_one_enum_compare_and_others_do_not() {
    checked(&app("  derive local = sync == Local\n")).unwrap();
    assert_eq!(
        checked(&app("  derive odd = sync == \"Local\"\n")),
        Err("type-operand")
    );
}

#[test]
fn no_enum_crosses_the_data_seam() {
    assert_eq!(
        checked(&app(
            "  resource r = load(sync) as shape string else empty()\n"
        )),
        Err("type-sum-seam")
    );
    assert_eq!(
        checked(&format!(
            "shape Holder\n  s: Sync\n{}",
            app("  resource r = load(\"a\") as shape Holder else empty(s=Local)\n")
        )),
        Err("type-sum-seam")
    );
    assert_eq!(
        checked(&app(
            "  mutation saved as shape Sync\n  action go\n    send saved = save(\"a\")\n"
        )),
        Err("type-sum-seam")
    );
}

#[test]
fn an_enum_reads_in_a_resources_gate() {
    checked(&app(
        "  resource r = load(\"a\") when sync != Local as shape string else empty()\n",
    ))
    .unwrap();
    checked(&app(
        "  resource r = load(\"a\") when (match sync { case Loading(l) => l.session != \"\", case Local => false, case Synced => true }) as shape string else empty()\n"
    ))
    .unwrap();
}
