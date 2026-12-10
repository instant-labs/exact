# Pure web compiler passes, Aeneas extraction scaffold, and Lean proofs

This directory mirrors `semantics/vm-extract/` for the pure Rust passes that
drive Exact's web target (`host/web-js/` and `runner/src/instance/`):

- `host/web-js/src/reads.rs`: `field_mask` (per-row item field read bitmask for
  fine-grained `each` updates) and `pure_key` (whether a row key reads only the
  row item, row index, and pure helpers).
- `runner/src/instance/deps_core.rs`: `deps_closure` (worklist fixed-point
  transitive closure over derive and resource graphs), `pack_smi_words`
  (31-bit SMI mask packing), and `masks_overlap` (bit-disjointness test used by
  overlap-guarded lazy adoption).

```
host/web-js/src/reads.rs        ──#[path]──┐
                                           ├──► src/lib.rs (crate web-extract, standalone workspace)
runner/src/instance/deps_core.rs ─#[path]──┘
        │ Charon (MIR -> LLBC)              │ Aeneas (LLBC -> pure Lean)
        └───────────────► generated Lean    └── checked by check.sh (exits 77 when tools absent)
semantics/Contract/WebExtractSpec.lean      Lean 4.34.1 soundness proofs (always built by lake)
```

## What is proved (`semantics/Contract/WebExtractSpec.lean`)

All proofs compile under `semantics/`'s pinned Lean toolchain with zero `sorry`
and standard Lean axioms (`[propext, Classical.choice, Quot.sound]`):

1. **`reads::field_mask` and `reads::pure_key`:**
   - `fieldMask_sound`: whenever `fieldMask` returns `some mask`, no derive
     reference (`d_*`) appears, all item references target a single item
     variable `it`, and every accessed field index `k < 31` has bit `k` set in
     `mask`.
   - `pureKey_sound`: `pureKey` returns `true` if and only if every non-literal
     word is `item`, `index`, a pure runtime helper (`x_*`, `$$s*`, `cc`, `K`),
     a numeric literal, or a JS primitive keyword (`true`, `false`, `null`,
     `undefined`).
2. **`deps_core::deps_closure`, `pack_smi_words`, and `masks_overlap`:**
   - Termination of the exact `List Bool` visited-set worklist loop via the
     strictly decreasing lexicographic measure `(unvisitedCount, work.length)`.
   - `depsClosure_sound`: every transitively reachable derive/resource node's
     root bits and clock flag appear in the non-opaque result, and any
     reachable opaque node or out-of-range edge forces `opaque = true`.
   - `packSmiWords_sound`: every bit in `bits` (and `clockBit` when
     `clock = true`) is set in the packed 31-bit SMI word vector.
   - `masksOverlap_false_disjoint`: `masksOverlap (some rw) (some ww) = false`
     implies every bit index `b` is absent from at least one mask.
   - `masksOverlap_implies_lazyAdopt_disjoint`: bridges packed bitmasks directly
     to `Contract.LazyAdopt.disjoint`, connecting `deps_core.rs` to
     `Contract.LazyAdopt.lazy_adoption_refinement`.

## Running it

```sh
cargo test --manifest-path semantics/web-extract/Cargo.toml
sh semantics/web-extract/check.sh
```

`cargo test` compiles and tests the shipped `reads.rs` and `deps_core.rs` files
in complete isolation with zero external crate dependencies. `check.sh` runs
Charon + Aeneas extraction and skips cleanly with exit status `77` when
`CHARON` or `AENEAS_DIR` is not installed.
