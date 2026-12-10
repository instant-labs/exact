/-
Trace-level proofs for the web target contract (`docs/web-engine-contract.md`):

1. **Commit-phase isolation (`host/web-js/commit-phase.js`):**
   Any trace executing `WritePhase` followed by `ReadPhase` (and any full
   six-phase commit pipeline `preRead -> write -> postLayoutWrite -> postMeasure
   -> focusAndCommands -> observe`) has strictly monotonic phase order and zero
   layout-read steps interleaved between DOM-write steps
   (`no_interleaved_read_write`, `commit_trace_phase_isolated`).

2. **Monomorphic state-shape preservation (`Contract.Runtime`, `Contract.Invariant`):**
   Across boot, settlement, `runAction`, `nextCommit`, `dispatch`, `advance`,
   `Event.step`, `Observe.step`, and all `Reachable` configurations of a
   Contract program, the state slot key list (`configSlotShape`) is strictly
   invariant in exact order with zero additions or deletions
   (`step_preserves_state_shape`, `reachable_preserves_state_shape`), and
   `applyRowWrites` preserves every row's slot key list.

Zero `sorry`, zero custom axioms.
-/
import Contract.Invariant
import Contract.Observe

namespace Contract.CommitPhases

open Contract

/-! ## Part 1: Commit-phase isolation -/

/-- Ordered commit phases mirroring `host/web-js/commit-phase.js`. -/
inductive Phase where
  | preRead
  | write
  | postLayoutWrite
  | postMeasure
  | focusAndCommands
  | observe
  deriving Repr, BEq, DecidableEq, Inhabited

/-- Numeric rank matching `PHASE_PRE_READ .. PHASE_OBSERVE` (`0 .. 5`). -/
def Phase.rank : Phase → Nat
  | .preRead => 0
  | .write => 1
  | .postLayoutWrite => 2
  | .postMeasure => 3
  | .focusAndCommands => 4
  | .observe => 5

/-- Observable browser-side operation categories performed during a commit. -/
inductive CommitOp where
  | domWrite (tag : String)
  | layoutRead (tag : String)
  | focusCmd (tag : String)
  | observeEvent (tag : String)
  deriving Repr, BEq, DecidableEq, Inhabited

def CommitOp.isDomWrite : CommitOp → Bool
  | .domWrite _ => true
  | _ => false

def CommitOp.isLayoutRead : CommitOp → Bool
  | .layoutRead _ => true
  | _ => false

/-- A single trace event annotated with the phase that executed it. -/
structure PhaseStep where
  phase : Phase
  op : CommitOp
  deriving Repr, BEq, DecidableEq, Inhabited

/-- A write-only phase payload (zero layout reads). -/
structure WritePhase where
  ops : List CommitOp
  noReads : ∀ op ∈ ops, op.isLayoutRead = false

/-- A read-only phase payload (zero DOM writes). -/
structure ReadPhase where
  ops : List CommitOp
  noWrites : ∀ op ∈ ops, op.isDomWrite = false

/-- A command/focus or observer payload (neither DOM writes nor layout reads). -/
structure PureSidePhase where
  ops : List CommitOp
  noWrites : ∀ op ∈ ops, op.isDomWrite = false
  noReads : ∀ op ∈ ops, op.isLayoutRead = false

/-- A full six-phase commit pipeline matching `runCommitPhases` in `host/web-js/commit-phase.js`. -/
structure CommitPipeline where
  preRead : ReadPhase
  write : WritePhase
  postLayoutWrite : WritePhase
  postMeasure : ReadPhase
  focusAndCommands : PureSidePhase
  observe : PureSidePhase

/-- Tag every operation in `ops` with `ph`. -/
def tagPhase (ph : Phase) (ops : List CommitOp) : List PhaseStep :=
  ops.map fun op => ⟨ph, op⟩

/-- Execute a six-phase commit pipeline, skipping layout write/measure when `domDirty = false`. -/
def runCommitPhasesTrace (pipe : CommitPipeline) (domDirty : Bool) : List PhaseStep :=
  tagPhase .preRead pipe.preRead.ops ++
  tagPhase .write pipe.write.ops ++
  (if domDirty then tagPhase .postLayoutWrite pipe.postLayoutWrite.ops else []) ++
  (if domDirty then tagPhase .postMeasure pipe.postMeasure.ops else []) ++
  tagPhase .focusAndCommands pipe.focusAndCommands.ops ++
  tagPhase .observe pipe.observe.ops

/-- Execute a slice settlement (`runSlice` in `host/web-js/commit-phase.js`). -/
def runSliceTrace (write : WritePhase) (postLayoutWrite : WritePhase)
    (postMeasure : ReadPhase) (domDirty : Bool) : List PhaseStep :=
  tagPhase .write write.ops ++
  (if domDirty then tagPhase .postLayoutWrite postLayoutWrite.ops else []) ++
  (if domDirty then tagPhase .postMeasure postMeasure.ops else [])

/-- No layout-read step occurs strictly between any two DOM-write steps
(zero forced synchronous layouts / write-read-write thrashing). -/
def TraceNoInterleavedReadWrite (ops : List CommitOp) : Prop :=
  ∀ (i j k : Nat) (hi : i < ops.length) (hj : j < ops.length) (hk : k < ops.length),
    i < j → j < k →
    (ops[i]'hi).isDomWrite = true →
    (ops[k]'hk).isDomWrite = true →
    (ops[j]'hj).isLayoutRead = false

/-- Phase ranks are monotonically non-decreasing across the trace. -/
def PhaseMonotonic (trace : List PhaseStep) : Prop :=
  ∀ (i j : Nat) (hi : i < trace.length) (hj : j < trace.length),
    i ≤ j → (trace[i]'hi).phase.rank ≤ (trace[j]'hj).phase.rank

/-- A contiguous block `[lo, hi)` holds every DOM write in `ops` and contains zero layout reads. -/
private theorem noInterleaved_of_window (ops : List CommitOp) (lo hi : Nat)
    (hWriteIn : ∀ (i : Nat) (h : i < ops.length), (ops[i]'h).isDomWrite = true → lo ≤ i ∧ i < hi)
    (hNoReadIn : ∀ (j : Nat) (h : j < ops.length), lo ≤ j → j < hi → (ops[j]'h).isLayoutRead = false) :
    TraceNoInterleavedReadWrite ops := by
  intro i j k hi' hj' hk' hij hjk hwi hwk
  have hlo : lo ≤ i := (hWriteIn i hi' hwi).1
  have hhi : k < hi := (hWriteIn k hk' hwk).2
  exact hNoReadIn j hj' (Nat.le_trans hlo (Nat.le_of_lt hij)) (Nat.lt_trans hjk hhi)

/-- Executing a `WritePhase` followed by a `ReadPhase` has zero layout-read steps
interleaved between DOM-write steps. -/
theorem no_interleaved_read_write (w : WritePhase) (r : ReadPhase) :
    TraceNoInterleavedReadWrite (w.ops ++ r.ops) := by
  apply noInterleaved_of_window (w.ops ++ r.ops) 0 w.ops.length
  · intro i hi hwrite
    refine ⟨Nat.zero_le i, ?_⟩
    by_cases hlt : i < w.ops.length
    · exact hlt
    · have hge : w.ops.length ≤ i := Nat.le_of_not_lt hlt
      have hrIdx : i - w.ops.length < r.ops.length := by
        simp only [List.length_append] at hi
        omega
      have heq : (w.ops ++ r.ops)[i]'hi = r.ops[i - w.ops.length]'hrIdx := by
        rw [List.getElem_append_right hge]
      rw [heq] at hwrite
      have hno := r.noWrites _ (List.getElem_mem hrIdx)
      rw [hno] at hwrite
      cases hwrite
  · intro j hj _ hlt
    have heq : (w.ops ++ r.ops)[j]'hj = w.ops[j]'hlt := by
      rw [List.getElem_append_left hlt]
    rw [heq]
    exact w.noReads _ (List.getElem_mem hlt)

/-- General three-stage isolation: pre-reads followed by writes followed by post-reads/commands
never interleave a layout read between two DOM writes. -/
theorem pre_write_post_no_interleaved (pre : List CommitOp) (w : WritePhase) (post : List CommitOp)
    (hPreNoWrite : ∀ op ∈ pre, op.isDomWrite = false)
    (hPostNoWrite : ∀ op ∈ post, op.isDomWrite = false) :
    TraceNoInterleavedReadWrite (pre ++ w.ops ++ post) := by
  apply noInterleaved_of_window (pre ++ w.ops ++ post) pre.length (pre.length + w.ops.length)
  · intro i hi hwrite
    by_cases h1 : i < pre.length
    · have hltPW : i < (pre ++ w.ops).length := by simp only [List.length_append]; omega
      have heq : (pre ++ w.ops ++ post)[i]'hi = pre[i]'h1 := by
        rw [List.getElem_append_left hltPW, List.getElem_append_left h1]
      rw [heq] at hwrite
      have hno := hPreNoWrite _ (List.getElem_mem h1)
      rw [hno] at hwrite
      cases hwrite
    · by_cases h2 : i < pre.length + w.ops.length
      · omega
      · have hgePW : (pre ++ w.ops).length ≤ i := by simp only [List.length_append]; omega
        have hpIdx : i - (pre ++ w.ops).length < post.length := by
          simp only [List.length_append] at hi ⊢; omega
        have heq : (pre ++ w.ops ++ post)[i]'hi = post[i - (pre ++ w.ops).length]'hpIdx := by
          rw [List.getElem_append_right hgePW]
        rw [heq] at hwrite
        have hno := hPostNoWrite _ (List.getElem_mem hpIdx)
        rw [hno] at hwrite
        cases hwrite
  · intro j hj hlo hhi
    have hltPW : j < (pre ++ w.ops).length := by simp only [List.length_append]; omega
    have hwIdx : j - pre.length < w.ops.length := by omega
    have heq : (pre ++ w.ops ++ post)[j]'hj = w.ops[j - pre.length]'hwIdx := by
      rw [List.getElem_append_left hltPW, List.getElem_append_right hlo]
    rw [heq]
    exact w.noReads _ (List.getElem_mem hwIdx)

private theorem phaseMonotonic_tagPhase (ph : Phase) (ops : List CommitOp) :
    PhaseMonotonic (tagPhase ph ops) := by
  intro i j hi hj _
  simp only [tagPhase, List.getElem_map]
  exact Nat.le_refl _

private theorem phaseMonotonic_append {a b : List PhaseStep}
    (ha : PhaseMonotonic a) (hb : PhaseMonotonic b)
    (hab : ∀ x ∈ a, ∀ y ∈ b, x.phase.rank ≤ y.phase.rank) :
    PhaseMonotonic (a ++ b) := by
  intro i j hi hj hij
  by_cases hiA : i < a.length
  · by_cases hjA : j < a.length
    · rw [List.getElem_append_left hiA, List.getElem_append_left hjA]
      exact ha i j hiA hjA hij
    · have hjGe : a.length ≤ j := Nat.le_of_not_lt hjA
      have hjB : j - a.length < b.length := by simp only [List.length_append] at hj; omega
      rw [List.getElem_append_left hiA, List.getElem_append_right hjGe]
      exact hab _ (List.getElem_mem hiA) _ (List.getElem_mem hjB)
  · have hiGe : a.length ≤ i := Nat.le_of_not_lt hiA
    have hjGe : a.length ≤ j := Nat.le_trans hiGe hij
    have hiB : i - a.length < b.length := by simp only [List.length_append] at hi; omega
    have hjB : j - a.length < b.length := by simp only [List.length_append] at hj; omega
    rw [List.getElem_append_right hiGe, List.getElem_append_right hjGe]
    exact hb (i - a.length) (j - a.length) hiB hjB (by omega)

private theorem tagPhase_mem_phase {ph : Phase} {ops : List CommitOp} {s : PhaseStep}
    (h : s ∈ tagPhase ph ops) : s.phase = ph := by
  simp only [tagPhase, List.mem_map] at h
  rcases h with ⟨_, _, rfl⟩
  rfl

private theorem map_op_tagPhase (ph : Phase) (ops : List CommitOp) :
    (tagPhase ph ops).map PhaseStep.op = ops := by
  induction ops with
  | nil => rfl
  | cons x rest ih =>
    change x :: (tagPhase ph rest).map PhaseStep.op = x :: rest
    rw [ih]

/-- Full commit-phase isolation theorem: any trace of `runCommitPhasesTrace`
has monotonic phase order, zero layout-read steps interleaved between DOM-write
steps, and executes zero layout-write/measure steps when `domDirty = false`. -/
theorem commit_trace_phase_isolated (pipe : CommitPipeline) (domDirty : Bool) :
    PhaseMonotonic (runCommitPhasesTrace pipe domDirty) ∧
    TraceNoInterleavedReadWrite ((runCommitPhasesTrace pipe domDirty).map PhaseStep.op) ∧
    (domDirty = false →
      ∀ s ∈ runCommitPhasesTrace pipe domDirty,
        s.phase ≠ .postLayoutWrite ∧ s.phase ≠ .postMeasure) := by
  have hMono : PhaseMonotonic (runCommitPhasesTrace pipe domDirty) := by
    unfold runCommitPhasesTrace
    have h12 : PhaseMonotonic (tagPhase .preRead pipe.preRead.ops ++ tagPhase .write pipe.write.ops) :=
      phaseMonotonic_append (phaseMonotonic_tagPhase _ _) (phaseMonotonic_tagPhase _ _)
        (fun x hx y hy => by rw [tagPhase_mem_phase hx, tagPhase_mem_phase hy]; decide)
    have h3 : PhaseMonotonic (if domDirty then tagPhase .postLayoutWrite pipe.postLayoutWrite.ops else []) := by
      cases domDirty
      · intro i _ hi; simp at hi
      · exact phaseMonotonic_tagPhase _ _
    have h4 : PhaseMonotonic (if domDirty then tagPhase .postMeasure pipe.postMeasure.ops else []) := by
      cases domDirty
      · intro i _ hi; simp at hi
      · exact phaseMonotonic_tagPhase _ _
    have h123 : PhaseMonotonic (tagPhase .preRead pipe.preRead.ops ++ tagPhase .write pipe.write.ops ++
        (if domDirty then tagPhase .postLayoutWrite pipe.postLayoutWrite.ops else [])) := by
      apply phaseMonotonic_append h12 h3
      intro x hx y hy
      cases domDirty
      · simp at hy
      · simp only [↓reduceIte] at hy
        rw [tagPhase_mem_phase hy]
        simp only [List.mem_append] at hx
        rcases hx with h | h <;> (rw [tagPhase_mem_phase h]; decide)
    have h1234 : PhaseMonotonic (tagPhase .preRead pipe.preRead.ops ++ tagPhase .write pipe.write.ops ++
        (if domDirty then tagPhase .postLayoutWrite pipe.postLayoutWrite.ops else []) ++
        (if domDirty then tagPhase .postMeasure pipe.postMeasure.ops else [])) := by
      apply phaseMonotonic_append h123 h4
      intro x hx y hy
      cases domDirty
      · simp at hy
      · simp only [↓reduceIte] at hy hx
        rw [tagPhase_mem_phase hy]
        simp only [List.mem_append] at hx
        rcases hx with (h | h) | h <;> (rw [tagPhase_mem_phase h]; decide)
    have h12345 : PhaseMonotonic (tagPhase .preRead pipe.preRead.ops ++ tagPhase .write pipe.write.ops ++
        (if domDirty then tagPhase .postLayoutWrite pipe.postLayoutWrite.ops else []) ++
        (if domDirty then tagPhase .postMeasure pipe.postMeasure.ops else []) ++
        tagPhase .focusAndCommands pipe.focusAndCommands.ops) := by
      apply phaseMonotonic_append h1234 (phaseMonotonic_tagPhase _ _)
      intro x hx y hy
      rw [tagPhase_mem_phase hy]
      cases domDirty <;> simp only [↓reduceIte, Bool.false_eq_true, List.append_nil, List.mem_append] at hx
      · rcases hx with h | h <;> (rw [tagPhase_mem_phase h]; decide)
      · rcases hx with ((h | h) | h) | h <;> (rw [tagPhase_mem_phase h]; decide)
    apply phaseMonotonic_append h12345 (phaseMonotonic_tagPhase _ _)
    intro x hx y hy
    rw [tagPhase_mem_phase hy]
    cases domDirty <;> simp only [↓reduceIte, Bool.false_eq_true, List.append_nil, List.mem_append] at hx
    · rcases hx with (h | h) | h <;> (rw [tagPhase_mem_phase h]; decide)
    · rcases hx with (((h | h) | h) | h) | h <;> (rw [tagPhase_mem_phase h]; decide)
  have hNoInter : TraceNoInterleavedReadWrite ((runCommitPhasesTrace pipe domDirty).map PhaseStep.op) := by
    let wCombined : WritePhase := {
      ops := pipe.write.ops ++ (if domDirty then pipe.postLayoutWrite.ops else [])
      noReads := by
        intro op hop
        simp only [List.mem_append] at hop
        rcases hop with h | h
        · exact pipe.write.noReads op h
        · cases domDirty
          · simp at h
          · exact pipe.postLayoutWrite.noReads op h
    }
    let postOps : List CommitOp :=
      (if domDirty then pipe.postMeasure.ops else []) ++
      pipe.focusAndCommands.ops ++ pipe.observe.ops
    have hPostNoWrite : ∀ op ∈ postOps, op.isDomWrite = false := by
      intro op hop
      simp only [postOps, List.mem_append] at hop
      rcases hop with (h | h) | h
      · cases domDirty
        · simp at h
        · exact pipe.postMeasure.noWrites op h
      · exact pipe.focusAndCommands.noWrites op h
      · exact pipe.observe.noWrites op h
    have hOpsEq : (runCommitPhasesTrace pipe domDirty).map PhaseStep.op =
        pipe.preRead.ops ++ wCombined.ops ++ postOps := by
      unfold runCommitPhasesTrace
      cases domDirty <;>
        simp only [↓reduceIte, Bool.false_eq_true, List.map_append,
          map_op_tagPhase, wCombined, postOps, List.append_assoc, List.nil_append, List.append_nil]
    rw [hOpsEq]
    exact pre_write_post_no_interleaved pipe.preRead.ops wCombined postOps
      pipe.preRead.noWrites hPostNoWrite
  refine ⟨hMono, hNoInter, ?_⟩
  intro hclean s hs
  subst hclean
  unfold runCommitPhasesTrace at hs
  simp only [Bool.false_eq_true, ↓reduceIte, List.append_nil, List.mem_append] at hs
  rcases hs with ((h | h) | h) | h <;> (rw [tagPhase_mem_phase h]; exact ⟨by decide, by decide⟩)

/-- Slice settlement (`runSlice` in `host/web-js/commit-phase.js`) is phase-isolated. -/
theorem runSlice_phase_isolated (write postLayoutWrite : WritePhase)
    (postMeasure : ReadPhase) (domDirty : Bool) :
    PhaseMonotonic (runSliceTrace write postLayoutWrite postMeasure domDirty) ∧
    TraceNoInterleavedReadWrite ((runSliceTrace write postLayoutWrite postMeasure domDirty).map PhaseStep.op) := by
  let emptyRead : ReadPhase := { ops := [], noWrites := (fun _ h => nomatch h) }
  let emptyPure : PureSidePhase := { ops := [], noWrites := (fun _ h => nomatch h), noReads := (fun _ h => nomatch h) }
  let pipe : CommitPipeline := {
    preRead := emptyRead
    write
    postLayoutWrite
    postMeasure
    focusAndCommands := emptyPure
    observe := emptyPure
  }
  have hEq : runSliceTrace write postLayoutWrite postMeasure domDirty =
      runCommitPhasesTrace pipe domDirty := by
    unfold runSliceTrace runCommitPhasesTrace
    simp [pipe, emptyRead, emptyPure, tagPhase]
  rw [hEq]
  exact ⟨(commit_trace_phase_isolated pipe domDirty).1,
         (commit_trace_phase_isolated pipe domDirty).2.1⟩

/-! ## Part 2: Monomorphic state-shape preservation over `Contract` -/

/-- The ordered key list of a slot store (the state object's hidden-class shape). -/
def slotShape (slots : List (String × Value)) : List String :=
  slots.map Prod.fst

/-- The ordered state slot key list of a runtime configuration `c`. -/
def configSlotShape (c : Config) : List String :=
  slotShape c.slots

/-- The canonical monomorphic root slot shape declared by program `p`:
root states in declaration order followed by all mutations in declaration order. -/
def declaredSlotShape (p : Program) : List String :=
  (p.states.filter fun st => !st.owner.isSome).map (·.name) ++ p.mutations.map (·.name)

theorem setSlot_preserves_shape (slots : List (String × Value)) (x : String) (v : Value) :
    slotShape (setSlot slots x v) = slotShape slots := by
  induction slots with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨y, w⟩
    simp only [setSlot, slotShape, List.map_cons] at ih ⊢
    by_cases h : (x == y) = true
    · simp only [h, ↓reduceIte, ih]
    · simp only [h, Bool.false_eq_true, ↓reduceIte, ih]

theorem foldl_setSlot_preserves_shape (ws : List (String × Value)) (slots : List (String × Value)) :
    slotShape (ws.foldl (fun s (x, v) => setSlot s x v) slots) = slotShape slots := by
  induction ws generalizing slots with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨x, v⟩
    simp only [List.foldl_cons]
    rw [ih, setSlot_preserves_shape]

private theorem initSlots_states_shape (p : Program) (o : Oracle) :
    ∀ (sts : List StateDecl) (acc res : List (String × Value)),
      sts.foldlM (fun slots st => do
        if st.owner.isSome then return slots
        if st.late then return slots ++ [(st.name, Value.unit)]
        if p.router == Option.some st.name then
          match Route.launch p.routes "/" with
          | .ok r => return slots ++ [(st.name, Route.routerValue p.routes r)]
          | .error why => throw (Err.refused s!"router launch refused: {why}")
        let env : Env := { prog := p, slots, now := 0 }
        let v ← eval fuel env false [] st.init
        if !conforms p v st.ty then
          throw (unfit (typed p v st.ty) s!"slot `{st.name}` initialized with a number that is not finite"
            s!"slot `{st.name}` initialized with the wrong type")
        pure (slots ++ [(st.name, restore p o st v)])) acc = .ok res →
      slotShape res = slotShape acc ++ (sts.filter fun st => !st.owner.isSome).map (·.name) := by
  intro sts
  induction sts with
  | nil =>
    intro acc res h
    simp only [List.foldlM_nil, Except.pure_ok_iff] at h
    subst h
    simp
  | cons st rest ih =>
    intro acc res h
    simp only [List.foldlM_cons, Except.bind_ok_iff] at h
    obtain ⟨acc', hstep, hrest⟩ := h
    have hTail := ih acc' res hrest
    cases hown : st.owner.isSome with
    | true =>
      simp only [hown, ↓reduceIte, Except.pure_ok_iff] at hstep
      subst hstep
      simp only [List.filter_cons, hown, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
      exact hTail
    | false =>
      have hStepShape : slotShape acc' = slotShape acc ++ [st.name] := by
        simp only [hown, Bool.false_eq_true, ↓reduceIte] at hstep
        cases hlate : st.late with
        | true =>
          simp only [hlate, ↓reduceIte, Except.pure_ok_iff] at hstep
          subst hstep
          simp [slotShape]
        | false =>
          simp only [hlate, Bool.false_eq_true, ↓reduceIte] at hstep
          cases hrt : (p.router == Option.some st.name) with
          | true =>
            simp only [hrt, ↓reduceIte] at hstep
            cases hlaunch : Route.launch p.routes "/" with
            | error e => simp [hlaunch, throw, throwThe, MonadExceptOf.throw] at hstep
            | ok r =>
              simp only [hlaunch, Except.pure_ok_iff] at hstep
              subst hstep
              simp [slotShape]
          | false =>
            simp only [hrt, Bool.false_eq_true, ↓reduceIte, Except.bind_ok_iff] at hstep
            obtain ⟨v, _, hstep⟩ := hstep
            cases hconf : (!conforms p v st.ty) with
            | true =>
              simp only [hconf, ↓reduceIte, throw, throwThe, MonadExceptOf.throw] at hstep
              cases hstep
            | false =>
              simp only [hconf, Bool.false_eq_true, ↓reduceIte, Except.pure_ok_iff] at hstep
              subst hstep
              simp [slotShape]
      simp only [List.filter_cons, hown, Bool.not_false, ↓reduceIte, List.map_cons]
      rw [hTail, hStepShape, List.append_assoc]
      rfl

theorem initSlots_shape {p : Program} {o : Oracle} {slots : List (String × Value)}
    (h : initSlots p o = .ok slots) :
    slotShape slots = declaredSlotShape p := by
  simp only [initSlots, Except.bind_ok_iff, Except.pure_ok_iff] at h
  obtain ⟨s, hs, rfl⟩ := h
  have hst := initSlots_states_shape p o p.states [] s hs
  simp only [slotShape, List.map_append, List.map_map] at hst ⊢
  simp only [List.map_nil, List.nil_append] at hst
  rw [hst]
  rfl

theorem lateSlots_preserves_shape {p : Program} {st : Settled} {slots slots' : List (String × Value)}
    (h : lateSlots p st slots = .ok slots') :
    slotShape slots' = slotShape slots := by
  refine foldlM_inv (fun s => slotShape s = slotShape slots) ?_ rfl h
  intro b a b' _ hb hf
  dsimp only at hf
  cases hskip : (!a.late || a.owner.isSome) with
  | true =>
    simp only [hskip, ↓reduceIte, Except.pure_ok_iff] at hf
    subst hf; exact hb
  | false =>
    simp only [hskip, Bool.false_eq_true, ↓reduceIte, Except.bind_ok_iff] at hf
    obtain ⟨v, _, hf⟩ := hf
    cases hc : (!conforms p v a.ty) with
    | true =>
      simp only [hc, ↓reduceIte, throw, throwThe, MonadExceptOf.throw] at hf
      cases hf
    | false =>
      simp only [hc, Bool.false_eq_true, ↓reduceIte, Except.pure_ok_iff] at hf
      subst hf
      rw [setSlot_preserves_shape, hb]

theorem boot_slot_shape {p : Program} {o : Oracle} {c : Config} {out : Outcome}
    (h : boot p o = (c, out)) :
    configSlotShape c = declaredSlotShape p ∨ c.slots = [] := by
  rcases boot_cases h with rfl | ⟨s₀, _, st, _, hi, -, hl, -, -⟩
  · exact .inr rfl
  · exact .inl ((lateSlots_preserves_shape hl).trans (initSlots_shape hi))

theorem boot_slot_shape_ok {p : Program} {o : Oracle} {c : Config}
    (h : boot p o = (c, .ok)) :
    configSlotShape c = declaredSlotShape p := by
  unfold boot at h
  dsimp only at h
  cases hi : initSlots p o with
  | error e => rw [hi] at h; cases h
  | ok slots₀ =>
    rw [hi] at h; dsimp only at h
    cases ht : startTimers p slots₀ with
    | error e => rw [ht] at h; cases h
    | ok timers =>
      rw [ht] at h; dsimp only at h
      cases hs : settle p o slots₀ 0 (lateReady := false) with
      | error e => rw [hs] at h; cases h
      | ok st =>
        rw [hs] at h; dsimp only at h
        cases hl : lateSlots p st slots₀ with
        | error e => rw [hl] at h; cases h
        | ok slots =>
          rw [hl] at h; dsimp only at h
          cases hs2 : (if p.resources.any (·.late) then settle p o slots 0 st else Except.ok st) with
          | error e => rw [hs2] at h; cases h
          | ok st2 =>
            rw [hs2] at h; dsimp only at h
            cases hg1 : gateStep p slots st2 0 timers with
            | error e => rw [hg1] at h; cases h
            | ok timers1 =>
              rw [hg1] at h; dsimp only at h
              cases hr : renderTabs fuel {
                env := { prog := p, slots, derives := st2.derives, resources := st2.resources, now := 0, idle := st2.idle },
                store := [], tabs := renderTabContext o [], oracle := o
              } with
              | error e => rw [hr] at h; cases h
              | ok vl =>
                rcases vl with ⟨view, live⟩
                rw [hr] at h; dsimp only at h
                cases hg2 : gateStep p slots st2 0 timers1 live view with
                | error e => rw [hg2] at h; cases h
                | ok timers2 =>
                  rw [hg2] at h; dsimp only at h
                  simp only [Prod.mk.injEq] at h
                  rcases h with ⟨rfl, _⟩
                  exact (lateSlots_preserves_shape hl).trans (initSlots_shape hi)

theorem runAction_preserves_state_shape {p : Program} {o : Oracle} {c c' : Config}
    {name : String} {args : List Value} {rows : List RowId} {out : Outcome}
    (h : runAction p o c name args rows = (c', out)) :
    configSlotShape c' = configSlotShape c := by
  unfold runAction at h
  dsimp only at h
  repeat' split at h
  all_goals
    simp only [Prod.mk.injEq] at h
    rcases h with ⟨rfl, _⟩
    try rfl
    try exact foldl_setSlot_preserves_shape _ _

theorem nextCommit_preserves_state_shape {p : Program} {o : Oracle} {c c' : Config}
    {m : String} {out : Outcome}
    (h : nextCommit p o c m = (c', out)) :
    configSlotShape c' = configSlotShape c := by
  unfold nextCommit at h
  dsimp only at h
  repeat' split at h
  all_goals
    simp only [Prod.mk.injEq] at h
    rcases h with ⟨rfl, _⟩
    try rfl
    try exact setSlot_preserves_shape _ _ _

theorem dispatch_preserves_state_shape {p : Program} {o : Oracle} {c c' : Config}
    {target event : String} {payload : Option Value} {out : Outcome}
    (h : dispatch p o c target event payload = (c', out)) :
    configSlotShape c' = configSlotShape c := by
  rcases dispatch_cases h with rfl | ⟨_, _, _, _, _, _, _, _, _, hrun⟩
  · rfl
  · exact runAction_preserves_state_shape hrun

theorem advance_preserves_state_shape {p : Program} {o : Oracle} {c c' : Config}
    {t : F64} {applyChanges : Bool} {out : Outcome}
    (h : advance p o c t applyChanges = (c', out)) :
    configSlotShape c' = configSlotShape c := by
  have hpres := advance_preserves
    (p := p) (o := o) (applyChanges := applyChanges)
    (I := fun cfg => configSlotShape cfg = configSlotShape c)
    (A := c.timers.map (·.action))
    (fun cfg _ _ _ _ _ hI => hI)
    (fun cfg cfg' _ _ _ _ hI _ hrun => (runAction_preserves_state_shape hrun).trans hI)
    (fun cfg cfg' _ _ hI _ hnext => (nextCommit_preserves_state_shape hnext).trans hI)
    rfl
    (fun tm htm => List.mem_map_of_mem htm)
    h
  exact hpres.1

/-- Every `Event.step` (`dispatch` or `advance`) preserves `configSlotShape` strictly. -/
theorem step_preserves_state_shape {p : Program} {o : Oracle} {c : Config} (ev : Event) :
    configSlotShape (ev.step p o c).1 = configSlotShape c := by
  cases ev with
  | dispatch target event payload =>
    exact dispatch_preserves_state_shape (c' := (dispatch p o c target event payload).1)
      (out := (dispatch p o c target event payload).2) rfl
  | advance t applyChanges =>
    exact advance_preserves_state_shape (c' := (advance p o c t applyChanges).1)
      (out := (advance p o c t applyChanges).2) rfl

private theorem dispatchAt_preserves_state_shape {p : Program} {o : Oracle} {c c' : Config}
    {target event : String} {payload : Option Value} {out : Outcome}
    (h : Observe.dispatchAt p o c target event payload = (c', out)) :
    configSlotShape c' = configSlotShape c := by
  unfold Observe.dispatchAt at h
  cases hfind : findTestId target c.view with
  | none =>
    rw [hfind] at h
    exact dispatch_preserves_state_shape h
  | some n =>
    rw [hfind] at h
    dsimp only at h
    by_cases hno : (n.handlers.find? (·.1 == event)).isNone = true
    · simp only [hno, ↓reduceIte] at h
      exact dispatch_preserves_state_shape h
    · simp only [hno, Bool.false_eq_true, ↓reduceIte] at h
      cases hadv : advance p o c c.now true with
      | mk c₁ o₁ =>
        rw [hadv] at h
        have h1 : configSlotShape c₁ = configSlotShape c := advance_preserves_state_shape hadv
        cases o₁ with
        | poisoned e =>
          simp only [Prod.mk.injEq] at h
          rcases h with ⟨rfl, _⟩
          exact h1
        | ok =>
          dsimp only at h
          cases hdisp : dispatch p o c₁ target event payload with
          | mk c₂ o₂ =>
            rw [hdisp] at h
            have h2 : configSlotShape c₂ = configSlotShape c₁ := dispatch_preserves_state_shape hdisp
            cases o₂ <;> (simp only [Prod.mk.injEq] at h; rcases h with ⟨rfl, _⟩; exact h2.trans h1)
        | refused e =>
          dsimp only at h
          cases hdisp : dispatch p o c₁ target event payload with
          | mk c₂ o₂ =>
            rw [hdisp] at h
            have h2 : configSlotShape c₂ = configSlotShape c₁ := dispatch_preserves_state_shape hdisp
            cases o₂ <;> (simp only [Prod.mk.injEq] at h; rcases h with ⟨rfl, _⟩; exact h2.trans h1)

/-- Every `Observe.step` (tap, change, clock, other) preserves `configSlotShape` strictly. -/
theorem observeStep_preserves_state_shape {p : Program} {o : Oracle} {c : Config}
    (ev : Observe.Event) :
    configSlotShape (Observe.step p o c ev).1 = configSlotShape c := by
  cases ev with
  | tap t =>
    exact dispatchAt_preserves_state_shape rfl
  | change t s =>
    exact dispatchAt_preserves_state_shape rfl
  | clock ms =>
    exact advance_preserves_state_shape rfl
  | other t e v =>
    exact dispatchAt_preserves_state_shape rfl

/-- Reachable state-shape invariance: every reachable configuration of program `p`
either has the exact canonical `declaredSlotShape p` in declaration order (after
any successful boot) or is the empty unbooted configuration (`slots = []`). -/
theorem reachable_preserves_state_shape {p : Program} {c : Config}
    (h : Reachable p c) :
    configSlotShape c = declaredSlotShape p ∨ c.slots = [] := by
  induction h with
  | boot o =>
    exact boot_slot_shape (c := (Contract.boot p o).1) (out := (Contract.boot p o).2) rfl
  | step o ev hprev ih =>
    rename_i c₀
    have hstep := step_preserves_state_shape (p := p) (o := o) (c := c₀) ev
    rcases ih with hshape | hempty
    · exact .inl (hstep.trans hshape)
    · right
      have hlen : (ev.step p o c₀).1.slots.length = 0 := by
        have hm : ((ev.step p o c₀).1.slots.map Prod.fst).length = 0 := by
          simpa [configSlotShape, slotShape, hempty] using congrArg List.length hstep
        simpa [List.length_map] using hm
      exact List.eq_nil_of_length_eq_zero hlen

/-- Starting from any successful boot (`boot p o₀ = (c₀, .ok)`), every finite
sequence of `(oracle, Event)` transitions strictly preserves `declaredSlotShape p`
in exact slot order with zero additions or deletions. -/
def runEvents (p : Program) (c : Config) : List (Oracle × Event) → Config
  | [] => c
  | (o, ev) :: rest => runEvents p (ev.step p o c).1 rest

theorem runEvents_preserves_state_shape {p : Program} {c : Config}
    (trace : List (Oracle × Event)) :
    configSlotShape (runEvents p c trace) = configSlotShape c := by
  induction trace generalizing c with
  | nil => rfl
  | cons oe rest ih =>
    rcases oe with ⟨o, ev⟩
    simp only [runEvents]
    exact (ih (c := (ev.step p o c).1)).trans (step_preserves_state_shape ev)

theorem booted_trace_has_declared_state_shape {p : Program} {o₀ : Oracle} {c₀ : Config}
    (hboot : boot p o₀ = (c₀, .ok)) (trace : List (Oracle × Event)) :
    configSlotShape (runEvents p c₀ trace) = declaredSlotShape p :=
  (runEvents_preserves_state_shape trace).trans (boot_slot_shape_ok hboot)

/-- Updating row slots via `applyRowWrites` preserves every row's slot key list. -/
theorem applyRowWrites_preserves_row_shapes (p : Program) (store : RowStore)
    (rows : List RowId) (ws : List (String × Value)) :
    (applyRowWrites p store rows ws).map (fun (id, s) => (id, slotShape s)) =
    store.map (fun (id, s) => (id, slotShape s)) := by
  unfold applyRowWrites
  induction ws generalizing store with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨x, v⟩
    simp only [List.foldl_cons]
    rw [ih]
    cases rows.find? (fun id => (id.getLast?.map (·.1)) == (slotOwner p x).map (·.1)) with
    | none => rfl
    | some id =>
      induction store with
      | nil => rfl
      | cons entry more ihs =>
        rcases entry with ⟨i, s⟩
        simp only [List.map_cons]
        by_cases hm : (RowStore.find [(i, s)] id).isSome = true
        · simp only [hm, ↓reduceIte, setSlot_preserves_shape, ihs]
        · simp only [hm, Bool.false_eq_true, ↓reduceIte, ihs]

end Contract.CommitPhases
