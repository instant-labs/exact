/-
Static read/write sets, environment agreement, and evaluation frame invariance
for overlap-guarded lazy adoption (`host/web-js/mount.js`,
`runner/src/instance/deps.rs`).

`Contract.LazyAdopt` builds render frame invariance and the multi-step lazy
adoption refinement proof on top of these lemmas.
-/
import Contract.Observe

namespace Contract.LazyAdopt

open Contract

/-! ## Static read/write sets and disjointness -/

/-- Static summary of root inputs (names in `slots`, `derives`, `resources`,
and `idle`, plus the evaluation clock `now`) that a waiting unit may read. -/
structure ReadSet where
  names : List String := []
  readsClock : Bool := false
  isOpaque : Bool := false
  deriving Repr, BEq, Inhabited

/-- Static summary of root inputs modified by a commit. -/
structure WriteSet where
  names : List String := []
  writesClock : Bool := false
  isOpaque : Bool := false
  deriving Repr, BEq, Inhabited

def ReadSet.empty : ReadSet := {}

def ReadSet.ofName (x : String) : ReadSet :=
  { names := [x] }

def ReadSet.clock : ReadSet :=
  { readsClock := true }

def ReadSet.union (a b : ReadSet) : ReadSet :=
  { names := a.names ++ b.names
    readsClock := a.readsClock || b.readsClock
    isOpaque := a.isOpaque || b.isOpaque }

/-- Inclusion on static `ReadSet`s. -/
def ReadSet.Sub (a b : ReadSet) : Prop :=
  b.isOpaque = true ∨
    (a.isOpaque = false ∧
      (a.readsClock = true → b.readsClock = true) ∧
      (∀ x ∈ a.names, x ∈ b.names))

theorem ReadSet.Sub.refl (r : ReadSet) : ReadSet.Sub r r := by
  cases h : r.isOpaque with
  | true => exact .inl h
  | false => exact .inr ⟨h, id, fun _ hx => hx⟩

theorem ReadSet.Sub.trans {a b c : ReadSet} (hab : ReadSet.Sub a b) (hbc : ReadSet.Sub b c) :
    ReadSet.Sub a c := by
  rcases hbc with hc | ⟨hbop, hbclk, hbnames⟩
  · exact .inl hc
  · rcases hab with hb | ⟨haop, haclk, hanames⟩
    · simp [hb] at hbop
    · exact .inr ⟨haop, fun h => hbclk (haclk h), fun x hx => hbnames x (hanames x hx)⟩

theorem ReadSet.Sub.empty (r : ReadSet) : ReadSet.Sub ReadSet.empty r := by
  cases h : r.isOpaque with
  | true => exact .inl h
  | false => exact .inr ⟨rfl, by simp [ReadSet.empty], by simp [ReadSet.empty]⟩

theorem ReadSet.Sub.union_left (a b : ReadSet) : ReadSet.Sub a (a.union b) := by
  cases h : (a.union b).isOpaque with
  | true => exact .inl h
  | false =>
    simp only [ReadSet.union, Bool.or_eq_false_iff] at h
    refine .inr ⟨h.1, ?_, ?_⟩
    · intro hclk; simp [ReadSet.union, hclk]
    · intro x hx; simp [ReadSet.union, hx]

theorem ReadSet.Sub.union_right (a b : ReadSet) : ReadSet.Sub b (a.union b) := by
  cases h : (a.union b).isOpaque with
  | true => exact .inl h
  | false =>
    simp only [ReadSet.union, Bool.or_eq_false_iff] at h
    refine .inr ⟨h.2, ?_, ?_⟩
    · intro hclk; simp [ReadSet.union, hclk]
    · intro x hx; simp [ReadSet.union, hx]

theorem ReadSet.Sub.union_lub {a b c : ReadSet}
    (ha : ReadSet.Sub a c) (hb : ReadSet.Sub b c) : ReadSet.Sub (a.union b) c := by
  rcases ha with hc | ⟨haop, haclk, hanames⟩
  · exact .inl hc
  · rcases hb with hc | ⟨hbop, hbclk, hbnames⟩
    · exact .inl hc
    · refine .inr ⟨by simp [ReadSet.union, haop, hbop], ?_, ?_⟩
      · intro hclk
        simp only [ReadSet.union, Bool.or_eq_true] at hclk
        rcases hclk with h1 | h2
        · exact haclk h1
        · exact hbclk h2
      · intro x hx
        simp only [ReadSet.union, List.mem_append] at hx
        rcases hx with h1 | h2
        · exact hanames x h1
        · exact hbnames x h2

theorem ReadSet.Sub.of_foldl_union {α : Type} (f : α → ReadSet) (init : ReadSet) (xs : List α) :
    ReadSet.Sub init (xs.foldl (fun acc a => acc.union (f a)) init) := by
  induction xs generalizing init with
  | nil => exact ReadSet.Sub.refl init
  | cons a rest ih =>
    exact ReadSet.Sub.trans (ReadSet.Sub.union_left init (f a)) (ih (init.union (f a)))

theorem ReadSet.Sub.mem_foldl_union {α : Type} (f : α → ReadSet) (init : ReadSet)
    {xs : List α} {a : α} (hmem : a ∈ xs) :
    ReadSet.Sub (f a) (xs.foldl (fun acc x => acc.union (f x)) init) := by
  induction xs generalizing init with
  | nil => cases hmem
  | cons b rest ih =>
    simp only [List.mem_cons] at hmem
    rcases hmem with rfl | hrest
    · exact ReadSet.Sub.trans (ReadSet.Sub.union_right init (f a))
        (ReadSet.Sub.of_foldl_union f (init.union (f a)) rest)
    · exact ih (init.union (f b)) hrest

/-- Whether `r` and `w` are statically disjoint.
Mirrors `!overlaps(rd, written)` in `host/web-js/mount.js`: an empty read set
(constant unit) is disjoint from every write, including opaque writes, and an
empty write set is disjoint from every read. -/
def disjoint (r : ReadSet) (w : WriteSet) : Bool :=
  let rEmpty := !r.isOpaque && !r.readsClock && r.names.isEmpty
  let wEmpty := !w.isOpaque && !w.writesClock && w.names.isEmpty
  if rEmpty || wEmpty then true
  else if r.isOpaque || w.isOpaque then false
  else
    !(r.readsClock && w.writesClock) &&
    !(r.names.any fun x => w.names.contains x)

/-! ## Environment agreement and write bounds -/

/-- Two environments agree on every root input named in `r` (while sharing the
same immutable program and instance row slots). -/
def EnvAgree (r : ReadSet) (e₁ e₂ : Env) : Prop :=
  e₁.prog = e₂.prog ∧
  e₁.rows = e₂.rows ∧
  (r.isOpaque = true → e₁ = e₂) ∧
  (r.readsClock = true → e₁.now = e₂.now) ∧
  (∀ x ∈ r.names,
    lookup x e₁.slots = lookup x e₂.slots ∧
    lookup x e₁.derives = lookup x e₂.derives ∧
    lookup x e₁.resources = lookup x e₂.resources ∧
    e₁.idle.contains x = e₂.idle.contains x)

/-- Environment transition `e₁ → e₂` only modifies root inputs covered by `w`. -/
def WritesBounded (w : WriteSet) (e₁ e₂ : Env) : Prop :=
  e₁.prog = e₂.prog ∧
  e₁.rows = e₂.rows ∧
  ((!w.isOpaque && !w.writesClock && w.names.isEmpty) = true → e₁ = e₂) ∧
  (w.isOpaque = false →
    (w.writesClock = false → e₁.now = e₂.now) ∧
    (∀ x, x ∉ w.names →
      lookup x e₁.slots = lookup x e₂.slots ∧
      lookup x e₁.derives = lookup x e₂.derives ∧
      lookup x e₁.resources = lookup x e₂.resources ∧
      e₁.idle.contains x = e₂.idle.contains x))

theorem EnvAgree.refl (r : ReadSet) (e : Env) : EnvAgree r e e :=
  ⟨rfl, rfl, fun _ => rfl, fun _ => rfl, fun _ _ => ⟨rfl, rfl, rfl, rfl⟩⟩

theorem EnvAgree.mono {r₁ r₂ : ReadSet} {e₁ e₂ : Env}
    (hsub : ReadSet.Sub r₁ r₂) (h : EnvAgree r₂ e₁ e₂) : EnvAgree r₁ e₁ e₂ := by
  rcases h with ⟨hprog, hrows, hop, hclk, hnames⟩
  rcases hsub with hr2 | ⟨hr1, hsubClk, hsubNames⟩
  · have heq := hop hr2
    subst heq
    exact EnvAgree.refl r₁ e₁
  · refine ⟨hprog, hrows, ?_, ?_, ?_⟩
    · intro h1; simp [hr1] at h1
    · intro h1; exact hclk (hsubClk h1)
    · intro x hx; exact hnames x (hsubNames x hx)

theorem envAgree_of_disjoint {r : ReadSet} {w : WriteSet} {e₁ e₂ : Env}
    (hdisj : disjoint r w = true) (hbound : WritesBounded w e₁ e₂) :
    EnvAgree r e₁ e₂ := by
  rcases hbound with ⟨hprog, hrows, hweq, hbw⟩
  unfold disjoint at hdisj
  by_cases hre : (!r.isOpaque && !r.readsClock && r.names.isEmpty) = true
  · simp only [Bool.and_eq_true, Bool.not_eq_true', List.isEmpty_iff] at hre
    rcases hre with ⟨⟨hrop, hrclk⟩, hrnames⟩
    refine ⟨hprog, hrows, ?_, ?_, ?_⟩
    · intro h; simp [hrop] at h
    · intro h; simp [hrclk] at h
    · intro x hx; simp [hrnames] at hx
  · by_cases hwe : (!w.isOpaque && !w.writesClock && w.names.isEmpty) = true
    · have heq := hweq hwe
      subst heq
      exact EnvAgree.refl r e₁
    · simp only [Bool.not_eq_true] at hre hwe
      simp only [hre, hwe, Bool.or_self, Bool.false_eq_true, ↓reduceIte] at hdisj
      by_cases hop : (r.isOpaque || w.isOpaque) = true
      · simp [hop] at hdisj
      · simp only [Bool.not_eq_true] at hop
        simp only [hop, Bool.false_eq_true, ↓reduceIte, Bool.and_eq_true, Bool.not_eq_true'] at hdisj
        simp only [Bool.or_eq_false_iff] at hop
        rcases hop with ⟨hrop, hwop⟩
        rcases hbw hwop with ⟨hnow, hrest⟩
        refine ⟨hprog, hrows, ?_, ?_, ?_⟩
        · intro h; simp [hrop] at h
        · intro hrclk
          have hwclk : w.writesClock = false := by
            have h1 := hdisj.1
            simp [hrclk] at h1
            exact h1
          exact hnow hwclk
        · intro x hx
          have hxnot : x ∉ w.names := by
            have h2 := hdisj.2
            simp at h2
            exact h2 x hx
          exact hrest x hxnot

private theorem lookup_append (x : String) (a b : List (String × Value)) :
    lookup x (a ++ b) = match lookup x a with | .some v => .some v | .none => lookup x b := by
  induction a with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨y, v⟩
    simp only [List.cons_append, lookup]
    by_cases h : (x == y) = true
    · simp [h]
    · simp [h, ih]

private theorem contains_filter_eq (x : String) (p : String → Bool) (xs ys : List String)
    (h : xs.contains x = ys.contains x) :
    (xs.filter p).contains x = (ys.filter p).contains x := by
  by_cases hp : p x = true
  · simp only [List.contains_eq_mem, List.mem_filter, decide_eq_decide] at h ⊢
    constructor
    · rintro ⟨hx, _⟩; exact ⟨h.mp hx, hp⟩
    · rintro ⟨hy, _⟩; exact ⟨h.mpr hy, hp⟩
  · simp only [List.contains_eq_mem, List.mem_filter, decide_eq_decide]
    constructor
    · rintro ⟨_, hpx⟩; exact absurd hpx hp
    · rintro ⟨_, hpx⟩; exact absurd hpx hp

theorem EnvAgree.withRows {r : ReadSet} {e₁ e₂ : Env} (s : List (String × Value))
    (h : EnvAgree r e₁ e₂) :
    EnvAgree r { e₁ with rows := s ++ e₁.rows } { e₂ with rows := s ++ e₂.rows } := by
  rcases h with ⟨hprog, hrows, hop, hclk, hnames⟩
  refine ⟨hprog, by rw [hrows], ?_, hclk, hnames⟩
  intro hr
  have heq := hop hr
  subst heq
  rfl

theorem EnvAgree.withOwned {r : ReadSet} {e₁ e₂ : Env} (h : EnvAgree r e₁ e₂) :
    EnvAgree r e₁.withOwned e₂.withOwned := by
  rcases h with ⟨hprog, hrows, hop, hclk, hnames⟩
  refine ⟨hprog, hrows, ?_, hclk, ?_⟩
  · intro hr
    have heq := hop hr
    subst heq
    rfl
  · intro x hx
    rcases hnames x hx with ⟨hs, hd, hres, hidle⟩
    refine ⟨hs, hd, ?_, ?_⟩
    · simp only [Env.withOwned, hprog, hrows, lookup_append, hres]
    · simp only [Env.withOwned, hprog, hrows]
      have hfilt := contains_filter_eq x (fun y => !isOwned e₂.prog y) e₁.idle e₂.idle hidle
      simp only [List.contains_eq_mem, List.mem_append, decide_eq_decide] at hfilt ⊢
      constructor
      · rintro (h1 | h2)
        · exact .inl h1
        · exact .inr (hfilt.mp h2)
      · rintro (h1 | h2)
        · exact .inl h1
        · exact .inr (hfilt.mpr h2)

theorem EnvAgree.global {r : ReadSet} {e₁ e₂ : Env} {x : String}
    (h : EnvAgree r e₁ e₂) (hx : x ∈ r.names) :
    e₁.global x = e₂.global x := by
  rcases h with ⟨hprog, hrows, _, _, hnames⟩
  rcases hnames x hx with ⟨hs, hd, hres, _⟩
  simp only [Env.global, hprog, hrows, hs, hd, hres]

theorem EnvAgree.stdlib {r : ReadSet} {e₁ e₂ : Env} {f : String} {args : List Value}
    (h : EnvAgree r e₁ e₂) (hclk : f = "performanceNow" → r.readsClock = true) :
    Contract.stdlib e₁ f args = Contract.stdlib e₂ f args := by
  rcases h with ⟨hprog, _, _, hnow, _⟩
  unfold Contract.stdlib
  split
  · exact congrArg (fun t => Except.ok (Value.num t)) (hnow (hclk rfl))
  all_goals try rfl
  all_goals try (simp only [hprog])
  all_goals try (simp only [routing, hprog])

/-! ## Static read-set collectors over `Contract.Syntax` -/

mutual

/-- Root resource/clock reads reachable inside a `fn` body (`inFn = true`).
Because `inFn = true` hides `env.global`, a `fn` body can only observe `env` via
`performanceNow()` and resource status checks (`pending`/`failed`/`failure`/`current`). -/
def fnExprReads : Expr → ReadSet
  | .num _ | .str _ | .bool _ | .none | .var _ => .empty
  | .list es => fnExprListReads es
  | .some e => fnExprReads e
  | .template es => fnExprListReads es
  | .member e _ => fnExprReads e
  | .call name args =>
    let argReads := fnExprListReads args
    let headReads :=
      if name == "performanceNow" then ReadSet.clock
      else match name, args with
        | "pending", [.var x] | "failed", [.var x] | "failure", [.var x] | "current", [.var x] =>
          ReadSet.ofName x
        | _, _ => .empty
    headReads.union argReads
  | .record _ base fields =>
    let b := match base with | .some e => fnExprReads e | .none => .empty
    b.union (fnExprFieldsReads fields)
  | .unary _ e => fnExprReads e
  | .binary _ a b => (fnExprReads a).union (fnExprReads b)
  | .ternary c a b => ((fnExprReads c).union (fnExprReads a)).union (fnExprReads b)
  | .matchOpt s _ a b => ((fnExprReads s).union (fnExprReads a)).union (fnExprReads b)
  | .arrow _ body => fnExprReads body
  | .letE _ v body => (fnExprReads v).union (fnExprReads body)
  | .named _ e => fnExprReads e
  | .typed e _ => fnExprReads e

def fnExprListReads : List Expr → ReadSet
  | [] => .empty
  | e :: es => (fnExprReads e).union (fnExprListReads es)

def fnExprFieldsReads : List (String × Expr) → ReadSet
  | [] => .empty
  | (_, e) :: rest => (fnExprReads e).union (fnExprFieldsReads rest)

end

/-- Conservative union of resource/clock reads over all `fn` declarations in `p`. -/
def allFnReads (p : Program) : ReadSet :=
  p.fns.foldl (fun acc fd => acc.union (fnExprReads fd.body)) .empty

mutual

/-- Static `ReadSet` of an expression evaluated in program `p` (`inFn = false`). -/
def exprReads (p : Program) : Expr → ReadSet
  | .num _ | .str _ | .bool _ | .none => .empty
  | .var x => ReadSet.ofName x
  | .list es => exprListReads p es
  | .some e => exprReads p e
  | .template es => exprListReads p es
  | .member e _ => exprReads p e
  | .call name args =>
    let argReads := exprListReads p args
    let headReads :=
      if (p.fns.find? (·.name == name)).isSome then allFnReads p
      else if name == "performanceNow" then ReadSet.clock
      else match name, args with
        | "pending", [.var x] | "failed", [.var x] | "failure", [.var x] | "current", [.var x] =>
          ReadSet.ofName x
        | _, _ => .empty
    headReads.union argReads
  | .record _ base fields =>
    let b := match base with | .some e => exprReads p e | .none => .empty
    b.union (exprFieldsReads p fields)
  | .unary _ e => exprReads p e
  | .binary _ a b => (exprReads p a).union (exprReads p b)
  | .ternary c a b => ((exprReads p c).union (exprReads p a)).union (exprReads p b)
  | .matchOpt s _ a b => ((exprReads p s).union (exprReads p a)).union (exprReads p b)
  | .arrow _ body => exprReads p body
  | .letE _ v body => (exprReads p v).union (exprReads p body)
  | .named _ e => exprReads p e
  | .typed e _ => exprReads p e

def exprListReads (p : Program) : List Expr → ReadSet
  | [] => .empty
  | e :: es => (exprReads p e).union (exprListReads p es)

def exprFieldsReads (p : Program) : List (String × Expr) → ReadSet
  | [] => .empty
  | (_, e) :: rest => (exprReads p e).union (exprFieldsReads p rest)

end

/-- Static `ReadSet` of the state initializers, owned resource gates/arguments,
and `#else` placeholder rows belonging to region arm `owner`. -/
def ownerReads (p : Program) (owner : Nat × Nat) : ReadSet :=
  let stReads : ReadSet := p.states.foldl (fun (acc : ReadSet) st =>
    acc.union (if st.owner == Option.some owner then exprReads p st.init else ReadSet.empty)) ReadSet.empty
  let resReads : ReadSet := p.resources.foldl (fun (acc : ReadSet) r =>
    acc.union (if r.owner == Option.some owner then
      ((match r.gate with | Option.some e => exprReads p e | Option.none => ReadSet.empty).union
        (exprListReads p r.args)).union
        (match placeholderRow? p r with | Option.some ph => ReadSet.ofName ph | Option.none => ReadSet.empty)
    else ReadSet.empty)) ReadSet.empty
  stReads.union resReads

mutual

/-- Static `ReadSet` of a single view `Node` in program `p`. -/
def nodeRead (p : Program) : Node → ReadSet
  | .element _ pos props _ children =>
    ((exprListReads p pos).union (exprFieldsReads p props)).union (nodeReads p children)
  | .when tag c thn els =>
    ((((exprReads p c).union (ownerReads p (tag, 0))).union (ownerReads p (tag, 1))).union
      (nodeReads p thn)).union (nodeReads p els)
  | .matchN tag s _ sm nn =>
    ((((exprReads p s).union (ownerReads p (tag, 0))).union (ownerReads p (tag, 1))).union
      (nodeReads p sm)).union (nodeReads p nn)
  | .each tag _ _ list key body =>
    ((((exprReads p list).union (exprReads p key)).union (ownerReads p (tag, 0))).union
      (nodeReads p body))

/-- Static `ReadSet` of a list of view `Node`s in program `p`. -/
def nodeReads (p : Program) : List Node → ReadSet
  | [] => .empty
  | n :: rest => (nodeRead p n).union (nodeReads p rest)

end

/-! ## Evaluation frame invariance over `Contract.Eval` -/

def exprReadsFor (p : Program) (inFn : Bool) (e : Expr) : ReadSet :=
  if inFn then (fnExprReads e).union (allFnReads p) else exprReads p e

def exprListReadsFor (p : Program) (inFn : Bool) (es : List Expr) : ReadSet :=
  if inFn then (fnExprListReads es).union (allFnReads p) else exprListReads p es

def exprFieldsReadsFor (p : Program) (inFn : Bool) (fs : List (String × Expr)) : ReadSet :=
  if inFn then (fnExprFieldsReads fs).union (allFnReads p) else exprFieldsReads p fs

theorem lookupField_mem_reads {p : Program} {inFn : Bool} {f : String}
    {written : List (String × Expr)} {e : Expr}
    (h : lookupField f written = .some e) :
    ReadSet.Sub (exprReadsFor p inFn e) (exprFieldsReadsFor p inFn written) := by
  induction written with
  | nil => simp [lookupField] at h
  | cons kv rest ih =>
    rcases kv with ⟨g, e'⟩
    simp only [lookupField] at h
    by_cases hfg : (f == g) = true
    · simp only [hfg, ↓reduceIte, Option.some.injEq] at h
      subst h
      cases inFn
      · exact ReadSet.Sub.union_left _ _
      · exact ReadSet.Sub.union_lub
          (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _))
          (ReadSet.Sub.union_right _ _)
    · simp only [hfg, Bool.false_eq_true, ↓reduceIte] at h
      have hsub := ih h
      cases inFn
      · exact ReadSet.Sub.trans hsub (ReadSet.Sub.union_right _ _)
      · exact ReadSet.Sub.trans hsub (ReadSet.Sub.union_lub
          (ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) (ReadSet.Sub.union_left _ _))
          (ReadSet.Sub.union_right _ _))

private theorem sub_fn_union_left (a b c : ReadSet) :
    ReadSet.Sub (a.union c) ((a.union b).union c) :=
  ReadSet.Sub.union_lub
    (ReadSet.Sub.trans (ReadSet.Sub.union_left a b) (ReadSet.Sub.union_left _ c))
    (ReadSet.Sub.union_right _ c)

private theorem sub_fn_union_right (a b c : ReadSet) :
    ReadSet.Sub (b.union c) ((a.union b).union c) :=
  ReadSet.Sub.union_lub
    (ReadSet.Sub.trans (ReadSet.Sub.union_right a b) (ReadSet.Sub.union_left _ c))
    (ReadSet.Sub.union_right _ c)

/-- Frame invariance for `eval` and its five mutual helpers, proved by induction on `fuel`. -/
theorem eval_frame_all (fuel : Nat) :
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {e : Expr} {r : ReadSet},
      ReadSet.Sub (exprReadsFor env₁.prog inFn e) r →
      EnvAgree r env₁ env₂ →
      eval fuel env₁ inFn ls e = eval fuel env₂ inFn ls e) ∧
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {es : List Expr} {r : ReadSet},
      ReadSet.Sub (exprListReadsFor env₁.prog inFn es) r →
      EnvAgree r env₁ env₂ →
      evalList fuel env₁ inFn ls es = evalList fuel env₂ inFn ls es) ∧
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {es : List Expr} {r : ReadSet},
      ReadSet.Sub (exprListReadsFor env₁.prog inFn es) r →
      EnvAgree r env₁ env₂ →
      evalDisplays fuel env₁ inFn ls es = evalDisplays fuel env₂ inFn ls es) ∧
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {ps : List String} {body : Expr}
      {xs : List Value} {i : Nat} {r : ReadSet},
      ReadSet.Sub (exprReadsFor env₁.prog inFn body) r →
      EnvAgree r env₁ env₂ →
      evalMap fuel env₁ inFn ls ps body xs i = evalMap fuel env₂ inFn ls ps body xs i) ∧
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {ps : List String} {body : Expr}
      {xs : List Value} {i : Nat} {r : ReadSet},
      ReadSet.Sub (exprReadsFor env₁.prog inFn body) r →
      EnvAgree r env₁ env₂ →
      evalFilter fuel env₁ inFn ls ps body xs i = evalFilter fuel env₂ inFn ls ps body xs i) ∧
    (∀ {env₁ env₂ : Env} {inFn : Bool} {ls : Locals} {written : List (String × Expr)}
      {base : Option (List Value)} {fs : List Field} {i : Nat} {r : ReadSet},
      ReadSet.Sub (exprFieldsReadsFor env₁.prog inFn written) r →
      EnvAgree r env₁ env₂ →
      evalFields fuel env₁ inFn ls written base fs i = evalFields fuel env₂ inFn ls written base fs i) := by
  induction fuel with
  | zero =>
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> intros <;> rfl
  | succ k ih =>
    rcases ih with ⟨ihE, ihL, ihD, ihM, ihF, ihR⟩
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · -- eval
      intro env₁ env₂ inFn ls e r hsub hag
      have hprog : env₁.prog = env₂.prog := hag.1
      cases e with
      | num b => rfl
      | str s => rfl
      | bool b => rfl
      | none => rfl
      | list items =>
        simp only [eval]
        have h1 : evalList k env₁ inFn ls items = evalList k env₂ inFn ls items := by
          apply ihL _ hag
          cases inFn <;> simpa [exprReadsFor, exprListReadsFor, exprReads, fnExprReads] using hsub
        rw [h1]
      | some e' =>
        simp only [eval]
        have h1 : eval k env₁ inFn ls e' = eval k env₂ inFn ls e' := by
          apply ihE _ hag
          cases inFn <;> simpa [exprReadsFor, exprReads, fnExprReads] using hsub
        rw [h1]
      | template parts =>
        simp only [eval]
        have h1 : evalDisplays k env₁ inFn ls parts = evalDisplays k env₂ inFn ls parts := by
          apply ihD _ hag
          cases inFn <;> simpa [exprReadsFor, exprListReadsFor, exprReads, fnExprReads] using hsub
        rw [h1]
      | var x =>
        simp only [eval]
        cases hlk : lookup x ls with
        | some v => rfl
        | none =>
          cases inFn with
          | true => rfl
          | false =>
            have hx : EnvAgree (ReadSet.ofName x) env₁ env₂ :=
              EnvAgree.mono (by simpa [exprReadsFor, exprReads] using hsub) hag
            exact EnvAgree.global hx (by simp [ReadSet.ofName])
      | member e' f =>
        simp only [eval]
        have h1 : eval k env₁ inFn ls e' = eval k env₂ inFn ls e' := by
          apply ihE _ hag
          cases inFn <;> simpa [exprReadsFor, exprReads, fnExprReads] using hsub
        rw [h1]
        simp only [Env.fieldIndex, Env.shape, hprog]
      | call name args =>
        simp only [eval, hprog]
        cases hfn : env₂.prog.fns.find? (·.name == name) with
        | some fd =>
          have hfn₁ : env₁.prog.fns.find? (·.name == name) = .some fd := by rw [hprog]; exact hfn
          have hargs : evalList k env₁ inFn ls args = evalList k env₂ inFn ls args := by
            apply ihL _ hag
            cases inFn with
            | false =>
              simp only [exprReadsFor, exprListReadsFor, exprReads, hfn₁, Option.isSome_some,
                ↓reduceIte] at hsub ⊢
              exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
            | true =>
              simp only [exprReadsFor, exprListReadsFor, fnExprReads] at hsub ⊢
              exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
          rw [hargs]
          cases evalList k env₂ inFn ls args with
          | error err => rfl
          | ok vs =>
            simp only [bind, Except.bind]
            have hfdMem : fd ∈ env₁.prog.fns := by
              rw [hprog]; exact List.mem_of_find?_eq_some hfn
            have hbodySub : ReadSet.Sub (exprReadsFor env₁.prog true fd.body) (allFnReads env₁.prog) := by
              simp only [exprReadsFor, ↓reduceIte]
              exact ReadSet.Sub.union_lub
                (ReadSet.Sub.mem_foldl_union (fun d => fnExprReads d.body) .empty hfdMem)
                (ReadSet.Sub.refl _)
            have hallSub : ReadSet.Sub (allFnReads env₁.prog) r := by
              cases inFn with
              | false =>
                simp only [exprReadsFor, exprReads, hfn₁, Option.isSome_some, ↓reduceIte] at hsub
                exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
              | true =>
                simp only [exprReadsFor, fnExprReads] at hsub
                exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
            exact ihE (ReadSet.Sub.trans hbodySub hallSub) hag
        | none =>
          dsimp only
          have hfn₁ : env₁.prog.fns.find? (·.name == name) = .none := by rw [hprog]; exact hfn
          have hargsSub : ReadSet.Sub (exprListReadsFor env₁.prog inFn args) r := by
            cases inFn with
            | false =>
              simp only [exprReadsFor, exprListReadsFor, exprReads, hfn₁] at hsub ⊢
              exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
            | true =>
              simp only [exprReadsFor, exprListReadsFor, fnExprReads] at hsub ⊢
              exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
          have hargsEq : evalList k env₁ inFn ls args = evalList k env₂ inFn ls args :=
            ihL hargsSub hag
          have hresAgree : ∀ (x : String),
              (name = "pending" ∨ name = "failed" ∨ name = "failure" ∨ name = "current") →
              args = [.var x] →
              EnvAgree (ReadSet.ofName x) env₁ env₂ := by
            intro x hnm ha
            subst ha
            apply EnvAgree.mono _ hag
            rcases hnm with rfl | rfl | rfl | rfl <;> (
              cases inFn with
              | false =>
                simp only [exprReadsFor, exprReads, hfn₁, Option.isSome_none,
                  Bool.false_eq_true, ↓reduceIte] at hsub
                exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
              | true =>
                simp only [exprReadsFor, fnExprReads] at hsub
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _))
                  hsub)
          have hstdlib : Contract.stdlib env₁ name = Contract.stdlib env₂ name := by
            funext vs
            by_cases hnm : name = "performanceNow"
            · subst hnm
              have hclkSub : ReadSet.Sub ReadSet.clock r := by
                cases inFn with
                | false =>
                  simp only [exprReadsFor, exprReads, hfn₁, Option.isSome_none,
                    Bool.false_eq_true, ↓reduceIte, beq_self_eq_true] at hsub
                  exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
                | true =>
                  simp only [exprReadsFor, fnExprReads, beq_self_eq_true, ↓reduceIte] at hsub
                  exact ReadSet.Sub.trans
                    (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _))
                    hsub
              have hagClk := EnvAgree.mono hclkSub hag
              exact EnvAgree.stdlib hagClk (fun _ => rfl)
            · exact EnvAgree.stdlib hag (fun h => absurd h hnm)
          split
          · rename_i _ _ l ps body
            have hlSub : ReadSet.Sub (exprReadsFor env₁.prog inFn l) r := by
              cases inFn with
              | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hargsSub
              | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hargsSub
            have hbSub : ReadSet.Sub (exprReadsFor env₁.prog inFn body) r := by
              cases inFn with
              | false =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_right _ _))
                  hargsSub
              | true =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (sub_fn_union_left _ _ _) (sub_fn_union_right _ _ _))
                  hargsSub
            rw [ihE hlSub hag]
            cases eval k env₂ inFn ls l with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v.asList with
              | error _ => rfl
              | ok xs =>
                dsimp only
                rw [ihM hbSub hag]
          · rename_i _ _ l ps body
            have hlSub : ReadSet.Sub (exprReadsFor env₁.prog inFn l) r := by
              cases inFn with
              | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hargsSub
              | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hargsSub
            have hbSub : ReadSet.Sub (exprReadsFor env₁.prog inFn body) r := by
              cases inFn with
              | false =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_right _ _))
                  hargsSub
              | true =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (sub_fn_union_left _ _ _) (sub_fn_union_right _ _ _))
                  hargsSub
            rw [ihE hlSub hag]
            cases eval k env₂ inFn ls l with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v.asList with
              | error _ => rfl
              | ok xs =>
                dsimp only
                rw [ihF hbSub hag]
          · rename_i _ _ l ps body dir
            have hlSub : ReadSet.Sub (exprReadsFor env₁.prog inFn l) r := by
              cases inFn with
              | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hargsSub
              | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hargsSub
            have hbSub : ReadSet.Sub (exprReadsFor env₁.prog inFn body) r := by
              cases inFn with
              | false =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_right _ _))
                  hargsSub
              | true =>
                exact ReadSet.Sub.trans
                  (ReadSet.Sub.trans (sub_fn_union_left _ _ _) (sub_fn_union_right _ _ _))
                  hargsSub
            rw [ihE hlSub hag]
            cases eval k env₂ inFn ls l with
            | error _ => rfl
            | ok v =>
              simp only [bind, Except.bind]
              cases v.asList with
              | error _ => rfl
              | ok xs =>
                dsimp only
                rw [ihM hbSub hag]
          · rename_i _ _ x
            have hrx := (hresAgree x (.inl rfl) rfl).2.2.2.2 x (by simp [ReadSet.ofName])
            simp only [hrx.2.2.1]
          · rename_i _ _ x
            have hrx := (hresAgree x (.inr (.inl rfl)) rfl).2.2.2.2 x (by simp [ReadSet.ofName])
            simp only [hrx.2.2.1]
          · rename_i _ _ x
            have hrx := (hresAgree x (.inr (.inr (.inl rfl))) rfl).2.2.2.2 x (by simp [ReadSet.ofName])
            simp only [hrx.2.2.1]
          · rename_i _ _ x
            have hrx := (hresAgree x (.inr (.inr (.inr rfl))) rfl).2.2.2.2 x (by simp [ReadSet.ofName])
            simp only [hrx.2.2.1, hrx.2.2.2]
          · rw [hargsEq, hstdlib]
      | record shape base fields =>
        simp only [eval, Env.shape, hprog]
        cases base with
        | none =>
          have hfsSub : ReadSet.Sub (exprFieldsReadsFor env₁.prog inFn fields) r := by
            cases inFn with
            | false =>
              simp only [exprReadsFor, exprReads] at hsub
              exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
            | true =>
              simp only [exprReadsFor, fnExprReads] at hsub
              exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
          dsimp only
          simp only [pure, Except.pure]
          cases env₂.prog.shapes.find? (·.name == shape) with
          | none => rfl
          | some decl =>
            simp only [Option.elim, bind, Except.bind]
            rw [ihR hfsSub hag]
        | some be =>
          have hfsSub : ReadSet.Sub (exprFieldsReadsFor env₁.prog inFn fields) r := by
            cases inFn with
            | false =>
              simp only [exprReadsFor, exprReads] at hsub
              exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
            | true =>
              simp only [exprReadsFor, fnExprReads] at hsub
              exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
          have hbe : eval k env₁ inFn ls be = eval k env₂ inFn ls be := by
            apply ihE _ hag
            cases inFn with
            | false =>
              simp only [exprReadsFor, exprReads] at hsub
              exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
            | true =>
              simp only [exprReadsFor, fnExprReads] at hsub
              exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hsub
          dsimp only
          rw [hbe]
          cases eval k env₂ inFn ls be with
          | error _ => rfl
          | ok bv =>
            simp only [bind, Except.bind]
            cases bv with
            | record _ fs =>
              simp only [pure, Except.pure]
              cases env₂.prog.shapes.find? (·.name == shape) with
              | none => rfl
              | some decl =>
                simp only [Option.elim]
                rw [ihR hfsSub hag]
            | _ => rfl
      | unary op e' =>
        have h1 : eval k env₁ inFn ls e' = eval k env₂ inFn ls e' := by
          apply ihE _ hag
          cases inFn <;> simpa [exprReadsFor, exprReads, fnExprReads] using hsub
        cases op <;> simp only [eval, h1]
      | binary op a b =>
        have ha : eval k env₁ inFn ls a = eval k env₂ inFn ls a := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hsub
        have hb : eval k env₁ inFn ls b = eval k env₂ inFn ls b := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        cases op <;> simp only [eval, ha, hb]
      | ternary c a b =>
        have hc : eval k env₁ inFn ls c = eval k env₂ inFn ls c := by
          apply ihE _ hag
          cases inFn with
          | false =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _)) hsub
          | true =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (sub_fn_union_left _ _ _) (sub_fn_union_left _ _ _)) hsub
        have ha : eval k env₁ inFn ls a = eval k env₂ inFn ls a := by
          apply ihE _ hag
          cases inFn with
          | false =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) (ReadSet.Sub.union_left _ _)) hsub
          | true =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (sub_fn_union_right _ _ _) (sub_fn_union_left _ _ _)) hsub
        have hb : eval k env₁ inFn ls b = eval k env₂ inFn ls b := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        simp only [eval, hc, ha, hb]
      | matchOpt s x a b =>
        have hs : eval k env₁ inFn ls s = eval k env₂ inFn ls s := by
          apply ihE _ hag
          cases inFn with
          | false =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) (ReadSet.Sub.union_left _ _)) hsub
          | true =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (sub_fn_union_left _ _ _) (sub_fn_union_left _ _ _)) hsub
        have ha : ∀ v, eval k env₁ inFn ((x, v) :: ls) a = eval k env₂ inFn ((x, v) :: ls) a := by
          intro v; apply ihE _ hag
          cases inFn with
          | false =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) (ReadSet.Sub.union_left _ _)) hsub
          | true =>
            exact ReadSet.Sub.trans
              (ReadSet.Sub.trans (sub_fn_union_right _ _ _) (sub_fn_union_left _ _ _)) hsub
        have hb : eval k env₁ inFn ls b = eval k env₂ inFn ls b := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        simp only [eval, hs]
        cases eval k env₂ inFn ls s with
        | error _ => rfl
        | ok v =>
          simp only [bind, Except.bind]
          cases v with
          | some w => exact ha w
          | none => exact hb
          | _ => rfl
      | arrow _ _ => rfl
      | letE x v body =>
        have hv : eval k env₁ inFn ls v = eval k env₂ inFn ls v := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hsub
        have hb : ∀ w, eval k env₁ inFn ((x, w) :: ls) body = eval k env₂ inFn ((x, w) :: ls) body := by
          intro w; apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        simp only [eval, hv]
        cases eval k env₂ inFn ls v with
        | error _ => rfl
        | ok w => exact hb w
      | named _ _ => rfl
      | typed e' _ =>
        simp only [eval]
        apply ihE _ hag
        cases inFn <;> simpa [exprReadsFor, exprReads, fnExprReads] using hsub
    · -- evalList
      intro env₁ env₂ inFn ls es r hsub hag
      cases es with
      | nil => rfl
      | cons e rest =>
        simp only [evalList]
        have he : eval k env₁ inFn ls e = eval k env₂ inFn ls e := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hsub
        have hrest : evalList k env₁ inFn ls rest = evalList k env₂ inFn ls rest := by
          apply ihL _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        rw [he, hrest]
    · -- evalDisplays
      intro env₁ env₂ inFn ls es r hsub hag
      cases es with
      | nil => rfl
      | cons e rest =>
        simp only [evalDisplays]
        have he : eval k env₁ inFn ls e = eval k env₂ inFn ls e := by
          apply ihE _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_left _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_left _ _ _) hsub
        have hrest : evalDisplays k env₁ inFn ls rest = evalDisplays k env₂ inFn ls rest := by
          apply ihD _ hag
          cases inFn with
          | false => exact ReadSet.Sub.trans (ReadSet.Sub.union_right _ _) hsub
          | true => exact ReadSet.Sub.trans (sub_fn_union_right _ _ _) hsub
        rw [he, hrest]
    · -- evalMap
      intro env₁ env₂ inFn ls ps body xs i r hsub hag
      cases xs with
      | nil => rfl
      | cons x rest =>
        simp only [evalMap]
        rw [ihE hsub hag, ihM hsub hag]
    · -- evalFilter
      intro env₁ env₂ inFn ls ps body xs i r hsub hag
      cases xs with
      | nil => rfl
      | cons x rest =>
        simp only [evalFilter]
        rw [ihE hsub hag, ihF hsub hag]
    · -- evalFields
      intro env₁ env₂ inFn ls written base fs i r hsub hag
      cases fs with
      | nil => rfl
      | cons f rest =>
        simp only [evalFields]
        cases hlk : lookupField f.name written with
        | none =>
          simp only [ihR hsub hag]
        | some e =>
          simp only [ihE (ReadSet.Sub.trans (lookupField_mem_reads hlk) hsub) hag, ihR hsub hag]

theorem eval_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals} {e : Expr} {r : ReadSet}
    (hsub : ReadSet.Sub (exprReads env₁.prog e) r) (hag : EnvAgree r env₁ env₂) :
    eval fuel env₁ false ls e = eval fuel env₂ false ls e :=
  (eval_frame_all fuel).1 hsub hag

theorem evalList_frame_agree {fuel : Nat} {env₁ env₂ : Env} {ls : Locals} {es : List Expr} {r : ReadSet}
    (hsub : ReadSet.Sub (exprListReads env₁.prog es) r) (hag : EnvAgree r env₁ env₂) :
    evalList fuel env₁ false ls es = evalList fuel env₂ false ls es :=
  (eval_frame_all fuel).2.1 hsub hag

end Contract.LazyAdopt
