/-
Formal Lean 4 specification and soundness proofs for the pure Rust passes
extracted by `semantics/web-extract/`:

1. `host/web-js/src/reads.rs`: `field_mask` and `pure_key`.
2. `runner/src/instance/deps_core.rs`: `deps_closure`, `pack_smi_words`, and
   `masks_overlap`, bridged directly to `Contract.LazyAdopt.disjoint`.

Zero `sorry`, zero custom axioms (`[propext, Classical.choice, Quot.sound]` only).
-/
import Contract.LazyAdoptFrame

namespace Contract.WebExtract

open Contract.LazyAdopt

/-! ## Part 1: `host/web-js/src/reads.rs` (`field_mask`, `pure_key`) -/

/-- Mirrors `reads::is_item`: `i` followed by one or more ASCII digits. -/
def isItemWord (w : String) : Bool :=
  match w.toList with
  | 'i' :: d :: rest => (d :: rest).all fun c => '0' ≤ c && c ≤ '9'
  | _ => false

/-- Parse a decimal `Nat` strictly from non-empty ASCII digits. -/
def parseDigits? (cs : List Char) : Option Nat :=
  match cs with
  | [] => .none
  | _ =>
    cs.foldlM (fun acc c =>
      if '0' ≤ c && c ≤ '9' then .some (acc * 10 + (c.toNat - '0'.toNat))
      else .none) 0

/-- Mirrors `rest.strip_prefix("()[").and_then(|r| r.split_once(']'))...filter(|k| *k < 31)`. -/
def parseFieldIndex (rest : String) : Option Nat :=
  match rest.toList with
  | '(' :: ')' :: '[' :: tail =>
    let digits := tail.takeWhile (· != ']')
    let after := tail.dropWhile (· != ']')
    match after with
    | ']' :: _ =>
      match parseDigits? digits with
      | .some k => if k < 31 then .some k else .none
      | .none => .none
    | _ => .none
  | _ => .none

theorem parseFieldIndex_lt_31 {rest : String} {k : Nat}
    (h : parseFieldIndex rest = .some k) : k < 31 := by
  unfold parseFieldIndex at h
  split at h
  · dsimp only at h
    split at h
    · split at h
      · split at h
        · simp only [Option.some.injEq] at h; subst h; assumption
        · cases h
      · cases h
    · cases h
  · cases h

/-- Mirrors `reads::field_mask` over the token stream produced by `words(code)`. -/
def fieldMaskLoop : List (String × String) → Option String → Nat → Option Nat
  | [], item, mask => item.map fun _ => mask
  | (w, rest) :: more, item, mask =>
    if w.startsWith "d_" then .none
    else if !isItemWord w then fieldMaskLoop more item mask
    else if item.any (· != w) then .none
    else
      match parseFieldIndex rest with
      | .none => .none
      | .some k => fieldMaskLoop more (.some w) (mask ||| (1 <<< k))

def fieldMask (tokens : List (String × String)) : Option Nat :=
  fieldMaskLoop tokens .none 0

private theorem fieldMaskLoop_monotone_bits :
    ∀ (tokens : List (String × String)) (item : Option String) (mask res : Nat),
      fieldMaskLoop tokens item mask = .some res →
      ∀ b, mask.testBit b = true → res.testBit b = true
  | [], item, mask, res, h, b, hb => by
    cases item with
    | none => simp [fieldMaskLoop] at h
    | some _ =>
      simp only [fieldMaskLoop, Option.map_some, Option.some.injEq] at h
      subst h; exact hb
  | (w, rest) :: more, item, mask, res, h, b, hb => by
    simp only [fieldMaskLoop] at h
    by_cases hd : w.startsWith "d_" = true
    · simp [hd] at h
    · simp only [hd, Bool.false_eq_true, ↓reduceIte] at h
      by_cases hi : (!isItemWord w) = true
      · simp only [hi, ↓reduceIte] at h
        exact fieldMaskLoop_monotone_bits more item mask res h b hb
      · simp only [hi, Bool.false_eq_true, ↓reduceIte] at h
        by_cases hc : item.any (· != w) = true
        · simp [hc] at h
        · simp only [hc, Bool.false_eq_true, ↓reduceIte] at h
          cases hp : parseFieldIndex rest with
          | none => simp [hp] at h
          | some k =>
            rw [hp] at h
            apply fieldMaskLoop_monotone_bits more (.some w) (mask ||| (1 <<< k)) res h b
            simp [Nat.testBit_or, hb]

private theorem fieldMaskLoop_sound_aux :
    ∀ (tokens : List (String × String)) (item : Option String) (mask res : Nat),
      fieldMaskLoop tokens item mask = .some res →
      (∀ tok ∈ tokens, tok.1.startsWith "d_" = false) ∧
      ∃ it,
        (∀ prev, item = .some prev → prev = it) ∧
        (∀ tok ∈ tokens, isItemWord tok.1 = true →
          tok.1 = it ∧ ∃ k, k < 31 ∧ parseFieldIndex tok.2 = .some k ∧ res.testBit k = true)
  | [], item, mask, res, h => by
    cases item with
    | none => simp [fieldMaskLoop] at h
    | some it =>
      simp only [fieldMaskLoop, Option.map_some, Option.some.injEq] at h
      exact ⟨(fun _ hm => nomatch hm), ⟨it, (fun prev hp => by cases hp; rfl), (fun _ hm => nomatch hm)⟩⟩
  | (w, rest) :: more, item, mask, res, h => by
    simp only [fieldMaskLoop] at h
    by_cases hd : w.startsWith "d_" = true
    · simp [hd] at h
    · have hdF : w.startsWith "d_" = false := Bool.eq_false_iff.mpr hd
      simp only [hdF, Bool.false_eq_true, ↓reduceIte] at h
      by_cases hi : (!isItemWord w) = true
      · simp only [hi, ↓reduceIte] at h
        have hiF : isItemWord w = false := by simpa using hi
        rcases fieldMaskLoop_sound_aux more item mask res h with ⟨hNoD, it, hPrev, hMore⟩
        refine ⟨?_, it, hPrev, ?_⟩
        · intro tok hmem
          simp only [List.mem_cons] at hmem
          rcases hmem with rfl | hm
          · exact hdF
          · exact hNoD tok hm
        · intro tok hmem hitem
          simp only [List.mem_cons] at hmem
          rcases hmem with rfl | hm
          · simp [hiF] at hitem
          · exact hMore tok hm hitem
      · simp only [hi, Bool.false_eq_true, ↓reduceIte] at h
        have hiT : isItemWord w = true := by simpa using hi
        by_cases hc : item.any (· != w) = true
        · simp [hc] at h
        · simp only [hc, Bool.false_eq_true, ↓reduceIte] at h
          cases hp : parseFieldIndex rest with
          | none => simp [hp] at h
          | some k =>
            rw [hp] at h
            rcases fieldMaskLoop_sound_aux more (.some w) (mask ||| (1 <<< k)) res h with
              ⟨hNoD, it, hPrev, hMore⟩
            have hweq : w = it := hPrev w rfl
            have hkLt : k < 31 := parseFieldIndex_lt_31 hp
            have hbit : res.testBit k = true := by
              apply fieldMaskLoop_monotone_bits more (.some w) (mask ||| (1 <<< k)) res h k
              simp [Nat.testBit_or, Nat.testBit_shiftLeft]
            refine ⟨?_, it, ?_, ?_⟩
            · intro tok hmem
              simp only [List.mem_cons] at hmem
              rcases hmem with rfl | hm
              · exact hdF
              · exact hNoD tok hm
            · intro prev hitemEq
              subst hitemEq
              simp only [Option.any_some, bne_iff_ne, ne_eq] at hc
              exact (Classical.not_not.mp hc).trans hweq
            · intro tok hmem htokItem
              simp only [List.mem_cons] at hmem
              rcases hmem with rfl | hm
              · exact ⟨hweq, k, hkLt, hp, hbit⟩
              · exact hMore tok hm htokItem

/-- Soundness of `reads::field_mask`: whenever `fieldMask tokens = some mask`,
no derive (`d_*`) is referenced, every item read targets one unique item
variable `it`, and every accessed field index `k < 31` has bit `k` set in `mask`. -/
theorem fieldMask_sound {tokens : List (String × String)} {mask : Nat}
    (h : fieldMask tokens = .some mask) :
    (∀ tok ∈ tokens, tok.1.startsWith "d_" = false) ∧
    ∃ it, ∀ tok ∈ tokens, isItemWord tok.1 = true →
      tok.1 = it ∧ ∃ k, k < 31 ∧ parseFieldIndex tok.2 = .some k ∧ mask.testBit k = true := by
  rcases fieldMaskLoop_sound_aux tokens .none 0 mask h with ⟨hNoD, it, _, hItems⟩
  exact ⟨hNoD, it, hItems⟩

/-- Mirrors the per-word predicate of `reads::pure_key`. -/
def isPureWord (item index w : String) : Bool :=
  w == item ||
  w == index ||
  w.startsWith "x_" ||
  w.startsWith "$$s" ||
  w == "cc" || w == "K" ||
  (match w.toList with | c :: _ => '0' ≤ c && c ≤ '9' | [] => false) ||
  w == "true" || w == "false" || w == "null" || w == "undefined"

/-- Mirrors `reads::pure_key`. -/
def pureKey (tokens : List (String × String)) (item index : String) : Bool :=
  tokens.all fun (w, _) => isPureWord item index w

/-- Soundness of `reads::pure_key`: returns `true` iff every word in the token
stream satisfies `isPureWord item index`. -/
theorem pureKey_sound (tokens : List (String × String)) (item index : String) :
    pureKey tokens item index = true ↔ ∀ tok ∈ tokens, isPureWord item index tok.1 = true := by
  simp only [pureKey, List.all_eq_true]

/-! ## Part 2: `runner/src/instance/deps_core.rs` (`deps_closure`, `pack_smi_words`, `masks_overlap`) -/

/-- Direct root-bit and transitive edge summary matching `deps_core::ReadNode`. -/
structure ReadNode where
  rootBits : List Nat := []
  derives : List Nat := []
  resources : List Nat := []
  clock : Bool := false
  isOpaque : Bool := false
  deriving Repr, BEq, Inhabited

/-- Transitive closure result matching `deps_core::ClosureResult`. -/
structure ClosureResult where
  rootBits : List Nat := []
  clock : Bool := false
  isOpaque : Bool := false
  deriving Repr, BEq, Inhabited

/-- Worklist item matching `deps_core::WorkItem`. -/
inductive WorkItem where
  | derive (d : Nat)
  | resource (r : Nat)
  deriving Repr, BEq, DecidableEq, Inhabited

/-- Count of unvisited entries (`false`) in a visited bitvector. -/
def countFalse : List Bool → Nat
  | [] => 0
  | false :: rest => countFalse rest + 1
  | true :: rest => countFalse rest

theorem countFalse_set_true : ∀ (xs : List Bool) (i : Nat) (hi : i < xs.length),
    xs[i]'hi = false → countFalse (xs.set i true) < countFalse xs
  | [], _, hi, _ => by cases hi
  | false :: rest, 0, _, _ => by
    simp only [List.set_cons_zero, countFalse]
    omega
  | true :: rest, 0, _, hf => by
    simp at hf
  | b :: rest, i + 1, hi, hf => by
    have hi' : i < rest.length := Nat.lt_of_succ_lt_succ hi
    have hf' : rest[i]'hi' = false := hf
    have ih := countFalse_set_true rest i hi' hf'
    cases b <;> simp only [List.set_cons_succ, countFalse] <;> omega

/-- Mirrors `deps_core::push_edges`, checking bounds and collecting direct bits + outgoing edges. -/
def pushEdges (node : ReadNode) (deriveLen resourceLen : Nat)
    (outBits : List Nat) (work : List WorkItem) : Option (List Nat × List WorkItem) :=
  if node.derives.any (· ≥ deriveLen) || node.resources.any (· ≥ resourceLen) then .none
  else .some (outBits ++ node.rootBits,
              work ++ node.derives.map WorkItem.derive ++ node.resources.map WorkItem.resource)

/-- Exact worklist loop mirroring `deps_core::deps_closure` (`while let Some(item) = work.pop()`).
Terminates without fuel by the lexicographic measure `(unvisitedCount, work.length)`. -/
def depsWorklist (derives resources : List ReadNode)
    (seenD seenR : List Bool) (outBits : List Nat) (clock : Bool) (work : List WorkItem) :
    ClosureResult :=
  match work with
  | [] => { rootBits := outBits, clock, isOpaque := false }
  | item :: rest =>
    match item with
    | .derive d =>
      if hbd : d < seenD.length then
        if hseen : seenD[d]'hbd = true then
          depsWorklist derives resources seenD seenR outBits clock rest
        else
          have hfalse : seenD[d]'hbd = false := Bool.eq_false_iff.mpr hseen
          have _hdec : countFalse (seenD.set d true) < countFalse seenD :=
            countFalse_set_true seenD d hbd hfalse
          match derives[d]? with
          | .none => { isOpaque := true }
          | .some node =>
            if node.isOpaque then { isOpaque := true }
            else
              match pushEdges node derives.length resources.length outBits rest with
              | .none => { isOpaque := true }
              | .some (outBits', work') =>
                depsWorklist derives resources (seenD.set d true) seenR
                  outBits' (clock || node.clock) work'
      else { isOpaque := true }
    | .resource r =>
      if hbr : r < seenR.length then
        if hseen : seenR[r]'hbr = true then
          depsWorklist derives resources seenD seenR outBits clock rest
        else
          have hfalse : seenR[r]'hbr = false := Bool.eq_false_iff.mpr hseen
          have _hdec : countFalse (seenR.set r true) < countFalse seenR :=
            countFalse_set_true seenR r hbr hfalse
          match resources[r]? with
          | .none => { isOpaque := true }
          | .some node =>
            if node.isOpaque then { isOpaque := true }
            else
              match pushEdges node derives.length resources.length outBits rest with
              | .none => { isOpaque := true }
              | .some (outBits', work') =>
                depsWorklist derives resources seenD (seenR.set r true)
                  outBits' (clock || node.clock) work'
      else { isOpaque := true }
termination_by (countFalse seenD + countFalse seenR, work.length)
decreasing_by
  · exact Prod.Lex.right _ (Nat.lt_succ_self _)
  · exact Prod.Lex.left _ _ (by omega)
  · exact Prod.Lex.right _ (Nat.lt_succ_self _)
  · exact Prod.Lex.left _ _ (by omega)

/-- Mirrors `deps_core::deps_closure`. -/
def depsClosure (start : ReadNode) (derives resources : List ReadNode) : ClosureResult :=
  if start.isOpaque then { isOpaque := true }
  else
    match pushEdges start derives.length resources.length [] [] with
    | .none => { isOpaque := true }
    | .some (outBits, work) =>
      depsWorklist derives resources
        (List.replicate derives.length false)
        (List.replicate resources.length false)
        outBits start.clock work

/-- Relational reachability from `start` through `derives` and `resources`. -/
inductive ReachableItem (derives resources : List ReadNode) (start : ReadNode) : WorkItem → Prop where
  | startDerive {d : Nat} : d ∈ start.derives → ReachableItem derives resources start (.derive d)
  | startResource {r : Nat} : r ∈ start.resources → ReachableItem derives resources start (.resource r)
  | stepDeriveDerive {d d' : Nat} {n : ReadNode} :
      ReachableItem derives resources start (.derive d) →
      derives[d]? = .some n → d' ∈ n.derives →
      ReachableItem derives resources start (.derive d')
  | stepDeriveResource {d r' : Nat} {n : ReadNode} :
      ReachableItem derives resources start (.derive d) →
      derives[d]? = .some n → r' ∈ n.resources →
      ReachableItem derives resources start (.resource r')
  | stepResourceDerive {r d' : Nat} {n : ReadNode} :
      ReachableItem derives resources start (.resource r) →
      resources[r]? = .some n → d' ∈ n.derives →
      ReachableItem derives resources start (.derive d')
  | stepResourceResource {r r' : Nat} {n : ReadNode} :
      ReachableItem derives resources start (.resource r) →
      resources[r]? = .some n → r' ∈ n.resources →
      ReachableItem derives resources start (.resource r')

/-- Loop invariant for `depsWorklist`: every visited node is non-opaque, has its
bits and clock recorded in `(outBits, clock)`, and has all its outgoing edges
either visited or queued in `work`. -/
private def WorkInv (derives resources : List ReadNode)
    (seenD seenR : List Bool) (outBits : List Nat) (clock : Bool) (work : List WorkItem) : Prop :=
  seenD.length = derives.length ∧
  seenR.length = resources.length ∧
  (∀ d (hd : d < derives.length) (hs : d < seenD.length), seenD[d]'hs = true →
    let n := derives[d]'hd
    n.isOpaque = false ∧
    (n.clock = true → clock = true) ∧
    (∀ b ∈ n.rootBits, b ∈ outBits) ∧
    (∀ d' ∈ n.derives, (∃ h, seenD[d']'h = true) ∨ WorkItem.derive d' ∈ work) ∧
    (∀ r' ∈ n.resources, (∃ h, seenR[r']'h = true) ∨ WorkItem.resource r' ∈ work)) ∧
  (∀ r (hr : r < resources.length) (hs : r < seenR.length), seenR[r]'hs = true →
    let n := resources[r]'hr
    n.isOpaque = false ∧
    (n.clock = true → clock = true) ∧
    (∀ b ∈ n.rootBits, b ∈ outBits) ∧
    (∀ d' ∈ n.derives, (∃ h, seenD[d']'h = true) ∨ WorkItem.derive d' ∈ work) ∧
    (∀ r' ∈ n.resources, (∃ h, seenR[r']'h = true) ∨ WorkItem.resource r' ∈ work))

private theorem pushEdges_some {node : ReadNode} {dLen rLen : Nat}
    {outBits outBits' : List Nat} {work work' : List WorkItem}
    (h : pushEdges node dLen rLen outBits work = .some (outBits', work')) :
    outBits' = outBits ++ node.rootBits ∧
    work' = work ++ node.derives.map WorkItem.derive ++ node.resources.map WorkItem.resource ∧
    (∀ d ∈ node.derives, d < dLen) ∧
    (∀ r ∈ node.resources, r < rLen) := by
  unfold pushEdges at h
  by_cases hbad : (node.derives.any (· ≥ dLen) || node.resources.any (· ≥ rLen)) = true
  · simp [hbad] at h
  · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq, Prod.mk.injEq] at h
    simp only [Bool.or_eq_true, not_or, Bool.not_eq_true, List.any_eq_false] at hbad
    refine ⟨h.1.symm, h.2.symm, ?_, ?_⟩
    · intro d hd
      have hnd := hbad.1 d hd
      simp only [decide_eq_false_iff_not, ge_iff_le, Nat.not_le] at hnd
      exact hnd
    · intro r hr
      have hnr := hbad.2 r hr
      simp only [decide_eq_false_iff_not, ge_iff_le, Nat.not_le] at hnr
      exact hnr

private theorem getElem_set_self_or {xs : List Bool} {i j : Nat}
    (hi : i < xs.length) (hj : j < (xs.set i true).length) :
    (xs.set i true)[j]'hj = true ↔ j = i ∨ ∃ hj' : j < xs.length, xs[j]'hj' = true := by
  have hj' : j < xs.length := by simpa using hj
  by_cases hji : j = i
  · subst hji
    simp [List.getElem_set_self]
  · simp [List.getElem_set_ne (Ne.symm hji), hji, hj']

/-- When `depsWorklist` returns a non-opaque result, there exist final closed
visited tables covering every item originally in `seenD`/`seenR`/`work`,
extending `outBits` and `clock`. -/
private theorem depsWorklist_sound (derives resources : List ReadNode)
    (seenD seenR : List Bool) (outBits : List Nat) (clock : Bool) (work : List WorkItem)
    (hInv : WorkInv derives resources seenD seenR outBits clock work)
    (hno : (depsWorklist derives resources seenD seenR outBits clock work).isOpaque = false) :
    (∀ b ∈ outBits, b ∈ (depsWorklist derives resources seenD seenR outBits clock work).rootBits) ∧
    (clock = true → (depsWorklist derives resources seenD seenR outBits clock work).clock = true) ∧
    ∃ seenD' seenR',
      WorkInv derives resources seenD' seenR'
        (depsWorklist derives resources seenD seenR outBits clock work).rootBits
        (depsWorklist derives resources seenD seenR outBits clock work).clock [] ∧
      (∀ d (h1 : d < seenD.length), seenD[d]'h1 = true → ∃ h2, seenD'[d]'h2 = true) ∧
      (∀ r (h1 : r < seenR.length), seenR[r]'h1 = true → ∃ h2, seenR'[r]'h2 = true) ∧
      (∀ item ∈ work, match item with
        | .derive d => ∃ h2, seenD'[d]'h2 = true
        | .resource r => ∃ h2, seenR'[r]'h2 = true) := by
  rcases hInv with ⟨hlenD, hlenR, hSeenD, hSeenR⟩
  cases hwork : work with
  | nil =>
    subst hwork
    unfold depsWorklist
    exact ⟨(fun _ hb => hb), id, seenD, seenR, ⟨hlenD, hlenR, hSeenD, hSeenR⟩,
      (fun d h1 hs => ⟨h1, hs⟩), (fun r h1 hs => ⟨h1, hs⟩), (fun _ hm => nomatch hm)⟩
  | cons item rest =>
    subst hwork
    cases item with
    | derive d =>
      unfold depsWorklist at hno
      dsimp only at hno
      by_cases hbd : d < seenD.length
      · simp only [hbd, ↓reduceDIte] at hno
        by_cases hseen : seenD[d]'hbd = true
        · simp only [hseen] at hno
          have hInvRest : WorkInv derives resources seenD seenR outBits clock rest := by
            refine ⟨hlenD, hlenR, ?_, ?_⟩
            · intro d₀ hd₀ hs₀ hsd₀
              rcases hSeenD d₀ hd₀ hs₀ hsd₀ with ⟨ho, hcl, hbt, hds, hrs⟩
              refine ⟨ho, hcl, hbt, ?_, ?_⟩
              · intro d' hd'
                rcases hds d' hd' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq; exact .inl ⟨hbd, hseen⟩
                  · exact .inr hInRest
              · intro r' hr'
                rcases hrs r' hr' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq
                  · exact .inr hInRest
            · intro r₀ hr₀ hs₀ hsr₀
              rcases hSeenR r₀ hr₀ hs₀ hsr₀ with ⟨ho, hcl, hbt, hds, hrs⟩
              refine ⟨ho, hcl, hbt, ?_, ?_⟩
              · intro d' hd'
                rcases hds d' hd' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq; exact .inl ⟨hbd, hseen⟩
                  · exact .inr hInRest
              · intro r' hr'
                rcases hrs r' hr' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq
                  · exact .inr hInRest
          have ih := depsWorklist_sound derives resources seenD seenR outBits clock rest hInvRest hno
          rcases ih with ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, hWork'⟩
          have hEqRes : depsWorklist derives resources seenD seenR outBits clock (.derive d :: rest) =
              depsWorklist derives resources seenD seenR outBits clock rest := by
            conv => lhs; unfold depsWorklist
            simp [hbd, hseen]
          rw [hEqRes]
          refine ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, ?_⟩
          intro it hit
          simp only [List.mem_cons] at hit
          rcases hit with rfl | hitRest
          · exact hMonoD d hbd hseen
          · exact hWork' it hitRest
        · have hfalse : seenD[d]'hbd = false := Bool.eq_false_iff.mpr hseen
          have _hdec : countFalse (seenD.set d true) < countFalse seenD :=
            countFalse_set_true seenD d hbd hfalse
          simp only [hseen] at hno
          have hdl : d < derives.length := hlenD ▸ hbd
          have hget : derives[d]? = .some (derives[d]'hdl) := List.getElem?_eq_getElem hdl
          rw [hget] at hno
          dsimp only at hno
          by_cases hop : (derives[d]'hdl).isOpaque = true
          · simp [hop] at hno
          · have hopF : (derives[d]'hdl).isOpaque = false := Bool.eq_false_iff.mpr hop
            simp only [hopF, Bool.false_eq_true, ↓reduceIte] at hno
            cases hpe : pushEdges (derives[d]'hdl) derives.length resources.length outBits rest with
            | none => simp [hpe] at hno
            | some pair =>
              rcases pair with ⟨outBits', work'⟩
              rw [hpe] at hno
              dsimp only at hno
              rcases pushEdges_some hpe with ⟨hOutEq, hWorkEq, _, _⟩
              have hInvNext : WorkInv derives resources (seenD.set d true) seenR
                  outBits' (clock || (derives[d]'hdl).clock) work' := by
                refine ⟨by simp [hlenD], hlenR, ?_, ?_⟩
                · intro d₀ hd₀ hs₀ hsd₀
                  rcases (getElem_set_self_or hbd hs₀).mp hsd₀ with rfl | ⟨hs₀', hOld⟩
                  · refine ⟨hopF, fun hc => by simp [hc], fun b hb => by rw [hOutEq]; simp [hb], ?_, ?_⟩
                    · intro d' hd'
                      right; rw [hWorkEq]; simp [List.mem_map, hd']
                    · intro r' hr'
                      right; rw [hWorkEq]; simp [List.mem_map, hr']
                  · rcases hSeenD d₀ hd₀ hs₀' hOld with ⟨ho, hcl, hbt, hds, hrs⟩
                    refine ⟨ho, fun hc => by simp [hcl hc], fun b hb => by rw [hOutEq]; simp [hbt b hb], ?_, ?_⟩
                    · intro d' hd'
                      rcases hds d' hd' with ⟨hd's, h1⟩ | h2
                      · left
                        have hd's' : d' < (seenD.set d true).length := by simpa using hd's
                        exact ⟨hd's', (getElem_set_self_or hbd hd's').mpr (.inr ⟨hd's, h1⟩)⟩
                      · simp only [List.mem_cons] at h2
                        rcases h2 with hEq | hInRest
                        · cases hEq
                          left
                          have hdSet : d < (seenD.set d true).length := by simpa using hbd
                          exact ⟨hdSet, (getElem_set_self_or hbd hdSet).mpr (.inl rfl)⟩
                        · right; rw [hWorkEq]; simp [hInRest]
                    · intro r' hr'
                      rcases hrs r' hr' with h1 | h2
                      · exact .inl h1
                      · simp only [List.mem_cons] at h2
                        rcases h2 with hEq | hInRest
                        · cases hEq
                        · right; rw [hWorkEq]; simp [hInRest]
                · intro r₀ hr₀ hs₀ hsr₀
                  rcases hSeenR r₀ hr₀ hs₀ hsr₀ with ⟨ho, hcl, hbt, hds, hrs⟩
                  refine ⟨ho, fun hc => by simp [hcl hc], fun b hb => by rw [hOutEq]; simp [hbt b hb], ?_, ?_⟩
                  · intro d' hd'
                    rcases hds d' hd' with ⟨hd's, h1⟩ | h2
                    · left
                      have hd's' : d' < (seenD.set d true).length := by simpa using hd's
                      exact ⟨hd's', (getElem_set_self_or hbd hd's').mpr (.inr ⟨hd's, h1⟩)⟩
                    · simp only [List.mem_cons] at h2
                      rcases h2 with hEq | hInRest
                      · cases hEq
                        left
                        have hdSet : d < (seenD.set d true).length := by simpa using hbd
                        exact ⟨hdSet, (getElem_set_self_or hbd hdSet).mpr (.inl rfl)⟩
                      · right; rw [hWorkEq]; simp [hInRest]
                  · intro r' hr'
                    rcases hrs r' hr' with h1 | h2
                    · exact .inl h1
                    · simp only [List.mem_cons] at h2
                      rcases h2 with hEq | hInRest
                      · cases hEq
                      · right; rw [hWorkEq]; simp [hInRest]
              have ih := depsWorklist_sound derives resources (seenD.set d true) seenR
                outBits' (clock || (derives[d]'hdl).clock) work' hInvNext hno
              rcases ih with ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, hWork'⟩
              have hEqRes : depsWorklist derives resources seenD seenR outBits clock (.derive d :: rest) =
                  depsWorklist derives resources (seenD.set d true) seenR
                    outBits' (clock || (derives[d]'hdl).clock) work' := by
                conv => lhs; unfold depsWorklist
                simp [hbd, hseen, hget, hopF, hpe]
              rw [hEqRes]
              refine ⟨fun b hb => hBits b (by rw [hOutEq]; simp [hb]),
                fun hc => hClk (by simp [hc]), seenD', seenR', hInv', ?_, hMonoR, ?_⟩
              · intro d₁ h1 hs1
                have h1' : d₁ < (seenD.set d true).length := by simpa using h1
                exact hMonoD d₁ h1' ((getElem_set_self_or hbd h1').mpr (.inr ⟨h1, hs1⟩))
              · intro it hit
                simp only [List.mem_cons] at hit
                rcases hit with rfl | hitRest
                · have hdSet : d < (seenD.set d true).length := by simpa using hbd
                  exact hMonoD d hdSet ((getElem_set_self_or hbd hdSet).mpr (.inl rfl))
                · exact hWork' it (by rw [hWorkEq]; simp [hitRest])
      · simp [hbd] at hno
    | resource r =>
      unfold depsWorklist at hno
      dsimp only at hno
      by_cases hbr : r < seenR.length
      · simp only [hbr, ↓reduceDIte] at hno
        by_cases hseen : seenR[r]'hbr = true
        · simp only [hseen] at hno
          have hInvRest : WorkInv derives resources seenD seenR outBits clock rest := by
            refine ⟨hlenD, hlenR, ?_, ?_⟩
            · intro d₀ hd₀ hs₀ hsd₀
              rcases hSeenD d₀ hd₀ hs₀ hsd₀ with ⟨ho, hcl, hbt, hds, hrs⟩
              refine ⟨ho, hcl, hbt, ?_, ?_⟩
              · intro d' hd'
                rcases hds d' hd' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq
                  · exact .inr hInRest
              · intro r' hr'
                rcases hrs r' hr' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq; exact .inl ⟨hbr, hseen⟩
                  · exact .inr hInRest
            · intro r₀ hr₀ hs₀ hsr₀
              rcases hSeenR r₀ hr₀ hs₀ hsr₀ with ⟨ho, hcl, hbt, hds, hrs⟩
              refine ⟨ho, hcl, hbt, ?_, ?_⟩
              · intro d' hd'
                rcases hds d' hd' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq
                  · exact .inr hInRest
              · intro r' hr'
                rcases hrs r' hr' with h1 | h2
                · exact .inl h1
                · simp only [List.mem_cons] at h2
                  rcases h2 with hEq | hInRest
                  · cases hEq; exact .inl ⟨hbr, hseen⟩
                  · exact .inr hInRest
          have ih := depsWorklist_sound derives resources seenD seenR outBits clock rest hInvRest hno
          rcases ih with ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, hWork'⟩
          have hEqRes : depsWorklist derives resources seenD seenR outBits clock (.resource r :: rest) =
              depsWorklist derives resources seenD seenR outBits clock rest := by
            conv => lhs; unfold depsWorklist
            simp [hbr, hseen]
          rw [hEqRes]
          refine ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, ?_⟩
          intro it hit
          simp only [List.mem_cons] at hit
          rcases hit with rfl | hitRest
          · exact hMonoR r hbr hseen
          · exact hWork' it hitRest
        · have hfalse : seenR[r]'hbr = false := Bool.eq_false_iff.mpr hseen
          have _hdec : countFalse (seenR.set r true) < countFalse seenR :=
            countFalse_set_true seenR r hbr hfalse
          simp only [hseen] at hno
          have hrl : r < resources.length := hlenR ▸ hbr
          have hget : resources[r]? = .some (resources[r]'hrl) := List.getElem?_eq_getElem hrl
          rw [hget] at hno
          dsimp only at hno
          by_cases hop : (resources[r]'hrl).isOpaque = true
          · simp [hop] at hno
          · have hopF : (resources[r]'hrl).isOpaque = false := Bool.eq_false_iff.mpr hop
            simp only [hopF, Bool.false_eq_true, ↓reduceIte] at hno
            cases hpe : pushEdges (resources[r]'hrl) derives.length resources.length outBits rest with
            | none => simp [hpe] at hno
            | some pair =>
              rcases pair with ⟨outBits', work'⟩
              rw [hpe] at hno
              dsimp only at hno
              rcases pushEdges_some hpe with ⟨hOutEq, hWorkEq, _, _⟩
              have hInvNext : WorkInv derives resources seenD (seenR.set r true)
                  outBits' (clock || (resources[r]'hrl).clock) work' := by
                refine ⟨hlenD, by simp [hlenR], ?_, ?_⟩
                · intro d₀ hd₀ hs₀ hsd₀
                  rcases hSeenD d₀ hd₀ hs₀ hsd₀ with ⟨ho, hcl, hbt, hds, hrs⟩
                  refine ⟨ho, fun hc => by simp [hcl hc], fun b hb => by rw [hOutEq]; simp [hbt b hb], ?_, ?_⟩
                  · intro d' hd'
                    rcases hds d' hd' with h1 | h2
                    · exact .inl h1
                    · simp only [List.mem_cons] at h2
                      rcases h2 with hEq | hInRest
                      · cases hEq
                      · right; rw [hWorkEq]; simp [hInRest]
                  · intro r' hr'
                    rcases hrs r' hr' with ⟨hr's, h1⟩ | h2
                    · left
                      have hr's' : r' < (seenR.set r true).length := by simpa using hr's
                      exact ⟨hr's', (getElem_set_self_or hbr hr's').mpr (.inr ⟨hr's, h1⟩)⟩
                    · simp only [List.mem_cons] at h2
                      rcases h2 with hEq | hInRest
                      · cases hEq
                        left
                        have hrSet : r < (seenR.set r true).length := by simpa using hbr
                        exact ⟨hrSet, (getElem_set_self_or hbr hrSet).mpr (.inl rfl)⟩
                      · right; rw [hWorkEq]; simp [hInRest]
                · intro r₀ hr₀ hs₀ hsr₀
                  rcases (getElem_set_self_or hbr hs₀).mp hsr₀ with rfl | ⟨hs₀', hOld⟩
                  · refine ⟨hopF, fun hc => by simp [hc], fun b hb => by rw [hOutEq]; simp [hb], ?_, ?_⟩
                    · intro d' hd'
                      right; rw [hWorkEq]; simp [List.mem_map, hd']
                    · intro r' hr'
                      right; rw [hWorkEq]; simp [List.mem_map, hr']
                  · rcases hSeenR r₀ hr₀ hs₀' hOld with ⟨ho, hcl, hbt, hds, hrs⟩
                    refine ⟨ho, fun hc => by simp [hcl hc], fun b hb => by rw [hOutEq]; simp [hbt b hb], ?_, ?_⟩
                    · intro d' hd'
                      rcases hds d' hd' with h1 | h2
                      · exact .inl h1
                      · simp only [List.mem_cons] at h2
                        rcases h2 with hEq | hInRest
                        · cases hEq
                        · right; rw [hWorkEq]; simp [hInRest]
                    · intro r' hr'
                      rcases hrs r' hr' with ⟨hr's, h1⟩ | h2
                      · left
                        have hr's' : r' < (seenR.set r true).length := by simpa using hr's
                        exact ⟨hr's', (getElem_set_self_or hbr hr's').mpr (.inr ⟨hr's, h1⟩)⟩
                      · simp only [List.mem_cons] at h2
                        rcases h2 with hEq | hInRest
                        · cases hEq
                          left
                          have hrSet : r < (seenR.set r true).length := by simpa using hbr
                          exact ⟨hrSet, (getElem_set_self_or hbr hrSet).mpr (.inl rfl)⟩
                        · right; rw [hWorkEq]; simp [hInRest]
              have ih := depsWorklist_sound derives resources seenD (seenR.set r true)
                outBits' (clock || (resources[r]'hrl).clock) work' hInvNext hno
              rcases ih with ⟨hBits, hClk, seenD', seenR', hInv', hMonoD, hMonoR, hWork'⟩
              have hEqRes : depsWorklist derives resources seenD seenR outBits clock (.resource r :: rest) =
                  depsWorklist derives resources seenD (seenR.set r true)
                    outBits' (clock || (resources[r]'hrl).clock) work' := by
                conv => lhs; unfold depsWorklist
                simp [hbr, hseen, hget, hopF, hpe]
              rw [hEqRes]
              refine ⟨fun b hb => hBits b (by rw [hOutEq]; simp [hb]),
                fun hc => hClk (by simp [hc]), seenD', seenR', hInv', hMonoD, ?_, ?_⟩
              · intro r₁ h1 hs1
                have h1' : r₁ < (seenR.set r true).length := by simpa using h1
                exact hMonoR r₁ h1' ((getElem_set_self_or hbr h1').mpr (.inr ⟨h1, hs1⟩))
              · intro it hit
                simp only [List.mem_cons] at hit
                rcases hit with rfl | hitRest
                · have hrSet : r < (seenR.set r true).length := by simpa using hbr
                  exact hMonoR r hrSet ((getElem_set_self_or hbr hrSet).mpr (.inl rfl))
                · exact hWork' it (by rw [hWorkEq]; simp [hitRest])
      · simp [hbr] at hno
termination_by (countFalse seenD + countFalse seenR, work.length)
decreasing_by
  · exact Prod.Lex.right _ (by rw [hwork]; exact Nat.lt_succ_self _)
  · exact Prod.Lex.left _ _ (by omega)
  · exact Prod.Lex.right _ (by rw [hwork]; exact Nat.lt_succ_self _)
  · exact Prod.Lex.left _ _ (by omega)

/-- Soundness of `deps_core::deps_closure`: when `depsClosure` returns a
non-opaque result `res`, `start` and every transitively reachable derive and
resource node is in bounds, non-opaque, has all its `rootBits` in `res.rootBits`,
and propagates `clock = true` into `res.clock`. -/
theorem depsClosure_sound {start : ReadNode} {derives resources : List ReadNode}
    (hno : (depsClosure start derives resources).isOpaque = false) :
    let res := depsClosure start derives resources
    start.isOpaque = false ∧
    (start.clock = true → res.clock = true) ∧
    (∀ b ∈ start.rootBits, b ∈ res.rootBits) ∧
    (∀ item, ReachableItem derives resources start item →
      match item with
      | .derive d => ∃ (hd : d < derives.length),
          let n := derives[d]'hd
          n.isOpaque = false ∧ (n.clock = true → res.clock = true) ∧
          (∀ b ∈ n.rootBits, b ∈ res.rootBits)
      | .resource r => ∃ (hr : r < resources.length),
          let n := resources[r]'hr
          n.isOpaque = false ∧ (n.clock = true → res.clock = true) ∧
          (∀ b ∈ n.rootBits, b ∈ res.rootBits)) := by
  unfold depsClosure at hno ⊢
  by_cases hsop : start.isOpaque = true
  · simp [hsop] at hno
  · have hsopF : start.isOpaque = false := Bool.eq_false_iff.mpr hsop
    simp only [hsopF, Bool.false_eq_true, ↓reduceIte] at hno ⊢
    cases hpe : pushEdges start derives.length resources.length [] [] with
    | none => simp [hpe] at hno
    | some pair =>
      rcases pair with ⟨outBits, work⟩
      simp only [hpe] at hno ⊢
      rcases pushEdges_some hpe with ⟨hOutEq, hWorkEq, _, _⟩
      have hInv0 : WorkInv derives resources
          (List.replicate derives.length false)
          (List.replicate resources.length false)
          outBits start.clock work := by
        refine ⟨by simp, by simp, ?_, ?_⟩
        · intro d _ hs htrue; simp [List.getElem_replicate] at htrue
        · intro r _ hs htrue; simp [List.getElem_replicate] at htrue
      rcases depsWorklist_sound derives resources
          (List.replicate derives.length false)
          (List.replicate resources.length false)
          outBits start.clock work hInv0 hno with
        ⟨hBits, hClk, seenD', seenR', ⟨hlenD', hlenR', hSD', hSR'⟩, _, _, hWork'⟩
      have hStartBits : ∀ b ∈ start.rootBits,
          b ∈ (depsWorklist derives resources (List.replicate derives.length false)
                (List.replicate resources.length false) outBits start.clock work).rootBits := by
        intro b hb; exact hBits b (by rw [hOutEq]; simp [hb])
      have hReachSeen : ∀ item, ReachableItem derives resources start item →
          match item with
          | .derive d => ∃ h, seenD'[d]'h = true
          | .resource r => ∃ h, seenR'[r]'h = true := by
        intro item hreach
        induction hreach with
        | startDerive hd =>
          exact hWork' (.derive _) (by rw [hWorkEq]; simp [List.mem_map, hd])
        | startResource hr =>
          exact hWork' (.resource _) (by rw [hWorkEq]; simp [List.mem_map, hr])
        | @stepDeriveDerive d d' n _ hget hd' ih =>
          rcases ih with ⟨hs, htrue⟩
          have hdl : d < derives.length := hlenD' ▸ hs
          have hEqN : derives[d]'hdl = n := by
            rw [List.getElem?_eq_getElem hdl, Option.some.injEq] at hget
            exact hget
          rcases hSD' d hdl hs htrue with ⟨_, _, _, hds, _⟩
          rw [hEqN] at hds
          rcases hds d' hd' with h1 | h2
          · exact h1
          · cases h2
        | @stepDeriveResource d r' n _ hget hr' ih =>
          rcases ih with ⟨hs, htrue⟩
          have hdl : d < derives.length := hlenD' ▸ hs
          have hEqN : derives[d]'hdl = n := by
            rw [List.getElem?_eq_getElem hdl, Option.some.injEq] at hget
            exact hget
          rcases hSD' d hdl hs htrue with ⟨_, _, _, _, hrs⟩
          rw [hEqN] at hrs
          rcases hrs r' hr' with h1 | h2
          · exact h1
          · cases h2
        | @stepResourceDerive r d' n _ hget hd' ih =>
          rcases ih with ⟨hs, htrue⟩
          have hrl : r < resources.length := hlenR' ▸ hs
          have hEqN : resources[r]'hrl = n := by
            rw [List.getElem?_eq_getElem hrl, Option.some.injEq] at hget
            exact hget
          rcases hSR' r hrl hs htrue with ⟨_, _, _, hds, _⟩
          rw [hEqN] at hds
          rcases hds d' hd' with h1 | h2
          · exact h1
          · cases h2
        | @stepResourceResource r r' n _ hget hr' ih =>
          rcases ih with ⟨hs, htrue⟩
          have hrl : r < resources.length := hlenR' ▸ hs
          have hEqN : resources[r]'hrl = n := by
            rw [List.getElem?_eq_getElem hrl, Option.some.injEq] at hget
            exact hget
          rcases hSR' r hrl hs htrue with ⟨_, _, _, _, hrs⟩
          rw [hEqN] at hrs
          rcases hrs r' hr' with h1 | h2
          · exact h1
          · cases h2
      refine ⟨trivial, hClk, hStartBits, ?_⟩
      intro item hreach
      have hSeen := hReachSeen item hreach
      cases item with
      | derive d =>
        rcases hSeen with ⟨hs, htrue⟩
        have hd : d < derives.length := hlenD' ▸ hs
        rcases hSD' d hd hs htrue with ⟨ho, hcl, hbt, _, _⟩
        exact ⟨hd, ho, hcl, hbt⟩
      | resource r =>
        rcases hSeen with ⟨hs, htrue⟩
        have hr : r < resources.length := hlenR' ▸ hs
        rcases hSR' r hr hs htrue with ⟨ho, hcl, hbt, _, _⟩
        exact ⟨hr, ho, hcl, hbt⟩

/-! ## Part 3: 31-bit SMI packing (`pack_smi_words`) and overlap (`masks_overlap`) -/

/-- Whether bit `b` is set in a 31-bit SMI word list `words`. -/
def smiBitSet (words : List Nat) (b : Nat) : Bool :=
  match words[b / 31]? with
  | .none => false
  | .some w => w.testBit (b % 31)

/-- Set bit `b` in a 31-bit SMI word list, extending with zeros as needed. -/
def setSmiBit (words : List Nat) (b : Nat) : List Nat :=
  let wi := b / 31
  let shift := b % 31
  let padded := if words.length ≤ wi then words ++ List.replicate (wi + 1 - words.length) 0 else words
  padded.set wi ((padded[wi]?.getD 0) ||| (1 <<< shift))

private theorem getElem?_pad_eq (words : List Nat) (wi j : Nat) :
    let padded := if words.length ≤ wi then words ++ List.replicate (wi + 1 - words.length) 0 else words
    (padded[j]?.getD 0) = (words[j]?.getD 0) := by
  dsimp only
  split
  · rename_i hle
    by_cases hj : j < words.length
    · rw [List.getElem?_append_left hj]
    · have hjGe : words.length ≤ j := Nat.le_of_not_lt hj
      rw [List.getElem?_eq_none hjGe, List.getElem?_append_right hjGe]
      by_cases h2 : j - words.length < wi + 1 - words.length
      · have h2' : j - words.length < (List.replicate (wi + 1 - words.length) 0).length := by
          simp [h2]
        rw [List.getElem?_eq_getElem h2', List.getElem_replicate]
        rfl
      · have h2' : (List.replicate (wi + 1 - words.length) 0).length ≤ j - words.length := by
          simp; omega
        rw [List.getElem?_eq_none h2']
  · rfl

theorem smiBitSet_setSmiBit_self (words : List Nat) (b : Nat) :
    smiBitSet (setSmiBit words b) b = true := by
  unfold smiBitSet setSmiBit
  dsimp only
  have hlen : b / 31 < (if words.length ≤ b / 31 then words ++ List.replicate (b / 31 + 1 - words.length) 0 else words).length := by
    split
    · simp only [List.length_append, List.length_replicate]; omega
    · omega
  rw [List.getElem?_set_self hlen]
  simp [Nat.testBit_or, Nat.testBit_shiftLeft]

theorem smiBitSet_setSmiBit_mono (words : List Nat) (b c : Nat)
    (hc : smiBitSet words c = true) :
    smiBitSet (setSmiBit words b) c = true := by
  unfold smiBitSet at hc ⊢
  unfold setSmiBit
  dsimp only
  have hlen : b / 31 < (if words.length ≤ b / 31 then words ++ List.replicate (b / 31 + 1 - words.length) 0 else words).length := by
    split
    · simp only [List.length_append, List.length_replicate]; omega
    · omega
  have hpadEq := getElem?_pad_eq words (b / 31) (c / 31)
  cases hw : words[c / 31]? with
  | none => simp [hw] at hc
  | some w =>
    rw [hw] at hc
    by_cases hEq : c / 31 = b / 31
    · rw [hEq, List.getElem?_set_self hlen]
      dsimp only
      have hw' : words[b / 31]? = some w := hEq ▸ hw
      have hpw : (if words.length ≤ b / 31 then words ++ List.replicate (b / 31 + 1 - words.length) 0 else words)[b / 31]?.getD 0 = w := by
        simpa [hEq, hw'] using hpadEq
      rw [hpw]
      simp [Nat.testBit_or, hc]
    · rw [List.getElem?_set_ne (Ne.symm hEq)]
      have hpw : (if words.length ≤ b / 31 then words ++ List.replicate (b / 31 + 1 - words.length) 0 else words)[c / 31]?.getD 0 = w := by
        simpa [hw] using hpadEq
      cases hpc : (if words.length ≤ b / 31 then words ++ List.replicate (b / 31 + 1 - words.length) 0 else words)[c / 31]? with
      | none =>
        have hzero : 0 = w := by simpa [hpc] using hpw
        subst hzero
        simp at hc
      | some pw =>
        have hEqW : pw = w := by simpa [hpc] using hpw
        subst hEqW
        exact hc

/-- Strip trailing zero words, matching `while words.last() == Some(&0) { words.pop(); }`. -/
def trimZeroWords : List Nat → List Nat
  | [] => []
  | w :: rest =>
    let tail := trimZeroWords rest
    if w == 0 && tail.isEmpty then [] else w :: tail

theorem smiBitSet_trimZeroWords (words : List Nat) (b : Nat) :
    smiBitSet (trimZeroWords words) b = smiBitSet words b := by
  suffices h : ∀ (ws : List Nat) (i : Nat), (trimZeroWords ws)[i]?.getD 0 = ws[i]?.getD 0 by
    unfold smiBitSet
    have hi := h words (b / 31)
    cases h1 : (trimZeroWords words)[b / 31]? with
    | none =>
      cases h2 : words[b / 31]? with
      | none => rfl
      | some v =>
        rw [h1, h2] at hi
        simp only [Option.getD_none, Option.getD_some] at hi
        rw [← hi]
        simp
    | some u =>
      cases h2 : words[b / 31]? with
      | none =>
        rw [h1, h2] at hi
        simp only [Option.getD_none, Option.getD_some] at hi
        rw [hi]
        simp
      | some v =>
        rw [h1, h2] at hi
        simp only [Option.getD_some] at hi
        rw [hi]
  intro ws
  induction ws with
  | nil => intro _; rfl
  | cons w rest ih =>
    intro i
    simp only [trimZeroWords]
    cases htr : (w == 0 && (trimZeroWords rest).isEmpty) with
    | true =>
      simp only [↓reduceIte]
      simp only [Bool.and_eq_true, beq_iff_eq, List.isEmpty_iff] at htr
      rcases htr with ⟨rfl, hnil⟩
      cases i with
      | zero => rfl
      | succ j =>
        have hj := ih j
        rw [hnil] at hj
        simpa using hj
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte]
      cases i with
      | zero => rfl
      | succ j => exact ih j

/-- Mirrors `deps_core::pack_smi_words`. -/
def packSmiWords (bits : List Nat) (clock : Bool) (clockBit : Nat) (isOpaque : Bool) :
    Option (List Nat) :=
  if isOpaque then .none
  else
    let w0 := bits.foldl setSmiBit []
    let w1 := if clock then setSmiBit w0 clockBit else w0
    .some (trimZeroWords w1)

private theorem smiBitSet_foldl_setSmiBit_mono (bits : List Nat) (init : List Nat) (b : Nat)
    (hb : smiBitSet init b = true) :
    smiBitSet (bits.foldl setSmiBit init) b = true := by
  induction bits generalizing init with
  | nil => exact hb
  | cons x rest ih =>
    exact ih (setSmiBit init x) (smiBitSet_setSmiBit_mono init x b hb)

private theorem smiBitSet_foldl_setSmiBit_mem (bits : List Nat) (init : List Nat) {b : Nat}
    (hmem : b ∈ bits) :
    smiBitSet (bits.foldl setSmiBit init) b = true := by
  induction bits generalizing init with
  | nil => cases hmem
  | cons x rest ih =>
    simp only [List.mem_cons] at hmem
    rcases hmem with rfl | hrest
    · exact smiBitSet_foldl_setSmiBit_mono rest (setSmiBit init b) b (smiBitSet_setSmiBit_self init b)
    · exact ih (setSmiBit init x) hrest

/-- Soundness of `deps_core::pack_smi_words`: every bit in `bits` (and `clockBit`
when `clock = true`) is set in the packed 31-bit SMI words. -/
theorem packSmiWords_sound {bits : List Nat} {clock isOpaque : Bool} {clockBit : Nat}
    {words : List Nat}
    (h : packSmiWords bits clock clockBit isOpaque = .some words) :
    isOpaque = false ∧
    (∀ b ∈ bits, smiBitSet words b = true) ∧
    (clock = true → smiBitSet words clockBit = true) := by
  unfold packSmiWords at h
  by_cases hop : isOpaque = true
  · simp [hop] at h
  · have hopF : isOpaque = false := Bool.eq_false_iff.mpr hop
    simp only [hopF, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
    subst h
    refine ⟨hopF, ?_, ?_⟩
    · intro b hb
      rw [smiBitSet_trimZeroWords]
      have hm := smiBitSet_foldl_setSmiBit_mem bits [] hb
      cases clock
      · exact hm
      · exact smiBitSet_setSmiBit_mono _ clockBit b hm
    · intro hc
      rw [smiBitSet_trimZeroWords]
      simp only [hc, ↓reduceIte]
      exact smiBitSet_setSmiBit_self _ clockBit

/-- Mirrors `deps_core::masks_overlap`. -/
def masksOverlap (rd wr : Option (List Nat)) : Bool :=
  let rdEmpty := match rd with | .some w => w.isEmpty | .none => false
  let wrEmpty := match wr with | .some w => w.isEmpty | .none => false
  if rdEmpty || wrEmpty then false
  else
    match rd, wr with
    | .some rw, .some ww => (rw.zip ww).any fun (a, b) => (a &&& b) != 0
    | _, _ => true

private theorem zip_any_false_getElem {rw ww : List Nat}
    (h : ((rw.zip ww).any fun (a, b) => (a &&& b) != 0) = false)
    {i : Nat} (hr : i < rw.length) (hw : i < ww.length) :
    (rw[i]'hr &&& ww[i]'hw) = 0 := by
  simp only [List.any_eq_false, bne_iff_ne, ne_eq, Classical.not_not] at h
  have hmem : (rw[i]'hr, ww[i]'hw) ∈ rw.zip ww := by
    have hlen : i < (rw.zip ww).length := by simp [List.length_zip]; omega
    have hget : (rw.zip ww)[i]'hlen = (rw[i]'hr, ww[i]'hw) := List.getElem_zip
    rw [← hget]
    exact List.getElem_mem hlen
  exact h (rw[i]'hr, ww[i]'hw) hmem

/-- Soundness of `deps_core::masks_overlap`: when `masksOverlap (some rw) (some ww) = false`,
no bit index `b` is set in both `rw` and `ww`. -/
theorem masksOverlap_false_disjoint {rw ww : List Nat}
    (h : masksOverlap (.some rw) (.some ww) = false) (b : Nat) :
    !(smiBitSet rw b && smiBitSet ww b) = true := by
  unfold masksOverlap at h
  dsimp only at h
  by_cases hempty : (rw.isEmpty || ww.isEmpty) = true
  · simp only [Bool.or_eq_true, List.isEmpty_iff] at hempty
    rcases hempty with rfl | rfl <;> simp [smiBitSet]
  · simp only [hempty, Bool.false_eq_true, ↓reduceIte] at h
    unfold smiBitSet
    by_cases hr : b / 31 < rw.length
    · by_cases hw : b / 31 < ww.length
      · rw [List.getElem?_eq_getElem hr, List.getElem?_eq_getElem hw]
        have hand := zip_any_false_getElem h hr hw
        have hbit : (rw[b / 31]'hr &&& ww[b / 31]'hw).testBit (b % 31) = false := by
          simp [hand]
        rw [Nat.testBit_and] at hbit
        simp [hbit]
      · rw [List.getElem?_eq_none (Nat.le_of_not_lt hw)]; simp
    · rw [List.getElem?_eq_none (Nat.le_of_not_lt hr)]; simp

/-- End-to-end bridge connecting `deps_core` (`packSmiWords` + `masksOverlap`)
to `Contract.LazyAdopt.disjoint`: if a `ReadSet` and `WriteSet` are encoded into
31-bit SMI masks using an injective bit assignment `bitOf` (with `clockBit`
distinct from name bits) and `masksOverlap` returns `false`, then
`Contract.LazyAdopt.disjoint r w = true`. -/
theorem masksOverlap_implies_lazyAdopt_disjoint
    (r : ReadSet) (w : WriteSet) (bitOf : String → Nat) (clockBit : Nat)
    (hDisj : masksOverlap
      (packSmiWords (r.names.map bitOf) r.readsClock clockBit r.isOpaque)
      (packSmiWords (w.names.map bitOf) w.writesClock clockBit w.isOpaque) = false) :
    Contract.LazyAdopt.disjoint r w = true := by
  unfold Contract.LazyAdopt.disjoint
  by_cases hre : (!r.isOpaque && !r.readsClock && r.names.isEmpty) = true
  · simp [hre]
  · by_cases hwe : (!w.isOpaque && !w.writesClock && w.names.isEmpty) = true
    · simp [hwe]
    · simp only [Bool.not_eq_true] at hre hwe
      simp only [hre, hwe, Bool.or_self, Bool.false_eq_true, ↓reduceIte]
      have hNonEmpty : ∀ (op clk : Bool) (ns : List String) (ws : List Nat),
          (!op && !clk && ns.isEmpty) = false →
          packSmiWords (ns.map bitOf) clk clockBit op = .some ws →
          ws.isEmpty = false := by
        intro op clk ns ws hne hpk
        rcases packSmiWords_sound hpk with ⟨hopF, hbits, hclk⟩
        cases hempty : ws.isEmpty with
        | false => rfl
        | true =>
          have hnil : ws = [] := List.isEmpty_iff.mp hempty
          subst hnil
          cases clk with
          | true =>
            have := hclk rfl
            simp [smiBitSet] at this
          | false =>
            cases ns with
            | nil => simp [hopF] at hne
            | cons x _ =>
              have := hbits (bitOf x) (by simp)
              simp [smiBitSet] at this
      cases hrop : r.isOpaque with
      | true =>
        cases hwop : w.isOpaque with
        | true =>
          simp [packSmiWords, hrop, hwop, masksOverlap] at hDisj
        | false =>
          cases hpkW : packSmiWords (w.names.map bitOf) w.writesClock clockBit false with
          | none => simp [packSmiWords] at hpkW
          | some ww =>
            have hneW := hNonEmpty false w.writesClock w.names ww (by simpa [hwop] using hwe) hpkW
            rw [hrop, hwop, hpkW] at hDisj
            simp [packSmiWords, masksOverlap, hneW] at hDisj
      | false =>
        cases hwop : w.isOpaque with
        | true =>
          cases hpkR : packSmiWords (r.names.map bitOf) r.readsClock clockBit false with
          | none => simp [packSmiWords] at hpkR
          | some rw =>
            have hneR := hNonEmpty false r.readsClock r.names rw (by simpa [hrop] using hre) hpkR
            rw [hrop, hwop, hpkR] at hDisj
            simp [packSmiWords, masksOverlap, hneR] at hDisj
        | false =>
          simp only [Bool.or_self, Bool.false_eq_true, ↓reduceIte, Bool.and_eq_true, Bool.not_eq_true']
          cases hpkR : packSmiWords (r.names.map bitOf) r.readsClock clockBit false with
          | none => simp [packSmiWords] at hpkR
          | some rw =>
            cases hpkW : packSmiWords (w.names.map bitOf) w.writesClock clockBit false with
            | none => simp [packSmiWords] at hpkW
            | some ww =>
              rw [hrop, hwop, hpkR, hpkW] at hDisj
              rcases packSmiWords_sound hpkR with ⟨_, hRB, hRC⟩
              rcases packSmiWords_sound hpkW with ⟨_, hWB, hWC⟩
              constructor
              · cases hclkBoth : (r.readsClock && w.writesClock) with
                | false => rfl
                | true =>
                  simp only [Bool.and_eq_true] at hclkBoth
                  have h1 := hRC hclkBoth.1
                  have h2 := hWC hclkBoth.2
                  have hd := masksOverlap_false_disjoint hDisj clockBit
                  simp [h1, h2] at hd
              · rw [List.any_eq_false]
                intro x hx
                cases hcw : w.names.contains x with
                | false => simp
                | true =>
                  have hxw : x ∈ w.names := List.contains_iff_mem.mp hcw
                  have h1 := hRB (bitOf x) (List.mem_map_of_mem hx)
                  have h2 := hWB (bitOf x) (List.mem_map_of_mem hxw)
                  have hd := masksOverlap_false_disjoint hDisj (bitOf x)
                  simp [h1, h2] at hd

end Contract.WebExtract
