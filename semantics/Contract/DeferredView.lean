/-
Deferred view refinement theorems: closed single-graph transitions,
open materialization, and budgeted post-boot `defer="shown"` sliced adoption.
-/
import Contract.DeferredViewBase

namespace Contract.DeferredView

open Contract
open Contract.StaticSubtree

/-! ## Theorem 1: Closed deferred container preserves single-graph transitions -/

/-- Closed-state single-graph refinement relation between a configuration with
closed deferred containers (`c_def`) and an eager configuration (`c_eager`) of
the same program. -/
structure ClosedConfigRefines (closedRegions : List Nat) (c_def c_eager : Config) : Prop where
  slots : c_def.slots = c_eager.slots
  settled : c_def.settled = c_eager.settled
  now : c_def.now = c_eager.now
  timers : c_def.timers = c_eager.timers
  poisoned : c_def.poisoned = c_eager.poisoned
  commands : c_def.commands = c_eager.commands
  effects : c_def.effects = c_eager.effects
  armed : c_def.armed = c_eager.armed
  queued : c_def.queued = c_eager.queued
  stalled : c_def.stalled = c_eager.stalled
  nexts : c_def.nexts = c_eager.nexts
  persistedRest : c_def.persistedRest = c_eager.persistedRest
  store : StoreShadow closedRegions c_def.store c_eager.store
  view : RelList VNodeClosedRel c_def.view c_eager.view

/-- Run a single-graph action commit using only the currently loaded actions
(`split.loadedActions opened`) and rendering with closed deferred containers
suspended (`renderDeferred opened`). -/
def runActionDeferred (split : DeferredSplit) (opened : List String) (o : Oracle) (c : Config)
    (name : String) (args : List Value) (rows : List RowId) : Config × Outcome :=
  let p := split.program
  let actions := split.loadedActions opened
  let refuse (e : Err) := (c, Outcome.refused e)
  if c.poisoned then refuse (.refused "poisoned") else
  match actions.find? (·.name == name) with
  | .none => refuse (.unbound name)
  | .some a =>
    if a.params.length != args.length then refuse (.refused "arity") else
    if !((a.params.zip args).all fun (q, v) => argOk p q v) then
      refuse (.refused "an argument of the wrong type") else
    let env : Env := ({ prog := p, slots := c.slots, derives := c.settled.derives,
                        resources := c.settled.resources, rows := rowSlots c.store rows,
                        now := c.now, idle := c.settled.idle } : Env).withOwned
    let ls : Locals := ((a.params.map (·.1)).zip args).reverse
    match execWithActions actions fuel env ls a.body {} with
    | .error e => refuse e
    | .ok fx =>
      let splitS := splitSends p c fx.sends
      let queued := c.queued ++ splitS.2
      if splitS.2.any (fun s => (queued.filter (·.1 == s.1)).length > queueBound) then
        refuse (.refused "a queue is full") else
      let answered : Result (List (String × Value)) := splitS.1.mapM fun (m, src, vs) => do
        let v ← o.ask src vs
        let ty := ((p.mutations.find? (·.name == m)).map (·.ty)).getD .unknown
        if !conforms p v ty then throw (.refused s!"mutation `{m}` answered with the wrong shape")
        pure (m, v)
      match answered with
      | .error e => refuse e
      | .ok answered =>
      let sent := (fx.sends.filter fun s => isOwnedMutation p s.1).mapM (sendOwned p o rows)
      match sent with
      | .error e => refuse e
      | .ok sent =>
        if !((fx.writes ++ fx.rowWrites).all fun (x, v) => conforms p v (slotTy p x)) then
          refuse (unfit ((fx.writes ++ fx.rowWrites).all fun (x, v) => typed p v (slotTy p x))
            "a write of a number that is not finite" "a write of the wrong type") else
        let writes := answered.map (fun (m, v) => (m, Value.some v)) ++ fx.writes
        let slots := writes.foldl (fun s (x, v) => setSlot s x v) c.slots
        if !routerValid p slots then refuse (.refused "an invalid router value") else
        let rowWrites := sent.map (fun s => (s.1, Value.some s.2.2)) ++ fx.rowWrites
        let store := refreshOwned p (applyRowWrites p c.store rows rowWrites) rows fx.refreshes
        match settle p o slots c.now c.settled fx.refreshes with
        | .error e => refuse e
        | .ok st =>
          let env' : Env := { prog := p, slots, derives := st.derives, resources := st.resources, now := c.now, idle := st.idle }
          let r := renderDeferred opened fuel { env := env', store, tabs := { every := true }, oracle := o } [] p.view []
          match gateStep p slots st c.now c.timers (r.toOption.map (·.2) |>.getD []) (r.toOption.map (·.1) |>.getD []) with
          | .error e => refuse e
          | .ok timers =>
            match r with
            | .ok (view, live) =>
              (({ c with slots, settled := st, store := live, view, timers,
                         commands := c.commands ++ hostCommands p fx.commands,
                         effects := c.effects ++ moduleEffectCommands p fx.commands, queued,
                         armed := armThens p c.armed answered c.now,
                         sendRows := landSends p c.sendRows sent c.now live,
                         persistedRest := keepRest c.persistedRest slots
                       }.unstall).armNexts p, .ok)
            | .error e =>
              ({ c with slots, settled := st, store, poisoned := true,
                        commands := c.commands ++ hostCommands p fx.commands, queued := [], stalled := [],
                        nexts := [] }, .poisoned e)

/-- Dispatch an event against the deferred single-graph runtime. -/
def dispatchDeferred (split : DeferredSplit) (opened : List String) (o : Oracle) (c : Config)
    (target event : String) (payload : Option Value) : Config × Outcome :=
  let p := split.program
  if c.poisoned then (c, .refused (.refused "poisoned")) else
  match findTestId target c.view with
  | .none => (c, .refused (.refused s!"no element `{target}`"))
  | .some n =>
    match n.handlers.find? (·.1 == event) with
    | .none => (c, .refused (.refused s!"`{target}` has no {event} handler"))
    | .some (_, a, args) =>
      if payload.isSome && n.control.isSome then
        (c, .refused (.unsupported s!"a payload for a `{n.control.getD ""}` control")) else
      let env : Env := ({ prog := p, slots := c.slots, derives := c.settled.derives,
                          resources := c.settled.resources, rows := rowSlots c.store n.rows,
                          now := c.now, idle := c.settled.idle } : Env).withOwned
      match evalList fuel env false n.locals args with
      | .error e => (c, .refused e)
      | .ok vs => runActionDeferred split opened o c a (vs ++ payload.toList) n.rows

private theorem gateStep_root_timers_indep {p : Program} {slots : List (String × Value)}
    {st : Settled} {now : F64} {timers : List Timer}
    (hroot : ∀ tm ∈ timers, tm.owner = .none)
    (store₁ store₂ : RowStore) (view₁ view₂ : List VNode) :
    gateStep p slots st now timers store₁ view₁ = gateStep p slots st now timers store₂ view₂ := by
  unfold gateStep
  induction timers with
  | nil => rfl
  | cons tm rest ih =>
    have htm : tm.owner = .none := hroot tm (List.mem_cons_self ..)
    have hrest : ∀ t ∈ rest, t.owner = .none := fun t ht => hroot t (List.mem_cons_of_mem _ ht)
    simp only [List.mapM_cons, gateTask, htm]
    rw [ih hrest]

private theorem splitSends_eq_of_refines {p : Program} {closedRegions : List Nat}
    {c_def c_eager : Config} (href : ClosedConfigRefines closedRegions c_def c_eager)
    (sends : List (String × String × List Value)) :
    splitSends p c_def sends = splitSends p c_eager sends := by
  simp only [splitSends, href.queued, href.stalled, href.armed, href.nexts]

private theorem tabCx_element_every {cx₁ cx₂ : TabCx} (hpath : cx₁.path = cx₂.path)
    (hsite : cx₁.site = cx₂.site) (hpar : cx₁.parent = cx₂.parent)
    (hfirst : cx₁.first = cx₂.first) (htabs : cx₁.tabs = cx₂.tabs)
    (he₁ : cx₁.every = true) (he₂ : cx₂.every = true)
    (props : List (String × Expr)) (vals : List (String × Value)) :
    cx₁.element props vals = cx₂.element props vals ∧ (cx₁.element props vals).opened = true := by
  simp [TabCx.element, TabCx.enter, hpath, hsite, hpar, hfirst, htabs, he₁, he₂]

private theorem render_every_opened_irrel :
    ∀ (fuel : Nat) (cx₁ cx₂ : RenderCx) (ls : Locals) (ns : List Node) (live : RowStore),
      cx₁.env = cx₂.env → cx₁.store = cx₂.store → cx₁.rows = cx₂.rows →
      cx₁.oracle = cx₂.oracle → cx₁.enterFrame = cx₂.enterFrame →
      cx₁.tabs.path = cx₂.tabs.path → cx₁.tabs.site = cx₂.tabs.site →
      cx₁.tabs.parent = cx₂.tabs.parent → cx₁.tabs.first = cx₂.tabs.first →
      cx₁.tabs.tabs = cx₂.tabs.tabs → cx₁.tabs.every = true → cx₂.tabs.every = true →
      render fuel cx₁ ls ns live = render fuel cx₂ ls ns live := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx₁ cx₂ ls ns live henv hst hrows hor hfr hp hsite hpar hfi hta he₁ he₂
  rcases cx₁ with ⟨e₁, s₁, r₁, t₁, o₁, f₁⟩
  rcases cx₂ with ⟨e₂, s₂, r₂, t₂, o₂, f₂⟩
  dsimp only at henv hst hrows hor hfr hp hsite hpar hfi hta he₁ he₂ ⊢
  subst henv hst hrows hor hfr
  cases fuel with
  | zero => rfl
  | succ fuel =>
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (c₁ c₂ : RenderCx) (l : Locals) (tag arm : Nat) (body : List Node) (lv : RowStore),
        c₁.env = c₂.env → c₁.store = c₂.store → c₁.rows = c₂.rows → c₁.oracle = c₂.oracle → c₁.enterFrame = c₂.enterFrame →
        c₁.tabs.path = c₂.tabs.path → c₁.tabs.site = c₂.tabs.site → c₁.tabs.parent = c₂.tabs.parent →
        c₁.tabs.first = c₂.tabs.first → c₁.tabs.tabs = c₂.tabs.tabs → c₁.tabs.every = true → c₂.tabs.every = true →
        render.renderArm f c₁ l tag arm body lv = render.renderArm f c₂ l tag arm body lv := by
      intro f hf c₁ c₂ l tag arm body lv h1 h2 h3 h4 h5 h6 h7 h8 h9 h10 h11 h12
      rcases c₁ with ⟨ce₁, cs₁, cr₁, ct₁, co₁, cf₁⟩
      rcases c₂ with ⟨ce₂, cs₂, cr₂, ct₂, co₂, cf₂⟩
      dsimp only at h1 h2 h3 h4 h5 h6 h7 h8 h9 h10 h11 h12 ⊢
      subst h1 h2 h3 h4 h5
      cases f with
      | zero => rfl
      | succ f =>
        simp only [render.renderArm, bind, Except.bind]
        have hslotEq : render.armSlots f ⟨ce₁, cs₁, cr₁, ct₁, co₁, cf₁⟩ l ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) =
            render.armSlots f ⟨ce₁, cs₁, cr₁, ct₂, co₁, cf₁⟩ l ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) := by
          simp [render.armSlots]
        rw [hslotEq]
        cases render.armSlots f ⟨ce₁, cs₁, cr₁, ct₂, co₁, cf₁⟩ l ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
        | error _ => rfl
        | ok slots =>
          dsimp only
          cases settleOwned f co₁ ce₁ l (tag, arm) slots with
          | error _ => rfl
          | ok slots' =>
            dsimp only
            exact ih f (by omega)
              { env := Env.withOwned { ce₁ with rows := slots' ++ ce₁.rows }, store := cs₁,
                rows := ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) :: cr₁,
                tabs := ct₁.enter (.num (F64.ofNat arm)), oracle := co₁, enterFrame := {} }
              { env := Env.withOwned { ce₁ with rows := slots' ++ ce₁.rows }, store := cs₁,
                rows := ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) :: cr₁,
                tabs := ct₂.enter (.num (F64.ofNat arm)), oracle := co₁, enterFrame := {} }
              l body
              (recordInstance ce₁.prog lv ((cr₁.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) slots' cf₁)
              rfl rfl rfl rfl rfl (by simp [TabCx.enter, h6, h7]) rfl h8 rfl h10 (by simp [TabCx.enter, h11]) (by simp [TabCx.enter, h12])
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (c₁ c₂ : RenderCx) (l : Locals) (tag : Nat) (x : String)
        (ix : Option String) (key : Expr) (body : List Node) (items : List Value) (i : Nat) (seen : List Value) (lv : RowStore),
        c₁.env = c₂.env → c₁.store = c₂.store → c₁.rows = c₂.rows → c₁.oracle = c₂.oracle →
        c₁.tabs.path = c₂.tabs.path → c₁.tabs.site = c₂.tabs.site → c₁.tabs.parent = c₂.tabs.parent →
        c₁.tabs.first = c₂.tabs.first → c₁.tabs.tabs = c₂.tabs.tabs → c₁.tabs.every = true → c₂.tabs.every = true →
        render.renderRows f c₁ l tag x ix key body items i seen lv = render.renderRows f c₂ l tag x ix key body items i seen lv := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _; rfl
      | succ f ihR =>
        intro hf c₁ c₂ l tag x ix key body items i seen lv h1 h2 h3 h4 h6 h7 h8 h9 h10 h11 h12
        rcases c₁ with ⟨ce₁, cs₁, cr₁, ct₁, co₁, cf₁⟩
        rcases c₂ with ⟨ce₂, cs₂, cr₂, ct₂, co₂, cf₂⟩
        dsimp only at h1 h2 h3 h4 h6 h7 h8 h9 h10 h11 h12 ⊢
        subst h1 h2 h3 h4
        cases items with
        | nil => rfl
        | cons item rest =>
          have hslotEq : ∀ ls' id, render.armSlots f ⟨ce₁, cs₁, cr₁, ct₁, co₁, cf₁⟩ ls' id (tag, 0) =
              render.armSlots f ⟨ce₁, cs₁, cr₁, ct₂, co₁, cf₂⟩ ls' id (tag, 0) := by
            intro ls' id; simp [render.armSlots]
          simp only [render.renderRows, hslotEq, bind, Except.bind, pure, Except.pure]
          cases ix <;>
          · dsimp only
            cases eval f ce₁ false _ key with
            | error _ => rfl
            | ok kv =>
              dsimp only
              cases rowKey kv with
              | error _ => rfl
              | ok k =>
                dsimp only
                cases render.armSlots f ⟨ce₁, cs₁, cr₁, ct₂, co₁, cf₂⟩ _ ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) (tag, 0) with
                | error _ => rfl
                | ok slots =>
                  dsimp only
                  cases settleOwned f co₁ ce₁ _ (tag, 0) slots with
                  | error _ => rfl
                  | ok slots' =>
                    dsimp only
                    rw [ih f (by omega)
                      { env := Env.withOwned { ce₁ with rows := slots' ++ ce₁.rows }, store := cs₁,
                        rows := ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cr₁,
                        tabs := ct₁.enter k (seen.filter (Value.same k ·)).length, oracle := co₁, enterFrame := {} }
                      { env := Env.withOwned { ce₁ with rows := slots' ++ ce₁.rows }, store := cs₁,
                        rows := ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cr₁,
                        tabs := ct₂.enter k (seen.filter (Value.same k ·)).length, oracle := co₁, enterFrame := {} }
                      _ body
                      (recordInstance ce₁.prog lv ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) slots' { item := some item, index := some i })
                      rfl rfl rfl rfl rfl (by simp [TabCx.enter, h6, h7]) rfl h8 rfl h10 (by simp [TabCx.enter, h11]) (by simp [TabCx.enter, h12])]
                    cases render f
                      { env := Env.withOwned { ce₁ with rows := slots' ++ ce₁.rows }, store := cs₁,
                        rows := ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cr₁,
                        tabs := ct₂.enter k (seen.filter (Value.same k ·)).length, oracle := co₁, enterFrame := {} }
                      _ body (recordInstance ce₁.prog lv
                        ((cr₁.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                        slots' { item := some item, index := some i }) with
                    | error _ => rfl
                    | ok bl =>
                      rcases bl with ⟨_, live1⟩; dsimp only
                      rw [ihR (by omega) ⟨ce₁, cs₁, cr₁, ct₁, co₁, cf₁⟩ ⟨ce₁, cs₁, cr₁, ct₂, co₁, cf₂⟩ l tag x _ key body rest (i + 1) (seen ++ [k]) live1 rfl rfl rfl rfl h6 h7 h8 h9 h10 h11 h12]
    cases ns with
    | nil => rfl
    | cons n rest =>
      simp only [render, bind, Except.bind, pure, Except.pure]
      cases n with
      | element tag pos props hs children =>
        dsimp only
        cases elementText fuel e₁ ls tag pos with
        | error _ => rfl
        | ok _ =>
          dsimp only
          cases elementTestId fuel e₁ ls props with
          | error _ => rfl
          | ok _ =>
            dsimp only
            have hnavEq : elementNavigation fuel e₁ ls t₁ props = elementNavigation fuel e₁ ls t₂ props := by
              simp only [elementNavigation, bind, Except.bind, pure, Except.pure]
              split
              · rfl
              · exact congrArg Except.ok (tabCx_element_every hp hsite hpar hfi hta he₁ he₂ props _).1
            rw [hnavEq]
            cases elementNavigation fuel e₁ ls t₂ props with
            | error _ => rfl
            | ok navigation =>
              dsimp only
              by_cases hopen : navigation.rendersChildren = true
              · simp only [hopen, ite_true]
                have hkidsEq : ∀ xs,
                    render fuel ⟨e₁, s₁, r₁, t₁.children props, o₁, f₁⟩ ls xs live =
                    render fuel ⟨e₁, s₁, r₁, t₂.children props, o₁, f₁⟩ ls xs live := fun xs =>
                  ih fuel (Nat.lt_succ_self fuel)
                    ⟨e₁, s₁, r₁, t₁.children props, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.children props, o₁, f₁⟩
                    ls xs live rfl rfl rfl rfl rfl
                    (by simp [TabCx.children, TabCx.enter, hp, hsite]) rfl
                    (by simp [TabCx.children, TabCx.enter, hp, hsite]) rfl
                    (by simp [TabCx.children, hta, hfi])
                    (by simp [TabCx.children, TabCx.enter, he₁]) (by simp [TabCx.children, TabCx.enter, he₂])
                rw [hkidsEq]
                split
                · rfl
                · next v _ =>
                  rw [ih fuel (Nat.lt_succ_self fuel)
                    ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                    ls rest v.snd rfl rfl rfl rfl rfl
                    hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
              · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                simp only [hopenF, Bool.false_eq_true, ↓reduceIte]
                rw [ih fuel (Nat.lt_succ_self fuel)
                  ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                  ls rest live rfl rfl rfl rfl rfl
                  hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
      | when tag c thn els =>
        dsimp only
        cases eval fuel e₁ false ls c with
        | error _ => rfl
        | ok vc =>
          dsimp only
          cases vc with
          | bool b =>
            cases b with
            | true =>
              dsimp only
              rw [ihArm (Nat.le_refl fuel)
                ⟨e₁, s₁, r₁, t₁, o₁, {}⟩ ⟨e₁, s₁, r₁, t₂, o₁, {}⟩
                ls tag 0 thn live rfl rfl rfl rfl rfl hp hsite hpar hfi hta he₁ he₂]
              cases render.renderArm fuel ⟨e₁, s₁, r₁, t₂, o₁, {}⟩ ls tag 0 thn live with
              | error _ => rfl
              | ok al =>
                rcases al with ⟨_, live1⟩; dsimp only
                rw [ih fuel (Nat.lt_succ_self fuel)
                  ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                  ls rest live1 rfl rfl rfl rfl rfl hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
            | false =>
              dsimp only
              rw [ihArm (Nat.le_refl fuel)
                ⟨e₁, s₁, r₁, t₁, o₁, {}⟩ ⟨e₁, s₁, r₁, t₂, o₁, {}⟩
                ls tag 1 els live rfl rfl rfl rfl rfl hp hsite hpar hfi hta he₁ he₂]
              cases render.renderArm fuel ⟨e₁, s₁, r₁, t₂, o₁, {}⟩ ls tag 1 els live with
              | error _ => rfl
              | ok al =>
                rcases al with ⟨_, live1⟩; dsimp only
                rw [ih fuel (Nat.lt_succ_self fuel)
                  ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                  ls rest live1 rfl rfl rfl rfl rfl hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
          | _ => rfl
      | matchN tag s x sm nn =>
        dsimp only
        cases eval fuel e₁ false ls s with
        | error _ => rfl
        | ok vs =>
          dsimp only
          cases vs with
          | some w =>
            dsimp only
            rw [ihArm (Nat.le_refl fuel)
              ⟨e₁, s₁, r₁, t₁, o₁, { bound := some w }⟩ ⟨e₁, s₁, r₁, t₂, o₁, { bound := some w }⟩
              ((x, w) :: ls) tag 0 sm live rfl rfl rfl rfl rfl hp hsite hpar hfi hta he₁ he₂]
            cases render.renderArm fuel ⟨e₁, s₁, r₁, t₂, o₁, { bound := some w }⟩ ((x, w) :: ls) tag 0 sm live with
            | error _ => rfl
            | ok al =>
              rcases al with ⟨_, live1⟩; dsimp only
              rw [ih fuel (Nat.lt_succ_self fuel)
                ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                ls rest live1 rfl rfl rfl rfl rfl hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
          | none =>
            dsimp only
            rw [ihArm (Nat.le_refl fuel)
              ⟨e₁, s₁, r₁, t₁, o₁, {}⟩ ⟨e₁, s₁, r₁, t₂, o₁, {}⟩
              ls tag 1 nn live rfl rfl rfl rfl rfl hp hsite hpar hfi hta he₁ he₂]
            cases render.renderArm fuel ⟨e₁, s₁, r₁, t₂, o₁, {}⟩ ls tag 1 nn live with
            | error _ => rfl
            | ok al =>
              rcases al with ⟨_, live1⟩; dsimp only
              rw [ih fuel (Nat.lt_succ_self fuel)
                ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                ls rest live1 rfl rfl rfl rfl rfl hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]
          | _ => rfl
      | each tag x ix list key body =>
        dsimp only
        cases eval fuel e₁ false ls list with
        | error _ => rfl
        | ok vl =>
          dsimp only
          cases vl.asList with
          | error _ => rfl
          | ok items =>
            dsimp only
            rw [ihRows (Nat.le_refl fuel) ⟨e₁, s₁, r₁, t₁, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂, o₁, f₁⟩ ls tag x ix key body items 0 [] live rfl rfl rfl rfl hp hsite hpar hfi hta he₁ he₂]
            cases render.renderRows fuel ⟨e₁, s₁, r₁, t₂, o₁, f₁⟩ ls tag x ix key body items 0 [] live with
            | error _ => rfl
            | ok rl =>
              rcases rl with ⟨_, live1⟩; dsimp only
              rw [ih fuel (Nat.lt_succ_self fuel)
                ⟨e₁, s₁, r₁, t₁.next, o₁, f₁⟩ ⟨e₁, s₁, r₁, t₂.next, o₁, f₁⟩
                ls rest live1 rfl rfl rfl rfl rfl hp (by simp [TabCx.next, hsite]) hpar rfl hta (by simp [TabCx.next, he₁]) (by simp [TabCx.next, he₂])]

private theorem tabIndex_nil : tabIndex [] = [] := by
  unfold tabIndex; rfl

private theorem tabIndex_cons (n : VNode) (rest : List VNode) :
    tabIndex (n :: rest) =
      n.navigation :: ((if n.windowed then [] else tabIndex n.children) ++ tabIndex rest) := by
  cases n; rw [tabIndex.eq_def]

private theorem tabIndex_append (a b : List VNode) :
    tabIndex (a ++ b) = tabIndex a ++ tabIndex b := by
  induction a with
  | nil => rw [List.nil_append, tabIndex_nil, List.nil_append]
  | cons hd tl ih => rw [List.cons_append, tabIndex_cons, tabIndex_cons, ih, List.cons_append, List.append_assoc]

private theorem render_every_all_opened :
    ∀ (fuel : Nat) (cx : RenderCx) (ls : Locals) (ns : List Node) (live : RowStore)
      (vs : List VNode) (l' : RowStore),
      cx.tabs.every = true →
      render fuel cx ls ns live = .ok (vs, l') →
      ∀ ti ∈ tabIndex vs, ti.opened = true := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx ls ns live vs l' hev hren
  cases fuel with
  | zero => cases hren
  | succ fuel =>
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (c : RenderCx) (l : Locals) (tag arm : Nat) (body : List Node) (lv : RowStore)
        (v' : List VNode) (lv' : RowStore),
        c.tabs.every = true → render.renderArm f c l tag arm body lv = .ok (v', lv') →
        ∀ ti ∈ tabIndex v', ti.opened = true := by
      intro f hf c l tag arm body lv v' lv' he ha
      cases f with
      | zero => cases ha
      | succ f =>
        simp only [render.renderArm, bind, Except.bind] at ha
        cases hsl : render.armSlots f c l ((c.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
        | error _ => rw [hsl] at ha; dsimp only at ha; cases ha
        | ok slots =>
          rw [hsl] at ha; dsimp only at ha
          cases hso : settleOwned f c.oracle c.env l (tag, arm) slots with
          | error _ => rw [hso] at ha; dsimp only at ha; cases ha
          | ok _ =>
            rw [hso] at ha; dsimp only at ha
            exact ih f (by omega) _ l body _ v' lv' (by simp [TabCx.enter, he]) ha
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (c : RenderCx) (l : Locals) (tag : Nat) (x : String)
        (ix : Option String) (key : Expr) (body : List Node) (items : List Value) (i : Nat) (seen : List Value)
        (lv : RowStore) (v' : List VNode) (lv' : RowStore),
        c.tabs.every = true → render.renderRows f c l tag x ix key body items i seen lv = .ok (v', lv') →
        ∀ ti ∈ tabIndex v', ti.opened = true := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ h; cases h
      | succ f ihR =>
        intro hf c l tag x ix key body items i seen lv v' lv' he hr
        cases items with
        | nil => cases hr; rw [tabIndex_nil]; intro _ h; cases h
        | cons item rest =>
          simp only [render.renderRows, bind, Except.bind, pure, Except.pure] at hr
          cases ix <;>
          · dsimp only at hr
            cases hkv : eval f c.env false _ key with
            | error _ => rw [hkv] at hr; dsimp only at hr; cases hr
            | ok kv =>
              rw [hkv] at hr; dsimp only at hr
              cases hk : rowKey kv with
              | error _ => rw [hk] at hr; dsimp only at hr; cases hr
              | ok k =>
                rw [hk] at hr; dsimp only at hr
                cases hsl : render.armSlots f c _ ((c.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) (tag, 0) with
                | error _ => rw [hsl] at hr; dsimp only at hr; cases hr
                | ok slots =>
                  rw [hsl] at hr; dsimp only at hr
                  cases hso : settleOwned f c.oracle c.env _ (tag, 0) slots with
                  | error _ => rw [hso] at hr; dsimp only at hr; cases hr
                  | ok slots' =>
                    rw [hso] at hr; dsimp only at hr
                    cases hb : render f { c with
                        env := Env.withOwned { c.env with rows := slots' ++ c.env.rows },
                        rows := ((c.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: c.rows,
                        tabs := c.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                        _ body (recordInstance c.env.prog lv
                          ((c.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                          slots' { item := some item, index := some i }) with
                    | error _ => rw [hb] at hr; dsimp only at hr; cases hr
                    | ok bl =>
                      rcases bl with ⟨vsb, live1⟩; rw [hb] at hr; dsimp only at hr
                      have h1 := ih f (by omega) _ _ body _ vsb live1 (by simp [TabCx.enter, he]) hb
                      cases hmr : render.renderRows f c l tag x _ key body rest (i + 1) (seen ++ [k]) live1 with
                      | error _ => rw [hmr] at hr; dsimp only at hr; cases hr
                      | ok ml =>
                        rcases ml with ⟨vsm, live2⟩; rw [hmr] at hr; dsimp only at hr; cases hr
                        have h2 := ihR (by omega) c l tag x _ key body rest (i + 1) (seen ++ [k]) live1 vsm lv' he hmr
                        intro ti hti
                        rw [tabIndex_append] at hti
                        rcases List.mem_append.mp hti with ha' | hb'
                        · exact h1 ti ha'
                        · exact h2 ti hb'
    cases ns with
    | nil => cases hren; rw [tabIndex_nil]; intro _ h; cases h
    | cons n rest =>
      simp only [render, bind, Except.bind, pure, Except.pure] at hren
      cases n with
      | element tag pos props hs children =>
        dsimp only at hren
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
              have hnavOpen : navigation.opened = true := by
                simp only [elementNavigation, bind, Except.bind, pure, Except.pure] at hnav
                split at hnav
                · cases hnav
                · cases hnav; simp [TabCx.element, hev]
              have hrenKids : navigation.rendersChildren = true := hnavOpen
              simp only [hrenKids, ite_true] at hren
              split at hren
              · cases hren
              · rename_i kl hk
                split at hk
                · cases hk
                · rename_i kl' hk'
                  rcases kl' with ⟨kids, live1⟩; cases hk; dsimp only at hren
                  have h1 := ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.children props } ls _ live kids live1 (by simp [TabCx.children, TabCx.enter, hev]) hk'
                  cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                    intro ti hti
                    rw [List.cons_append, List.nil_append, tabIndex_cons] at hti
                    simp only [List.mem_cons, List.mem_append] at hti
                    rcases hti with rfl | hmid | htail
                    · exact hnavOpen
                    · split at hmid
                      · cases hmid
                      · exact h1 ti hmid
                    · exact h2 ti htail
      | when tag c thn els =>
        dsimp only at hren
        cases hc : eval fuel cx.env false ls c with
        | error _ => rw [hc] at hren; dsimp only at hren; cases hren
        | ok vc =>
          rw [hc] at hren; dsimp only at hren
          cases vc with
          | bool b =>
            cases b with
            | true =>
              dsimp only at hren
              cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 0 thn live with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                have h1 := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 0 thn live vs1 live1 hev ha
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                  intro ti hti; rw [tabIndex_append] at hti
                  rcases List.mem_append.mp hti with h | h; exact h1 ti h; exact h2 ti h
            | false =>
              dsimp only at hren
              cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 els live with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                have h1 := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 els live vs1 live1 hev ha
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                  intro ti hti; rw [tabIndex_append] at hti
                  rcases List.mem_append.mp hti with h | h; exact h1 ti h; exact h2 ti h
          | _ => cases hren
      | matchN tag s x sm nn =>
        dsimp only at hren
        cases hs : eval fuel cx.env false ls s with
        | error _ => rw [hs] at hren; dsimp only at hren; cases hren
        | ok vs =>
          rw [hs] at hren; dsimp only at hren
          cases vs with
          | some w =>
            dsimp only at hren
            cases ha : render.renderArm fuel { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              have h1 := ihArm (Nat.le_refl fuel) { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live vs1 live1 hev ha
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                intro ti hti; rw [tabIndex_append] at hti
                rcases List.mem_append.mp hti with h | h; exact h1 ti h; exact h2 ti h
          | none =>
            dsimp only at hren
            cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 nn live with
            | error _ => rw [ha] at hren; dsimp only at hren; cases hren
            | ok al =>
              rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
              have h1 := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 nn live vs1 live1 hev ha
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                intro ti hti; rw [tabIndex_append] at hti
                rcases List.mem_append.mp hti with h | h; exact h1 ti h; exact h2 ti h
          | _ => cases hren
      | each tag x ix list key body =>
        dsimp only at hren
        cases hl : eval fuel cx.env false ls list with
        | error _ => rw [hl] at hren; dsimp only at hren; cases hren
        | ok vl =>
          rw [hl] at hren; dsimp only at hren
          cases hitems : vl.asList with
          | error _ => rw [hitems] at hren; dsimp only at hren; cases hren
          | ok items =>
            rw [hitems] at hren; dsimp only at hren
            cases hr : render.renderRows fuel cx ls tag x ix key body items 0 [] live with
            | error _ => rw [hr] at hren; dsimp only at hren; cases hren
            | ok rl =>
              rcases rl with ⟨vs1, live1⟩; rw [hr] at hren; dsimp only at hren
              have h1 := ihRows (Nat.le_refl fuel) cx ls tag x ix key body items 0 [] live vs1 live1 hev hr
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                have h2 := ih fuel (Nat.lt_succ_self fuel) _ ls rest live1 more l' (by simp [TabCx.next, hev]) hm
                intro ti hti; rw [tabIndex_append] at hti
                rcases List.mem_append.mp hti with h | h; exact h1 ti h; exact h2 ti h

private theorem tabs_toOpen_of_all_opened {index : Tabs.Index}
    (hall : ∀ ti ∈ index, ti.opened = true) :
    Tabs.toOpen index = [] := by
  have hfilt : index.filter (fun n => n.panel && !n.opened) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro ti hti
    simp [hall ti hti]
  simp [Tabs.toOpen, hfilt]

private theorem renderTabs_every_eq_render {cx : RenderCx} (he : cx.tabs.every = true) :
    renderTabs fuel cx = render fuel cx [] cx.env.prog.view [] := by
  have hfuel : fuel = (fuel - 1) + 1 := by decide
  have hstep : renderTabs fuel cx = renderTabs ((fuel - 1) + 1) cx :=
    congrArg (renderTabs · cx) hfuel
  rw [hstep, renderTabs]
  simp only [bind, Except.bind, pure, Except.pure]
  cases hren : render fuel cx [] cx.env.prog.view [] with
  | error _ => rfl
  | ok vl =>
    rcases vl with ⟨view, live⟩
    have hno : Tabs.toOpen (tabIndex view) = [] :=
      tabs_toOpen_of_all_opened (render_every_all_opened fuel cx [] cx.env.prog.view [] view live he hren)
    simp [hno]

/-- **Closed Deferred Container Single-Graph Step Refinement:**
While deferred containers remain closed, if the module split is closure-complete
for all eager actions, its closed regions are disjoint from eager regions, and
all active timers are root timers, then dispatching any event targeting an
element outside the closed containers in `dispatchDeferred` refines eager
`Contract.dispatch`: both produce the exact same commit outcome and preserve
`ClosedConfigRefines` (identical root `slots`, `settled` derives/resources,
`commands`, `effects`, `timers`, and eager `RowStore` shadow). -/
theorem deferred_closed_step_refines_eager (split : DeferredSplit) (opened : List String)
    (allowed : String → Prop) (o : Oracle) (c_def c_eager : Config)
    (target event : String) (payload : Option Value)
    (href : ClosedConfigRefines (split.closedRegions opened) c_def c_eager)
    (hact : ActionsClosureComplete allowed (split.loadedActions opened) split.program.actions)
    (hpart : RegionsPartitioned opened (split.closedRegions opened) split.program.view)
    (hmarker : (split.closedRegions opened).contains (instanceMarkerTag split.program) = false)
    (hrootTimers : ∀ tm ∈ c_eager.timers, tm.owner = .none)
    (htargetOut : TargetNotInSuspended target c_def.view c_eager.view)
    (hhandlerAllowed : ∀ n a args,
      findTestId target c_eager.view = .some n →
      n.handlers.find? (·.1 == event) = .some (event, a, args) →
      allowed a ∧ ∀ id ∈ n.rows, rowIdOutside (split.closedRegions opened) id = true)
    (hevery : o.everyTab = true)
    (heagerOk : (dispatch split.program o c_eager target event payload).2 = .ok) :
    let r_def := dispatchDeferred split opened o c_def target event payload
    let r_eager := dispatch split.program o c_eager target event payload
    r_def.2 = r_eager.2 ∧ ClosedConfigRefines (split.closedRegions opened) r_def.1 r_eager.1 := by
  dsimp only
  unfold dispatchDeferred dispatch
  unfold dispatch at heagerOk
  rw [href.poisoned]
  by_cases hpois : c_eager.poisoned = true
  · simp only [hpois, ite_true] at heagerOk; cases heagerOk
  · have hpoisF : c_eager.poisoned = false := Bool.eq_false_iff.mpr hpois
    simp only [hpoisF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
    have hft := findTestId_closed_agree href.view htargetOut
    cases hfd : findTestId target c_def.view <;> cases hfe : findTestId target c_eager.view <;>
      simp only [hfd, hfe] at hft
    · rw [hfe] at heagerOk; cases heagerOk
    · rename_i nd ne
      rw [hfe] at heagerOk; dsimp only at heagerOk ⊢
      rcases hft with ⟨hhs, hls, hrows, hctl⟩
      rw [hhs, hctl]
      cases hhand : ne.handlers.find? (·.1 == event) with
      | none => rw [hhand] at heagerOk; cases heagerOk
      | some h =>
        rcases h with ⟨evName, a, args⟩
        rw [hhand] at heagerOk; dsimp only at heagerOk ⊢
        have hevEq : evName = event := by
          have := List.find?_some hhand; simpa using this
        subst hevEq
        obtain ⟨hallow, hrowsOut⟩ := hhandlerAllowed ne a args hfe hhand
        by_cases hpay : (payload.isSome && ne.control.isSome) = true
        · simp only [hpay, ite_true] at heagerOk; cases heagerOk
        · have hpayF : (payload.isSome && ne.control.isSome) = false := Bool.eq_false_iff.mpr hpay
          simp only [hpayF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
          have hrowSlots : rowSlots c_def.store nd.rows = rowSlots c_eager.store ne.rows := by
            rw [hrows]; exact rowSlots_shadow href.store hrowsOut
          rw [href.slots, href.settled, href.now, hls, hrowSlots]
          let envE : Env := {
            prog := split.program, slots := c_eager.slots,
            derives := c_eager.settled.derives, resources := c_eager.settled.resources,
            rows := rowSlots c_eager.store ne.rows, now := c_eager.now,
            idle := c_eager.settled.idle }
          cases hev : evalList fuel envE.withOwned false ne.locals args with
          | error e => rw [hev] at heagerOk; cases heagerOk
          | ok vs =>
            rw [hev] at heagerOk; dsimp only at heagerOk ⊢
            unfold runActionDeferred runAction
            unfold runAction at heagerOk
            simp only [href.poisoned, hpoisF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
            obtain ⟨hfindA, hbodyA⟩ := hact a hallow
            rw [hfindA]
            cases had : split.program.actions.find? (·.name == a) with
            | none => rw [had] at heagerOk; cases heagerOk
            | some ad =>
              rw [had] at heagerOk; dsimp only at heagerOk ⊢
              by_cases harity : (ad.params.length != (vs ++ payload.toList).length) = true
              · simp only [harity, ite_true] at heagerOk; cases heagerOk
              · have harityF : (ad.params.length != (vs ++ payload.toList).length) = false := Bool.eq_false_iff.mpr harity
                simp only [harityF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
                by_cases hargOk : (!((ad.params.zip (vs ++ payload.toList)).all fun (q, v) => argOk split.program q v)) = true
                · simp only [hargOk, ite_true] at heagerOk; cases heagerOk
                · have hargOkF : (!((ad.params.zip (vs ++ payload.toList)).all fun (q, v) => argOk split.program q v)) = false := Bool.eq_false_iff.mpr hargOk
                  simp only [hargOkF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
                  rw [href.slots, href.settled, href.now, hrowSlots]
                  have hexecEq : execWithActions (split.loadedActions opened) fuel
                      envE.withOwned
                      ((ad.params.map (·.1)).zip (vs ++ payload.toList)).reverse ad.body {} =
                      exec fuel envE.withOwned
                      ((ad.params.map (·.1)).zip (vs ++ payload.toList)).reverse ad.body {} :=
                    execWithActions_eq_exec fuel _ _ ad.body {} hact (hbodyA ad had)
                  rw [hexecEq]
                  cases hex : exec fuel envE.withOwned
                      ((ad.params.map (·.1)).zip (vs ++ payload.toList)).reverse ad.body {} with
                  | error e => rw [hex] at heagerOk; cases heagerOk
                  | ok fx =>
                    rw [hex] at heagerOk; dsimp only at heagerOk ⊢
                    rw [splitSends_eq_of_refines href fx.sends, href.queued]
                    let splitS := splitSends split.program c_eager fx.sends
                    let queued := c_eager.queued ++ splitS.2
                    by_cases hqfull : splitS.2.any (fun s => (queued.filter (·.1 == s.1)).length > queueBound) = true
                    · dsimp only [splitS, queued] at hqfull
                      simp only [hqfull, ite_true] at heagerOk; cases heagerOk
                    · have hqfullF : splitS.2.any (fun s => (queued.filter (·.1 == s.1)).length > queueBound) = false := Bool.eq_false_iff.mpr hqfull
                      dsimp only [splitS, queued] at hqfullF
                      simp only [hqfullF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
                      cases hans : ((splitSends split.program c_eager fx.sends).1.mapM fun (m, src, vs') => do
                          let v ← o.ask src vs'
                          let ty := ((split.program.mutations.find? (fun md : MutationDecl => md.name == m)).map MutationDecl.ty).getD Ty.unknown
                          if !conforms split.program v ty then throw (Err.refused s!"mutation `{m}` answered with the wrong shape")
                          pure (m, v)) with
                      | error e => rw [hans] at heagerOk; cases heagerOk
                      | ok answered =>
                        rw [hans] at heagerOk; dsimp only at heagerOk ⊢
                        rw [hrows]
                        cases hsent : ((fx.sends.filter fun s => isOwnedMutation split.program s.1).mapM (sendOwned split.program o ne.rows)) with
                        | error e => rw [hsent] at heagerOk; cases heagerOk
                        | ok sent =>
                          rw [hsent] at heagerOk; dsimp only at heagerOk ⊢
                          by_cases hconf : (!((fx.writes ++ fx.rowWrites).all fun (x, v) => conforms split.program v (slotTy split.program x))) = true
                          · simp only [hconf, ite_true] at heagerOk; cases heagerOk
                          · have hconfF : (!((fx.writes ++ fx.rowWrites).all fun (x, v) => conforms split.program v (slotTy split.program x))) = false := Bool.eq_false_iff.mpr hconf
                            simp only [hconfF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
                            let writes := answered.map (fun (m, v) => (m, Value.some v)) ++ fx.writes
                            let slots := writes.foldl (fun s (x, v) => setSlot s x v) c_eager.slots
                            by_cases hrout : (!routerValid split.program slots) = true
                            · dsimp only [writes, slots] at hrout
                              simp only [hrout, ite_true] at heagerOk; cases heagerOk
                            · have hroutF : (!routerValid split.program slots) = false := Bool.eq_false_iff.mpr hrout
                              dsimp only [writes, slots] at hroutF
                              simp only [hroutF, Bool.false_eq_true, ↓reduceIte] at heagerOk ⊢
                              let rowWrites := sent.map (fun s => (s.1, Value.some s.2.2)) ++ fx.rowWrites
                              let store_d := refreshOwned split.program (applyRowWrites split.program c_def.store ne.rows rowWrites) ne.rows fx.refreshes
                              let store_e := refreshOwned split.program (applyRowWrites split.program c_eager.store ne.rows rowWrites) ne.rows fx.refreshes
                              have hstoreSh' : StoreShadow (split.closedRegions opened) store_d store_e :=
                                storeShadow_refreshOwned (storeShadow_applyRowWrites href.store)
                              unfold update
                              unfold update at heagerOk
                              simp only [bind, Except.bind] at heagerOk ⊢
                              cases hset : settle split.program o slots c_eager.now c_eager.settled fx.refreshes with
                              | error e => rw [hset] at heagerOk; cases heagerOk
                              | ok st =>
                                rw [hset] at heagerOk; dsimp only at heagerOk ⊢
                                let env' : Env := { prog := split.program, slots, derives := st.derives, resources := st.resources, now := c_eager.now, idle := st.idle }
                                have hrtEq : renderTabs fuel { env := env', store := store_e, tabs := renderTabContext o c_eager.view, oracle := o } =
                                    render fuel { env := env', store := store_e, tabs := { every := true }, oracle := o } [] split.program.view [] := by
                                  rw [renderTabs_every_eq_render (by simp [renderTabContext, hevery])]
                                  exact render_every_opened_irrel fuel _ _ [] split.program.view []
                                    rfl rfl rfl rfl rfl rfl rfl rfl rfl rfl (by simp [renderTabContext, hevery]) rfl
                                rw [hrtEq] at heagerOk ⊢
                                cases hre : render fuel { env := env', store := store_e, tabs := { every := true }, oracle := o } [] split.program.view [] with
                                | error e =>
                                  rw [hre] at heagerOk; dsimp only [Except.toOption, Option.map, Option.getD] at heagerOk
                                  cases hgs : gateStep split.program slots st c_eager.now c_eager.timers [] [] with
                                  | error _ => rw [hgs] at heagerOk; cases heagerOk
                                  | ok _ => rw [hgs] at heagerOk; cases heagerOk
                                | ok vl =>
                                  rcases vl with ⟨view_e, live_e⟩
                                  rw [hre] at heagerOk; dsimp only [Except.toOption, Option.map, Option.getD] at heagerOk ⊢
                                  obtain ⟨view_d, live_d, hrd, hrelv, hshl⟩ :=
                                    renderDeferred_closed_refines_render opened (split.closedRegions opened) fuel
                                      { env := env', store := store_d, tabs := { every := true }, oracle := o }
                                      { env := env', store := store_e, tabs := { every := true }, oracle := o }
                                      [] split.program.view [] [] live_e view_e
                                      rfl rfl rfl rfl rfl (fun _ h => nomatch h) hmarker hstoreSh' rfl hpart hre
                                  rw [hrd, href.timers]
                                  dsimp only
                                  rw [gateStep_root_timers_indep hrootTimers live_d live_e view_d view_e]
                                  cases hgs : gateStep split.program slots st c_eager.now c_eager.timers live_e view_e with
                                  | error e => rw [hgs] at heagerOk; cases heagerOk
                                  | ok timers' =>
                                    dsimp only
                                    refine ⟨rfl, ?_⟩
                                    exact {
                                      slots := rfl
                                      settled := rfl
                                      now := rfl
                                      timers := rfl
                                      poisoned := rfl
                                      commands := by simp [Config.armNexts, Config.unstall, href.commands]
                                      effects := by simp [Config.armNexts, Config.unstall, href.effects]
                                      armed := by simp [Config.armNexts, Config.unstall, href.armed]
                                      queued := by simp [Config.armNexts, Config.unstall]
                                      stalled := by simp [Config.armNexts, Config.unstall, Config.moved, href.stalled]
                                      nexts := by
                                        unfold Config.armNexts Config.unstall Config.moved
                                        dsimp only
                                        rw [href.stalled, href.armed, href.nexts]
                                      persistedRest := by simp [Config.armNexts, Config.unstall, href.persistedRest]
                                      store := hshl
                                      view := hrelv
                                    }

/-! ## Theorem 2: Opening a deferred view yields the identical rendered tree -/

mutual
/-- Every deferred container in `ns` has been opened (`isSuspendedDefer = false`). -/
def AllDeferredOpened (opened : List String) : List Node → Prop
  | [] => True
  | n :: rest => NodeDeferredOpened opened n ∧ AllDeferredOpened opened rest

def NodeDeferredOpened (opened : List String) : Node → Prop
  | .element _ _ props _ children =>
    isSuspendedDefer opened props = false ∧ AllDeferredOpened opened children
  | .when _ _ thn els => AllDeferredOpened opened thn ∧ AllDeferredOpened opened els
  | .matchN _ _ _ sm nn => AllDeferredOpened opened sm ∧ AllDeferredOpened opened nn
  | .each _ _ _ _ _ body => AllDeferredOpened opened body
end

/-- **Deferred View Open Refinement:**
Once a deferred view container (and any nested deferred containers) is opened,
`renderDeferred opened` evaluates to the exact same `VNode` tree and `RowStore`
as eager `render`. -/
private theorem allDeferredOpened_if_window (opened : List String)
    (b : Bool) (children : List Node) (f : Node → Node)
    (hf : ∀ c, NodeDeferredOpened opened c → NodeDeferredOpened opened (f c))
    (hp : AllDeferredOpened opened children) :
    AllDeferredOpened opened (if b = true then children.map f else children) := by
  cases b with
  | false => exact hp
  | true =>
    induction children with
    | nil => trivial
    | cons c cs ih =>
      obtain ⟨hc, hcs⟩ := hp
      exact ⟨hf c hc, ih hcs⟩

theorem deferred_open_refines_eager (opened : List String) :
    ∀ (fuel : Nat) (cx : RenderCx) (ls : Locals) (ns : List Node) (live : RowStore),
      AllDeferredOpened opened ns →
      renderDeferred opened fuel cx ls ns live = render fuel cx ls ns live := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx ls ns live hall
  cases fuel with
  | zero => rfl
  | succ fuel =>
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag arm : Nat) (body : List Node) (live' : RowStore),
        AllDeferredOpened opened body →
        renderDeferred.renderArmDef opened f cx' ls' tag arm body live' =
          render.renderArm f cx' ls' tag arm body live' := by
      intro f hf cx' ls' tag arm body live' hb
      cases f with
      | zero => rfl
      | succ f =>
        simp only [renderDeferred.renderArmDef, render.renderArm, bind, Except.bind]
        cases render.armSlots f cx' ls' ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
        | error _ => rfl
        | ok slots =>
          dsimp only
          cases settleOwned f cx'.oracle cx'.env ls' (tag, arm) slots with
          | error _ => rfl
          | ok _ => dsimp only; exact ih f (by omega) _ ls' body _ hb
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag : Nat) (x : String) (ix : Option String) (key : Expr) (body : List Node)
        (items : List Value) (i : Nat) (seen : List Value) (live' : RowStore),
        AllDeferredOpened opened body →
        renderDeferred.renderRowsDef opened f cx' ls' tag x ix key body items i seen live' =
          render.renderRows f cx' ls' tag x ix key body items i seen live' := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _; rfl
      | succ f ihR =>
        intro hf cx' ls' tag x ix key body items i seen live' hb
        cases items with
        | nil => rfl
        | cons item rest =>
          simp only [renderDeferred.renderRowsDef, render.renderRows, bind, Except.bind, pure, Except.pure]
          cases ix <;>
          · dsimp only
            cases eval f cx'.env false _ key with
            | error _ => rfl
            | ok kv =>
              dsimp only
              cases rowKey kv with
              | error _ => rfl
              | ok k =>
                dsimp only
                cases render.armSlots f cx' _ ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) (tag, 0) with
                | error _ => rfl
                | ok slots =>
                  dsimp only
                  cases settleOwned f cx'.oracle cx'.env _ (tag, 0) slots with
                  | error _ => rfl
                  | ok slots' =>
                    dsimp only
                    rw [ih f (by omega)
                      { cx' with
                        env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                        rows := ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cx'.rows,
                        tabs := cx'.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                      _ body
                      (recordInstance cx'.env.prog live' ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) slots' { item := some item, index := some i })
                      hb]
                    cases render f { cx' with
                        env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                        rows := ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cx'.rows,
                        tabs := cx'.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                        _ body (recordInstance cx'.env.prog live'
                          ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                          slots' { item := some item, index := some i }) with
                    | error _ => rfl
                    | ok bl =>
                      rcases bl with ⟨_, live1⟩; dsimp only
                      rw [ihR (by omega) cx' ls' tag x _ key body rest (i + 1) (seen ++ [k]) live1 hb]
    cases ns with
    | nil => rfl
    | cons n rest =>
      obtain ⟨hn, hrest⟩ := hall
      simp only [renderDeferred, render, bind, Except.bind, pure, Except.pure]
      cases n with
      | element tag pos props hs children =>
        dsimp only
        obtain ⟨hnsusp, hkids⟩ := hn
        simp only [hnsusp, Bool.not_false, Bool.and_true]
        cases elementText fuel cx.env ls tag pos with
        | error _ => rfl
        | ok _ =>
          dsimp only
          cases elementTestId fuel cx.env ls props with
          | error _ => rfl
          | ok _ =>
            dsimp only
            cases elementNavigation fuel cx.env ls cx.tabs props with
            | error _ => rfl
            | ok navigation =>
              dsimp only
              by_cases hopen : navigation.rendersChildren = true
              · simp only [hopen, ite_true]
                generalize hkidsIn : (if (tag == "list" && match Option.map tabLiteral (lookupField "virtualized" props) with
                    | some (Expr.bool true) => true | _ => false) = true then
                    List.map (fun child => match child with | Node.each tag x index list key body => Node.element "#window" [] [] [] [child] | x => child) children
                    else children) = kidsIn
                have hwin_all : AllDeferredOpened opened kidsIn := by
                  rw [← hkidsIn]
                  refine allDeferredOpened_if_window opened _ children _ (fun c hc => ?_) hkids
                  cases c with
                  | each _ _ _ _ _ _ =>
                    exact ⟨by simp [isSuspendedDefer, deferModeOf, lookupField], ⟨hc, trivial⟩⟩
                  | element _ _ _ _ _ | when _ _ _ _ | matchN _ _ _ _ _ => exact hc
                rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.children props } ls kidsIn live hwin_all]
                cases render fuel { cx with tabs := cx.tabs.children props } ls kidsIn live with
                | error _ => rfl
                | ok kl =>
                  rcases kl with ⟨_, live1⟩; dsimp only
                  rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]
              · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                simp only [hopenF, Bool.false_eq_true, ↓reduceIte]
                rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live hrest]
      | when tag c thn els =>
        dsimp only
        obtain ⟨hthn, hels⟩ := hn
        cases eval fuel cx.env false ls c with
        | error _ => rfl
        | ok vc =>
          dsimp only
          cases vc with
          | bool b =>
            cases b with
            | true =>
              dsimp only
              rw [ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 0 thn live hthn]
              cases render.renderArm fuel { cx with enterFrame := {} } ls tag 0 thn live with
              | error _ => rfl
              | ok al => rcases al with ⟨_, live1⟩; dsimp only; rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]
            | false =>
              dsimp only
              rw [ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 els live hels]
              cases render.renderArm fuel { cx with enterFrame := {} } ls tag 1 els live with
              | error _ => rfl
              | ok al => rcases al with ⟨_, live1⟩; dsimp only; rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]
          | _ => rfl
      | matchN tag s x sm nn =>
        dsimp only
        obtain ⟨hsm, hnn⟩ := hn
        cases eval fuel cx.env false ls s with
        | error _ => rfl
        | ok vs =>
          dsimp only
          cases vs with
          | some w =>
            dsimp only
            rw [ihArm (Nat.le_refl fuel) { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live hsm]
            cases render.renderArm fuel { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live with
            | error _ => rfl
            | ok al => rcases al with ⟨_, live1⟩; dsimp only; rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]
          | none =>
            dsimp only
            rw [ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 nn live hnn]
            cases render.renderArm fuel { cx with enterFrame := {} } ls tag 1 nn live with
            | error _ => rfl
            | ok al => rcases al with ⟨_, live1⟩; dsimp only; rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]
          | _ => rfl
      | each tag x ix list key body =>
        dsimp only
        cases eval fuel cx.env false ls list with
        | error _ => rfl
        | ok vl =>
          dsimp only
          cases vl.asList with
          | error _ => rfl
          | ok items =>
            dsimp only
            rw [ihRows (Nat.le_refl fuel) cx ls tag x ix key body items 0 [] live hn]
            cases render.renderRows fuel cx ls tag x ix key body items 0 [] live with
            | error _ => rfl
            | ok rl => rcases rl with ⟨_, live1⟩; dsimp only; rw [ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 hrest]

/-! ## Theorem 3: Budgeted post-boot `defer="shown"` sliced adoption refinement -/

/-- State of a budgeted post-boot `defer="shown"` adoption pass: processes
`pending` top-level body nodes across bounded slices (adopting cached static
subtrees in O(1) and dynamic units via `renderWithStaticOmission`). -/
structure SliceState where
  remFuel : Nat
  cx : RenderCx
  ls : Locals
  pending : List Node
  adopted : List VNode
  live : RowStore

/-- Adopt one top-level unit of a `defer="shown"` body (either an O(1) static
subtree from `served` or one dynamic unit). -/
def adoptSingleNode (served : StaticCache) (fuel : Nat) (cx : RenderCx) (ls : Locals)
    (n : Node) (live : RowStore) : Result (List VNode × RowStore) :=
  match served n with
  | .some r => pure ([adoptRendered cx.rows r], live)
  | .none =>
    match n with
    | .element tag pos props hs children => do
      let text ← elementText fuel cx.env ls tag pos
      let testId ← elementTestId fuel cx.env ls props
      let navigation ← elementNavigation fuel cx.env ls cx.tabs props
      let windowed := tag == "list" && ((lookupField "virtualized" props).map tabLiteral matches .some (.bool true))
      let children := if windowed then children.map (fun child => match child with
        | .each .. => .element "#window" [] [] [] [child]
        | _ => child) else children
      let (kids, live) ← (if navigation.rendersChildren then
        renderWithStaticOmission served fuel { cx with tabs := cx.tabs.children props } ls children live
        else pure ([], live))
      pure ([{ tag, testId, text, handlers := hs, locals := ls, rows := cx.rows,
               control := elementControl tag props, windowed := tag == "#window",
               navigation, children := kids : VNode }], live)
    | .when tag c thn els => do
      match ← eval fuel cx.env false ls c with
      | .bool true => renderWithStaticOmission.renderArmOpt served fuel { cx with enterFrame := {} } ls tag 0 thn live
      | .bool false => renderWithStaticOmission.renderArmOpt served fuel { cx with enterFrame := {} } ls tag 1 els live
      | _ => .error (.type "`when` on a value that is not a bool")
    | .matchN tag s x sm nn => do
      match ← eval fuel cx.env false ls s with
      | .some v =>
        renderWithStaticOmission.renderArmOpt served fuel { cx with enterFrame := { bound := some v } } ((x, v) :: ls) tag 0 sm live
      | .none => renderWithStaticOmission.renderArmOpt served fuel { cx with enterFrame := {} } ls tag 1 nn live
      | _ => .error (.type "`match` on a value that is not an option")
    | .each tag x ix list key body => do
      let items ← (← eval fuel cx.env false ls list).asList
      renderWithStaticOmission.renderRowsOpt served fuel cx ls tag x ix key body items 0 [] live

/-- Advance a `SliceState` by a single adoption unit. -/
def adoptUnit (served : StaticCache) (st : SliceState) : Result SliceState :=
  match st.remFuel, st.pending with
  | 0, _ => .error outOfFuel
  | _ + 1, [] => .ok st
  | fuel + 1, n :: rest => do
    let (here, live') ← adoptSingleNode served fuel st.cx st.ls n st.live
    .ok { remFuel := fuel, cx := { st.cx with tabs := st.cx.tabs.next }, ls := st.ls,
          pending := rest, adopted := st.adopted ++ here, live := live' }

/-- Run one budgeted slice: adopts at most `budget` units and yields. -/
def adoptSlice (served : StaticCache) : Nat → SliceState → Result SliceState
  | 0, st => .ok st
  | budget + 1, st =>
    match st.pending with
    | [] => .ok st
    | _ :: _ => do
      let st' ← adoptUnit served st
      adoptSlice served budget st'

/-- Drain a `defer="shown"` body across repeated budgeted slices. -/
def adoptAllSlices (served : StaticCache) (budget : Nat) : Nat → SliceState → Result SliceState
  | 0, st => .ok st
  | maxSlices + 1, st =>
    match st.pending with
    | [] => .ok st
    | _ :: _ => do
      let st' ← adoptSlice served budget st
      adoptAllSlices served budget maxSlices st'

private theorem renderWithStaticOmission_unfold (served : StaticCache) (fuel : Nat)
    (cx : RenderCx) (ls : Locals) (n : Node) (rest : List Node) (live : RowStore) :
    renderWithStaticOmission served (fuel + 1) cx ls (n :: rest) live = (do
      let (here, live1) ← adoptSingleNode served fuel cx ls n live
      let (more, live2) ← renderWithStaticOmission served fuel { cx with tabs := cx.tabs.next } ls rest live1
      pure (here ++ more, live2)) := by
  rfl

/-- Invariant linking an in-progress `SliceState` to full `renderWithStaticOmission`:
adopting one unit preserves `st.adopted ++ remaining = total`. -/
private theorem adoptUnit_preserves_total (served : StaticCache) {st : SliceState}
    {vs_total : List VNode} {live_total : RowStore}
    (hne : st.pending ≠ [])
    (hrem : renderWithStaticOmission served st.remFuel st.cx st.ls st.pending st.live = .ok (vs_total, live_total)) :
    ∃ st' vs_rest,
      adoptUnit served st = .ok st' ∧
      st'.pending.length + 1 = st.pending.length ∧
      renderWithStaticOmission served st'.remFuel st'.cx st'.ls st'.pending st'.live = .ok (vs_rest, live_total) ∧
      st'.adopted ++ vs_rest = st.adopted ++ vs_total := by
  rcases st with ⟨remFuel, cx, ls, pending, adopted, live⟩
  cases pending with
  | nil => exact absurd rfl hne
  | cons n rest =>
    cases remFuel with
    | zero => cases hrem
    | succ fuel =>
      rw [renderWithStaticOmission_unfold] at hrem; dsimp only at hrem
      simp only [adoptUnit, bind, Except.bind] at hrem ⊢
      cases hs : adoptSingleNode served fuel cx ls n live with
      | error _ => rw [hs] at hrem; dsimp only at hrem; cases hrem
      | ok hl =>
        rcases hl with ⟨here, live1⟩; rw [hs] at hrem; dsimp only at hrem
        cases hm : renderWithStaticOmission served fuel { cx with tabs := cx.tabs.next } ls rest live1 with
        | error _ => rw [hm] at hrem; dsimp only at hrem; cases hrem
        | ok ml =>
          rcases ml with ⟨more, live2⟩; rw [hm] at hrem; dsimp only at hrem; cases hrem
          exact ⟨_, more, rfl, rfl, hm, by simp [List.append_assoc]⟩

private theorem adoptUnit_len_le (served : StaticCache) {st st' : SliceState}
    (hu : adoptUnit served st = .ok st') :
    st'.pending.length ≤ st.pending.length := by
  rcases st with ⟨remFuel, cx, ls, pending, adopted, live⟩
  cases remFuel with
  | zero => cases hu
  | succ fuel =>
    cases pending with
    | nil => cases hu; exact Nat.le_refl 0
    | cons n rest =>
      simp only [adoptUnit, bind, Except.bind] at hu
      cases hs : adoptSingleNode served fuel cx ls n live with
      | error _ => rw [hs] at hu; cases hu
      | ok hl =>
        rcases hl with ⟨_, _⟩; rw [hs] at hu; cases hu
        exact Nat.le_succ _

private theorem adoptSlice_len_le (served : StaticCache) :
    ∀ (budget : Nat) (st st' : SliceState),
      adoptSlice served budget st = .ok st' →
      st'.pending.length ≤ st.pending.length := by
  intro budget
  induction budget with
  | zero => intro _ _ h; cases h; exact Nat.le_refl _
  | succ b ih =>
    intro st st' h
    cases hp : st.pending with
    | nil => simp [adoptSlice, hp] at h; cases h; rw [hp]; exact Nat.le_refl _
    | cons n rest =>
      simp only [adoptSlice, hp, bind, Except.bind] at h
      cases hu : adoptUnit served st with
      | error _ => rw [hu] at h; cases h
      | ok st1 =>
        rw [hu] at h
        have h1 := adoptUnit_len_le served hu
        rw [hp] at h1
        have h2 := ih st1 st' h
        omega

/-- One slice with positive `budget` strictly reduces `pending.length` while
preserving the total rendered result. -/
theorem adoptSlice_progress_and_invariant (served : StaticCache) :
    ∀ (budget : Nat) (st : SliceState) (vs_total : List VNode) (live_total : RowStore),
      renderWithStaticOmission served st.remFuel st.cx st.ls st.pending st.live = .ok (vs_total, live_total) →
      ∃ st' vs_rest,
        adoptSlice served budget st = .ok st' ∧
        (budget > 0 → st.pending ≠ [] → st'.pending.length < st.pending.length) ∧
        renderWithStaticOmission served st'.remFuel st'.cx st'.ls st'.pending st'.live = .ok (vs_rest, live_total) ∧
        st'.adopted ++ vs_rest = st.adopted ++ vs_total := by
  intro budget
  induction budget with
  | zero =>
    intro st vs_total live_total hrem
    exact ⟨st, vs_total, rfl, fun h _ => absurd h (by omega), hrem, rfl⟩
  | succ budget ih =>
    intro st vs_total live_total hrem
    cases hp : st.pending with
    | nil =>
      refine ⟨st, vs_total, ?_, fun _ hne => absurd rfl hne, hrem, rfl⟩
      simp [adoptSlice, hp]
    | cons n rest =>
      have hne : st.pending ≠ [] := by rw [hp]; simp
      obtain ⟨st1, vs1, hu, hlen1, hrem1, hacc1⟩ := adoptUnit_preserves_total served hne hrem
      obtain ⟨st2, vs2, hsl, _, hrem2, hacc2⟩ := ih st1 vs1 live_total hrem1
      have hle2 : st2.pending.length ≤ st1.pending.length := adoptSlice_len_le served budget st1 st2 hsl
      rw [hp] at hlen1
      refine ⟨st2, vs2, ?_, fun _ _ => by omega, hrem2, by rw [hacc2, hacc1]⟩
      simp only [adoptSlice, hp, bind, Except.bind, hu, hsl]

/-- Draining `adoptAllSlices` over at least `st.pending.length` slices with any
positive `budget > 0` terminates with `pending = []` and produces the exact
result of `renderWithStaticOmission`. -/
theorem adoptAllSlices_eq_omission (served : StaticCache) (budget : Nat) (hb : budget > 0) :
    ∀ (maxSlices : Nat) (st : SliceState) (vs_total : List VNode) (live_total : RowStore),
      st.pending.length ≤ maxSlices →
      renderWithStaticOmission served st.remFuel st.cx st.ls st.pending st.live = .ok (vs_total, live_total) →
      ∃ st',
        adoptAllSlices served budget maxSlices st = .ok st' ∧
        st'.pending = [] ∧
        st'.adopted = st.adopted ++ vs_total ∧
        st'.live = live_total := by
  intro maxSlices
  induction maxSlices with
  | zero =>
    intro st vs_total live_total hle hrem
    have hnil : st.pending = [] := List.eq_nil_of_length_eq_zero (Nat.eq_zero_of_le_zero hle)
    rcases st with ⟨remFuel, cx, ls, pending, adopted, live⟩
    simp only at hnil hrem ⊢
    subst hnil
    cases remFuel with
    | zero => cases hrem
    | succ _ =>
      cases hrem
      exact ⟨_, rfl, rfl, by simp, rfl⟩
  | succ maxSlices ih =>
    intro st vs_total live_total hle hrem
    cases hp : st.pending with
    | nil =>
      rcases st with ⟨remFuel, cx, ls, pending, adopted, live⟩
      simp only at hp hrem ⊢
      subst hp
      cases remFuel with
      | zero => cases hrem
      | succ _ =>
        cases hrem
        exact ⟨_, rfl, rfl, by simp, rfl⟩
    | cons n rest =>
      have hne : st.pending ≠ [] := by rw [hp]; simp
      obtain ⟨st1, vs1, hsl, hprog, hrem1, hacc1⟩ := adoptSlice_progress_and_invariant served budget st vs_total live_total hrem
      have hlt : st1.pending.length < st.pending.length := hprog hb hne
      obtain ⟨st2, hall2, hnil2, hacc2, hlive2⟩ := ih st1 vs1 live_total (by omega) hrem1
      refine ⟨st2, ?_, hnil2, by rw [hacc2, hacc1], hlive2⟩
      simp only [adoptAllSlices, hp, bind, Except.bind, hsl, hall2]

/-- **Budgeted Post-Boot `defer="shown"` Sliced Adoption Refinement:**
For any positive slice budget `budget > 0`, any `maxSlices ≥ body.length`, and
any valid served static-subtree cache `served`, budgeted post-boot sliced
adoption of a `defer="shown"` body terminates with an empty pending queue and
produces the exact same observable rendered tree (`renderProjection`) and live
`RowStore` as eager single-shot `render`. -/
theorem deferred_shown_sliced_refines_eager (served : StaticCache)
    (fuel budget maxSlices : Nat) (hb : budget > 0)
    (cx : RenderCx) (ls : Locals) (body : List Node) (live : RowStore)
    (vs_eager : List VNode) (live_eager : RowStore)
    (hfns : PureProgramFns cx.env.prog)
    (hvalid : StaticCacheValid cx.env.prog served)
    (hslices : body.length ≤ maxSlices)
    (hren : render fuel cx ls body live = .ok (vs_eager, live_eager)) :
    ∃ st',
      adoptAllSlices served budget maxSlices
        { remFuel := fuel, cx, ls, pending := body, adopted := [], live } = .ok st' ∧
      st'.pending = [] ∧
      renderProjection st'.adopted = renderProjection vs_eager ∧
      st'.live = live_eager := by
  obtain ⟨vs_opt, hopt, hproj⟩ :=
    static_subtree_omission_refines_eager served fuel cx ls body live vs_eager live_eager hfns hvalid hren
  obtain ⟨st', hall, hnil, hadopt, hlive⟩ :=
    adoptAllSlices_eq_omission served budget hb maxSlices
      { remFuel := fuel, cx, ls, pending := body, adopted := [], live } vs_opt live_eager hslices hopt
  exact ⟨st', hall, hnil, by simpa [hadopt] using hproj, hlive⟩

end Contract.DeferredView
