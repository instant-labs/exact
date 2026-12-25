//! Inspection sites leave every accepted corpus plan byte unchanged.
use std::path::Path;

#[path = "../../../plan/tests/support/digests.rs"]
mod digests;

/// A plan's length and the SHA-256 of its bytes without the two digests in its header.
fn row(bytes: Vec<u8>) -> String {
    let length = bytes.len();
    let digest = contract::plan_digest(&digests::without_digests(bytes));
    format!("{length} {digest}")
}

#[test]
fn corpus_plan_bytes_and_digest_do_not_move() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
    let mut files: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "contract"))
        .collect();
    files.sort();
    let mut rows = String::new();
    let mut shares_more = Vec::new();
    for path in files {
        let Ok(plan) = contract::compile_path(&path) else {
            continue;
        };
        let name = path.file_name().unwrap().to_str().unwrap();
        let bytes = plan.encode();
        let (mapped, _) = contract::compile_path_mapped(&path).unwrap();
        assert_eq!(bytes, mapped.encode(), "{}", path.display());
        let [release, development] = [false, true].map(|development| {
            let (publication, _) =
                contract::compile_path_mapped_with_omissions(&path, development).unwrap();
            publication
        });
        assert_eq!(release.encode(), development.encode(), "{}", path.display());
        if release.component_defs.len() > plan.component_defs.len() {
            shares_more.push(name.to_owned());
        } else {
            assert_eq!(bytes, release.encode(), "{}", path.display());
        }
        rows.push_str(&format!("{name} {}\n", row(bytes)));
    }
    // A page also shares components that the other targets must expand.
    assert_eq!(shares_more, ["provide.contract"]);
    assert_eq!(rows, include_str!("fixtures/plan-bytes.txt"));
}

#[test]
fn publication_keeps_each_surface_call_signature_beside_the_plan() {
    use contract_lower::SurfaceType::*;
    let entry =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/surface-signature.contract");
    let row = Record(vec![
        ("label".into(), String),
        ("title".into(), String),
        ("count".into(), Number),
    ]);
    let plain = contract::compile_path(&entry).unwrap().encode();
    for development in [false, true] {
        let (plan, map) =
            contract::compile_path_mapped_with_omissions(&entry, development).unwrap();
        assert_eq!(plain, plan.encode());
        assert_eq!(plan.surfaces.len(), 2);
        assert_eq!(
            map.surface_signature(exact_plan::SurfacesId(0)).unwrap(),
            [List(Box::new(row.clone())), Bool, Number]
        );
        assert_eq!(
            map.surface_signature(exact_plan::SurfacesId(1)).unwrap(),
            [row.clone(), String]
        );
    }
}

/// P9's seed for component-owned requests (LLP 1172.013 E9): the check above
/// pins each plan's bytes, so a lowering that added a row for a child would
/// fail it. Giving `slot.contract`'s child one owned resource moves its
/// pinned row; the unseeded file holds it.
#[test]
fn a_child_owned_row_moves_the_pinned_plan_bytes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/slot.contract");
    let slot = |source: &str| {
        let bytes = contract::compile(source).unwrap().encode();
        format!("slot.contract {}", row(bytes))
    };
    let pinned = include_str!("fixtures/plan-bytes.txt")
        .lines()
        .find(|l| l.starts_with("slot.contract "))
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    assert_eq!(slot(&source), pinned, "the unseeded child adds nothing");
    let seeded = source.replace(
        "  slot\n",
        "  slot\n  resource extra = more(title) as shape string\n",
    );
    assert_eq!(source.matches("  slot\n").count(), 1, "the seed's anchor");
    assert_ne!(slot(&seeded), pinned, "an owned row must move the bytes");
}

#[test]
fn a_recorded_plan_leaves_out_only_the_current_digests() {
    let source = include_str!("../../corpus/slot.contract");
    let bytes = contract::compile(source).unwrap().encode();
    let mut masked = bytes.clone();
    masked[8..24].fill(0);
    assert_eq!(digests::without_digests(bytes.clone()), masked);
    let refused = |bytes| std::panic::catch_unwind(|| digests::without_digests(bytes)).is_err();
    for digest in [8, 16] {
        let mut old = bytes.clone();
        old[digest] ^= 1;
        assert!(refused(old), "an old digest at byte {digest}");
    }
    assert!(refused(bytes[1..].to_vec()), "no plan");
    assert!(refused([bytes.clone(), bytes].concat()), "two plans");
}

/// Each corpus plan's pinned row, after `seed` changes the compiled plan.
fn corpus_rows(seed: &dyn Fn(&mut exact_plan::Plan)) -> String {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
    let mut files: Vec<_> = (std::fs::read_dir(&corpus).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "contract"))
        .collect();
    files.sort();
    let mut rows = String::new();
    for path in files {
        let Ok(mut plan) = contract::compile_path(&path) else {
            continue;
        };
        seed(&mut plan);
        let name = path.file_name().unwrap().to_str().unwrap();
        rows.push_str(&format!("{name} {}\n", row(plan.encode())));
    }
    rows
}

/// P9's seeds for the lowering (LLP 1191 S4b): what a lowering that reached
/// apps with no component-owned request would emit, every child state of a
/// use outside every region started with the root's, or a gate on a
/// resource that wrote none, moves the pinned bytes of those apps.
#[test]
fn a_lowering_that_reaches_untouched_apps_moves_the_pinned_plan_bytes() {
    let pinned = include_str!("fixtures/plan-bytes.txt");
    assert_eq!(corpus_rows(&|_| {}), pinned, "the unseeded corpus");
    let early = corpus_rows(&|plan| {
        for slot in &mut plan.slots {
            slot.late = false;
        }
    });
    let gated = corpus_rows(&|plan| {
        for r in &mut plan.resources {
            if r.gate.len == 0 && r.args.len > 0 {
                r.gate = exact_plan::ArgsRange {
                    start: r.args.start,
                    len: 1,
                };
            }
        }
    });
    for (seed, rows) in [("early", early), ("gated", gated)] {
        let moved: Vec<&str> = (rows.lines().zip(pinned.lines()))
            .filter(|(seeded, pinned)| seeded != pinned)
            .map(|(seeded, _)| seeded.split(' ').next().unwrap())
            .collect();
        assert!(!moved.is_empty(), "the {seed} seed must move a pinned row");
        eprintln!("{seed}: moves {moved:?}");
    }
}
