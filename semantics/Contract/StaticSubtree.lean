/-
Static subtree invariance and O(1) adoption refinement.

A view subtree with an empty environment read set, an empty event-handler set,
no dynamic regions (`when`, `each`, `matchN`), and no tab-panel hooks evaluates
to the same observable rendered tree across every reachable environment and
leaves the live `RowStore` unchanged. Consequently, omitting client
re-evaluation of static subtrees and adopting served or cached HTML in O(1)
refines eager `render`.
-/
import Contract.Render

namespace Contract.StaticSubtree

open Contract

/-! ## Observable rendered tree projection -/

/-- The observable DOM-level projection of a `VNode`, erasing internal runtime
bookkeeping (`locals`, `rows`, `navigation.path`) that only affects event
dispatch or tab discovery. -/
structure RenderedNode where
  tag : String
  testId : Option String
  text : Option String
  control : Option String
  windowed : Bool
  children : List RenderedNode
  deriving Repr, BEq, Inhabited

/-- Project a rendered `VNode` to its observable rendered tree. -/
def _root_.Contract.VNode.rendered : VNode → RenderedNode
  | { tag, testId, text, control, windowed, children, .. } =>
    { tag, testId, text, control, windowed, children := children.map VNode.rendered }

/-- Project a list of rendered `VNode`s to observable rendered trees. -/
def renderProjection (vs : List VNode) : List RenderedNode :=
  vs.map VNode.rendered

/-- A `VNode` (and all of its descendants) carries no event handlers. -/
def HasNoHandlers : VNode → Prop
  | { handlers, children, .. } => handlers = [] ∧ ∀ c ∈ children, HasNoHandlers c

/-- Every `VNode` in a list carries no event handlers anywhere in its subtree. -/
def HasNoHandlersList (vs : List VNode) : Prop :=
  ∀ v ∈ vs, HasNoHandlers v

/-! ## Static expressions (empty environment read set) -/

/-- Roster calls that read mutable runtime state (`env.now`, `env.resources`,
or `env.idle`) rather than purely `env.prog` and their arguments. -/
def isImpureCall (name : String) : Bool :=
  name == "performanceNow" || name == "pending" || name == "failed" ||
    name == "failure" || name == "current"

mutual
/-- An expression with no mutable environment reads; when `inFn = false`, every
`.var x` must also be locally bound inside `bound` (empty free read set). When
`inFn = true`, `eval` already isolates `env.global` so only clock/resource calls
are excluded. -/
def IsStaticExpr (inFn : Bool) (bound : List String) : Expr → Prop
  | .num _ | .str _ | .bool _ | .none => True
  | .var x => inFn = true ∨ x ∈ bound
  | .list items => IsStaticExprList inFn bound items
  | .some e => IsStaticExpr inFn bound e
  | .template parts => IsStaticExprList inFn bound parts
  | .member e _ => IsStaticExpr inFn bound e
  | .call name args => isImpureCall name = false ∧ IsStaticExprList inFn bound args
  | .record _ base fields =>
    (match base with | .none => True | .some b => IsStaticExpr inFn bound b) ∧
      IsStaticExprFields inFn bound fields
  | .unary _ e => IsStaticExpr inFn bound e
  | .binary _ a b => IsStaticExpr inFn bound a ∧ IsStaticExpr inFn bound b
  | .ternary c a b => IsStaticExpr inFn bound c ∧ IsStaticExpr inFn bound a ∧ IsStaticExpr inFn bound b
  | .matchOpt s x a b =>
    IsStaticExpr inFn bound s ∧ IsStaticExpr inFn (x :: bound) a ∧ IsStaticExpr inFn bound b
  | .arrow ps body => IsStaticExpr inFn (ps.take 2 ++ bound) body
  | .letE x v body => IsStaticExpr inFn bound v ∧ IsStaticExpr inFn (x :: bound) body
  | .named _ e => IsStaticExpr inFn bound e
  | .typed e _ => IsStaticExpr inFn bound e

def IsStaticExprList (inFn : Bool) (bound : List String) : List Expr → Prop
  | [] => True
  | e :: es => IsStaticExpr inFn bound e ∧ IsStaticExprList inFn bound es

def IsStaticExprFields (inFn : Bool) (bound : List String) : List (String × Expr) → Prop
  | [] => True
  | (_, e) :: rest => IsStaticExpr inFn bound e ∧ IsStaticExprFields inFn bound rest
end

/-- Every user-defined `fn` in `prog` avoids mutable clock/resource reads. -/
def PureProgramFns (prog : Program) : Prop :=
  ∀ fd ∈ prog.fns, IsStaticExpr true [] fd.body

/-- Local-scope agreement between two evaluations: identical scopes inside a
`fn` (`inFn = true`), or matching bindings on every name in `bound`. -/
def ScopeAgree (inFn : Bool) (bound : List String) (ls₁ ls₂ : Locals) : Prop :=
  if inFn then ls₁ = ls₂
  else ∀ x ∈ bound, ∃ v, lookup x ls₁ = .some v ∧ lookup x ls₂ = .some v

theorem ScopeAgree.nil (ls₁ ls₂ : Locals) : ScopeAgree false [] ls₁ ls₂ :=
  fun _ h => nomatch h

theorem ScopeAgree.cons {inFn : Bool} {bound : List String} {ls₁ ls₂ : Locals}
    (h : ScopeAgree inFn bound ls₁ ls₂) (x : String) (v : Value) :
    ScopeAgree inFn (x :: bound) ((x, v) :: ls₁) ((x, v) :: ls₂) := by
  cases inFn with
  | true => simpa [ScopeAgree] using congrArg ((x, v) :: ·) h
  | false =>
    intro y hy
    simp only [List.mem_cons] at hy
    by_cases hyx : y = x
    · subst hyx; exact ⟨v, by simp [lookup], by simp [lookup]⟩
    · obtain ⟨w, h1, h2⟩ := h y (hy.resolve_left hyx)
      have hne : (y == x) = false := beq_false_of_ne hyx
      exact ⟨w, by simp [lookup, hne, h1], by simp [lookup, hne, h2]⟩

theorem ScopeAgree.bindParams {inFn : Bool} {bound : List String} {ls₁ ls₂ : Locals}
    (h : ScopeAgree inFn bound ls₁ ls₂) (ps : List String) (item : Value) (i : Nat) :
    ScopeAgree inFn (ps.take 2 ++ bound) (Contract.bindParams ps item i ls₁) (Contract.bindParams ps item i ls₂) := by
  cases inFn with
  | true =>
    simp only [ScopeAgree, ite_true] at h ⊢
    rw [h]
  | false =>
    cases ps with
    | nil => simpa [Contract.bindParams] using h
    | cons p rest =>
      cases rest with
      | nil => simpa [Contract.bindParams] using h.cons p item
      | cons q _ =>
        have h1 := (h.cons p item).cons q (.num (F64.ofNat i))
        intro y hy
        simp only [List.take_succ_cons, List.take_zero, List.cons_append, List.nil_append, List.mem_cons] at hy
        rcases hy with rfl | rfl | hyb
        · exact h1 y (by simp)
        · exact h1 y (by simp)
        · exact h1 y (by simp [hyb])

theorem lookupField_static {inFn : Bool} {bound : List String} {f : String}
    {fields : List (String × Expr)} {e : Expr}
    (hs : IsStaticExprFields inFn bound fields) (hl : lookupField f fields = .some e) :
    IsStaticExpr inFn bound e := by
  induction fields with
  | nil => simp [lookupField] at hl
  | cons hd tl ih =>
    rcases hd with ⟨g, eg⟩
    simp only [IsStaticExprFields] at hs
    simp only [lookupField] at hl
    split at hl
    · cases hl; exact hs.1
    · exact ih hs.2 hl

/-! ## Fuel monotonicity of non-`outOfFuel` evaluation results -/

private theorem bind_ne_oof {α β} {x : Result α} {f : α → Result β}
    (h : (x >>= f) ≠ .error outOfFuel) : x ≠ .error outOfFuel :=
  fun hx => h (by rw [hx]; rfl)

private theorem eval_ne_oof_mono_aux (n : Nat) :
    ∀ {m : Nat} (_ : n ≤ m) (env : Env) (inFn : Bool) (ls : Locals),
      (∀ e, eval n env inFn ls e ≠ .error outOfFuel → eval m env inFn ls e = eval n env inFn ls e) ∧
      (∀ es, evalList n env inFn ls es ≠ .error outOfFuel → evalList m env inFn ls es = evalList n env inFn ls es) ∧
      (∀ es, evalDisplays n env inFn ls es ≠ .error outOfFuel → evalDisplays m env inFn ls es = evalDisplays n env inFn ls es) ∧
      (∀ ps body xs i, evalMap n env inFn ls ps body xs i ≠ .error outOfFuel →
        evalMap m env inFn ls ps body xs i = evalMap n env inFn ls ps body xs i) ∧
      (∀ ps body xs i, evalFilter n env inFn ls ps body xs i ≠ .error outOfFuel →
        evalFilter m env inFn ls ps body xs i = evalFilter n env inFn ls ps body xs i) ∧
      (∀ written base fs i, evalFields n env inFn ls written base fs i ≠ .error outOfFuel →
        evalFields m env inFn ls written base fs i = evalFields n env inFn ls written base fs i) := by
  induction n with
  | zero =>
    intro _ _ _ _ _
    exact ⟨fun _ h => absurd rfl h, fun _ h => absurd rfl h, fun _ h => absurd rfl h,
      fun _ _ _ _ h => absurd rfl h, fun _ _ _ _ h => absurd rfl h, fun _ _ _ _ h => absurd rfl h⟩
  | succ n ih =>
    intro m hnm env inFn ls
    cases m with
    | zero => omega
    | succ m =>
      have hle : n ≤ m := Nat.le_of_succ_le_succ hnm
      have hE := fun i l e h => (ih hle env i l).1 e h
      have hL := fun i l es h => (ih hle env i l).2.1 es h
      have hD := fun i l es h => (ih hle env i l).2.2.1 es h
      have hM := fun i l ps b xs k h => (ih hle env i l).2.2.2.1 ps b xs k h
      have hF := fun i l ps b xs k h => (ih hle env i l).2.2.2.2.1 ps b xs k h
      have hR := fun i l w b fs k h => (ih hle env i l).2.2.2.2.2 w b fs k h
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro e he
        cases e with
        | num _ | str _ | bool _ | none | var _ | arrow _ _ | named _ _ => rfl
        | list items => simp only [eval] at he ⊢; rw [hL inFn ls items (bind_ne_oof he)]
        | some e => simp only [eval] at he ⊢; rw [hE inFn ls e (bind_ne_oof he)]
        | template parts => simp only [eval] at he ⊢; rw [hD inFn ls parts (bind_ne_oof he)]
        | member e _ => simp only [eval] at he ⊢; rw [hE inFn ls e (bind_ne_oof he)]
        | unary op e => cases op <;> (simp only [eval] at he ⊢; rw [hE inFn ls e (bind_ne_oof he)])
        | typed e _ => simp only [eval] at he ⊢; exact hE inFn ls e he
        | call name args =>
          simp only [eval] at he ⊢
          cases hfd : env.prog.fns.find? (·.name == name) with
          | some fd =>
            simp only [hfd] at he ⊢
            rw [hL inFn ls args (bind_ne_oof he)]
            cases hv : evalList n env inFn ls args with
            | error _ => rfl
            | ok vs => simp only [hv, bind, Except.bind] at he ⊢; exact hE true ((fd.params.map (·.1)).zip vs).reverse fd.body he
          | none =>
            simp only [hfd] at he ⊢
            split
            · next l ps body =>
              simp only [bind, Except.bind] at he ⊢
              rw [hE inFn ls l (bind_ne_oof he)]
              cases hv : eval n env inFn ls l with
              | error _ => rfl
              | ok v =>
                simp only [hv] at he ⊢
                cases hxs : v.asList with
                | error _ => rfl
                | ok xs => simp only [hxs] at he ⊢; rw [hM inFn ls ps body xs 0 (bind_ne_oof he)]
            · next l ps body =>
              simp only [bind, Except.bind] at he ⊢
              rw [hE inFn ls l (bind_ne_oof he)]
              cases hv : eval n env inFn ls l with
              | error _ => rfl
              | ok v =>
                simp only [hv] at he ⊢
                cases hxs : v.asList with
                | error _ => rfl
                | ok xs => simp only [hxs] at he ⊢; rw [hF inFn ls ps body xs 0 (bind_ne_oof he)]
            · next l ps body _ =>
              simp only [bind, Except.bind] at he ⊢
              rw [hE inFn ls l (bind_ne_oof he)]
              cases hv : eval n env inFn ls l with
              | error _ => rfl
              | ok v =>
                simp only [hv] at he ⊢
                cases hxs : v.asList with
                | error _ => rfl
                | ok xs => simp only [hxs] at he ⊢; rw [hM inFn ls ps body xs 0 (bind_ne_oof he)]
            · rfl
            · rfl
            · rfl
            · rfl
            · split at he
              all_goals first
                | rw [hL inFn ls args (bind_ne_oof he)]
                | (exfalso; grind)
        | record shape base fields =>
          simp only [eval] at he ⊢
          cases base with
          | none =>
            simp only [pure, Except.pure, bind, Except.bind] at he ⊢
            cases hsh : env.shape shape with
            | none => rfl
            | some decl => simp only [hsh, Option.elim] at he ⊢; rw [hR inFn ls fields Option.none decl.fields 0 (bind_ne_oof he)]
          | some b =>
            simp only [bind, Except.bind, pure, Except.pure] at he ⊢
            rw [hE inFn ls b (bind_ne_oof he)]
            cases hbv : eval n env inFn ls b with
            | error _ => rfl
            | ok v =>
              simp only [hbv] at he ⊢
              cases v with
              | record _ fs =>
                cases hsh : env.shape shape with
                | none => rfl
                | some decl => simp only [hsh, Option.elim] at he ⊢; rw [hR inFn ls fields (Option.some fs) decl.fields 0 (bind_ne_oof he)]
              | _ => rfl
        | binary op a b =>
          cases op with
          | and =>
            simp only [eval] at he ⊢; rw [hE inFn ls a (bind_ne_oof he)]
            cases ha : eval n env inFn ls a with
            | error _ => rfl
            | ok va =>
              simp only [ha, bind, Except.bind] at he ⊢
              cases va with
              | bool bv => cases bv with | false => rfl | true => exact hE inFn ls b he
              | _ => rfl
          | or =>
            simp only [eval] at he ⊢; rw [hE inFn ls a (bind_ne_oof he)]
            cases ha : eval n env inFn ls a with
            | error _ => rfl
            | ok va =>
              simp only [ha, bind, Except.bind] at he ⊢
              cases va with
              | bool bv => cases bv with | true => rfl | false => exact hE inFn ls b he
              | _ => rfl
          | _ =>
            simp only [eval] at he ⊢; rw [hE inFn ls a (bind_ne_oof he)]
            cases ha : eval n env inFn ls a with
            | error _ => rfl
            | ok va => simp only [ha, bind, Except.bind] at he ⊢; rw [hE inFn ls b (bind_ne_oof he)]
        | ternary c a b =>
          simp only [eval] at he ⊢; rw [hE inFn ls c (bind_ne_oof he)]
          cases hc : eval n env inFn ls c with
          | error _ => rfl
          | ok vc =>
            simp only [hc, bind, Except.bind] at he ⊢
            cases vc with
            | bool bv => cases bv with | true => exact hE inFn ls a he | false => exact hE inFn ls b he
            | _ => rfl
        | matchOpt s x a b =>
          simp only [eval] at he ⊢; rw [hE inFn ls s (bind_ne_oof he)]
          cases hs : eval n env inFn ls s with
          | error _ => rfl
          | ok vs =>
            simp only [hs, bind, Except.bind] at he ⊢
            cases vs with
            | some w => exact hE inFn ((x, w) :: ls) a he
            | none => exact hE inFn ls b he
            | _ => rfl
        | letE x v body =>
          simp only [eval] at he ⊢; rw [hE inFn ls v (bind_ne_oof he)]
          cases hv : eval n env inFn ls v with
          | error _ => rfl
          | ok w => simp only [hv, bind, Except.bind] at he ⊢; exact hE inFn ((x, w) :: ls) body he
      · intro es hes
        cases es with
        | nil => rfl
        | cons e rest =>
          simp only [evalList] at hes ⊢; rw [hE inFn ls e (bind_ne_oof hes)]
          cases hv : eval n env inFn ls e with
          | error _ => rfl
          | ok _ => simp only [hv, bind, Except.bind] at hes ⊢; rw [hL inFn ls rest (bind_ne_oof hes)]
      · intro es hes
        cases es with
        | nil => rfl
        | cons e rest =>
          simp only [evalDisplays] at hes ⊢; rw [hE inFn ls e (bind_ne_oof hes)]
          cases hv : eval n env inFn ls e with
          | error _ => rfl
          | ok v =>
            simp only [hv, bind, Except.bind] at hes ⊢
            cases hd : v.display with
            | error _ => rfl
            | ok _ => simp only [hd] at hes ⊢; rw [hD inFn ls rest (bind_ne_oof hes)]
      · intro ps body xs i hm
        cases xs with
        | nil => rfl
        | cons x rest =>
          simp only [evalMap] at hm ⊢; rw [hE inFn (bindParams ps x i ls) body (bind_ne_oof hm)]
          cases hy : eval n env inFn (bindParams ps x i ls) body with
          | error _ => rfl
          | ok _ => simp only [hy, bind, Except.bind] at hm ⊢; rw [hM inFn ls ps body rest (i + 1) (bind_ne_oof hm)]
      · intro ps body xs i hf
        cases xs with
        | nil => rfl
        | cons x rest =>
          simp only [evalFilter] at hf ⊢; rw [hE inFn (bindParams ps x i ls) body (bind_ne_oof hf)]
          cases hk : eval n env inFn (bindParams ps x i ls) body with
          | error _ => rfl
          | ok _ => simp only [hk, bind, Except.bind] at hf ⊢; rw [hF inFn ls ps body rest (i + 1) (bind_ne_oof hf)]
      · intro written base fs i hr
        cases fs with
        | nil => rfl
        | cons f rest =>
          simp only [evalFields] at hr ⊢
          cases hl : lookupField f.name written with
          | some e =>
            simp only [hl] at hr ⊢; rw [hE inFn ls e (bind_ne_oof hr)]
            cases hv : eval n env inFn ls e with
            | error _ => rfl
            | ok _ => simp only [hv, bind, Except.bind] at hr ⊢; rw [hR inFn ls written base rest (i + 1) (bind_ne_oof hr)]
          | none =>
            simp only [hl] at hr ⊢
            cases base with
            | none => rfl
            | some bs =>
              dsimp only at hr ⊢
              cases hbs : bs[i]? with
              | none => rfl
              | some _ => simp only [hbs, Option.elim, bind, Except.bind] at hr ⊢; rw [hR inFn ls written (Option.some bs) rest (i + 1) (bind_ne_oof hr)]

theorem eval_ne_outOfFuel_mono {n m : Nat} {env : Env} {inFn : Bool} {ls : Locals} {e : Expr}
    (hle : n ≤ m) (h : eval n env inFn ls e ≠ .error outOfFuel) :
    eval m env inFn ls e = eval n env inFn ls e :=
  (eval_ne_oof_mono_aux n hle env inFn ls).1 e h

private theorem unsetRefused_ok_ne_oof {α} {r : Result α} {o : Option α}
    (h : unsetRefused r = .ok o) : r ≠ .error outOfFuel := by
  intro hr; rw [hr] at h; simp [unsetRefused, outOfFuel] at h

private theorem elementText_mono {n m : Nat} {env : Env} {ls : Locals} {tag : String} {pos : List Expr}
    {txt : Option String} (hle : n ≤ m) (h : elementText n env ls tag pos = .ok txt) :
    elementText m env ls tag pos = .ok txt := by
  cases pos with
  | nil => exact h
  | cons e rest =>
    simp only [elementText] at h ⊢
    split at h
    · next ht =>
      simp only [ht, ite_true, bind, Except.bind] at h ⊢
      cases hu : unsetRefused (eval n env false ls e) with
      | error _ => rw [hu] at h; cases h
      | ok _ => rw [eval_ne_outOfFuel_mono hle (unsetRefused_ok_ne_oof hu), hu]; rw [hu] at h; exact h
    · next ht => simp [ht] at h ⊢; exact h

private theorem elementTestId_mono {n m : Nat} {env : Env} {ls : Locals} {props : List (String × Expr)}
    {tid : Option String} (hle : n ≤ m) (h : elementTestId n env ls props = .ok tid) :
    elementTestId m env ls props = .ok tid := by
  simp only [elementTestId] at h ⊢
  cases hl : lookupField "testId" props with
  | none => rw [hl] at h; exact h
  | some e =>
    rw [hl] at h; simp only [bind, Except.bind] at h ⊢
    cases hu : unsetRefused (eval n env false ls e) with
    | error _ => rw [hu] at h; cases h
    | ok _ => rw [eval_ne_outOfFuel_mono hle (unsetRefused_ok_ne_oof hu), hu]; rw [hu] at h; exact h

/-! ## Environment invariance of `stdlib` and `eval` -/

theorem routing_env_invariant {env₁ env₂ : Env} (hp : env₁.prog = env₂.prog)
    (f : String) (args : List Value) :
    routing env₁ f args = routing env₂ f args := by
  cases env₁; cases env₂; simp only at hp; subst hp; rfl

theorem stdlib_env_invariant {env₁ env₂ : Env} (hp : env₁.prog = env₂.prog)
    {f : String} (hf : f ≠ "performanceNow") (args : List Value) :
    stdlib env₁ f args = stdlib env₂ f args := by
  cases env₁; cases env₂; simp only at hp; subst hp
  unfold stdlib; split
  · exact absurd rfl hf
  all_goals rfl

private theorem impure_parts {name : String} (h : isImpureCall name = false) :
    name ≠ "performanceNow" ∧ name ≠ "pending" ∧ name ≠ "failed" ∧
      name ≠ "failure" ∧ name ≠ "current" := by
  simp only [isImpureCall, Bool.or_eq_false_iff, beq_eq_false_iff_ne] at h
  exact ⟨h.1.1.1.1, h.1.1.1.2, h.1.1.2, h.1.2, h.2⟩

/-- Any static expression evaluates identically across all environments sharing
`prog` and all agreeing local scopes (covering both component scope and `fn` bodies). -/
theorem eval_static_env_invariant (fuel : Nat) :
    ∀ {env₁ env₂ : Env} (_ : env₁.prog = env₂.prog) (_ : PureProgramFns env₁.prog)
      {inFn : Bool} {bound : List String} {ls₁ ls₂ : Locals} (_ : ScopeAgree inFn bound ls₁ ls₂),
      (∀ e, IsStaticExpr inFn bound e → eval fuel env₁ inFn ls₁ e = eval fuel env₂ inFn ls₂ e) ∧
      (∀ es, IsStaticExprList inFn bound es → evalList fuel env₁ inFn ls₁ es = evalList fuel env₂ inFn ls₂ es) ∧
      (∀ es, IsStaticExprList inFn bound es → evalDisplays fuel env₁ inFn ls₁ es = evalDisplays fuel env₂ inFn ls₂ es) ∧
      (∀ ps body xs i, IsStaticExpr inFn (ps.take 2 ++ bound) body →
        evalMap fuel env₁ inFn ls₁ ps body xs i = evalMap fuel env₂ inFn ls₂ ps body xs i) ∧
      (∀ ps body xs i, IsStaticExpr inFn (ps.take 2 ++ bound) body →
        evalFilter fuel env₁ inFn ls₁ ps body xs i = evalFilter fuel env₂ inFn ls₂ ps body xs i) ∧
      (∀ written base fs i, IsStaticExprFields inFn bound written →
        evalFields fuel env₁ inFn ls₁ written base fs i = evalFields fuel env₂ inFn ls₂ written base fs i) := by
  induction fuel with
  | zero =>
    intro _ _ _ _ _ _ _ _ _
    exact ⟨fun _ _ => rfl, fun _ _ => rfl, fun _ _ => rfl, fun _ _ _ _ _ => rfl,
      fun _ _ _ _ _ => rfl, fun _ _ _ _ _ => rfl⟩
  | succ fuel ih =>
    intro env₁ env₂ hp hfns inFn bound ls₁ ls₂ hba
    have hE := fun {i b l₁ l₂} ha e he => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).1 e he
    have hL := fun {i b l₁ l₂} ha es hes => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).2.1 es hes
    have hD := fun {i b l₁ l₂} ha es hes => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).2.2.1 es hes
    have hM := fun {i b l₁ l₂} ha ps body xs k hb => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).2.2.2.1 ps body xs k hb
    have hF := fun {i b l₁ l₂} ha ps body xs k hb => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).2.2.2.2.1 ps body xs k hb
    have hR := fun {i b l₁ l₂} ha w base fs k hw => (ih hp hfns (inFn := i) (bound := b) (ls₁ := l₁) (ls₂ := l₂) ha).2.2.2.2.2 w base fs k hw
    have hfield : ∀ s f, env₁.fieldIndex s f = env₂.fieldIndex s f := fun s f => by simp [Env.fieldIndex, Env.shape, hp]
    have hshape : ∀ s, env₁.shape s = env₂.shape s := fun s => by simp [Env.shape, hp]
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro e he
      cases e with
      | num _ | str _ | bool _ | none | arrow _ _ | named _ _ => rfl
      | var x =>
        cases inFn with
        | true =>
          simp only [ScopeAgree, ite_true] at hba
          subst hba; rfl
        | false =>
          have hxb : x ∈ bound := he.resolve_left (by decide)
          obtain ⟨v, h1, h2⟩ := hba x hxb
          simp [eval, h1, h2]
      | list items => simp only [eval, hL hba items he]
      | some e => simp only [eval, hE hba e he]
      | template parts => simp only [eval, hD hba parts he]
      | member e _ => simp only [eval, hE hba e he, hfield]
      | unary op e => cases op <;> simp only [eval, hE hba e he]
      | binary op a b => obtain ⟨ha, hb⟩ := he; cases op <;> simp only [eval, hE hba a ha, hE hba b hb]
      | ternary c a b => obtain ⟨hc, ha, hb⟩ := he; simp only [eval, hE hba c hc, hE hba a ha, hE hba b hb]
      | typed e _ => exact hE hba e he
      | matchOpt s x a b =>
        obtain ⟨hs, ha, hb⟩ := he
        simp only [eval, hE hba s hs]
        cases eval fuel env₂ inFn ls₂ s with
        | error _ => rfl
        | ok v =>
          cases v with
          | some w => exact hE (hba.cons x w) a ha
          | none => exact hE hba b hb
          | _ => rfl
      | letE x v body =>
        obtain ⟨hv, hb⟩ := he
        simp only [eval, hE hba v hv]
        cases eval fuel env₂ inFn ls₂ v with
        | error _ => rfl
        | ok w => exact hE (hba.cons x w) body hb
      | record shape base fields =>
        rw [IsStaticExpr.eq_def] at he; dsimp only at he
        obtain ⟨hb, hfs⟩ := he
        simp only [eval, hshape, bind, Except.bind, pure, Except.pure]
        cases base with
        | none =>
          dsimp only
          cases env₂.shape shape with
          | none => rfl
          | some decl => simp only [Option.elim, hR hba fields Option.none decl.fields 0 hfs]
        | some b =>
          dsimp only
          rw [hE hba b hb]
          cases eval fuel env₂ inFn ls₂ b with
          | error _ => rfl
          | ok v =>
            cases v with
            | record _ fs =>
              cases env₂.shape shape with
              | none => rfl
              | some decl => simp only [Option.elim, hR hba fields (Option.some fs) decl.fields 0 hfs]
            | _ => rfl
      | call name args =>
        dsimp only [IsStaticExpr] at he
        obtain ⟨himp, hargs⟩ := he
        obtain ⟨hnow, hpend, hfail, hfailure, hcurr⟩ := impure_parts himp
        simp only [eval, hp, bind, Except.bind]
        cases hfd : env₂.prog.fns.find? (·.name == name) with
        | some fd =>
          dsimp only
          have hbody : IsStaticExpr true [] fd.body := hfns fd (hp ▸ List.mem_of_find?_eq_some hfd)
          rw [hL hba args hargs]
          cases evalList fuel env₂ inFn ls₂ args with
          | error _ => rfl
          | ok vs => exact hE (i := true) (b := []) rfl fd.body hbody
        | none =>
          dsimp only
          split
          · next l ps body =>
            rw [hE hba l hargs.1]
            cases eval fuel env₂ inFn ls₂ l with
            | error _ => rfl
            | ok v =>
              dsimp only
              cases v.asList with
              | error _ => rfl
              | ok xs => dsimp only; rw [hM hba ps body xs 0 hargs.2.1]
          · next l ps body =>
            rw [hE hba l hargs.1]
            cases eval fuel env₂ inFn ls₂ l with
            | error _ => rfl
            | ok v =>
              dsimp only
              cases v.asList with
              | error _ => rfl
              | ok xs => dsimp only; rw [hF hba ps body xs 0 hargs.2.1]
          · next l ps body dir =>
            rw [hE hba l hargs.1]
            cases eval fuel env₂ inFn ls₂ l with
            | error _ => rfl
            | ok v =>
              dsimp only
              cases v.asList with
              | error _ => rfl
              | ok xs => dsimp only; rw [hM hba ps body xs 0 hargs.2.1]
          · exact absurd rfl hpend
          · exact absurd rfl hfail
          · exact absurd rfl hfailure
          · exact absurd rfl hcurr
          · rw [hL hba args hargs]
            cases evalList fuel env₂ inFn ls₂ args with
            | error _ => rfl
            | ok vs => exact stdlib_env_invariant hp hnow vs
    · intro es hes
      cases es with
      | nil => rfl
      | cons e rest => obtain ⟨he, hrest⟩ := hes; simp only [evalList, hE hba e he, hL hba rest hrest]
    · intro es hes
      cases es with
      | nil => rfl
      | cons e rest => obtain ⟨he, hrest⟩ := hes; simp only [evalDisplays, hE hba e he, hD hba rest hrest]
    · intro ps body xs i hb
      cases xs with
      | nil => rfl
      | cons x rest => simp only [evalMap, hE (hba.bindParams ps x i) body hb, hM hba ps body rest (i + 1) hb]
    · intro ps body xs i hb
      cases xs with
      | nil => rfl
      | cons x rest => simp only [evalFilter, hE (hba.bindParams ps x i) body hb, hF hba ps body rest (i + 1) hb]
    · intro written base fs i hw
      cases fs with
      | nil => rfl
      | cons f rest =>
        simp only [evalFields, hR hba written base rest (i + 1) hw]
        cases hl : lookupField f.name written with
        | none => rfl
        | some e => simp only [hE hba e (lookupField_static hw hl)]

/-! ## Static view subtrees -/

mutual
/-- A Contract view subtree with an empty read set, empty event-handler set,
no dynamic control-flow/iteration regions (`when`, `each`, `matchN`), and no
tab-panel suspension hooks (`tabProps props = []`). -/
def IsStaticSubtree : Node → Prop
  | .element _ pos props handlers children =>
    handlers = [] ∧
      tabProps props = [] ∧
      IsStaticExprList false [] pos ∧
      IsStaticExprFields false [] props ∧
      IsStaticSubtreeList children
  | .when .. | .each .. | .matchN .. => False

def IsStaticSubtreeList : List Node → Prop
  | [] => True
  | n :: rest => IsStaticSubtree n ∧ IsStaticSubtreeList rest
end

private theorem no_role_of_tabProps_nil {props : List (String × Expr)} (h : tabProps props = []) :
    lookupField "role" props = .none := by
  induction props with
  | nil => rfl
  | cons hd tl ih =>
    rcases hd with ⟨name, _⟩
    simp only [tabProps, List.filter_cons] at h
    by_cases hrole : name = "role"
    · subst hrole; simp at h
    · have hne : ("role" == name) = false := beq_false_of_ne (Ne.symm hrole)
      simp only [lookupField, hne]
      split at h
      · cases h
      · exact ih h

private theorem elementNavigation_of_tabProps_nil (fuel : Nat) (env : Env) (ls : Locals)
    (tabs : TabCx) {props : List (String × Expr)} (h : tabProps props = []) :
    ∃ nav, elementNavigation fuel env ls tabs props = .ok nav ∧ nav.rendersChildren = true := by
  refine ⟨tabs.element props [], ?_, ?_⟩
  · simp [elementNavigation, h, pure, Except.pure, bind, Except.bind]
  · simp [TabInfo.rendersChildren, TabCx.element, no_role_of_tabProps_nil h]

private theorem map_window_static (f : Node → Node)
    (hf : ∀ tag pos props hs kids, f (.element tag pos props hs kids) = .element tag pos props hs kids)
    {children : List Node} (h : IsStaticSubtreeList children) :
    children.map f = children := by
  induction children with
  | nil => rfl
  | cons n rest ih =>
    obtain ⟨hn, hrest⟩ := h
    cases n with
    | element tag pos props hs kids => simp [hf, ih hrest]
    | when _ _ _ _ | each _ _ _ _ _ _ | matchN _ _ _ _ _ => exact False.elim hn

private theorem if_map_window_static (cond : Bool) (f : Node → Node)
    (hf : ∀ tag pos props hs kids, f (.element tag pos props hs kids) = .element tag pos props hs kids)
    {children : List Node} (h : IsStaticSubtreeList children) :
    (if cond = true then children.map f else children) = children := by
  rw [map_window_static f hf h, ite_self]

private theorem elementText_env_invariant (fuel : Nat) {env₁ env₂ : Env}
    (hp : env₁.prog = env₂.prog) (hfns : PureProgramFns env₁.prog)
    (ls₁ ls₂ : Locals) (tag : String) {pos : List Expr} (hpos : IsStaticExprList false [] pos) :
    elementText fuel env₁ ls₁ tag pos = elementText fuel env₂ ls₂ tag pos := by
  cases pos with
  | nil => rfl
  | cons e _ =>
    simp only [elementText]
    split
    · have := (eval_static_env_invariant fuel hp hfns (ScopeAgree.nil ls₁ ls₂)).1 e hpos.1
      simp [this]
    · rfl

private theorem elementTestId_env_invariant (fuel : Nat) {env₁ env₂ : Env}
    (hp : env₁.prog = env₂.prog) (hfns : PureProgramFns env₁.prog)
    (ls₁ ls₂ : Locals) {props : List (String × Expr)} (hprops : IsStaticExprFields false [] props) :
    elementTestId fuel env₁ ls₁ props = elementTestId fuel env₂ ls₂ props := by
  simp only [elementTestId]
  cases hl : lookupField "testId" props with
  | none => rfl
  | some e =>
    have := (eval_static_env_invariant fuel hp hfns (ScopeAgree.nil ls₁ ls₂)).1 e (lookupField_static hprops hl)
    simp [this]

/-- Rendering a static subtree is monotonic in fuel whenever it succeeds. -/
theorem static_subtree_render_mono (f₁ : Nat) :
    ∀ {f₂ : Nat} (_ : f₁ ≤ f₂) (cx : RenderCx) (ls : Locals) (ns : List Node)
      (live : RowStore) (vs : List VNode) (live' : RowStore),
      IsStaticSubtreeList ns →
      render f₁ cx ls ns live = .ok (vs, live') →
      render f₂ cx ls ns live = .ok (vs, live') := by
  induction f₁ with
  | zero => intro _ _ _ _ _ _ _ _ _ h; cases h
  | succ f₁ ih =>
    intro f₂ hle cx ls ns live vs live' hns hren
    cases f₂ with
    | zero => omega
    | succ f₂ =>
      have hle' : f₁ ≤ f₂ := Nat.le_of_succ_le_succ hle
      cases ns with
      | nil => cases hren; rfl
      | cons n rest =>
        obtain ⟨hn, hrest⟩ := hns
        cases n with
        | when _ _ _ _ | each _ _ _ _ _ _ | matchN _ _ _ _ _ => exact False.elim hn
        | element tag pos props hs children =>
          obtain ⟨rfl, htab, _, _, hkids⟩ := hn
          obtain ⟨nav₁, hnav₁, hopen₁⟩ := elementNavigation_of_tabProps_nil f₁ cx.env ls cx.tabs htab
          obtain ⟨nav₂, hnav₂, hopen₂⟩ := elementNavigation_of_tabProps_nil f₂ cx.env ls cx.tabs htab
          have hnavEq : nav₁ = nav₂ := by
            simp only [elementNavigation, htab, List.mapM_nil, pure, Except.pure, bind, Except.bind,
              List.filterMap_nil, Except.ok.injEq] at hnav₁ hnav₂
            exact hnav₁.symm.trans hnav₂
          simp only [render, bind, Except.bind, pure, Except.pure, hnav₁, hnav₂, hopen₁, hopen₂,
            ite_true] at hren ⊢
          rw [if_map_window_static _ _ (fun _ _ _ _ _ => rfl) hkids] at hren ⊢
          cases htxt : elementText f₁ cx.env ls tag pos with
          | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
          | ok _ =>
            rw [htxt] at hren; dsimp only at hren; rw [elementText_mono hle' htxt]; dsimp only
            cases htid : elementTestId f₁ cx.env ls props with
            | error _ => rw [htid] at hren; dsimp only at hren; cases hren
            | ok _ =>
              rw [htid] at hren; dsimp only at hren; rw [elementTestId_mono hle' htid]; dsimp only
              cases hk : render f₁ { cx with tabs := cx.tabs.children props } ls children live with
              | error _ => rw [hk] at hren; dsimp only at hren; cases hren
              | ok kl =>
                rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren; rw [ih hle' _ _ _ _ _ _ hkids hk]; dsimp only
                cases hm : render f₁ { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; rw [ih hle' _ _ _ _ _ _ hrest hm]; dsimp only
                  cases hren; subst hnavEq; rfl

/-- Rendering a static subtree leaves `RowStore` unchanged and attaches zero
event handlers anywhere in the produced `VNode` tree. -/
theorem static_subtree_rowstore_and_handlers (fuel : Nat) :
    ∀ (cx : RenderCx) (ls : Locals) (ns : List Node) (live : RowStore) (vs : List VNode) (live' : RowStore),
      IsStaticSubtreeList ns →
      render fuel cx ls ns live = .ok (vs, live') →
      live' = live ∧ HasNoHandlersList vs := by
  induction fuel with
  | zero => intro _ _ _ _ _ _ _ h; cases h
  | succ fuel ih =>
    intro cx ls ns live vs live' hns hren
    cases ns with
    | nil => cases hren; exact ⟨rfl, fun _ hm => nomatch hm⟩
    | cons n rest =>
      obtain ⟨hn, hrest⟩ := hns
      cases n with
      | when _ _ _ _ | each _ _ _ _ _ _ | matchN _ _ _ _ _ => exact False.elim hn
      | element tag pos props hs children =>
        obtain ⟨rfl, htab, _, _, hkids⟩ := hn
        obtain ⟨nav, hnav, hopen⟩ := elementNavigation_of_tabProps_nil fuel cx.env ls cx.tabs htab
        simp only [render, bind, Except.bind, pure, Except.pure, hnav, hopen, ite_true] at hren
        rw [if_map_window_static _ _ (fun _ _ _ _ _ => rfl) hkids] at hren
        cases htxt : elementText fuel cx.env ls tag pos with
        | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
        | ok _ =>
          rw [htxt] at hren; dsimp only at hren
          cases htid : elementTestId fuel cx.env ls props with
          | error _ => rw [htid] at hren; dsimp only at hren; cases hren
          | ok _ =>
            rw [htid] at hren; dsimp only at hren
            cases hk : render fuel { cx with tabs := cx.tabs.children props } ls children live with
            | error _ => rw [hk] at hren; dsimp only at hren; cases hren
            | ok kl =>
              rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
              obtain ⟨hlive1, hno1⟩ := ih _ _ _ _ _ _ hkids hk
              rw [hlive1] at hren
              cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live with
              | error _ => rw [hm] at hren; dsimp only at hren; cases hren
              | ok ml =>
                rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                obtain ⟨hlive2, hno2⟩ := ih _ _ _ _ _ _ hrest hm
                refine ⟨hlive2, fun v hv => ?_⟩
                simp only [List.cons_append, List.nil_append, List.mem_cons] at hv
                rcases hv with rfl | hvm
                · rw [HasNoHandlers]; exact ⟨rfl, hno1⟩
                · exact hno2 v hvm

/-- **Static Subtree Environment Invariance:**
Any Contract view subtree with an empty read set and empty event-handler set
(`IsStaticSubtreeList ns`) evaluates to the exact same observable rendered tree
(`renderProjection`) across all reachable environments sharing `prog`, all local
scopes, all row stores, and all tab contexts, while leaving `live` unchanged. -/
theorem static_subtree_env_invariant (fuel : Nat) :
    ∀ {cx₁ cx₂ : RenderCx} (_ : cx₁.env.prog = cx₂.env.prog) (_ : PureProgramFns cx₁.env.prog)
      (ls₁ ls₂ : Locals) (ns : List Node) (live₁ live₂ : RowStore),
      IsStaticSubtreeList ns →
      match render fuel cx₁ ls₁ ns live₁, render fuel cx₂ ls₂ ns live₂ with
      | .ok (vs₁, l₁), .ok (vs₂, l₂) =>
        renderProjection vs₁ = renderProjection vs₂ ∧ l₁ = live₁ ∧ l₂ = live₂
      | .error e₁, .error e₂ => e₁ = e₂
      | _, _ => False := by
  induction fuel with
  | zero => intro _ _ _ _ _ _ _ _ _ _; simp [render]
  | succ fuel ih =>
    intro cx₁ cx₂ hp hfns ls₁ ls₂ ns live₁ live₂ hns
    cases ns with
    | nil => simp [render, renderProjection]
    | cons n rest =>
      obtain ⟨hn, hrest⟩ := hns
      cases n with
      | when _ _ _ _ | each _ _ _ _ _ _ | matchN _ _ _ _ _ => exact False.elim hn
      | element tag pos props hs children =>
        obtain ⟨rfl, htab, hpos, hprops, hkids⟩ := hn
        have htxt := elementText_env_invariant fuel hp hfns ls₁ ls₂ tag hpos
        have htid := elementTestId_env_invariant fuel hp hfns ls₁ ls₂ hprops
        obtain ⟨nav₁, hnav₁, hopen₁⟩ := elementNavigation_of_tabProps_nil fuel cx₁.env ls₁ cx₁.tabs htab
        obtain ⟨nav₂, hnav₂, hopen₂⟩ := elementNavigation_of_tabProps_nil fuel cx₂.env ls₂ cx₂.tabs htab
        simp only [render, bind, Except.bind, pure, Except.pure, htxt, htid, hnav₁, hnav₂,
          hopen₁, hopen₂, ite_true]
        rw [if_map_window_static _ _ (fun _ _ _ _ _ => rfl) hkids]
        cases elementText fuel cx₂.env ls₂ tag pos with
        | error _ => rfl
        | ok _ =>
          dsimp only
          cases elementTestId fuel cx₂.env ls₂ props with
          | error _ => rfl
          | ok _ =>
            dsimp only
            have hk_ih := ih (cx₁ := { cx₁ with tabs := cx₁.tabs.children props })
              (cx₂ := { cx₂ with tabs := cx₂.tabs.children props }) hp hfns ls₁ ls₂ children live₁ live₂ hkids
            cases hk₁ : render fuel { cx₁ with tabs := cx₁.tabs.children props } ls₁ children live₁ with
            | error e₁ =>
              cases hk₂ : render fuel { cx₂ with tabs := cx₂.tabs.children props } ls₂ children live₂ with
              | error e₂ => dsimp only; simp only [hk₁, hk₂] at hk_ih; exact hk_ih
              | ok _ => simp only [hk₁, hk₂] at hk_ih
            | ok kl₁ =>
              rcases kl₁ with ⟨kids₁, l₁⟩
              cases hk₂ : render fuel { cx₂ with tabs := cx₂.tabs.children props } ls₂ children live₂ with
              | error _ => simp only [hk₁, hk₂] at hk_ih
              | ok kl₂ =>
                rcases kl₂ with ⟨kids₂, l₂⟩
                simp only [hk₁, hk₂] at hk_ih
                rcases hk_ih with ⟨hkproj, hl1, hl2⟩
                dsimp only
                rw [hl1, hl2]
                have hm_ih := ih (cx₁ := { cx₁ with tabs := cx₁.tabs.next })
                  (cx₂ := { cx₂ with tabs := cx₂.tabs.next }) hp hfns ls₁ ls₂ rest live₁ live₂ hrest
                cases hm₁ : render fuel { cx₁ with tabs := cx₁.tabs.next } ls₁ rest live₁ with
                | error e₁ =>
                  cases hm₂ : render fuel { cx₂ with tabs := cx₂.tabs.next } ls₂ rest live₂ with
                  | error e₂ => dsimp only; simp only [hm₁, hm₂] at hm_ih; exact hm_ih
                  | ok _ => simp only [hm₁, hm₂] at hm_ih
                | ok ml₁ =>
                  rcases ml₁ with ⟨more₁, ml₁'⟩
                  cases hm₂ : render fuel { cx₂ with tabs := cx₂.tabs.next } ls₂ rest live₂ with
                  | error _ => simp only [hm₁, hm₂] at hm_ih
                  | ok ml₂ =>
                    rcases ml₂ with ⟨more₂, ml₂'⟩
                    simp only [hm₁, hm₂] at hm_ih
                    rcases hm_ih with ⟨hmproj, hml1, hml2⟩
                    dsimp only
                    refine ⟨?_, hml1, hml2⟩
                    simp only [renderProjection, List.cons_append, List.nil_append, List.map_cons,
                      VNode.rendered] at hkproj hmproj ⊢
                    rw [hkproj, hmproj]

/-- Cross-fuel corollary: whenever a static subtree succeeds in two reachable
environments (even at different fuel bounds), it produces the identical
`renderProjection` and leaves both `RowStore`s unchanged. -/
theorem static_subtree_env_invariant_ok {f₁ f₂ : Nat} {cx₁ cx₂ : RenderCx}
    (hp : cx₁.env.prog = cx₂.env.prog) (hfns : PureProgramFns cx₁.env.prog)
    {ls₁ ls₂ : Locals} {ns : List Node} {live₁ live₂ l₁ l₂ : RowStore} {vs₁ vs₂ : List VNode}
    (hns : IsStaticSubtreeList ns)
    (h₁ : render f₁ cx₁ ls₁ ns live₁ = .ok (vs₁, l₁))
    (h₂ : render f₂ cx₂ ls₂ ns live₂ = .ok (vs₂, l₂)) :
    renderProjection vs₁ = renderProjection vs₂ ∧ l₁ = live₁ ∧ l₂ = live₂ := by
  let f := max f₁ f₂
  have hm₁ := static_subtree_render_mono f₁ (Nat.le_max_left f₁ f₂) cx₁ ls₁ ns live₁ vs₁ l₁ hns h₁
  have hm₂ := static_subtree_render_mono f₂ (Nat.le_max_right f₁ f₂) cx₂ ls₂ ns live₂ vs₂ l₂ hns h₂
  have hinv := static_subtree_env_invariant f hp hfns ls₁ ls₂ ns live₁ live₂ hns
  rw [hm₁, hm₂] at hinv
  exact hinv

/-! ## O(1) static subtree omission and served HTML adoption refinement -/

/-- Lift a served or cached `RenderedNode` into a handler-free `VNode` in O(1)
without evaluating any expression or touching `RowStore`. -/
def adoptRendered (rows : List RowId) : RenderedNode → VNode
  | { tag, testId, text, control, windowed, children } =>
    { tag, testId, text, handlers := [], locals := [], control, windowed,
      navigation := {}, rows, children := children.map (adoptRendered rows) }

mutual
theorem adoptRendered_projection (rows : List RowId) :
    ∀ r : RenderedNode, (adoptRendered rows r).rendered = r
  | { tag, testId, text, control, windowed, children } => by
    simp only [adoptRendered, VNode.rendered, List.map_map]
    exact congrArg (RenderedNode.mk tag testId text control windowed)
      (adoptRendered_projection_list rows children)

theorem adoptRendered_projection_list (rows : List RowId) :
    ∀ cs : List RenderedNode, cs.map (VNode.rendered ∘ adoptRendered rows) = cs
  | [] => rfl
  | c :: cs => by
    simp only [List.map_cons, Function.comp_apply, adoptRendered_projection rows c,
      adoptRendered_projection_list rows cs]
end

/-- A served/cached static subtree lookup table: maps a static view node to its
pre-rendered observable tree (served by SSR or detached into the client cache). -/
abbrev StaticCache := Node → Option RenderedNode

/-- A static cache is valid for `prog` when every cached entry is a genuine
static subtree whose cached `RenderedNode` matches rendering that node in some
reference (SSR) environment `cx₀` of `prog`. -/
def StaticCacheValid (prog : Program) (served : StaticCache) : Prop :=
  ∀ n r, served n = .some r →
    IsStaticSubtree n ∧
      ∃ f₀ cx₀ ls₀ live₀ vs₀,
        cx₀.env.prog = prog ∧
        render f₀ cx₀ ls₀ [n] live₀ = .ok (vs₀, live₀) ∧
        renderProjection vs₀ = [r]

/-- Client rendering with O(1) static subtree adoption: whenever a node is
present in `served`, it is adopted directly in O(1) without re-evaluating its
props or descendants; every non-static node runs the normal eager renderer. -/
def renderWithStaticOmission (served : StaticCache) :
    Nat → RenderCx → Locals → List Node → RowStore → Result (List VNode × RowStore)
  | 0, _, _, _, _ => .error outOfFuel
  | _ + 1, _, _, [], live => .ok ([], live)
  | fuel + 1, cx, ls, n :: rest, live => do
    let (here, live) ← (match served n with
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
          | .bool true => renderArmOpt served fuel { cx with enterFrame := {} } ls tag 0 thn live
          | .bool false => renderArmOpt served fuel { cx with enterFrame := {} } ls tag 1 els live
          | _ => .error (.type "`when` on a value that is not a bool")
        | .matchN tag s x sm nn => do
          match ← eval fuel cx.env false ls s with
          | .some v =>
            renderArmOpt served fuel { cx with enterFrame := { bound := some v } } ((x, v) :: ls) tag 0 sm live
          | .none => renderArmOpt served fuel { cx with enterFrame := {} } ls tag 1 nn live
          | _ => .error (.type "`match` on a value that is not an option")
        | .each tag x ix list key body => do
          let items ← (← eval fuel cx.env false ls list).asList
          renderRowsOpt served fuel cx ls tag x ix key body items 0 [] live)
    let (more, live) ← renderWithStaticOmission served fuel { cx with tabs := cx.tabs.next } ls rest live
    pure (here ++ more, live)
where
  renderArmOpt (served : StaticCache) :
      Nat → RenderCx → Locals → Nat → Nat → List Node → RowStore → Result (List VNode × RowStore)
    | 0, _, _, _, _, _, _ => .error outOfFuel
    | fuel + 1, cx, ls, tag, arm, body, live => do
      let id : RowId := (cx.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]
      let slots ← render.armSlots fuel cx ls id (tag, arm)
      let slots ← settleOwned fuel cx.oracle cx.env ls (tag, arm) slots
      let cx' : RenderCx := { cx with
        env := Env.withOwned { cx.env with rows := slots ++ cx.env.rows }, rows := id :: cx.rows,
        tabs := cx.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
      renderWithStaticOmission served fuel cx' ls body (recordInstance cx.env.prog live id slots cx.enterFrame)
  renderRowsOpt (served : StaticCache) :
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
      let (vs, live) ← renderWithStaticOmission served fuel cx' ls' body
        (recordInstance cx.env.prog live id slots frame)
      let (more, live) ← renderRowsOpt served fuel cx ls tag x ix key body items (i + 1) (seen ++ [k]) live
      pure (vs ++ more, live)

private theorem render_cons_split_static {fuel : Nat} {cx : RenderCx} {ls : Locals}
    {n : Node} {rest : List Node} {live : RowStore} {vs : List VNode} {live' : RowStore}
    (hstat : IsStaticSubtree n)
    (hren : render (fuel + 1) cx ls (n :: rest) live = .ok (vs, live')) :
    ∃ v more,
      vs = v :: more ∧
      render (fuel + 2) cx ls [n] live = .ok ([v], live) ∧
      render fuel { cx with tabs := cx.tabs.next } ls rest live = .ok (more, live') := by
  cases n with
  | when _ _ _ _ | each _ _ _ _ _ _ | matchN _ _ _ _ _ => exact False.elim hstat
  | element tag pos props hs children =>
    obtain ⟨rfl, htab, _, _, hkids⟩ := hstat
    obtain ⟨nav, hnav, hopen⟩ := elementNavigation_of_tabProps_nil fuel cx.env ls cx.tabs htab
    obtain ⟨nav', hnav', hopen'⟩ := elementNavigation_of_tabProps_nil (fuel + 1) cx.env ls cx.tabs htab
    have hnavEq : nav = nav' := by
      simp only [elementNavigation, htab, List.mapM_nil, pure, Except.pure, bind, Except.bind,
        List.filterMap_nil, Except.ok.injEq] at hnav hnav'
      exact hnav.symm.trans hnav'
    simp only [render, bind, Except.bind, pure, Except.pure, hnav, hopen, ite_true] at hren
    rw [if_map_window_static _ _ (fun _ _ _ _ _ => rfl) hkids] at hren
    cases htxt : elementText fuel cx.env ls tag pos with
    | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
    | ok text =>
      rw [htxt] at hren; dsimp only at hren
      cases htid : elementTestId fuel cx.env ls props with
      | error _ => rw [htid] at hren; dsimp only at hren; cases hren
      | ok testId =>
        rw [htid] at hren; dsimp only at hren
        cases hk : render fuel { cx with tabs := cx.tabs.children props } ls children live with
        | error _ => rw [hk] at hren; dsimp only at hren; cases hren
        | ok kl =>
          rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
          obtain ⟨hlive1, _⟩ := static_subtree_rowstore_and_handlers fuel _ _ _ _ _ _ hkids hk
          rw [hlive1] at hren
          cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live with
          | error _ => rw [hm] at hren; dsimp only at hren; cases hren
          | ok ml =>
            rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
            refine ⟨{ tag, testId, text, handlers := [], locals := ls, rows := cx.rows,
                      control := elementControl tag props, windowed := tag == "#window",
                      navigation := nav, children := kids }, more, rfl, ?_, rfl⟩
            simp only [render, bind, Except.bind, pure, Except.pure, hnav', hopen', ite_true]
            rw [if_map_window_static _ _ (fun _ _ _ _ _ => rfl) hkids]
            rw [elementText_mono (Nat.le_succ fuel) htxt, elementTestId_mono (Nat.le_succ fuel) htid,
              static_subtree_render_mono fuel (Nat.le_succ fuel) _ _ _ _ _ _ hkids hk]
            subst hnavEq; simp [hlive1]

/-- **Static Subtree Omission Refines Eager Evaluation:**
For any valid served static-subtree cache, whenever eager `render` succeeds on a
view, `renderWithStaticOmission` succeeds with the identical observable rendered
tree (`renderProjection`) and the identical live `RowStore`, while skipping all
re-evaluation of cached static subtrees in O(1). -/
theorem static_subtree_omission_refines_eager (served : StaticCache) :
    ∀ (fuel : Nat) (cx : RenderCx) (ls : Locals) (ns : List Node)
      (live : RowStore) (vs_eager : List VNode) (live_eager : RowStore),
      PureProgramFns cx.env.prog →
      StaticCacheValid cx.env.prog served →
      render fuel cx ls ns live = .ok (vs_eager, live_eager) →
      ∃ vs_opt,
        renderWithStaticOmission served fuel cx ls ns live = .ok (vs_opt, live_eager) ∧
        renderProjection vs_opt = renderProjection vs_eager := by
  intro fuel
  refine Nat.strongRecOn fuel ?_
  intro fuel ih cx ls ns live vs_eager live_eager hfns hvalid hren
  cases fuel with
  | zero => cases hren
  | succ fuel =>
    have ihArm : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag arm : Nat) (body : List Node) (live' : RowStore) (vs' : List VNode) (l' : RowStore),
        PureProgramFns cx'.env.prog → StaticCacheValid cx'.env.prog served →
        render.renderArm f cx' ls' tag arm body live' = .ok (vs', l') →
        ∃ vs_opt,
          renderWithStaticOmission.renderArmOpt served f cx' ls' tag arm body live' = .ok (vs_opt, l') ∧
          renderProjection vs_opt = renderProjection vs' := by
      intro f hf cx' ls' tag arm body live' vs' l' hfns' hvalid' harm
      cases f with
      | zero => cases harm
      | succ f =>
        simp only [render.renderArm, bind, Except.bind] at harm
        simp only [renderWithStaticOmission.renderArmOpt, bind, Except.bind]
        cases hsl : render.armSlots f cx' ls' ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) (tag, arm) with
        | error _ => rw [hsl] at harm; dsimp only at harm; cases harm
        | ok slots =>
          rw [hsl] at harm; dsimp only at harm ⊢
          cases hso : settleOwned f cx'.oracle cx'.env ls' (tag, arm) slots with
          | error _ => rw [hso] at harm; dsimp only at harm; cases harm
          | ok slots' =>
            rw [hso] at harm; dsimp only at harm ⊢
            exact ih f (by omega)
              { cx' with
                env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                rows := ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) :: cx'.rows,
                tabs := cx'.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
              ls' body (recordInstance cx'.env.prog live' ((cx'.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]) slots' cx'.enterFrame)
              vs' l' hfns' hvalid' harm
    have ihRows : ∀ {f : Nat} (_ : f ≤ fuel) (cx' : RenderCx) (ls' : Locals)
        (tag : Nat) (x : String) (ix : Option String) (key : Expr) (body : List Node)
        (items : List Value) (i : Nat) (seen : List Value) (live' : RowStore) (vs' : List VNode) (l' : RowStore),
        PureProgramFns cx'.env.prog → StaticCacheValid cx'.env.prog served →
        render.renderRows f cx' ls' tag x ix key body items i seen live' = .ok (vs', l') →
        ∃ vs_opt,
          renderWithStaticOmission.renderRowsOpt served f cx' ls' tag x ix key body items i seen live' = .ok (vs_opt, l') ∧
          renderProjection vs_opt = renderProjection vs' := by
      intro f
      induction f with
      | zero => intro _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ hrows; cases hrows
      | succ f ihR =>
        intro hf cx' ls' tag x ix key body items i seen live' vs' l' hfns' hvalid' hrows
        cases items with
        | nil => cases hrows; exact ⟨[], rfl, rfl⟩
        | cons item rest =>
          simp only [render.renderRows, bind, Except.bind, pure, Except.pure] at hrows
          simp only [renderWithStaticOmission.renderRowsOpt, bind, Except.bind, pure, Except.pure]
          cases ix <;>
          · dsimp only at hrows ⊢
            cases hkv : eval f cx'.env false _ key with
            | error _ => rw [hkv] at hrows; dsimp only at hrows; cases hrows
            | ok kv =>
              rw [hkv] at hrows; dsimp only at hrows ⊢
              cases hk : rowKey kv with
              | error _ => rw [hk] at hrows; dsimp only at hrows; cases hrows
              | ok k =>
                rw [hk] at hrows; dsimp only at hrows ⊢
                cases hsl : render.armSlots f cx' _ ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) (tag, 0) with
                | error _ => rw [hsl] at hrows; dsimp only at hrows; cases hrows
                | ok slots =>
                  rw [hsl] at hrows; dsimp only at hrows ⊢
                  cases hso : settleOwned f cx'.oracle cx'.env _ (tag, 0) slots with
                  | error _ => rw [hso] at hrows; dsimp only at hrows; cases hrows
                  | ok slots' =>
                    rw [hso] at hrows; dsimp only at hrows ⊢
                    cases hb : render f { cx' with
                        env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                        rows := ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cx'.rows,
                        tabs := cx'.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                        _ body (recordInstance cx'.env.prog live'
                          ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                          slots' { item := some item, index := some i }) with
                    | error _ => rw [hb] at hrows; dsimp only at hrows; cases hrows
                    | ok bl =>
                      rcases bl with ⟨vsb, live1⟩; rw [hb] at hrows; dsimp only at hrows
                      obtain ⟨vsb_opt, hb_opt, hproj_b⟩ := ih f (by omega)
                        { cx' with
                          env := Env.withOwned { cx'.env with rows := slots' ++ cx'.env.rows },
                          rows := ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)]) :: cx'.rows,
                          tabs := cx'.tabs.enter k (seen.filter (Value.same k ·)).length, enterFrame := {} }
                        _ body
                        (recordInstance cx'.env.prog live'
                          ((cx'.rows.head?.getD []) ++ [(tag, k, (seen.filter (Value.same k ·)).length)])
                          slots' { item := some item, index := some i })
                        vsb live1 hfns' hvalid' hb
                      rw [hb_opt]; dsimp only
                      cases hmr : render.renderRows f cx' ls' tag x _ key body rest (i + 1) (seen ++ [k]) live1 with
                      | error _ => rw [hmr] at hrows; dsimp only at hrows; cases hrows
                      | ok ml =>
                        rcases ml with ⟨vsm, live2⟩; rw [hmr] at hrows; dsimp only at hrows; cases hrows
                        obtain ⟨vsm_opt, hm_opt, hproj_m⟩ := ihR (by omega) cx' ls' tag x _ key body rest (i + 1) (seen ++ [k]) live1 vsm l' hfns' hvalid' hmr
                        rw [hm_opt]; dsimp only
                        exact ⟨vsb_opt ++ vsm_opt, rfl, by simp only [renderProjection, List.map_append] at hproj_b hproj_m ⊢; rw [hproj_b, hproj_m]⟩
    have combineRest : ∀ {rest : List Node} {vs1 vs1_opt more : List VNode} {live1 : RowStore},
        renderProjection vs1_opt = renderProjection vs1 →
        render fuel { cx with tabs := cx.tabs.next } ls rest live1 = .ok (more, live_eager) →
        ∃ more_opt,
          renderWithStaticOmission served fuel { cx with tabs := cx.tabs.next } ls rest live1 = .ok (more_opt, live_eager) ∧
          renderProjection (vs1_opt ++ more_opt) = renderProjection (vs1 ++ more) := by
      intro rest vs1 vs1_opt more live1 hp1 hm
      obtain ⟨more_opt, hm_opt, hmp⟩ := ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 more live_eager hfns hvalid hm
      exact ⟨more_opt, hm_opt, by simp only [renderProjection, List.map_append] at hp1 hmp ⊢; rw [hp1, hmp]⟩
    cases ns with
    | nil => cases hren; exact ⟨[], rfl, rfl⟩
    | cons n rest =>
      simp only [renderWithStaticOmission, bind, Except.bind, pure, Except.pure]
      cases hserv : served n with
      | some r =>
        dsimp only
        obtain ⟨hstat, f₀, cx₀, ls₀, live₀, vs₀, hp₀, hren₀, hproj₀⟩ := hvalid n r hserv
        obtain ⟨v, more, rfl, hsingle, hrest⟩ := render_cons_split_static hstat hren
        have hinv := static_subtree_env_invariant_ok (hp := hp₀) (hfns := hp₀ ▸ hfns)
          (hns := show IsStaticSubtreeList [n] from ⟨hstat, trivial⟩) hren₀ hsingle
        have hr_eq : r = v.rendered := List.cons.inj (hproj₀.symm.trans hinv.1) |>.1
        obtain ⟨more_opt, hmore_opt, hmore_proj⟩ :=
          ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live more live_eager hfns hvalid hrest
        rw [hmore_opt]
        exact ⟨adoptRendered cx.rows r :: more_opt, rfl, by simp only [renderProjection, List.map_cons, adoptRendered_projection, hr_eq]; exact congrArg (v.rendered :: ·) hmore_proj⟩
      | none =>
        dsimp only
        simp only [render, bind, Except.bind, pure, Except.pure] at hren
        cases n with
        | element tag pos props hs children =>
          dsimp only at hren ⊢
          cases htxt : elementText fuel cx.env ls tag pos with
          | error _ => rw [htxt] at hren; dsimp only at hren; cases hren
          | ok text =>
            rw [htxt] at hren; dsimp only at hren ⊢
            cases htid : elementTestId fuel cx.env ls props with
            | error _ => rw [htid] at hren; dsimp only at hren; cases hren
            | ok testId =>
              rw [htid] at hren; dsimp only at hren ⊢
              cases hnav : elementNavigation fuel cx.env ls cx.tabs props with
              | error _ => rw [hnav] at hren; dsimp only at hren; cases hren
              | ok navigation =>
                rw [hnav] at hren; dsimp only at hren ⊢
                by_cases hopen : navigation.rendersChildren = true
                · simp only [hopen, ite_true] at hren ⊢
                  generalize hkidsIn : (if (tag == "list" && match Option.map tabLiteral (lookupField "virtualized" props) with
                      | some (Expr.bool true) => true | _ => false) = true then
                      List.map (fun child => match child with | Node.each tag x index list key body => Node.element "#window" [] [] [] [child] | x => child) children
                      else children) = kidsIn at hren ⊢
                  cases hk : render fuel { cx with tabs := cx.tabs.children props } ls kidsIn live with
                  | error _ => rw [hk] at hren; dsimp only at hren; cases hren
                  | ok kl =>
                    rcases kl with ⟨kids, live1⟩; rw [hk] at hren; dsimp only at hren
                    obtain ⟨kids_opt, hk_opt, hk_proj⟩ :=
                      ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.children props } ls kidsIn live kids live1 hfns hvalid hk
                    rw [hk_opt]; dsimp only
                    cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                    | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                    | ok ml =>
                      rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                      obtain ⟨more_opt, hm_opt, hm_proj⟩ :=
                        ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live1 more live_eager hfns hvalid hm
                      rw [hm_opt]; dsimp only
                      refine ⟨{ tag, testId, text, handlers := hs, locals := ls, rows := cx.rows,
                                control := elementControl tag props, windowed := tag == "#window",
                                navigation, children := kids_opt } :: more_opt, rfl, ?_⟩
                      simp only [renderProjection, List.cons_append, List.nil_append, List.map_cons,
                        VNode.rendered] at hk_proj hm_proj ⊢
                      rw [hk_proj, hm_proj]
                · have hopenF : navigation.rendersChildren = false := Bool.eq_false_iff.mpr hopen
                  simp only [hopenF, Bool.false_eq_true, ↓reduceIte] at hren ⊢
                  cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    obtain ⟨more_opt, hm_opt, hm_proj⟩ :=
                      ih fuel (Nat.lt_succ_self fuel) { cx with tabs := cx.tabs.next } ls rest live more live_eager hfns hvalid hm
                    rw [hm_opt]; dsimp only
                    refine ⟨{ tag, testId, text, handlers := hs, locals := ls, rows := cx.rows,
                              control := elementControl tag props, windowed := tag == "#window",
                              navigation, children := [] } :: more_opt, rfl, ?_⟩
                    simp only [renderProjection, List.cons_append, List.nil_append, List.map_cons,
                      VNode.rendered] at hm_proj ⊢
                    rw [hm_proj]
        | when tag c thn els =>
          dsimp only at hren ⊢
          cases hc : eval fuel cx.env false ls c with
          | error _ => rw [hc] at hren; dsimp only at hren; cases hren
          | ok vc =>
            rw [hc] at hren; dsimp only at hren ⊢
            cases vc with
            | bool b =>
              cases b with
              | true =>
                dsimp only at hren ⊢
                cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 0 thn live with
                | error _ => rw [ha] at hren; dsimp only at hren; cases hren
                | ok al =>
                  rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                  obtain ⟨vs1_opt, ha_opt, ha_proj⟩ := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 0 thn live vs1 live1 hfns hvalid ha
                  rw [ha_opt]; dsimp only
                  cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    obtain ⟨more_opt, hm_opt, hproj⟩ := combineRest ha_proj hm
                    rw [hm_opt]; exact ⟨vs1_opt ++ more_opt, rfl, hproj⟩
              | false =>
                dsimp only at hren ⊢
                cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 els live with
                | error _ => rw [ha] at hren; dsimp only at hren; cases hren
                | ok al =>
                  rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                  obtain ⟨vs1_opt, ha_opt, ha_proj⟩ := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 els live vs1 live1 hfns hvalid ha
                  rw [ha_opt]; dsimp only
                  cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                  | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                  | ok ml =>
                    rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                    obtain ⟨more_opt, hm_opt, hproj⟩ := combineRest ha_proj hm
                    rw [hm_opt]; exact ⟨vs1_opt ++ more_opt, rfl, hproj⟩
            | _ => cases hren
        | matchN tag s x sm nn =>
          dsimp only at hren ⊢
          cases hs : eval fuel cx.env false ls s with
          | error _ => rw [hs] at hren; dsimp only at hren; cases hren
          | ok vs =>
            rw [hs] at hren; dsimp only at hren ⊢
            cases vs with
            | some w =>
              dsimp only at hren ⊢
              cases ha : render.renderArm fuel { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                obtain ⟨vs1_opt, ha_opt, ha_proj⟩ := ihArm (Nat.le_refl fuel) { cx with enterFrame := { bound := some w } } ((x, w) :: ls) tag 0 sm live vs1 live1 hfns hvalid ha
                rw [ha_opt]; dsimp only
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  obtain ⟨more_opt, hm_opt, hproj⟩ := combineRest ha_proj hm
                  rw [hm_opt]; exact ⟨vs1_opt ++ more_opt, rfl, hproj⟩
            | none =>
              dsimp only at hren ⊢
              cases ha : render.renderArm fuel { cx with enterFrame := {} } ls tag 1 nn live with
              | error _ => rw [ha] at hren; dsimp only at hren; cases hren
              | ok al =>
                rcases al with ⟨vs1, live1⟩; rw [ha] at hren; dsimp only at hren
                obtain ⟨vs1_opt, ha_opt, ha_proj⟩ := ihArm (Nat.le_refl fuel) { cx with enterFrame := {} } ls tag 1 nn live vs1 live1 hfns hvalid ha
                rw [ha_opt]; dsimp only
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  obtain ⟨more_opt, hm_opt, hproj⟩ := combineRest ha_proj hm
                  rw [hm_opt]; exact ⟨vs1_opt ++ more_opt, rfl, hproj⟩
            | _ => cases hren
        | each tag x ix list key body =>
          dsimp only at hren ⊢
          cases hl : eval fuel cx.env false ls list with
          | error _ => rw [hl] at hren; dsimp only at hren; cases hren
          | ok vl =>
            rw [hl] at hren; dsimp only at hren ⊢
            cases hitems : vl.asList with
            | error _ => rw [hitems] at hren; dsimp only at hren; cases hren
            | ok items =>
              rw [hitems] at hren; dsimp only at hren ⊢
              cases hr : render.renderRows fuel cx ls tag x ix key body items 0 [] live with
              | error _ => rw [hr] at hren; dsimp only at hren; cases hren
              | ok rl =>
                rcases rl with ⟨vs1, live1⟩; rw [hr] at hren; dsimp only at hren
                obtain ⟨vs1_opt, hr_opt, hr_proj⟩ := ihRows (Nat.le_refl fuel) cx ls tag x ix key body items 0 [] live vs1 live1 hfns hvalid hr
                rw [hr_opt]; dsimp only
                cases hm : render fuel { cx with tabs := cx.tabs.next } ls rest live1 with
                | error _ => rw [hm] at hren; dsimp only at hren; cases hren
                | ok ml =>
                  rcases ml with ⟨more, live2⟩; rw [hm] at hren; dsimp only at hren; cases hren
                  obtain ⟨more_opt, hm_opt, hproj⟩ := combineRest hr_proj hm
                  rw [hm_opt]; exact ⟨vs1_opt ++ more_opt, rfl, hproj⟩

end Contract.StaticSubtree
