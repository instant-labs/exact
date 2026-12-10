/-
Deferred view closure completeness, closed-state single-graph refinement,
open materialization refinement, and budgeted post-boot sliced adoption
refinement for `defer="open"|"shown"`.
-/
import Contract.Runtime
import Contract.StaticSubtree

namespace Contract.DeferredView

open Contract
open Contract.StaticSubtree

/-! ## Deferred view containers and closure-complete splits -/

/-- The deferral mode of a view container (`defer="open"` or `defer="shown"`). -/
inductive DeferMode where
  | open_
  | shown
  deriving Repr, BEq, DecidableEq, Inhabited

/-- Read a container's `defer` mode from its literal props. -/
def deferModeOf (props : List (String × Expr)) : Option DeferMode :=
  match lookupField "defer" props with
  | .some (.str "open") => .some .open_
  | .some (.str "shown") => .some .shown
  | _ => .none

/-- A deferred container's stable identifier (`id` or `testId` literal). -/
def deferContainerId (props : List (String × Expr)) : Option String :=
  match lookupField "id" props with
  | .some (.str s) => .some s
  | _ =>
    match lookupField "testId" props with
    | .some (.str s) => .some s
    | _ => .none

/-- Whether a view container is currently suspended (closed and not yet opened). -/
def isSuspendedDefer (opened : List String) (props : List (String × Expr)) : Bool :=
  match deferModeOf props, deferContainerId props with
  | .some _, .some id => !opened.contains id
  | _, _ => false

/-- A single deferred view module extracted by `defer-split.mjs`: it owns its
container identity, deferral mode, exclusively referenced actions, and owned
region tags. -/
structure DeferredChunk where
  containerId : String
  mode : DeferMode
  ownedActions : List ActionDecl
  ownedRegions : List Nat
  deriving Inhabited

/-- A single-graph program partitioned into an eager base module and a list of
closure-complete deferred view chunks. -/
structure DeferredSplit where
  program : Program
  baseActions : List ActionDecl
  chunks : List DeferredChunk
  deriving Inhabited

/-- The actions currently loaded: the eager base module plus every chunk whose
container has been opened. -/
def DeferredSplit.loadedActions (split : DeferredSplit) (opened : List String) : List ActionDecl :=
  split.baseActions ++ (split.chunks.filter (fun ch => opened.contains ch.containerId)).flatMap (·.ownedActions)

/-- All region tags owned exclusively by chunks that are still closed. -/
def DeferredSplit.closedRegions (split : DeferredSplit) (opened : List String) : List Nat :=
  (split.chunks.filter (fun ch => !opened.contains ch.containerId)).flatMap (·.ownedRegions)

/-! ## Action closure completeness -/

mutual
/-- Every action invoked directly by a statement block satisfies `allowed`. -/
def StmtsOnlyCall (allowed : String → Prop) : List Stmt → Prop
  | [] => True
  | s :: rest => StmtOnlyCall allowed s ∧ StmtsOnlyCall allowed rest

def StmtOnlyCall (allowed : String → Prop) : Stmt → Prop
  | .letS _ _ | .assign _ _ | .command _ _ | .send _ _ _ | .refresh _ => True
  | .ifS _ thn els => StmtsOnlyCall allowed thn ∧ StmtsOnlyCall allowed els
  | .matchS _ _ sm nn => StmtsOnlyCall allowed sm ∧ StmtsOnlyCall allowed nn
  | .call a _ => allowed a
end

/-- `loaded` agrees with `full` on every action in `allowed`, and `allowed` is
closed under `.call` statements (closure completeness). -/
def ActionsClosureComplete (allowed : String → Prop) (loaded full : List ActionDecl) : Prop :=
  ∀ a, allowed a →
    loaded.find? (·.name == a) = full.find? (·.name == a) ∧
    ∀ ad, full.find? (·.name == a) = .some ad → StmtsOnlyCall allowed ad.body

/-- Statement execution resolving `.call` targets against the currently loaded
action table `actions` rather than `env.prog.actions`. -/
def execWithActions (actions : List ActionDecl) :
    Nat → Env → Locals → List Stmt → Effects → Result Effects
  | 0, _, _, _, _ => .error outOfFuel
  | _ + 1, _, _, [], fx => .ok fx
  | fuel + 1, env, ls, s :: rest, fx =>
    match s with
    | .letS x e => do
      let v ← eval fuel env false ls e
      execWithActions actions fuel env ((x, v) :: ls) rest fx
    | .assign t e => do
      let v ← eval fuel env false ls e
      let fx ←
        if isRootState env.prog t then pure { fx with writes := fx.writes ++ [(t, v)] }
        else if isRowState env.prog t then
          if (lookup t env.rows).isSome then pure { fx with rowWrites := fx.rowWrites ++ [(t, v)] }
          else .error (.refused s!"row slot `{t}` written outside its row")
        else .error (.unbound t)
      execWithActions actions fuel env ls rest fx
    | .command name args => do
      let vs ← evalList fuel env false ls args
      execWithActions actions fuel env ls rest { fx with commands := fx.commands ++ [(name, vs)] }
    | .send t src args => do
      let vs ← evalList fuel env false ls args
      execWithActions actions fuel env ls rest { fx with sends := fx.sends ++ [(t, src, vs)] }
    | .refresh t => execWithActions actions fuel env ls rest { fx with refreshes := fx.refreshes ++ [t] }
    | .ifS c thn els => do
      let fx ← match ← eval fuel env false ls c with
        | .bool true => execWithActions actions fuel env ls thn fx
        | .bool false => execWithActions actions fuel env ls els fx
        | _ => .error (.type "`if` on a value that is not a bool")
      execWithActions actions fuel env ls rest fx
    | .matchS subj x sm nn => do
      let fx ← match ← eval fuel env false ls subj with
        | .some v => execWithActions actions fuel env ((x, v) :: ls) sm fx
        | .none => execWithActions actions fuel env ls nn fx
        | _ => .error (.type "`match` on a value that is not an option")
      execWithActions actions fuel env ls rest fx
    | .call a args => do
      let vs ← evalList fuel env false ls args
      match actions.find? (·.name == a) with
      | .none => .error (.unbound a)
      | .some ad =>
        if ad.params.length != vs.length then .error (.refused "arity") else
        let fx ← execWithActions actions fuel env ((ad.params.map (·.1)).zip vs).reverse ad.body fx
        execWithActions actions fuel env ls rest fx

theorem execWithActions_eq_exec {allowed : String → Prop} {actions : List ActionDecl}
    (fuel : Nat) :
    ∀ (env : Env) (ls : Locals) (stmts : List Stmt) (fx : Effects),
      ActionsClosureComplete allowed actions env.prog.actions →
      StmtsOnlyCall allowed stmts →
      execWithActions actions fuel env ls stmts fx = exec fuel env ls stmts fx := by
  induction fuel with
  | zero => intro _ _ _ _ _ _; rfl
  | succ fuel ih =>
    intro env ls stmts fx hcl hstmts
    cases stmts with
    | nil => rfl
    | cons s rest =>
      obtain ⟨hs, hrest⟩ := hstmts
      cases s with
      | letS x e =>
        simp only [execWithActions, exec, bind, Except.bind]
        cases eval fuel env false ls e with
        | error _ => rfl
        | ok v => exact ih env ((x, v) :: ls) rest fx hcl hrest
      | assign t e =>
        simp only [execWithActions, exec, bind, Except.bind, pure, Except.pure]
        cases eval fuel env false ls e with
        | error _ => rfl
        | ok v =>
          dsimp only
          split
          · exact ih env ls rest _ hcl hrest
          · split
            · split
              · exact ih env ls rest _ hcl hrest
              · rfl
            · rfl
      | command name args =>
        simp only [execWithActions, exec, bind, Except.bind]
        cases evalList fuel env false ls args with
        | error _ => rfl
        | ok vs => exact ih env ls rest _ hcl hrest
      | send t src args =>
        simp only [execWithActions, exec, bind, Except.bind]
        cases evalList fuel env false ls args with
        | error _ => rfl
        | ok vs => exact ih env ls rest _ hcl hrest
      | refresh t =>
        exact ih env ls rest _ hcl hrest
      | ifS c thn els =>
        obtain ⟨hthn, hels⟩ := hs
        simp only [execWithActions, exec, bind, Except.bind]
        cases eval fuel env false ls c with
        | error _ => rfl
        | ok vc =>
          cases vc with
          | bool b =>
            cases b with
            | true =>
              rw [ih env ls thn fx hcl hthn]
              cases exec fuel env ls thn fx with
              | error _ => rfl
              | ok fx' => exact ih env ls rest fx' hcl hrest
            | false =>
              rw [ih env ls els fx hcl hels]
              cases exec fuel env ls els fx with
              | error _ => rfl
              | ok fx' => exact ih env ls rest fx' hcl hrest
          | _ => rfl
      | matchS subj x sm nn =>
        obtain ⟨hsm, hnn⟩ := hs
        simp only [execWithActions, exec, bind, Except.bind]
        cases eval fuel env false ls subj with
        | error _ => rfl
        | ok vs =>
          dsimp only
          cases vs with
          | some w =>
            dsimp only
            rw [ih env ((x, w) :: ls) sm fx hcl hsm]
            cases exec fuel env ((x, w) :: ls) sm fx with
            | error _ => rfl
            | ok fx' => exact ih env ls rest fx' hcl hrest
          | none =>
            dsimp only
            rw [ih env ls nn fx hcl hnn]
            cases exec fuel env ls nn fx with
            | error _ => rfl
            | ok fx' => exact ih env ls rest fx' hcl hrest
          | _ => rfl
      | call a args =>
        obtain ⟨hfind, hbody⟩ := hcl a hs
        simp only [execWithActions, exec, bind, Except.bind, hfind]
        cases evalList fuel env false ls args with
        | error _ => rfl
        | ok vs =>
          dsimp only
          cases had : env.prog.actions.find? (·.name == a) with
          | none => rfl
          | some ad =>
            dsimp only
            split
            · rfl
            · rw [ih env ((ad.params.map (·.1)).zip vs).reverse ad.body fx hcl (hbody ad had)]
              cases exec fuel env ((ad.params.map (·.1)).zip vs).reverse ad.body fx with
              | error _ => rfl
              | ok fx' => exact ih env ls rest fx' hcl hrest

/-! ## Row-store isolation outside closed deferred regions -/

/-- A `RowId` belongs strictly outside `closedRegions` when none of its path
tags is owned by a closed deferred container. -/
def rowIdOutside (closedRegions : List Nat) (id : RowId) : Bool :=
  id.all fun entry => !closedRegions.contains entry.1

/-- `s_def` is the exact restriction of `s_eager` to row instances outside
`closedRegions` (closed deferred bodies hold no mounted instances). -/
def StoreShadow (closedRegions : List Nat) (s_def s_eager : RowStore) : Prop :=
  s_def = s_eager.filter fun entry => rowIdOutside closedRegions entry.1

private theorem rowIdOutside_append (closedRegions : List Nat) (a b : RowId) :
    rowIdOutside closedRegions (a ++ b) = (rowIdOutside closedRegions a && rowIdOutside closedRegions b) := by
  simp [rowIdOutside, List.all_append]

private theorem rowIdOutside_singleton_true {closedRegions : List Nat} {t : Nat} {k : Value} {d : Nat}
    (h : closedRegions.contains t = false) :
    rowIdOutside closedRegions [(t, k, d)] = true := by
  simp only [rowIdOutside, List.all_cons, List.all_nil, Bool.and_true, h, Bool.not_false]

private theorem rowIdOutside_singleton_false {closedRegions : List Nat} {t : Nat} {k : Value} {d : Nat}
    (h : closedRegions.contains t = true) :
    rowIdOutside closedRegions [(t, k, d)] = false := by
  simp only [rowIdOutside, List.all_cons, List.all_nil, Bool.and_true, h, Bool.not_true]

private theorem rowIdOutside_of_same {closedRegions : List Nat} {i id : RowId}
    (hsame : (i.length == id.length &&
      (i.zip id).all fun ((t, k, d), (t', k', d')) => t == t' && d == d' && Value.same k k') = true)
    (hout : rowIdOutside closedRegions id = true) :
    rowIdOutside closedRegions i = true := by
  simp only [Bool.and_eq_true, beq_iff_eq, List.all_eq_true] at hsame
  obtain ⟨hlen, hall⟩ := hsame
  simp only [rowIdOutside, List.all_eq_true] at hout ⊢
  intro entry hentry
  induction i generalizing id with
  | nil => cases hentry
  | cons a as ih =>
    cases id with
    | nil => cases hlen
    | cons b bs =>
      simp only [List.length_cons, Nat.succ.injEq] at hlen
      simp only [List.mem_cons] at hentry
      rcases hentry with rfl | hmem
      · have hp := hall (entry, b) (by simp)
        have hb := hout b (by simp)
        rw [hp.1.1]
        exact hb
      · exact ih hlen
          (fun p hp => hall p (List.mem_cons_of_mem _ hp))
          (fun e he => hout e (List.mem_cons_of_mem _ he))
          hmem

theorem rowStore_find_shadow {closedRegions : List Nat} {s_def s_eager : RowStore} {id : RowId}
    (hsh : StoreShadow closedRegions s_def s_eager)
    (hout : rowIdOutside closedRegions id = true) :
    s_def.find id = s_eager.find id := by
  rw [hsh]
  clear hsh
  simp only [RowStore.find]
  congr 1
  induction s_eager with
  | nil => rfl
  | cons hd tl ih =>
    rcases hd with ⟨i, slots⟩
    simp only [List.filter_cons, List.find?_cons]
    cases hp : rowIdOutside closedRegions i with
    | true =>
      simp only [↓reduceIte, List.find?_cons]
      cases (i.length == id.length &&
          (i.zip id).all fun ((t, k, d), (t', k', d')) => t == t' && d == d' && Value.same k k') with
      | true => rfl
      | false => exact ih
    | false =>
      have hfalse : (i.length == id.length &&
          (i.zip id).all fun ((t, k, d), (t', k', d')) => t == t' && d == d' && Value.same k k') = false := by
        cases h : (i.length == id.length &&
            (i.zip id).all fun ((t, k, d), (t', k', d')) => t == t' && d == d' && Value.same k k')
        · rfl
        · exact absurd (rowIdOutside_of_same h hout) (by simp [hp])
      simp only [hfalse]
      exact ih

theorem rowSlots_shadow {closedRegions : List Nat} {s_def s_eager : RowStore} {rows : List RowId}
    (hsh : StoreShadow closedRegions s_def s_eager)
    (hout : ∀ id ∈ rows, rowIdOutside closedRegions id = true) :
    rowSlots s_def rows = rowSlots s_eager rows := by
  induction rows with
  | nil => rfl
  | cons id rest ih =>
    dsimp only [rowSlots]
    rw [List.foldr_cons, List.foldr_cons, rowStore_find_shadow hsh (hout id (List.mem_cons_self ..))]
    exact congrArg _ (ih (fun r hr => hout r (List.mem_cons_of_mem _ hr)))

private theorem filter_map_if_key {α β : Type} (p : α → Bool) (c : α → β → Bool) (f : α → β → β)
    (xs : List (α × β)) :
    (xs.map fun (a, b) => if c a b then (a, f a b) else (a, b)).filter (fun (a, _) => p a) =
      (xs.filter fun (a, _) => p a).map fun (a, b) => if c a b then (a, f a b) else (a, b) := by
  induction xs with
  | nil => rfl
  | cons hd tl ih =>
    rcases hd with ⟨a, b⟩
    simp only [List.map_cons, List.filter_cons]
    cases hc : c a b <;> cases hp : p a <;> simp [hc, hp, ih]

theorem storeShadow_applyRowWrites {p : Program} {closedRegions : List Nat}
    {s_def s_eager : RowStore} {rows : List RowId} {ws : List (String × Value)}
    (hsh : StoreShadow closedRegions s_def s_eager) :
    StoreShadow closedRegions (applyRowWrites p s_def rows ws) (applyRowWrites p s_eager rows ws) := by
  induction ws generalizing s_def s_eager with
  | nil => exact hsh
  | cons w rest ih =>
    rcases w with ⟨x, v⟩
    simp only [applyRowWrites, List.foldl_cons]
    cases rows.find? (fun id => (id.getLast?.map (·.1)) == (slotOwner p x).map (·.1)) with
    | none => exact ih hsh
    | some id =>
      apply ih
      unfold StoreShadow at hsh ⊢
      rw [hsh]
      exact (filter_map_if_key (rowIdOutside closedRegions)
        (fun i s => (RowStore.find [(i, s)] id).isSome)
        (fun _ s => setSlot s x v) s_eager).symm

theorem storeShadow_refreshOwned {p : Program} {closedRegions : List Nat}
    {s_def s_eager : RowStore} {rows : List RowId} {names : List String}
    (hsh : StoreShadow closedRegions s_def s_eager) :
    StoreShadow closedRegions (refreshOwned p s_def rows names) (refreshOwned p s_eager rows names) := by
  induction names generalizing s_def s_eager with
  | nil => exact hsh
  | cons x rest ih =>
    simp only [refreshOwned, List.foldl_cons]
    cases (p.resources.find? (·.name == x)).bind (·.owner) with
    | none => exact ih hsh
    | some owner =>
      dsimp only
      cases rows.find? (fun id => (id.getLast?.map (·.1)) == Option.some owner.1) with
      | none => exact ih hsh
      | some id =>
        apply ih
        unfold StoreShadow at hsh ⊢
        rw [hsh]
        exact (filter_map_if_key (rowIdOutside closedRegions)
          (fun i s => (RowStore.find [(i, s)] id).isSome)
          (fun _ s => s.filter (·.1 != ownedArgs x)) s_eager).symm

theorem storeShadow_recordInstance_outside {p : Program} {closedRegions : List Nat}
    {live_def live_eager : RowStore} {id : RowId} {slots : List (String × Value)} {frame : RowFrame}
    (hsh : StoreShadow closedRegions live_def live_eager)
    (hout : rowIdOutside closedRegions id = true)
    (hmarker : closedRegions.contains (instanceMarkerTag p) = false) :
    StoreShadow closedRegions
      (recordInstance p live_def id slots frame)
      (recordInstance p live_eager id slots frame) := by
  unfold StoreShadow at hsh ⊢
  unfold recordInstance
  rw [List.filter_append, List.filter_append, ← hsh]
  have hsingle : [(id, slots)].filter (fun e => rowIdOutside closedRegions e.1) = [(id, slots)] := by
    simp [hout]
  have hfm : (frameMarkers p id frame).filter (fun e => rowIdOutside closedRegions e.1) = frameMarkers p id frame := by
    apply List.filter_eq_self.mpr
    intro entry hentry
    simp only [frameMarkers, List.mem_map] at hentry
    obtain ⟨m, hm, rfl⟩ := hentry
    simp only [frameMarkerIds, List.mem_append, Option.mem_toList, Option.map_eq_some_iff] at hm
    rcases hm with (⟨_, _, rfl⟩ | ⟨_, _, rfl⟩) | ⟨_, _, rfl⟩ <;>
      · rw [rowIdOutside_append, hout, rowIdOutside_singleton_true hmarker]; rfl
  rw [hsingle, hfm]

private theorem storeShadow_recordInstance_closed {p : Program} {closedRegions : List Nat}
    {live_def live_eager : RowStore} {id : RowId} {slots : List (String × Value)} {frame : RowFrame}
    (hsh : StoreShadow closedRegions live_def live_eager)
    (hin : rowIdOutside closedRegions id = false) :
    StoreShadow closedRegions live_def (recordInstance p live_eager id slots frame) := by
  unfold StoreShadow at hsh ⊢
  unfold recordInstance
  rw [List.filter_append, List.filter_append, ← hsh]
  have hsingle : [(id, slots)].filter (fun e => rowIdOutside closedRegions e.1) = [] := by
    simp [hin]
  have hfm : (frameMarkers p id frame).filter (fun e => rowIdOutside closedRegions e.1) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro entry hentry
    simp only [frameMarkers, List.mem_map] at hentry
    obtain ⟨m, hm, rfl⟩ := hentry
    simp only [frameMarkerIds, List.mem_append, Option.mem_toList, Option.map_eq_some_iff] at hm
    rcases hm with (⟨_, _, rfl⟩ | ⟨_, _, rfl⟩) | ⟨_, _, rfl⟩ <;>
      simp [rowIdOutside_append, hin]
  rw [hsingle, hfm, List.append_nil, List.append_nil]

/-! ## Deferred rendering and view pruning -/

/-- Render a view while keeping suspended deferred containers' bodies empty
(matching `host/web/src/document.rs` and `host/web-js/document.js`). -/
def renderDeferred (opened : List String) :
    Nat → RenderCx → Locals → List Node → RowStore → Result (List VNode × RowStore)
  | 0, _, _, _, _ => .error outOfFuel
  | _ + 1, _, _, [], live => .ok ([], live)
  | fuel + 1, cx, ls, n :: rest, live => do
    let (here, live) ← (match n with
      | .element tag pos props hs children => do
        let text ← elementText fuel cx.env ls tag pos
        let testId ← elementTestId fuel cx.env ls props
        let navigation ← elementNavigation fuel cx.env ls cx.tabs props
        let windowed := tag == "list" && ((lookupField "virtualized" props).map tabLiteral matches .some (.bool true))
        let children := if windowed then children.map (fun child => match child with
          | .each .. => .element "#window" [] [] [] [child]
          | _ => child) else children
        let (kids, live) ← (if navigation.rendersChildren && !isSuspendedDefer opened props then
          renderDeferred opened fuel { cx with tabs := cx.tabs.children props } ls children live
          else pure ([], live))
        pure ([{ tag, testId, text, handlers := hs, locals := ls, rows := cx.rows,
                 control := elementControl tag props, windowed := tag == "#window",
                 navigation, children := kids : VNode }], live)
      | .when tag c thn els => do
        match ← eval fuel cx.env false ls c with
        | .bool true => renderArmDef opened fuel { cx with enterFrame := {} } ls tag 0 thn live
        | .bool false => renderArmDef opened fuel { cx with enterFrame := {} } ls tag 1 els live
        | _ => .error (.type "`when` on a value that is not a bool")
      | .matchN tag s x sm nn => do
        match ← eval fuel cx.env false ls s with
        | .some v =>
          renderArmDef opened fuel { cx with enterFrame := { bound := some v } } ((x, v) :: ls) tag 0 sm live
        | .none => renderArmDef opened fuel { cx with enterFrame := {} } ls tag 1 nn live
        | _ => .error (.type "`match` on a value that is not an option")
      | .each tag x ix list key body => do
        let items ← (← eval fuel cx.env false ls list).asList
        renderRowsDef opened fuel cx ls tag x ix key body items 0 [] live)
    let (more, live) ← renderDeferred opened fuel { cx with tabs := cx.tabs.next } ls rest live
    pure (here ++ more, live)
where
  renderArmDef (opened : List String) :
      Nat → RenderCx → Locals → Nat → Nat → List Node → RowStore → Result (List VNode × RowStore)
    | 0, _, _, _, _, _, _ => .error outOfFuel
    | fuel + 1, cx, ls, tag, arm, body, live => do
      let id : RowId := (cx.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]
      let slots ← render.armSlots fuel cx ls id (tag, arm)
      let slots ← settleOwned fuel cx.oracle cx.env ls (tag, arm) slots
      let cx' : RenderCx := { cx with
        env := Env.withOwned { cx.env with rows := slots ++ cx.env.rows }, rows := id :: cx.rows,
        tabs := cx.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
      renderDeferred opened fuel cx' ls body (recordInstance cx.env.prog live id slots cx.enterFrame)
  renderRowsDef (opened : List String) :
      Nat → RenderCx → Locals → Nat → String → Option String → Expr → List Node →
      List Value → Nat → List Value → RowStore → Result (List VNode × RowStore)
    | 0, _, _, _, _, _, _, _, _, _, _, _ => .error outOfFuel
    | _ + 1, _, _, _, _, _, _, _, [], _, _, live => .ok ([], live)
    | fuel + 1, cx, ls, tag, x, ix, key, body, item :: items, i, seen, live => do
      let ls' := (x, item) :: ls
      let ls' := match ix with
        | .some n => (n, Value.num (F64.ofNat i)) :: ls'
        | .none => ls'
      let k ← rowKey (← eval fuel cx.env false ls' key)
      let dup := (seen.filter (Value.same k ·)).length
      let id : RowId := (cx.rows.head?.getD []) ++ [(tag, k, dup)]
      let slots ← render.armSlots fuel cx ls' id (tag, 0)
      let slots ← settleOwned fuel cx.oracle cx.env ls' (tag, 0) slots
      let cx' : RenderCx := { cx with
        env := Env.withOwned { cx.env with rows := slots ++ cx.env.rows },
        rows := id :: cx.rows, tabs := cx.tabs.enter k dup, enterFrame := {} }
      let frame : RowFrame := { item := some item, index := some i }
      let (vs, live) ← renderDeferred opened fuel cx' ls' body
        (recordInstance cx.env.prog live id slots frame)
      let (more, live) ← renderRowsDef opened fuel cx ls tag x ix key body items (i + 1) (seen ++ [k]) live
      pure (vs ++ more, live)

mutual
/-- Every region inside a suspended deferred container has its tag in
`closedRegions`; every region outside suspended containers has its tag outside
`closedRegions`. -/
def RegionsPartitioned (opened : List String) (closedRegions : List Nat) : List Node → Prop
  | [] => True
  | n :: rest => NodePartitioned opened closedRegions n ∧ RegionsPartitioned opened closedRegions rest

def NodePartitioned (opened : List String) (closedRegions : List Nat) : Node → Prop
  | .element _ _ props _ children =>
    if isSuspendedDefer opened props then
      ∀ tag ∈ regionTags children, closedRegions.contains tag = true
    else
      RegionsPartitioned opened closedRegions children
  | .when tag _ thn els =>
    closedRegions.contains tag = false ∧
      RegionsPartitioned opened closedRegions thn ∧
      RegionsPartitioned opened closedRegions els
  | .matchN tag _ _ sm nn =>
    closedRegions.contains tag = false ∧
      RegionsPartitioned opened closedRegions sm ∧
      RegionsPartitioned opened closedRegions nn
  | .each tag _ _ _ _ body =>
    closedRegions.contains tag = false ∧
      RegionsPartitioned opened closedRegions body
end

private theorem regionTags_cons (n : Node) (rest : List Node) :
    regionTags (n :: rest) = regionTags [n] ++ regionTags rest := by
  cases n <;> simp [regionTags]

private theorem regionTags_if_window (b : Bool) (children : List Node)
    (f : Node → Node)
    (hf : ∀ c, regionTags [f c] = regionTags [c]) :
    regionTags (if b = true then children.map f else children) = regionTags children := by
  cases b with
  | false => rfl
  | true =>
    simp only [ite_true]
    induction children with
    | nil => rfl
    | cons c cs ih =>
      rw [List.map_cons, regionTags_cons, hf c, ih, ← regionTags_cons]

private theorem regionsPartitioned_if_window (opened : List String) (closedRegions : List Nat)
    (b : Bool) (children : List Node) (f : Node → Node)
    (hf : ∀ c, NodePartitioned opened closedRegions c → NodePartitioned opened closedRegions (f c))
    (hp : RegionsPartitioned opened closedRegions children) :
    RegionsPartitioned opened closedRegions (if b = true then children.map f else children) := by
  cases b with
  | false => exact hp
  | true =>
    induction children with
    | nil => trivial
    | cons c cs ih =>
      obtain ⟨hc, hcs⟩ := hp
      exact ⟨hf c hc, ih hcs⟩

private theorem render_closed_body_preserves_shadow (closedRegions : List Nat) :
    ∀ (fuel : Nat) (cx : RenderCx) (ls : Locals) (ns : List Node)
      (live_def live_eager l_eager : RowStore) (vs : List VNode),
      (∀ tag ∈ regionTags ns, closedRegions.contains tag = true) →
      StoreShadow closedRegions live_def live_eager →
      render fuel cx ls ns live_eager = .ok (vs, l_eager) →
      StoreShadow closedRegions live_def l_eager := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx ls ns live_def live_eager l_eager vs htags hsh hren
  cases fuel with
  | zero => cases hren
  | succ fuel =>
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag arm : Nat) (body : List Node) (le l' : RowStore) (vs' : List VNode),
        closedRegions.contains tag = true →
        (∀ t ∈ regionTags body, closedRegions.contains t = true) →
        StoreShadow closedRegions live_def le →
        render.renderArm f cx' ls' tag arm body le = .ok (vs', l') →
        StoreShadow closedRegions live_def l' := by
      intro f hf cx' ls' tag arm body le l' vs' htag hbt hsh' harm
      cases f with
      | zero => cases harm
      | succ f =>
        simp only [render.renderArm, bind, Except.bind] at harm
        cases hsl : render.armSlots f cx' ls' ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
        | error _ => rw [hsl] at harm; dsimp only at harm; cases harm
        | ok slots =>
          rw [hsl] at harm; dsimp only at harm
          cases hso : settleOwned f cx'.oracle cx'.env ls' (tag, arm) slots with
          | error _ => rw [hso] at harm; dsimp only at harm; cases harm
          | ok slots' =>
            rw [hso] at harm; dsimp only at harm
            have hin : rowIdOutside closedRegions ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) = false := by
              rw [rowIdOutside_append, rowIdOutside_singleton_false htag, Bool.and_false]
            exact ih f (by omega) _ ls' body live_def _ l' vs' hbt
              (storeShadow_recordInstance_closed hsh' hin) harm
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag : Nat) (x : String) (ix : Option String) (key : Expr) (body : List Node)
        (items : List Value) (i : Nat) (seen : List Value) (le l' : RowStore) (vs' : List VNode),
        closedRegions.contains tag = true →
        (∀ t ∈ regionTags body, closedRegions.contains t = true) →
        StoreShadow closedRegions live_def le →
        render.renderRows f cx' ls' tag x ix key body items i seen le = .ok (vs', l') →
        StoreShadow closedRegions live_def l' := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ h; cases h
      | succ f ihR =>
        intro hf cx' ls' tag x ix key body items i seen le l' vs' htag hbt hsh' hrows
        cases items with
        | nil => cases hrows; exact hsh'
        | cons item rest =>
          simp only [render.renderRows, bind, Except.bind, pure, Except.pure] at hrows
          cases ix <;>
          · dsimp only at hrows
            cases hkv : eval f cx'.env false _ key with
            | error _ => rw [hkv] at hrows; dsimp only at hrows; cases hrows
            | ok kv =>
              rw [hkv] at hrows; dsimp only at hrows
              cases hk : rowKey kv with
              | error _ => rw [hk] at hrows; dsimp only at hrows; cases hrows
              | ok k =>
                rw [hk] at hrows; dsimp only at hrows
                cases hsl : render.armSlots f cx' _ ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) (tag, 0) with
                | error _ => rw [hsl] at hrows; dsimp only at hrows; cases hrows
                | ok slots =>
                  rw [hsl] at hrows; dsimp only at hrows
                  cases hso : settleOwned f cx'.oracle cx'.env _ (tag, 0) slots with
                  | error _ => rw [hso] at hrows; dsimp only at hrows; cases hrows
                  | ok slots' =>
                    rw [hso] at hrows; dsimp only at hrows
                    cases hb : render f { cx' with
                        env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                        rows := ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cx'.rows,
                        tabs := cx'.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                        _ body (recordInstance cx'.env.prog le
                          ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                          slots' { item := some item, index := some i }) with
                    | error _ => rw [hb] at hrows; dsimp only at hrows; cases hrows
                    | ok bl =>
                      rcases bl with ⟨vsb, live1⟩; rw [hb] at hrows; dsimp only at hrows
                      have hin : rowIdOutside closedRegions ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) = false := by
                        rw [rowIdOutside_append, rowIdOutside_singleton_false htag, Bool.and_false]
                      have hsh1 := ih f (by omega) _ _ body live_def _ live1 vsb hbt
                        (storeShadow_recordInstance_closed hsh' hin) hb
                      cases hmr : render.renderRows f cx' ls' tag x _ key body rest (i + 1) (seen ++ [k]) live1 with
                      | error _ => rw [hmr] at hrows; dsimp only at hrows; cases hrows
                      | ok ml =>
                        rcases ml with ⟨vsm, live2⟩; rw [hmr] at hrows; dsimp only at hrows; cases hrows
                        exact ihR (by omega) cx' ls' tag x _ key body rest (i + 1) (seen ++ [k]) live1 l' vsm htag hbt hsh1 hmr
    cases ns with
    | nil => cases hren; exact hsh
    | cons n rest =>
      simp only [render, bind, Except.bind, pure, Except.pure] at hren
      cases n with
      | element tag pos props hs children =>
        dsimp only at hren
        have hkids_tags : ∀ t ∈ regionTags children, closedRegions.contains t = true :=
          fun t ht => htags t (by simp [regionTags, ht])
        have hrest_tags : ∀ t ∈ regionTags rest, closedRegions.contains t = true :=
          fun t ht => htags t (by simp [regionTags, ht])
        cases htxt : elementText fuel cx.env ls tag pos with
        | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
        | ok _ =>
          rw [htxt] at hren; dsimp only at hren
          cases htid : elementTestId fuel cx.env ls props with
          | error _ => rw [htid] at hren; dsimp only at hren; cases hren
          | ok _ =>
            rw [htid] at hren; dsimp only at hren
            cases hnav : elementNavigation fuel cx.env ls cx.tabs props with
            | error _ => rw [hnav] at hren; dsimp only at hren; cases hren
            | ok navigation =>
              rw [hnav] at hren; dsimp only at hren
              by_cases hopen : navigation.rendersChildren = true
              · simp only [hopen, ite_true] at hren
                generalize hkidsIn : (if (tag == "list" && match Option.map tabLiteral (lookupField "virtualized" props) with
                    | some (Expr.bool true) => true | _ => false) = true then
                    List.map (fun child => match child with | Node.each tag x index list key body => Node.element "#window" [] [] [] [child] | x => child) children
                    else children) = kidsIn at hren
                have hwin_tags : ∀ t ∈ regionTags kidsIn, closedRegions.contains t = true := by
                  rw [← hkidsIn, regionTags_if_window _ children _ (fun c => by cases c <;> simp [regionTags])]
                  exact hkids_tags
                cases hk : render fuel { cx with tabs := cx.tabs.children props } ls kidsIn live_eager with
                | error _ => rw [hk] at hren; dsimp only at hren; cases hren
                | ok kl =>
                  rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
                  have hsh1 := ih fuel (Nat.lt_succ_self fuel) _ ls kidsIn live_def live_eager live1 kids hwin_tags hsh hk
                  cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest_tags hsh1 hm
              · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                simp only [hopenF, Bool.false_eq_true, ↓reduceIte] at hren
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live_eager with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live_eager l_eager more hrest_tags hsh hm
      | when tag c thn els =>
        dsimp only at hren
        have htag : closedRegions.contains tag = true := htags tag (by simp [regionTags])
        have hthn : ∀ t ∈ regionTags thn, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        have hels : ∀ t ∈ regionTags els, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        have hrest : ∀ t ∈ regionTags rest, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        cases hc : eval fuel cx.env false ls c with
        | error _ => rw [hc] at hren; dsimp only at hren; cases hren
        | ok vc =>
          rw [hc] at hren; dsimp only at hren
          cases vc with
          | bool b =>
            cases b with
            | true =>
              dsimp only at hren
              cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 0 thn live_eager with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                have hsh1 := ihArm (Nat.le_refl fuel) _ ls tag 0 thn live_eager live1 vs1 htag hthn hsh ha
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest hsh1 hm
            | false =>
              dsimp only at hren
              cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 els live_eager with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                have hsh1 := ihArm (Nat.le_refl fuel) _ ls tag 1 els live_eager live1 vs1 htag hels hsh ha
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest hsh1 hm
          | _ => cases hren
      | matchN tag s x sm nn =>
        dsimp only at hren
        have htag : closedRegions.contains tag = true := htags tag (by simp [regionTags])
        have hsm : ∀ t ∈ regionTags sm, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        have hnn : ∀ t ∈ regionTags nn, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        have hrest : ∀ t ∈ regionTags rest, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        cases hs : eval fuel cx.env false ls s with
        | error _ => rw [hs] at hren; dsimp only at hren; cases hren
        | ok vs =>
          rw [hs] at hren; dsimp only at hren
          cases vs with
          | some w =>
            dsimp only at hren
            cases ha : render.renderArm fuel { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live_eager with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              have hsh1 := ihArm (Nat.le_refl fuel) _ ((x, w) :: ls) tag 0 sm live_eager live1 vs1 htag hsm hsh ha
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest hsh1 hm
          | none =>
            dsimp only at hren
            cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 nn live_eager with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              have hsh1 := ihArm (Nat.le_refl fuel) _ ls tag 1 nn live_eager live1 vs1 htag hnn hsh ha
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest hsh1 hm
          | _ => cases hren
      | each tag x ix list key body =>
        dsimp only at hren
        have htag : closedRegions.contains tag = true := htags tag (by simp [regionTags])
        have hbody : ∀ t ∈ regionTags body, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        have hrest : ∀ t ∈ regionTags rest, closedRegions.contains t = true := fun t ht => htags t (by simp [regionTags, ht])
        cases hl : eval fuel cx.env false ls list with
        | error _ => rw [hl] at hren; dsimp only at hren; cases hren
        | ok vl =>
          rw [hl] at hren; dsimp only at hren
          cases hitems : vl.asList with
          | error _ => rw [hitems] at hren; dsimp only at hren; cases hren
          | ok items =>
            rw [hitems] at hren; dsimp only at hren
            cases hr : render.renderRows fuel cx ls tag x ix key body items 0 [] live_eager with
            | error _ => rw [hr] at hren; dsimp only at hren; cases hren
            | ok rl =>
              rcases rl with ⟨vs1, live1⟩; rw [hr] at hren; dsimp only at hren
              have hsh1 := ihRows (Nat.le_refl fuel) cx ls tag x ix key body items 0 [] live_eager live1 vs1 htag hbody hsh hr
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                exact ih fuel (Nat.lt_succ_self fuel) _ ls rest live_def live1 l_eager more hrest hsh1 hm

/-- Pointwise list relation (equivalent to `List.Forall₂`, avoiding external libraries). -/
inductive RelList {α β : Type} (R : α → β → Prop) : List α → List β → Prop where
  | nil : RelList R [] []
  | cons {a : α} {b : β} {as : List α} {bs : List β} :
      R a b → RelList R as bs → RelList R (a :: as) (b :: bs)

theorem RelList.append {α β : Type} {R : α → β → Prop} {as₁ as₂ : List α} {bs₁ bs₂ : List β}
    (h₁ : RelList R as₁ bs₁) (h₂ : RelList R as₂ bs₂) :
    RelList R (as₁ ++ as₂) (bs₁ ++ bs₂) := by
  induction h₁ with
  | nil => exact h₂
  | cons hab _ ih => exact .cons hab ih

/-- Structural relation between a deferred view (where closed containers have
empty children) and an eager view: outside closed containers, every `VNode`
field is identical; inside a closed container shell, all shell fields match and
only its deferred children are omitted (`[]`). -/
inductive VNodeClosedRel : VNode → VNode → Prop where
  | same (v_def v_eager : VNode)
      (htag : v_def.tag = v_eager.tag)
      (htid : v_def.testId = v_eager.testId)
      (htxt : v_def.text = v_eager.text)
      (hhs : v_def.handlers = v_eager.handlers)
      (hls : v_def.locals = v_eager.locals)
      (hctl : v_def.control = v_eager.control)
      (hwin : v_def.windowed = v_eager.windowed)
      (hnav : v_def.navigation = v_eager.navigation)
      (hrows : v_def.rows = v_eager.rows)
      (hkids : RelList VNodeClosedRel v_def.children v_eager.children) :
      VNodeClosedRel v_def v_eager
  | suspended (v_def v_eager : VNode)
      (htag : v_def.tag = v_eager.tag)
      (htid : v_def.testId = v_eager.testId)
      (htxt : v_def.text = v_eager.text)
      (hhs : v_def.handlers = v_eager.handlers)
      (hls : v_def.locals = v_eager.locals)
      (hctl : v_def.control = v_eager.control)
      (hwin : v_def.windowed = v_eager.windowed)
      (hnav : v_def.navigation = v_eager.navigation)
      (hrows : v_def.rows = v_eager.rows)
      (hempty : v_def.children = []) :
      VNodeClosedRel v_def v_eager

mutual
/-- An event target `id` does not reside inside any suspended deferred subtree
in a single node pair. -/
def TargetNotInSuspendedNode (id : String) : VNode → VNode → Prop
  | { children := dc, .. }, { children := ec, .. } =>
    ((dc = [] ∧ ec ≠ []) → findTestId id ec = .none) ∧
      (dc = [] ∨ TargetNotInSuspended id dc ec)

/-- An event target `id` does not reside inside any suspended deferred subtree
in the eager tree: every suspended shell's omitted descendants lack `id`. -/
def TargetNotInSuspended (id : String) : List VNode → List VNode → Prop
  | [], [] => True
  | d :: ds, e :: es =>
    TargetNotInSuspendedNode id d e ∧ TargetNotInSuspended id ds es
  | _, _ => False
end

private theorem findTestId_nil (id : String) : findTestId id [] = .none := by
  unfold findTestId; rfl

private theorem findTestId_cons (id : String) (n : VNode) (rest : List VNode) :
    findTestId id (n :: rest) =
      if n.testId == Option.some id then .some n
      else match findTestId id n.children with
        | .some m => .some m
        | .none => findTestId id rest := by
  cases n; rw [findTestId.eq_def]; rfl

/-- Looking up an outside `testId` finds the exact same shell metadata,
handlers, locals, and row bindings in both the deferred and eager views. -/
theorem findTestId_closed_agree {id : String} :
    ∀ {ds es : List VNode},
      RelList VNodeClosedRel ds es →
      TargetNotInSuspended id ds es →
      match findTestId id ds, findTestId id es with
      | .some nd, .some ne =>
        nd.handlers = ne.handlers ∧ nd.locals = ne.locals ∧ nd.rows = ne.rows ∧ nd.control = ne.control
      | .none, .none => True
      | _, _ => False
  | [], [], .nil, _ => by rw [findTestId_nil]; trivial
  | d :: ds, e :: es, .cons hrel htail, ⟨hnode, hrest⟩ => by
    have hfields : d.testId = e.testId ∧ d.handlers = e.handlers ∧ d.locals = e.locals ∧
        d.rows = e.rows ∧ d.control = e.control := by
      cases hrel <;> exact ⟨‹_›, ‹_›, ‹_›, ‹_›, ‹_›⟩
    obtain ⟨hsusp, hkids⟩ := (show ((d.children = [] ∧ e.children ≠ []) → findTestId id e.children = .none) ∧
      (d.children = [] ∨ TargetNotInSuspended id d.children e.children) from by
        cases d; cases e; exact hnode)
    rw [findTestId_cons, findTestId_cons, hfields.1]
    by_cases hhit : (e.testId == Option.some id) = true
    · simp only [hhit, ite_true]
      exact ⟨hfields.2.1, hfields.2.2.1, hfields.2.2.2.1, hfields.2.2.2.2⟩
    · have hhitF : (e.testId == Option.some id) = false := Bool.eq_false_iff.mpr hhit
      simp only [hhitF, Bool.false_eq_true, ↓reduceIte]
      cases hrel with
      | same _ _ _ _ _ _ _ _ _ _ _ hfk =>
        by_cases hemp : d.children = []
        · rw [hemp] at hfk ⊢
          generalize hec : e.children = ec at hfk ⊢
          cases hfk with
          | nil =>
            rw [findTestId_nil]
            exact findTestId_closed_agree htail hrest
        · have htk : TargetNotInSuspended id d.children e.children := hkids.resolve_left hemp
          have hk := findTestId_closed_agree hfk htk
          cases h1 : findTestId id d.children <;> cases h2 : findTestId id e.children <;>
            simp only [h1, h2] at hk
          · exact findTestId_closed_agree htail hrest
          · exact hk
      | suspended _ _ _ _ _ _ _ _ _ _ _ hemp =>
        rw [hemp]
        have heNone : findTestId id e.children = .none := by
          cases hec : e.children with
          | nil => exact findTestId_nil id
          | cons _ _ => rw [← hec]; exact hsusp ⟨hemp, by rw [hec]; simp⟩
        rw [findTestId_nil, heNone]
        exact findTestId_closed_agree htail hrest
termination_by ds _ _ => sizeOf ds
decreasing_by
  all_goals
    try cases d
    simp_wf
    omega

theorem renderDeferred_closed_refines_render (opened : List String) (closedRegions : List Nat) :
    ∀ (fuel : Nat) (cx_def cx_eager : RenderCx) (ls : Locals) (ns : List Node)
      (live_def live_eager l_eager : RowStore) (vs_eager : List VNode),
      cx_def.env = cx_eager.env →
      cx_def.rows = cx_eager.rows →
      cx_def.tabs = cx_eager.tabs →
      cx_def.oracle = cx_eager.oracle →
      cx_def.enterFrame = cx_eager.enterFrame →
      (∀ id ∈ cx_def.rows, rowIdOutside closedRegions id = true) →
      closedRegions.contains (instanceMarkerTag cx_def.env.prog) = false →
      StoreShadow closedRegions cx_def.store cx_eager.store →
      StoreShadow closedRegions live_def live_eager →
      RegionsPartitioned opened closedRegions ns →
      render fuel cx_eager ls ns live_eager = .ok (vs_eager, l_eager) →
      ∃ vs_def l_def,
        renderDeferred opened fuel cx_def ls ns live_def = .ok (vs_def, l_def) ∧
        RelList VNodeClosedRel vs_def vs_eager ∧
        StoreShadow closedRegions l_def l_eager := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx_def cx_eager ls ns live_def live_eager l_eager vs_eager
    henv hrows htabs horacle hframe hrowsOut hmarker hstoreSh hliveSh hpart hren
  cases fuel with
  | zero => cases hren
  | succ fuel =>
    have armSlotsEq : ∀ (f : Nat) (cd ce : RenderCx) (l : Locals) (id : RowId) (own : Nat × Nat),
        cd.env = ce.env → StoreShadow closedRegions cd.store ce.store →
        rowIdOutside closedRegions id = true →
        render.armSlots f cd l id own = render.armSlots f ce l id own := by
      intro f cd ce l id own he hs ho
      simp only [render.armSlots, rowStore_find_shadow hs ho, he]
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (cd ce : RenderCx) (l : Locals)
        (tag arm : Nat) (body : List Node) (ld le l_e : RowStore) (vs_e : List VNode),
        cd.env = ce.env → cd.rows = ce.rows → cd.tabs = ce.tabs → cd.oracle = ce.oracle →
        cd.enterFrame = ce.enterFrame →
        (∀ id ∈ cd.rows, rowIdOutside closedRegions id = true) →
        closedRegions.contains (instanceMarkerTag cd.env.prog) = false →
        closedRegions.contains tag = false →
        StoreShadow closedRegions cd.store ce.store →
        StoreShadow closedRegions ld le →
        RegionsPartitioned opened closedRegions body →
        render.renderArm f ce l tag arm body le = .ok (vs_e, l_e) →
        ∃ vs_d l_d,
          renderDeferred.renderArmDef opened f cd l tag arm body ld = .ok (vs_d, l_d) ∧
          RelList VNodeClosedRel vs_d vs_e ∧
          StoreShadow closedRegions l_d l_e := by
      intro f hf cd ce l tag arm body ld le l_e vs_e he hr ht ho hfr hro hm htag hss hls hp harm
      cases f with
      | zero => cases harm
      | succ f =>
        let id : RowId := (ce.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]
        have hidOut : rowIdOutside closedRegions id = true := by
          have hhead : rowIdOutside closedRegions (ce.rows.head?.getD []) = true := by
            rw [← hr]
            cases hcr : cd.rows with
            | nil => simp [rowIdOutside]
            | cons r _ => exact hro r (by simp [hcr])
          dsimp only [id]
          rw [rowIdOutside_append, hhead, rowIdOutside_singleton_true htag]; rfl
        simp only [render.renderArm, bind, Except.bind] at harm
        simp only [renderDeferred.renderArmDef, bind, Except.bind]
        rw [he, hr, ho]
        rw [armSlotsEq f cd ce l id (tag, arm) he hss hidOut]
        cases hsl : render.armSlots f ce l id (tag, arm) with
        | error _ => rw [hsl] at harm; dsimp only at harm; cases harm
        | ok slots =>
          rw [hsl] at harm; dsimp only at harm ⊢
          cases hso : settleOwned f ce.oracle ce.env l (tag, arm) slots with
          | error _ => rw [hso] at harm; dsimp only at harm; cases harm
          | ok slots' =>
            rw [hso] at harm; dsimp only at harm ⊢
            have hro' : ∀ r ∈ id :: cd.rows, rowIdOutside closedRegions r = true := by
              intro r hr'; rcases List.mem_cons.mp hr' with rfl | hmem
              · exact hidOut
              · exact hro r hmem
            have hls' := storeShadow_recordInstance_outside (slots := slots') (frame := cd.enterFrame) hls hidOut hm
            obtain ⟨vs_d, l_d, hres, hrel, hsh⟩ := ih f (by omega)
              { cd with
                env := Env.withOwned { cd.env with rows := slots' ++ cd.env.rows },
                rows := id :: cd.rows, tabs := cd.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
              { ce with
                env := Env.withOwned { ce.env with rows := slots' ++ ce.env.rows },
                rows := id :: ce.rows, tabs := ce.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
              l body
              (recordInstance cd.env.prog ld id slots' cd.enterFrame)
              (recordInstance ce.env.prog le id slots' ce.enterFrame)
              l_e vs_e
              (by simp [he]) (by simp [hr]) (by simp [ht]) ho rfl hro' hm hss
              (by simpa [he, hfr] using hls') hp harm
            rw [he, hr, ho] at hres
            exact ⟨vs_d, l_d, hres, hrel, hsh⟩
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (cd ce : RenderCx) (l : Locals)
        (tag : Nat) (x : String) (ix : Option String) (key : Expr) (body : List Node)
        (items : List Value) (i : Nat) (seen : List Value) (ld le l_e : RowStore) (vs_e : List VNode),
        cd.env = ce.env → cd.rows = ce.rows → cd.tabs = ce.tabs → cd.oracle = ce.oracle →
        (∀ id ∈ cd.rows, rowIdOutside closedRegions id = true) →
        closedRegions.contains (instanceMarkerTag cd.env.prog) = false →
        closedRegions.contains tag = false →
        StoreShadow closedRegions cd.store ce.store →
        StoreShadow closedRegions ld le →
        RegionsPartitioned opened closedRegions body →
        render.renderRows f ce l tag x ix key body items i seen le = .ok (vs_e, l_e) →
        ∃ vs_d l_d,
          renderDeferred.renderRowsDef opened f cd l tag x ix key body items i seen ld = .ok (vs_d, l_d) ∧
          RelList VNodeClosedRel vs_d vs_e ∧
          StoreShadow closedRegions l_d l_e := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ h; cases h
      | succ f ihR =>
        intro hf cd ce l tag x ix key body items i seen ld le l_e vs_e he hr ht ho hro hm htag hss hls hp hrows'
        cases items with
        | nil => cases hrows'; exact ⟨[], ld, rfl, .nil, hls⟩
        | cons item rest =>
          simp only [render.renderRows, bind, Except.bind, pure, Except.pure] at hrows'
          simp only [renderDeferred.renderRowsDef, bind, Except.bind, pure, Except.pure]
          rw [he, hr, ho]
          cases ix <;>
          · dsimp only at hrows' ⊢
            cases hkv : eval f ce.env false _ key with
            | error _ => rw [hkv] at hrows'; dsimp only at hrows'; cases hrows'
            | ok kv =>
              rw [hkv] at hrows'; dsimp only at hrows' ⊢
              cases hk : rowKey kv with
              | error _ => rw [hk] at hrows'; dsimp only at hrows'; cases hrows'
              | ok k =>
                rw [hk] at hrows'; dsimp only at hrows' ⊢
                let id : RowId := (ce.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]
                have hidOut : rowIdOutside closedRegions id = true := by
                  have hhead : rowIdOutside closedRegions (ce.rows.head?.getD []) = true := by
                    rw [← hr]
                    cases hcr : cd.rows with
                    | nil => simp [rowIdOutside]
                    | cons r _ => exact hro r (by simp [hcr])
                  dsimp only [id]
                  rw [rowIdOutside_append, hhead, rowIdOutside_singleton_true htag]; rfl
                rw [armSlotsEq f cd ce _ id (tag, 0) he hss hidOut]
                cases hsl : render.armSlots f ce _ id (tag, 0) with
                | error _ => rw [hsl] at hrows'; dsimp only at hrows'; cases hrows'
                | ok slots =>
                  rw [hsl] at hrows'; dsimp only at hrows' ⊢
                  cases hso : settleOwned f ce.oracle ce.env _ (tag, 0) slots with
                  | error _ => rw [hso] at hrows'; dsimp only at hrows'; cases hrows'
                  | ok slots' =>
                    rw [hso] at hrows'; dsimp only at hrows' ⊢
                    cases hb : render f { ce with
                        env := Env.withOwned { ce.env with rows := slots' ++ ce.env.rows },
                        rows := id :: ce.rows, tabs := ce.tabs.enter k (seen.filter (Value.same k ·)).length,
                        enterFrame := {} } _ body
                        (recordInstance ce.env.prog le id slots' { item := some item, index := some i }) with
                    | error _ => rw [hb] at hrows'; dsimp only at hrows'; cases hrows'
                    | ok bl =>
                      rcases bl with ⟨vsb, live1⟩; rw [hb] at hrows'; dsimp only at hrows'
                      have hro' : ∀ r ∈ id :: cd.rows, rowIdOutside closedRegions r = true := by
                        intro r hr'; rcases List.mem_cons.mp hr' with rfl | hmem
                        · exact hidOut
                        · exact hro r hmem
                      have hls1 := storeShadow_recordInstance_outside (slots := slots') (frame := { item := some item, index := some i }) hls hidOut hm
                      obtain ⟨vsb_d, live1_d, hb_d, hrel_b, hsh1⟩ :=
                        ih f (by omega)
                          { cd with
                            env := Env.withOwned { cd.env with rows := slots' ++ cd.env.rows },
                            rows := id :: cd.rows, tabs := cd.tabs.enter k (seen.filter (Value.same k ·)).length,
                            enterFrame := {} }
                          { ce with
                            env := Env.withOwned { ce.env with rows := slots' ++ ce.env.rows },
                            rows := id :: ce.rows, tabs := ce.tabs.enter k (seen.filter (Value.same k ·)).length,
                            enterFrame := {} }
                          _ body
                          (recordInstance cd.env.prog ld id slots' { item := some item, index := some i })
                          (recordInstance ce.env.prog le id slots' { item := some item, index := some i })
                          live1 vsb
                          (by simp [he]) (by simp [hr]) (by simp [ht]) ho rfl hro' hm hss
                          (by simpa [he] using hls1) hp hb
                      rw [he, hr, ho] at hb_d
                      rw [hb_d]; dsimp only
                      cases hmr : render.renderRows f ce l tag x _ key body rest (i + 1) (seen ++ [k]) live1 with
                      | error _ => rw [hmr] at hrows'; dsimp only at hrows'; cases hrows'
                      | ok ml =>
                        rcases ml with ⟨vsm, live2⟩; rw [hmr] at hrows'; dsimp only at hrows'; cases hrows'
                        obtain ⟨vsm_d, live2_d, hm_d, hrel_m, hsh2⟩ :=
                          ihR (by omega) cd ce l tag x _ key body rest (i + 1) (seen ++ [k]) live1_d live1 l_e vsm
                            he hr ht ho hro hm htag hss hsh1 hp hmr
                        rw [hm_d]; dsimp only
                        exact ⟨vsb_d ++ vsm_d, live2_d, rfl, RelList.append hrel_b hrel_m, hsh2⟩
    cases ns with
    | nil =>
      cases hren
      exact ⟨[], live_def, rfl, .nil, hliveSh⟩
    | cons n rest =>
      obtain ⟨hnp, hrestp⟩ := hpart
      simp only [render, bind, Except.bind, pure, Except.pure] at hren
      simp only [renderDeferred, bind, Except.bind, pure, Except.pure]
      cases n with
      | element tag pos props hs children =>
        dsimp only at hren ⊢
        rw [henv, htabs]
        cases htxt : elementText fuel cx_eager.env ls tag pos with
        | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
        | ok text =>
          rw [htxt] at hren; dsimp only at hren ⊢
          cases htid : elementTestId fuel cx_eager.env ls props with
          | error _ => rw [htid] at hren; dsimp only at hren; cases hren
          | ok testId =>
            rw [htid] at hren; dsimp only at hren ⊢
            cases hnav : elementNavigation fuel cx_eager.env ls cx_eager.tabs props with
            | error _ => rw [hnav] at hren; dsimp only at hren; cases hren
            | ok navigation =>
              rw [hnav] at hren; dsimp only at hren ⊢
              by_cases hsusp : isSuspendedDefer opened props = true
              · simp only [NodePartitioned, hsusp, ite_true] at hnp
                simp only [hsusp, Bool.not_true, Bool.and_false, Bool.false_eq_true, ↓reduceIte]
                by_cases hopen : navigation.rendersChildren = true
                · simp only [hopen, ite_true] at hren
                  generalize hkidsIn : (if (tag == "list" && match Option.map tabLiteral (lookupField "virtualized" props) with
                      | some (Expr.bool true) => true | _ => false) = true then
                      List.map (fun child => match child with | Node.each tag x index list key body => Node.element "#window" [] [] [] [child] | x => child) children
                      else children) = kidsIn at hren
                  have hwin_tags : ∀ t ∈ regionTags kidsIn, closedRegions.contains t = true := by
                    rw [← hkidsIn, regionTags_if_window _ children _ (fun c => by cases c <;> simp [regionTags])]
                    exact hnp
                  cases hk : render fuel { cx_eager with tabs := cx_eager.tabs.children props } ls kidsIn live_eager with
                  | error _ => rw [hk] at hren; dsimp only at hren; cases hren
                  | ok kl =>
                    rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
                    have hsh1 := render_closed_body_preserves_shadow closedRegions fuel _ ls kidsIn live_def live_eager live1 kids hwin_tags hliveSh hk
                    cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
                    | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                    | ok ml =>
                      rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                      obtain ⟨more_d, live2_d, hm_d, hrel_m, hsh2⟩ :=
                        ih fuel (Nat.lt_succ_self fuel)
                          { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                          ls rest live_def live1 l_eager more
                          henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                      rw [henv, htabs] at hm_d
                      rw [hm_d]; dsimp only
                      refine ⟨_ :: more_d, live2_d, rfl, .cons ?_ hrel_m, hsh2⟩
                      exact .suspended _ _ rfl rfl rfl rfl rfl rfl rfl rfl hrows rfl
                · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                  simp only [hopenF, Bool.false_eq_true, ↓reduceIte] at hren
                  cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live_eager with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    obtain ⟨more_d, live2_d, hm_d, hrel_m, hsh2⟩ :=
                      ih fuel (Nat.lt_succ_self fuel)
                        { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                        ls rest live_def live_eager l_eager more
                        henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hliveSh hrestp hm
                    rw [henv, htabs] at hm_d
                    rw [hm_d]; dsimp only
                    refine ⟨_ :: more_d, live2_d, rfl, .cons ?_ hrel_m, hsh2⟩
                    exact .suspended _ _ rfl rfl rfl rfl rfl rfl rfl rfl hrows rfl
              · have hnsusp : isSuspendedDefer opened props = false := Bool.eq_false_iff.mpr hsusp
                simp only [NodePartitioned, hnsusp, Bool.false_eq_true, ↓reduceIte] at hnp
                simp only [hnsusp, Bool.not_false, Bool.and_true]
                by_cases hopen : navigation.rendersChildren = true
                · simp only [hopen, ite_true] at hren ⊢
                  generalize hkidsIn : (if (tag == "list" && match Option.map tabLiteral (lookupField "virtualized" props) with
                      | some (Expr.bool true) => true | _ => false) = true then
                      List.map (fun child => match child with | Node.each tag x index list key body => Node.element "#window" [] [] [] [child] | x => child) children
                      else children) = kidsIn at hren ⊢
                  have hwin_part : RegionsPartitioned opened closedRegions kidsIn := by
                    rw [← hkidsIn]
                    refine regionsPartitioned_if_window opened closedRegions _ children _ (fun c hc => ?_) hnp
                    cases c with
                    | each _ _ _ _ _ _ =>
                      simp [NodePartitioned, isSuspendedDefer, deferModeOf, lookupField, RegionsPartitioned] at hc ⊢
                      exact hc
                    | element _ _ _ _ _ | when _ _ _ _ | matchN _ _ _ _ _ => exact hc
                  cases hk : render fuel { cx_eager with tabs := cx_eager.tabs.children props } ls kidsIn live_eager with
                  | error _ => rw [hk] at hren; dsimp only at hren; cases hren
                  | ok kl =>
                    rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
                    obtain ⟨kids_d, live1_d, hk_d, hrel_k, hsh1⟩ :=
                      ih fuel (Nat.lt_succ_self fuel)
                        { cx_def with tabs := cx_def.tabs.children props } { cx_eager with tabs := cx_eager.tabs.children props }
                        ls kidsIn live_def live_eager live1 kids
                        henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hliveSh hwin_part hk
                    rw [henv, htabs] at hk_d
                    rw [hk_d]; dsimp only
                    cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
                    | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                    | ok ml =>
                      rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                      obtain ⟨more_d, live2_d, hm_d, hrel_m, hsh2⟩ :=
                        ih fuel (Nat.lt_succ_self fuel)
                          { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                          ls rest live1_d live1 l_eager more
                          henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                      rw [henv, htabs] at hm_d
                      rw [hm_d]; dsimp only
                      refine ⟨_ :: more_d, live2_d, rfl, .cons ?_ hrel_m, hsh2⟩
                      exact .same _ _ rfl rfl rfl rfl rfl rfl rfl rfl hrows hrel_k
                · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                  simp only [hopenF, Bool.false_eq_true, ↓reduceIte] at hren ⊢
                  cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live_eager with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    obtain ⟨more_d, live2_d, hm_d, hrel_m, hsh2⟩ :=
                      ih fuel (Nat.lt_succ_self fuel)
                        { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                        ls rest live_def live_eager l_eager more
                        henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hliveSh hrestp hm
                    rw [henv, htabs] at hm_d
                    rw [hm_d]; dsimp only
                    refine ⟨_ :: more_d, live2_d, rfl, .cons ?_ hrel_m, hsh2⟩
                    exact .same _ _ rfl rfl rfl rfl rfl rfl rfl rfl hrows .nil
      | when tag c thn els =>
        dsimp only at hren ⊢
        obtain ⟨htag, hthn, hels⟩ := hnp
        rw [henv]
        cases hc : eval fuel cx_eager.env false ls c with
        | error _ => rw [hc] at hren; dsimp only at hren; cases hren
        | ok vc =>
          rw [hc] at hren; dsimp only at hren ⊢
          cases vc with
          | bool b =>
            cases b with
            | true =>
              dsimp only at hren ⊢
              cases ha : render.renderArm fuel { cx_eager with enterFrame := {} } ls tag 0 thn live_eager with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                obtain ⟨vs1_d, live1_d, ha_d, hrel1, hsh1⟩ :=
                  ihArm (Nat.le_refl fuel) { cx_def with enterFrame := {} } { cx_eager with enterFrame := {} }
                    ls tag 0 thn live_def live_eager live1 vs1
                    henv hrows htabs horacle rfl hrowsOut hmarker htag hstoreSh hliveSh hthn ha
                rw [henv] at ha_d
                rw [ha_d]; dsimp only
                cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  obtain ⟨more_d, live2_d, hm_d, hrel2, hsh2⟩ :=
                    ih fuel (Nat.lt_succ_self fuel)
                      { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                      ls rest live1_d live1 l_eager more
                      henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                  rw [henv] at hm_d
                  rw [hm_d]; dsimp only
                  exact ⟨vs1_d ++ more_d, live2_d, rfl, RelList.append hrel1 hrel2, hsh2⟩
            | false =>
              dsimp only at hren ⊢
              cases ha : render.renderArm fuel { cx_eager with enterFrame := {} } ls tag 1 els live_eager with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                obtain ⟨vs1_d, live1_d, ha_d, hrel1, hsh1⟩ :=
                  ihArm (Nat.le_refl fuel) { cx_def with enterFrame := {} } { cx_eager with enterFrame := {} }
                    ls tag 1 els live_def live_eager live1 vs1
                    henv hrows htabs horacle rfl hrowsOut hmarker htag hstoreSh hliveSh hels ha
                rw [henv] at ha_d
                rw [ha_d]; dsimp only
                cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  obtain ⟨more_d, live2_d, hm_d, hrel2, hsh2⟩ :=
                    ih fuel (Nat.lt_succ_self fuel)
                      { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                      ls rest live1_d live1 l_eager more
                      henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                  rw [henv] at hm_d
                  rw [hm_d]; dsimp only
                  exact ⟨vs1_d ++ more_d, live2_d, rfl, RelList.append hrel1 hrel2, hsh2⟩
          | _ => cases hren
      | matchN tag s x sm nn =>
        dsimp only at hren ⊢
        obtain ⟨htag, hsm, hnn⟩ := hnp
        rw [henv]
        cases hs : eval fuel cx_eager.env false ls s with
        | error _ => rw [hs] at hren; dsimp only at hren; cases hren
        | ok vs =>
          rw [hs] at hren; dsimp only at hren ⊢
          cases vs with
          | some w =>
            dsimp only at hren ⊢
            cases ha : render.renderArm fuel { cx_eager with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live_eager with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              obtain ⟨vs1_d, live1_d, ha_d, hrel1, hsh1⟩ :=
                ihArm (Nat.le_refl fuel)
                  { cx_def with enterFrame := { bound := some w } } { cx_eager with enterFrame := { bound := some w } }
                  ((x, w) :: ls) tag 0 sm live_def live_eager live1 vs1
                  henv hrows htabs horacle rfl hrowsOut hmarker htag hstoreSh hliveSh hsm ha
              rw [henv] at ha_d
              rw [ha_d]; dsimp only
              cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                obtain ⟨more_d, live2_d, hm_d, hrel2, hsh2⟩ :=
                  ih fuel (Nat.lt_succ_self fuel)
                    { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                    ls rest live1_d live1 l_eager more
                    henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                rw [henv] at hm_d
                rw [hm_d]; dsimp only
                exact ⟨vs1_d ++ more_d, live2_d, rfl, RelList.append hrel1 hrel2, hsh2⟩
          | none =>
            dsimp only at hren ⊢
            cases ha : render.renderArm fuel { cx_eager with enterFrame := {} } ls tag 1 nn live_eager with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              obtain ⟨vs1_d, live1_d, ha_d, hrel1, hsh1⟩ :=
                ihArm (Nat.le_refl fuel) { cx_def with enterFrame := {} } { cx_eager with enterFrame := {} }
                  ls tag 1 nn live_def live_eager live1 vs1
                  henv hrows htabs horacle rfl hrowsOut hmarker htag hstoreSh hliveSh hnn ha
              rw [henv] at ha_d
              rw [ha_d]; dsimp only
              cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                obtain ⟨more_d, live2_d, hm_d, hrel2, hsh2⟩ :=
                  ih fuel (Nat.lt_succ_self fuel)
                    { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                    ls rest live1_d live1 l_eager more
                    henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                rw [henv] at hm_d
                rw [hm_d]; dsimp only
                exact ⟨vs1_d ++ more_d, live2_d, rfl, RelList.append hrel1 hrel2, hsh2⟩
          | _ => cases hren
      | each tag x ix list key body =>
        dsimp only at hren ⊢
        obtain ⟨htag, hbody⟩ := hnp
        rw [henv]
        cases hl : eval fuel cx_eager.env false ls list with
        | error _ => rw [hl] at hren; dsimp only at hren; cases hren
        | ok vl =>
          rw [hl] at hren; dsimp only at hren ⊢
          cases hitems : vl.asList with
          | error _ => rw [hitems] at hren; dsimp only at hren; cases hren
          | ok items =>
            rw [hitems] at hren; dsimp only at hren ⊢
            cases hr : render.renderRows fuel cx_eager ls tag x ix key body items 0 [] live_eager with
            | error _ => rw [hr] at hren; dsimp only at hren; cases hren
            | ok rl =>
              rcases rl with ⟨vs1, live1⟩; rw [hr] at hren; dsimp only at hren
              obtain ⟨vs1_d, live1_d, hr_d, hrel1, hsh1⟩ :=
                ihRows (Nat.le_refl fuel) cx_def cx_eager ls tag x ix key body items 0 [] live_def live_eager live1 vs1
                  henv hrows htabs horacle hrowsOut hmarker htag hstoreSh hliveSh hbody hr
              rw [hr_d]; dsimp only
              cases hm : render fuel { cx_eager with tabs := cx_eager.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                obtain ⟨more_d, live2_d, hm_d, hrel2, hsh2⟩ :=
                  ih fuel (Nat.lt_succ_self fuel)
                    { cx_def with tabs := cx_def.tabs.next } { cx_eager with tabs := cx_eager.tabs.next }
                    ls rest live1_d live1 l_eager more
                    henv hrows (by simp [htabs]) horacle hframe hrowsOut hmarker hstoreSh hsh1 hrestp hm
                rw [henv] at hm_d
                rw [hm_d]; dsimp only
                exact ⟨vs1_d ++ more_d, live2_d, rfl, RelList.append hrel1 hrel2, hsh2⟩


end Contract.DeferredView
