/-
Formal refinement proof for overlap-guarded lazy adoption (`host/web-js/mount.js`,
`runner/src/instance/deps.rs`).

Proves that any interleaving of:
  1. background slice adoptions (`sliceAdopt`),
  2. on-demand targeted adoptions (`targetAdopt`), and
  3. state-mutating commits that synchronously flush overlapping waiting units
     before writing state (`commitStep`)

preserves the validity of every remaining waiting unit (`PendingValid`) and
refines atomic eager adoption (`EagerTrace`) with identical observable output
(`Contract.Observe.lines`).

The core frame theorem (`render_frame_disjoint`) is proved directly by induction
over the executable semantics `Contract.eval` (`Contract.Eval`, proved in
`Contract.LazyAdoptFrame`) and `Contract.render` (`Contract.Render`) without
axioms or `sorry`.
-/
import Contract.LazyAdoptFrame

namespace Contract.LazyAdopt

open Contract

/-! ## Render frame invariance over `Contract.Render` -/

private theorem elementText_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals}
    {tag : String} {pos : List Expr} {r : ReadSet}
    (hsub : ReadSet.Sub (exprListReads env₁.prog pos) r) (hag : EnvAgree r env₁ env₂) :
    elementText fuel env₁ ls tag pos = elementText fuel env₂ ls tag pos := by
  cases pos with
  | nil => rfl
  | cons e rest =>
    simp only [elementText]
    split
    · have he := eval_frame_agree (fuel := fuel) (ls := ls)
        (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub) hag
      rw [he]
    · rfl

private theorem elementTestId_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals}
    {props : List (String × Expr)} {r : ReadSet}
    (hsub : ReadSet.Sub (exprFieldsReads env₁.prog props) r) (hag : EnvAgree r env₁ env₂) :
    elementTestId fuel env₁ ls props = elementTestId fuel env₂ ls props := by
  simp only [elementTestId]
  cases hlk : lookupField "testId" props with
  | none => rfl
  | some e =>
    have hsubE : ReadSet.Sub (exprReads env₁.prog e) r :=
      ReadSet.Sub.trans (lookupField_mem_reads (inFn := false) hlk) hsub
    simp only [eval_frame_agree (fuel := fuel) (ls := ls) hsubE hag]

private theorem tabProps_sub {p : Program} {props : List (String × Expr)} :
    ∀ {k e}, (k, e) ∈ tabProps props → ReadSet.Sub (exprReads p e) (exprFieldsReads p props) := by
  intro k e hmem
  induction props with
  | nil => simp [tabProps] at hmem
  | cons kv rest ih =>
    rcases kv with ⟨k', e'⟩
    simp only [tabProps, List.filter_cons] at hmem
    split at hmem
    · simp only [List.mem_cons] at hmem
      rcases hmem with hEq | hrest
      · cases hEq; exact ReadSet.Sub.union_left _ _
      · exact ReadSet.Sub.trans (ih hrest) (ReadSet.Sub.union_right _ _)
    · exact ReadSet.Sub.trans (ih hmem) (ReadSet.Sub.union_right _ _)

private theorem mapM_eval_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals} {r : ReadSet}
    (hag : EnvAgree r env₁ env₂) (xs : List (String × Expr))
    (hxs : ∀ kv ∈ xs, ReadSet.Sub (exprReads env₁.prog kv.2) r) :
    (xs.mapM fun (name, e) => do pure (name, ← unsetRefused (eval fuel env₁ false ls e))) =
    (xs.mapM fun (name, e) => do pure (name, ← unsetRefused (eval fuel env₂ false ls e))) := by
  induction xs with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨name, e⟩
    have he := eval_frame_agree (fuel := fuel) (ls := ls) (hxs (name, e) (by simp)) hag
    have hr := ih (fun y hy => hxs y (by simp [hy]))
    simp only [List.mapM_cons]
    rw [he, hr]

private theorem elementNavigation_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals}
    {tabs : TabCx} {props : List (String × Expr)} {r : ReadSet}
    (hsub : ReadSet.Sub (exprFieldsReads env₁.prog props) r) (hag : EnvAgree r env₁ env₂) :
    elementNavigation fuel env₁ ls tabs props = elementNavigation fuel env₂ ls tabs props := by
  simp only [elementNavigation]
  rw [mapM_eval_frame_agree hag (tabProps props) (fun ⟨k, e⟩ hm =>
    ReadSet.Sub.trans (tabProps_sub hm) hsub)]

private theorem bind_congr_result {α β : Type} {x y : Result α} {f g : α → Result β}
    (hxy : x = y) (hfg : ∀ a, f a = g a) :
    (x >>= f) = (y >>= g) := by
  rw [hxy]
  cases y with
  | error _ => rfl
  | ok a => exact hfg a

private theorem forIn_congr_result {α β : Type} (xs : List α) (init : β)
    (f g : α → β → Result (ForInStep β))
    (h : ∀ x ∈ xs, ∀ b, f x b = g x b) :
    forIn (m := Result) xs init f = forIn (m := Result) xs init g := by
  induction xs generalizing init with
  | nil => rfl
  | cons x rest ih =>
    simp only [List.forIn_cons]
    rw [h x (by simp) init]
    cases g x init with
    | error _ => rfl
    | ok step =>
      cases step with
      | done b => rfl
      | yield b => exact ih b (fun y hy => h y (by simp [hy]))

private theorem placeholderValue_frame_agree {env₁ env₂ : Env} {res : ResourceDecl} {r : ReadSet}
    (hph : match placeholderRow? env₁.prog res with
      | Option.some ph => ReadSet.Sub (ReadSet.ofName ph) r
      | Option.none => True)
    (hag : EnvAgree r env₁ env₂) :
    placeholderValue env₁.prog res env₁.resources = placeholderValue env₂.prog res env₂.resources := by
  have hprog : env₁.prog = env₂.prog := hag.1
  unfold placeholderValue
  rw [← hprog]
  cases hrow : placeholderRow? env₁.prog res with
  | none => rfl
  | some ph =>
    rw [hrow] at hph
    have hphAg := EnvAgree.mono hph hag
    have hresEq := (hphAg.2.2.2.2 ph (by simp [ReadSet.ofName])).2.2.1
    simp only [Option.bind_some, hresEq]

private theorem settleOwned_frame_agree {fuel : Nat} {o : Oracle} {env₁ env₂ : Env}
    {ls : Locals} {owner : Nat × Nat} {slots : List (String × Value)} {r : ReadSet}
    (hsub : ReadSet.Sub (ownerReads env₁.prog owner) r) (hag : EnvAgree r env₁ env₂) :
    settleOwned fuel o env₁ ls owner slots = settleOwned fuel o env₂ ls owner slots := by
  have hprog : env₁.prog = env₂.prog := hag.1
  have hresSub : ∀ res ∈ env₁.prog.resources.filter (·.owner == Option.some owner),
      (∀ g, res.gate = .some g → ReadSet.Sub (exprReads env₁.prog g) r) ∧
      ReadSet.Sub (exprListReads env₁.prog res.args) r ∧
      (match placeholderRow? env₁.prog res with
        | Option.some ph => ReadSet.Sub (ReadSet.ofName ph) r
        | Option.none => True) := by
    intro res hmem
    simp only [List.mem_filter] at hmem
    have hf : ReadSet.Sub
        (if res.owner == Option.some owner then
          ((match res.gate with | Option.some e => exprReads env₁.prog e | Option.none => ReadSet.empty).union
            (exprListReads env₁.prog res.args)).union
            (match placeholderRow? env₁.prog res with | Option.some ph => ReadSet.ofName ph | Option.none => ReadSet.empty)
        else ReadSet.empty) r := by
      have hm := ReadSet.Sub.mem_foldl_union
        (fun (res : ResourceDecl) => if res.owner == Option.some owner then
          ((match res.gate with | Option.some e => exprReads env₁.prog e | Option.none => ReadSet.empty).union
            (exprListReads env₁.prog res.args)).union
            (match placeholderRow? env₁.prog res with | Option.some ph => ReadSet.ofName ph | Option.none => ReadSet.empty)
        else ReadSet.empty) ReadSet.empty hmem.1
      exact ReadSet.Sub.trans hm (ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub)
    simp only [hmem.2, ↓reduceIte] at hf
    have hga : ReadSet.Sub
        ((match res.gate with | Option.some e => exprReads env₁.prog e | Option.none => ReadSet.empty).union
          (exprListReads env₁.prog res.args)) r :=
      ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hf
    have hphSub : ReadSet.Sub
        (match placeholderRow? env₁.prog res with | Option.some ph => ReadSet.ofName ph | Option.none => ReadSet.empty) r :=
      ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hf
    refine ⟨?_, ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hga, ?_⟩
    · intro g hg
      rw [hg] at hga
      exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hga
    · cases hrow : placeholderRow? env₁.prog res with
      | none => trivial
      | some ph =>
        rw [hrow] at hphSub
        exact hphSub
  have hgo : ∀ (rs : List ResourceDecl)
      (hrs : ∀ res ∈ rs,
        (∀ g, res.gate = .some g → ReadSet.Sub (exprReads env₁.prog g) r) ∧
        ReadSet.Sub (exprListReads env₁.prog res.args) r ∧
        (match placeholderRow? env₁.prog res with
          | Option.some ph => ReadSet.Sub (ReadSet.ofName ph) r
          | Option.none => True))
      (n : Nat) (s : List (String × Value)),
      settleOwned.go fuel o env₁ ls rs n s =
      settleOwned.go fuel o env₂ ls rs n s := by
    intro rs hrs n
    induction n with
    | zero => intro _; rfl
    | succ m ih =>
      intro s
      unfold settleOwned.go
      dsimp only
      apply bind_congr_result
      · apply forIn_congr_result
        intro res hmem acc
        rcases acc with ⟨curSlots, changed⟩
        dsimp only
        rcases hrs res hmem with ⟨hgate, hargs, hph⟩
        have hphEq : placeholderValue env₁.prog res env₁.resources =
            placeholderValue env₂.prog res env₂.resources :=
          placeholderValue_frame_agree hph hag
        have hag' : EnvAgree r
            ({ env₁ with rows := curSlots ++ env₁.rows } : Env).withOwned
            ({ env₂ with rows := curSlots ++ env₂.rows } : Env).withOwned :=
          EnvAgree.withOwned (EnvAgree.withRows curSlots hag)
        have hargsEq := evalList_frame_agree (fuel := fuel)
          (env₁ := ({ env₁ with rows := curSlots ++ env₁.rows } : Env).withOwned)
          (env₂ := ({ env₂ with rows := curSlots ++ env₂.rows } : Env).withOwned)
          (ls := ls) hargs hag'
        cases hg : res.gate with
        | none =>
          dsimp only
          simp only [pure, Except.pure, bind, Except.bind, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
          rw [hargsEq]
          simp only [hprog]
        | some g =>
          have he := eval_frame_agree (fuel := fuel)
            (env₁ := ({ env₁ with rows := curSlots ++ env₁.rows } : Env).withOwned)
            (env₂ := ({ env₂ with rows := curSlots ++ env₂.rows } : Env).withOwned)
            (ls := ls) (hgate g hg) hag'
          dsimp only
          apply bind_congr_result he
          intro gv
          cases gv with
          | bool b =>
            cases b with
            | true =>
              dsimp only
              simp only [pure, Except.pure, bind, Except.bind, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
              rw [hargsEq]
              simp only [hprog]
            | false =>
              dsimp only
              rw [hphEq]
              simp only [pure, Except.pure, bind, Except.bind, Bool.not_false, ↓reduceIte, hprog]
          | _ =>
            dsimp only
            rw [hphEq]
            simp only [pure, Except.pure, bind, Except.bind, Bool.not_false, ↓reduceIte, hprog]
      · intro acc
        rcases acc with ⟨curSlots, changed⟩
        dsimp only
        by_cases hc : (!changed) = true
        · simp only [hc, ↓reduceIte]
        · simp only [hc, Bool.false_eq_true, ↓reduceIte]
          exact ih curSlots
  unfold settleOwned
  dsimp only
  have hgo' := hgo (env₁.prog.resources.filter (·.owner == Option.some owner)) hresSub
    ((env₁.prog.resources.filter (·.owner == Option.some owner)).length + 2) slots
  have hrsEq : env₁.prog.resources.filter (·.owner == Option.some owner) =
      env₂.prog.resources.filter (·.owner == Option.some owner) := by rw [hprog]
  rw [← hrsEq, hgo']
  simp only [hprog]

private theorem armSlots_frame_agree {fuel : Nat} {cx₁ cx₂ : RenderCx} {ls : Locals}
    {id : RowId} {owner : Nat × Nat} {r : ReadSet}
    (hsub : ReadSet.Sub (ownerReads cx₁.env.prog owner) r)
    (hag : EnvAgree r cx₁.env cx₂.env)
    (hstore : cx₁.store = cx₂.store) :
    render.armSlots fuel cx₁ ls id owner = render.armSlots fuel cx₂ ls id owner := by
  have hprog : cx₁.env.prog = cx₂.env.prog := hag.1
  unfold render.armSlots
  dsimp only
  rw [hstore]
  cases cx₂.store.find id with
  | some s => rfl
  | none =>
    have hstSub : ∀ st ∈ cx₁.env.prog.states,
        st.owner == Option.some owner → ReadSet.Sub (exprReads cx₁.env.prog st.init) r := by
      intro st hmem hown
      have hf := ReadSet.Sub.mem_foldl_union
        (fun s : StateDecl => if s.owner == Option.some owner then exprReads cx₁.env.prog s.init else .empty)
        .empty hmem
      have htot := ReadSet.Sub.trans hf (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub)
      simpa [hown] using htot
    dsimp only
    rw [← hprog]
    apply bind_congr_result
    · apply forIn_congr_result
      intro st hmem acc
      by_cases hown : (st.owner == Option.some owner) = true
      · simp only [hown, ↓reduceIte]
        have he := eval_frame_agree (fuel := fuel)
          (env₁ := { cx₁.env with rows := acc ++ cx₁.env.rows })
          (env₂ := { cx₂.env with rows := acc ++ cx₂.env.rows })
          (ls := ls) (hstSub st hmem hown) (EnvAgree.withRows acc hag)
        rw [he]
        simp only [hprog]
      · simp only [hown, Bool.false_eq_true, ↓reduceIte]
    · intro acc
      simp only [hprog]

private theorem windowed_children_reads (p : Program) (children : List Node) :
    ReadSet.Sub
      (nodeReads p (children.map fun child => match child with
        | .each _ _ _ _ _ _ => .element "#window" [] [] [] [child]
        | _ => child))
      (nodeReads p children) := by
  induction children with
  | nil => exact ReadSet.Sub.refl _
  | cons c rest ih =>
    simp only [List.map_cons, nodeReads]
    apply ReadSet.Sub.union_lub
    · cases c with
      | each tag x ix list key body =>
        simp only [nodeRead, nodeReads, exprListReads, exprFieldsReads]
        exact ReadSet.Sub.trans
          (ReadSet.Sub.union_lub
            (ReadSet.Sub.union_lub (ReadSet.Sub.empty _) (ReadSet.Sub.empty _))
            (ReadSet.Sub.union_lub (ReadSet.Sub.refl _) (ReadSet.Sub.empty _)))
          (ReadSet.Sub.union_left _ _)
      | element _ _ _ _ _ => exact ReadSet.Sub.union_left _ _
      | when _ _ _ _ => exact ReadSet.Sub.union_left _ _
      | matchN _ _ _ _ _ => exact ReadSet.Sub.union_left _ _
    · exact ReadSet.Sub.trans ih (ReadSet.Sub.union_right _ _)

/-- Mutual frame invariance for `render`, `renderArm`, and `renderRows`, proved by induction on `fuel`. -/
theorem render_frame_all (fuel : Nat) :
    (∀ {cx₁ cx₂ : RenderCx} {ls : Locals} {nodes : List Node} {live : RowStore} {r : ReadSet},
      ReadSet.Sub (nodeReads cx₁.env.prog nodes) r →
      EnvAgree r cx₁.env cx₂.env →
      cx₁.store = cx₂.store → cx₁.rows = cx₂.rows → cx₁.tabs = cx₂.tabs →
      cx₁.oracle = cx₂.oracle → cx₁.enterFrame = cx₂.enterFrame →
      render fuel cx₁ ls nodes live = render fuel cx₂ ls nodes live) ∧
    (∀ {cx₁ cx₂ : RenderCx} {ls : Locals} {tag arm : Nat} {body : List Node} {live : RowStore} {r : ReadSet},
      ReadSet.Sub (ownerReads cx₁.env.prog (tag, arm)) r →
      ReadSet.Sub (nodeReads cx₁.env.prog body) r →
      EnvAgree r cx₁.env cx₂.env →
      cx₁.store = cx₂.store → cx₁.rows = cx₂.rows → cx₁.tabs = cx₂.tabs →
      cx₁.oracle = cx₂.oracle → cx₁.enterFrame = cx₂.enterFrame →
      render.renderArm fuel cx₁ ls tag arm body live = render.renderArm fuel cx₂ ls tag arm body live) ∧
    (∀ {cx₁ cx₂ : RenderCx} {ls : Locals} {tag : Nat} {x : String} {ix : Option String}
      {key : Expr} {body : List Node} {items : List Value} {i : Nat} {seen : List Value}
      {live : RowStore} {r : ReadSet},
      ReadSet.Sub (exprReads cx₁.env.prog key) r →
      ReadSet.Sub (ownerReads cx₁.env.prog (tag, 0)) r →
      ReadSet.Sub (nodeReads cx₁.env.prog body) r →
      EnvAgree r cx₁.env cx₂.env →
      cx₁.store = cx₂.store → cx₁.rows = cx₂.rows → cx₁.tabs = cx₂.tabs →
      cx₁.oracle = cx₂.oracle → cx₁.enterFrame = cx₂.enterFrame →
      render.renderRows fuel cx₁ ls tag x ix key body items i seen live =
      render.renderRows fuel cx₂ ls tag x ix key body items i seen live) := by
  induction fuel with
  | zero =>
    refine ⟨?_, ?_, ?_⟩ <;> intros <;> rfl
  | succ k ih =>
    rcases ih with ⟨ihR, ihArm, ihRows⟩
    refine ⟨?_, ?_, ?_⟩
    · -- render
      intro cx₁ cx₂ ls nodes live r hsub hag hstore hrows htabs horacle hframe
      cases nodes with
      | nil => rfl
      | cons n rest =>
        have hnSub : ReadSet.Sub (nodeRead cx₁.env.prog n) r :=
          ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
        have hrestSub : ReadSet.Sub (nodeReads cx₁.env.prog rest) r :=
          ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
        unfold render
        apply bind_congr_result
        · cases n with
          | element tag pos props hs children =>
            dsimp only
            have hposSub : ReadSet.Sub (exprListReads cx₁.env.prog pos) r :=
              ReadSet.Sub.trans
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _)) hnSub
            have hpropsSub : ReadSet.Sub (exprFieldsReads cx₁.env.prog props) r :=
              ReadSet.Sub.trans
                (ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) (ReadSet.Sub.union_left _ _)) hnSub
            have hkidsSub : ReadSet.Sub (nodeReads cx₁.env.prog children) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hnSub
            have htxt := elementText_frame_agree (fuel := k) (ls := ls) (tag := tag) hposSub hag
            have htid := elementTestId_frame_agree (fuel := k) (ls := ls) hpropsSub hag
            have hnav := elementNavigation_frame_agree (fuel := k) (ls := ls) (tabs := cx₁.tabs) hpropsSub hag
            have hkidsSub' : ReadSet.Sub
                (nodeReads cx₁.env.prog (if (tag == "list" && ((lookupField "virtualized" props).map tabLiteral matches .some (.bool true)))
                  then children.map (fun child => match child with | .each .. => .element "#window" [] [] [] [child] | _ => child)
                  else children)) r := by
              by_cases hw : (tag == "list" && ((lookupField "virtualized" props).map tabLiteral matches .some (.bool true))) = true
              · simp only [hw, ↓reduceIte]
                exact ReadSet.Sub.trans (windowed_children_reads cx₁.env.prog children) hkidsSub
              · simp only [hw, Bool.false_eq_true, ↓reduceIte]
                exact hkidsSub
            have hkidsEq := ihR
              (cx₁ := { cx₁ with tabs := cx₁.tabs.children props })
              (cx₂ := { cx₂ with tabs := cx₂.tabs.children props })
              (ls := ls) (live := live) hkidsSub' hag hstore hrows
              (by rw [htabs]) horacle hframe
            apply bind_congr_result htxt
            intro text
            apply bind_congr_result htid
            intro testId
            apply bind_congr_result (by rw [hnav, htabs])
            intro navigation
            apply bind_congr_result
            · by_cases hrc : navigation.rendersChildren = true
              · simp only [hrc, ↓reduceIte]
                exact hkidsEq
              · simp only [hrc, Bool.false_eq_true, ↓reduceIte]
            · intro p
              simp only [hrows]
          | when tag c thn els =>
            dsimp only
            have hcSub : ReadSet.Sub (exprReads cx₁.env.prog c) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                    (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)))
            have ho0Sub : ReadSet.Sub (ownerReads cx₁.env.prog (tag, 0)) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                    (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)))
            have ho1Sub : ReadSet.Sub (ownerReads cx₁.env.prog (tag, 1)) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub))
            have hthnSub : ReadSet.Sub (nodeReads cx₁.env.prog thn) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)
            have helsSub : ReadSet.Sub (nodeReads cx₁.env.prog els) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hnSub
            rw [eval_frame_agree (fuel := k) (ls := ls) hcSub hag]
            cases eval k cx₂.env false ls c with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v with
              | bool b =>
                cases b with
                | true => exact ihArm ho0Sub hthnSub hag hstore hrows htabs horacle rfl
                | false => exact ihArm ho1Sub helsSub hag hstore hrows htabs horacle rfl
              | _ => rfl
          | matchN tag s x sm nn =>
            dsimp only
            have hsSub : ReadSet.Sub (exprReads cx₁.env.prog s) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                    (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)))
            have ho0Sub : ReadSet.Sub (ownerReads cx₁.env.prog (tag, 0)) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                    (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)))
            have ho1Sub : ReadSet.Sub (ownerReads cx₁.env.prog (tag, 1)) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub))
            have hsmSub : ReadSet.Sub (nodeReads cx₁.env.prog sm) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)
            have hnnSub : ReadSet.Sub (nodeReads cx₁.env.prog nn) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hnSub
            rw [eval_frame_agree (fuel := k) (ls := ls) hsSub hag]
            cases eval k cx₂.env false ls s with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v with
              | some w => exact ihArm ho0Sub hsmSub hag hstore hrows htabs horacle rfl
              | none => exact ihArm ho1Sub hnnSub hag hstore hrows htabs horacle rfl
              | _ => rfl
          | each tag x ix list key body =>
            dsimp only
            have hlSub : ReadSet.Sub (exprReads cx₁.env.prog list) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub))
            have hkSub : ReadSet.Sub (exprReads cx₁.env.prog key) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _)
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub))
            have hoSub : ReadSet.Sub (ownerReads cx₁.env.prog (tag, 0)) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _)
                (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hnSub)
            have hbSub : ReadSet.Sub (nodeReads cx₁.env.prog body) r :=
              ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hnSub
            rw [eval_frame_agree (fuel := k) (ls := ls) hlSub hag]
            cases eval k cx₂.env false ls list with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v.asList with
              | error _ => rfl
              | ok items =>
                exact ihRows hkSub hoSub hbSub hag hstore hrows htabs horacle hframe
        · intro pair
          rcases pair with ⟨here, live'⟩
          dsimp only
          have hmore := ihR
            (cx₁ := { cx₁ with tabs := cx₁.tabs.next })
            (cx₂ := { cx₂ with tabs := cx₂.tabs.next })
            (ls := ls) (live := live') hrestSub hag hstore hrows
            (by rw [htabs]) horacle hframe
          rw [hmore]
    · -- renderArm
      intro cx₁ cx₂ ls tag arm body live r hoSub hbSub hag hstore hrows htabs horacle hframe
      unfold render.renderArm
      dsimp only
      rw [hrows, horacle]
      have hslots := armSlots_frame_agree (fuel := k) (ls := ls)
        (id := (cx₂.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) hoSub hag hstore
      rw [hslots]
      cases render.armSlots k cx₂ ls ((cx₂.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
      | error _ => rfl
      | ok slots =>
        simp only [bind, Except.bind]
        have hown := settleOwned_frame_agree (fuel := k) (o := cx₂.oracle) (ls := ls)
          (slots := slots) hoSub hag
        rw [hown]
        cases settleOwned k cx₂.oracle cx₂.env ls (tag, arm) slots with
        | error _ => rfl
        | ok slots' =>
          have hrec : recordInstance cx₁.env.prog live
              ((cx₂.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) slots' cx₁.enterFrame =
              recordInstance cx₂.env.prog live
              ((cx₂.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) slots' cx₂.enterFrame := by
            rw [hag.1, hframe]
          dsimp only
          rw [hrec]
          exact ihR hbSub (EnvAgree.withOwned (EnvAgree.withRows slots' hag))
            hstore rfl (by rw [htabs]) rfl rfl
    · -- renderRows
      intro cx₁ cx₂ ls tag x ix key body items i seen live r hkSub hoSub hbSub hag
        hstore hrows htabs horacle hframe
      cases items with
      | nil => rfl
      | cons item rest =>
        unfold render.renderRows
        dsimp only
        let ls' : Locals := match ix with
          | .some n => (n, Value.num (F64.ofNat i)) :: (x, item) :: ls
          | .none => (x, item) :: ls
        apply bind_congr_result (eval_frame_agree (fuel := k) (ls := ls') hkSub hag)
        intro kv
        apply bind_congr_result rfl
        intro rk
        rw [hrows, horacle]
        let dup := (seen.filter (Value.same rk ·)).length
        let id : RowId := (cx₂.rows.head?.getD []) ++ [(tag, rk, dup)]
        apply bind_congr_result (armSlots_frame_agree (fuel := k) (ls := ls') (id := id) hoSub hag hstore)
        intro slots
        apply bind_congr_result (settleOwned_frame_agree (fuel := k) (o := cx₂.oracle) (ls := ls') (slots := slots) hoSub hag)
        intro slots'
        have hrec : recordInstance cx₁.env.prog live id slots' { item := some item, index := some i } =
            recordInstance cx₂.env.prog live id slots' { item := some item, index := some i } := by
          rw [hag.1]
        rw [hrec]
        have hbody := ihR
          (cx₁ := { cx₁ with env := Env.withOwned { cx₁.env with rows := slots' ++ cx₁.env.rows },
                             rows := id :: cx₂.rows, tabs := cx₁.tabs.enter rk dup,
                             oracle := cx₂.oracle, enterFrame := {} })
          (cx₂ := { cx₂ with env := Env.withOwned { cx₂.env with rows := slots' ++ cx₂.env.rows },
                             rows := id :: cx₂.rows, tabs := cx₂.tabs.enter rk dup,
                             oracle := cx₂.oracle, enterFrame := {} })
          (ls := ls') (live := recordInstance cx₂.env.prog live id slots' { item := some item, index := some i })
          hbSub (EnvAgree.withOwned (EnvAgree.withRows slots' hag))
          hstore rfl (by rw [htabs]) rfl rfl
        apply bind_congr_result hbody
        intro pair
        rcases pair with ⟨vs, live'⟩
        dsimp only
        have hrest := ihRows (ls := ls) (x := x) (ix := ix) (items := rest) (i := i + 1) (seen := seen ++ [rk]) (live := live')
          hkSub hoSub hbSub hag hstore hrows htabs horacle hframe
        rw [hrest]

/-- Disjointness frame theorem: if a commit's writes are bounded by `w` and
statically disjoint from `r` covering `nodeReads p nodes`, then `Contract.render`
produces the exact same rendered DOM and row store before and after the commit. -/
theorem render_frame_disjoint
    {p : Program} {fuel : Nat} {cx₁ cx₂ : RenderCx} {ls : Locals}
    {nodes : List Node} {live : RowStore} {w : WriteSet} {r : ReadSet}
    (hprog : cx₁.env.prog = p)
    (hsub : ReadSet.Sub (nodeReads p nodes) r)
    (hdisj : disjoint r w = true)
    (hbound : WritesBounded w cx₁.env cx₂.env)
    (hstore : cx₁.store = cx₂.store)
    (hrows : cx₁.rows = cx₂.rows)
    (htabs : cx₁.tabs = cx₂.tabs)
    (horacle : cx₁.oracle = cx₂.oracle)
    (hframe : cx₁.enterFrame = cx₂.enterFrame) :
    render fuel cx₁ ls nodes live = render fuel cx₂ ls nodes live := by
  subst hprog
  exact (render_frame_all fuel).1 hsub (envAgree_of_disjoint hdisj hbound)
    hstore hrows htabs horacle hframe

/-! ## Lazy adoption state machine and refinement to eager semantics -/

/-- One waiting lazy-adoption unit (a deferred `when`/`match` arm or `sl` subtree):
holds the view AST `nodes`, its captured render context, the served DOM already
present in the document, and its static transitive `reads`. -/
structure PendingUnit where
  id : Nat
  nodes : List Node
  locals : Locals
  store : RowStore
  rows : List RowId
  tabs : TabCx
  oracle : Oracle
  enterFrame : RowFrame
  live : RowStore
  served : List VNode × RowStore
  reads : ReadSet

/-- Construct the `RenderCx` for adopting unit `u` under live root environment `env`. -/
def PendingUnit.renderCx (u : PendingUnit) (env : Env) : RenderCx :=
  { env
    store := u.store
    rows := u.rows
    tabs := u.tabs
    oracle := u.oracle
    enterFrame := u.enterFrame }

/-- A waiting unit `u` is valid at root environment `env` when its static `reads`
covers `nodeReads p u.nodes` and rendering `u.nodes` under `env` reproduces the
exact `u.served` DOM and row store already present in the document. -/
def PendingUnit.valid (p : Program) (env : Env) (u : PendingUnit) : Prop :=
  env.prog = p ∧
  ReadSet.Sub (nodeReads p u.nodes) u.reads ∧
  render fuel (u.renderCx env) u.locals u.nodes u.live = .ok u.served

/-- Root environment projected from a runtime `Config`. -/
def configEnv (p : Program) (c : Config) : Env :=
  { prog := p
    slots := c.slots
    derives := c.settled.derives
    resources := c.settled.resources
    rows := []
    now := c.now
    idle := c.settled.idle }

/-- Configuration of the overlap-guarded lazy adoption runtime. -/
structure LazyConfig where
  cfg : Config
  pending : List PendingUnit

/-- Erasure map from a lazy runtime configuration to the atomic eager `Config`. -/
def erase (lc : LazyConfig) : Config := lc.cfg

/-- Global lazy-adoption invariant: every unit still waiting in `lc.pending`
matches the live configuration's environment. -/
def PendingValid (p : Program) (lc : LazyConfig) : Prop :=
  ∀ u ∈ lc.pending, u.valid p (configEnv p lc.cfg)

/-- Overlap-guarded flush: adopt (remove from `pending`) every unit whose read
set overlaps `w`, keeping all disjoint units lazy. -/
def flushOverlapping (w : WriteSet) (units : List PendingUnit) : List PendingUnit :=
  units.filter fun u => disjoint u.reads w

/-- Pending queue remaining after flushing `w` and observing outcome `out`. -/
def pendingAfterCommit (w : WriteSet) (units : List PendingUnit) : Outcome → List PendingUnit
  | .ok => flushOverlapping w units
  | .refused _ => flushOverlapping w units
  | .poisoned _ => []

/-- A commit on the reference semantics paired with a sound write-set bound `writeSet`. -/
structure BoundedCommit (p : Program) where
  writeSet : WriteSet
  run : Config → Config × Outcome
  bounded : ∀ c c' out,
    run c = (c', out) →
    match out with
    | .ok => WritesBounded writeSet (configEnv p c) (configEnv p c')
    | .refused _ => configEnv p c = configEnv p c'
    | .poisoned _ => True

/-- One step of the overlap-guarded lazy adoption runtime. -/
inductive LazyStep (p : Program) :
    LazyConfig → Option (BoundedCommit p × Outcome) → LazyConfig → Prop where
  /-- Background slice adopts the head waiting unit (`slice()`). -/
  | sliceAdopt (u : PendingUnit) (rest : List PendingUnit) (c : Config) :
      LazyStep p ⟨c, u :: rest⟩ .none ⟨c, rest⟩
  /-- User input or command adopts a specific waiting unit (`Waiting.adopt()`). -/
  | targetAdopt (pre post : List PendingUnit) (u : PendingUnit) (c : Config) :
      LazyStep p ⟨c, pre ++ u :: post⟩ .none ⟨c, pre ++ post⟩
  /-- Commit synchronously flushes overlapping units before mutating state (`beforeCommitWrite`). -/
  | commitStep (bc : BoundedCommit p) (lc : LazyConfig) (c' : Config) (out : Outcome)
      (hrun : bc.run lc.cfg = (c', out)) :
      LazyStep p lc (.some (bc, out)) ⟨c', pendingAfterCommit bc.writeSet lc.pending out⟩

/-- Single-step refinement: every lazy adoption step preserves `PendingValid`
and refines the atomic eager semantics under `erase`. -/
theorem lazyStep_refines_eagerStep
    {p : Program} {lc lc' : LazyConfig} {ev : Option (BoundedCommit p × Outcome)}
    (hinv : PendingValid p lc)
    (hstep : LazyStep p lc ev lc') :
    PendingValid p lc' ∧
    match ev with
    | .none => erase lc' = erase lc
    | .some (bc, out) => bc.run (erase lc) = (erase lc', out) := by
  cases hstep with
  | sliceAdopt u rest c =>
    refine ⟨?_, rfl⟩
    intro v hv
    exact hinv v (by simp [hv])
  | targetAdopt pre post u c =>
    refine ⟨?_, rfl⟩
    intro v hv
    simp only [List.mem_append] at hv
    rcases hv with hpre | hpost
    · exact hinv v (by simp [hpre])
    · exact hinv v (by simp [hpost])
  | commitStep bc lc c' out hrun =>
    refine ⟨?_, hrun⟩
    have hbound := bc.bounded lc.cfg c' out hrun
    cases out with
    | ok =>
      intro u hu
      simp only [pendingAfterCommit, flushOverlapping, List.mem_filter] at hu
      rcases hu with ⟨hmem, hdisj⟩
      rcases hinv u hmem with ⟨hprog, hsub, hrender⟩
      refine ⟨rfl, hsub, ?_⟩
      have hsame := render_frame_disjoint
        (fuel := fuel)
        (cx₁ := u.renderCx (configEnv p lc.cfg))
        (cx₂ := u.renderCx (configEnv p c'))
        (ls := u.locals) (nodes := u.nodes) (live := u.live)
        hprog hsub hdisj hbound rfl rfl rfl rfl rfl
      rw [← hsame]
      exact hrender
    | refused e =>
      intro u hu
      simp only [pendingAfterCommit, flushOverlapping, List.mem_filter] at hu
      have hvalid := hinv u hu.1
      rw [← hbound]
      exact hvalid
    | poisoned e =>
      intro u hu
      simp only [pendingAfterCommit] at hu
      cases hu

/-- Multi-step execution trace of the overlap-guarded lazy runtime. -/
inductive LazyTrace (p : Program) :
    LazyConfig → List (BoundedCommit p × Outcome) → LazyConfig → Prop where
  | refl (lc : LazyConfig) : LazyTrace p lc [] lc
  | stutter {lc₁ lc₂ lc₃ : LazyConfig} {evs} :
      LazyStep p lc₁ .none lc₂ →
      LazyTrace p lc₂ evs lc₃ →
      LazyTrace p lc₁ evs lc₃
  | commit {lc₁ lc₂ lc₃ : LazyConfig} {bc out evs} :
      LazyStep p lc₁ (.some (bc, out)) lc₂ →
      LazyTrace p lc₂ evs lc₃ →
      LazyTrace p lc₁ ((bc, out) :: evs) lc₃

/-- Multi-step execution trace of the atomic eager reference semantics. -/
inductive EagerTrace (p : Program) :
    Config → List (BoundedCommit p × Outcome) → Config → Prop where
  | refl (c : Config) : EagerTrace p c [] c
  | step {c₁ c₂ c₃ : Config} {bc out evs} :
      bc.run c₁ = (c₂, out) →
      EagerTrace p c₂ evs c₃ →
      EagerTrace p c₁ ((bc, out) :: evs) c₃

theorem eagerTrace_det {p : Program} {c c₁ c₂ : Config} {evs : List (BoundedCommit p × Outcome)}
    (h₁ : EagerTrace p c evs c₁) (h₂ : EagerTrace p c evs c₂) : c₁ = c₂ := by
  induction h₁ generalizing c₂ with
  | refl =>
    cases h₂
    rfl
  | step hrun₁ _ ih =>
    cases h₂ with
    | step hrun₂ hrest₂ =>
      rw [hrun₁] at hrun₂
      cases hrun₂
      exact ih hrest₂

/-- Multi-step refinement theorem: any trace of interleaved background slice
adoptions, targeted adoptions, and overlap-flushed commits preserves `PendingValid`,
refines the atomic eager trace, and produces identical observable output
(`Contract.Observe.lines`) to atomic eager adoption. -/
theorem lazy_adoption_refinement
    {p : Program} {lc lc' : LazyConfig} {evs : List (BoundedCommit p × Outcome)}
    (hinv : PendingValid p lc)
    (htrace : LazyTrace p lc evs lc') :
    PendingValid p lc' ∧
    EagerTrace p (erase lc) evs (erase lc') ∧
    ∀ {c_eager : Config},
      EagerTrace p (erase lc) evs c_eager →
      erase lc' = c_eager ∧
      ∀ (label : String) (out : Outcome) (cmdsBefore : Nat),
        Observe.lines p label (erase lc') out cmdsBefore =
        Observe.lines p label c_eager out cmdsBefore := by
  have hcore : PendingValid p lc' ∧ EagerTrace p (erase lc) evs (erase lc') := by
    induction htrace with
    | refl lc₀ =>
      exact ⟨hinv, .refl (erase lc₀)⟩
    | stutter hstep _ ih =>
      rcases lazyStep_refines_eagerStep hinv hstep with ⟨hinv', herase⟩
      rcases ih hinv' with ⟨hinvFin, heager⟩
      rw [herase] at heager
      exact ⟨hinvFin, heager⟩
    | commit hstep _ ih =>
      rcases lazyStep_refines_eagerStep hinv hstep with ⟨hinv', hrun⟩
      rcases ih hinv' with ⟨hinvFin, heager⟩
      exact ⟨hinvFin, .step hrun heager⟩
  rcases hcore with ⟨hinvFin, heager⟩
  refine ⟨hinvFin, heager, ?_⟩
  intro c_eager heager'
  have heq := eagerTrace_det heager heager'
  refine ⟨heq, ?_⟩
  intro label out cmdsBefore
  rw [heq]

/-- Draining all remaining pending units via `sliceAdopt` always terminates in
the empty queue with the same configuration. -/
theorem lazy_drain_complete (p : Program) (c : Config) (units : List PendingUnit) :
    LazyTrace p ⟨c, units⟩ [] ⟨c, []⟩ := by
  induction units with
  | nil => exact .refl ⟨c, []⟩
  | cons u rest ih =>
    exact .stutter (.sliceAdopt u rest c) ih

end Contract.LazyAdopt
