/-
Serve-to-runtime structural equivalence, zero-write adoption, and strict CSP
(`style-src-attr 'none'`) / HTML+CSS escaping soundness.

Models:
1. Pass 1 (`documentWrite`): `host/web/src/document.rs` + `document_styles.rs`
   (`PageStyles`), which writes static classes from `NodeTables` and interns
   every element's full CSS declarations (`carried ++ dynDecls`) into raw `.xdN`
   rules with zero inline `style="..."` attributes.
2. Pass 2 (`forRuntimePair`): `host/render/src/page_dyn.rs`, which resolves
   each raw `.xdN` class against Pass 1's `<style data-exact-dyn>`, strips
   declarations already covered by the element's static class, and re-interns
   only non-empty residual declarations in document order.
3. Single-pass runtime initialization (`runtimeInit`) and adoption walk
   (`adopt`): `host/web-js/tree.js` (`h()`, `adopt()`, `shows()`, `dynRuleFor()`).
4. HTML attribute/text escaping and `<style data-exact-dyn>` CSS escaping
   (`host/web/src/document_keys.rs`, `host/render/src/page.rs`).

All theorems are proven directly in Lean 4 with zero `sorry` and standard
axioms only.
-/
import Contract.Render

namespace Contract.ServeEquiv

/-! ## CSS Declarations and `.xdN` Interner -/

/-- A single CSS property/value declaration (`prop:value;`). -/
structure CssDecl where
  prop : String
  value : String
  deriving DecidableEq, Repr

/-- Maps a compiled static class name (`c_<hash8>`) to the CSS declarations
that class already carries in the shell stylesheet (`page.rs` `Classes`). -/
abbrev StaticClassMap := String → List CssDecl

/-- Residual declarations of `all` not already carried by `carried`
(`page_dyn.rs` `residual_css`). -/
def residualDecls (carried : List CssDecl) (all : List CssDecl) : List CssDecl :=
  all.filter fun d => !carried.contains d

/-- Stripping declarations carried by a static class cancels any `carried`
prefix emitted during Pass 1 (`document.rs`). -/
theorem residualDecls_append_carried (carried dyn : List CssDecl) :
    residualDecls carried (carried ++ dyn) = residualDecls carried dyn := by
  unfold residualDecls
  rw [List.filter_append]
  have hzero : carried.filter (fun d => !carried.contains d) = [] := by
    rw [List.filter_eq_nil_iff]
    intro d hd
    simp [List.contains_eq_mem, hd]
  rw [hzero, List.nil_append]

/-- Deduplicating per-page interner for residual SSR declarations emitted into
`<style data-exact-dyn>` as `.xd1`, `.xd2`, ... (`document_styles.rs`
`PageStyles`, `page_dyn.rs` `DynInterner`). -/
structure DynInterner where
  rules : List (List CssDecl) := []
  deriving DecidableEq, Repr

/-- First 0-based index of `decls` in `rules`, if already interned. -/
def findRuleIdx : List (List CssDecl) → List CssDecl → Option Nat
  | [], _ => none
  | r :: rs, decls =>
    if r = decls then some 0
    else (findRuleIdx rs decls).map (· + 1)

theorem findRuleIdx_spec {rules : List (List CssDecl)} {decls : List CssDecl} {k : Nat}
    (h : findRuleIdx rules decls = some k) :
    rules[k]? = some decls := by
  induction rules generalizing k with
  | nil => simp [findRuleIdx] at h
  | cons r rs ih =>
    simp only [findRuleIdx] at h
    split at h
    · rename_i heq
      cases h
      simp [heq]
    · cases h' : findRuleIdx rs decls with
      | none => simp [h'] at h
      | some j =>
        simp [h'] at h
        subst h
        simpa using ih h'

/-- Name of the 1-based dynamic class at 0-based slot `idx`. -/
def xdName (idx : Nat) : String :=
  "xd" ++ toString (idx + 1)

/-- Intern `decls` in document order, returning its 0-based rule index and
updated interner (`PageStyles::intern` / `DynInterner::intern`). -/
def DynInterner.intern (d : DynInterner) (decls : List CssDecl) : Nat × DynInterner :=
  match findRuleIdx d.rules decls with
  | some idx => (idx, d)
  | none => (d.rules.length, { rules := d.rules ++ [decls] })

/-- Prefix ordering on interner rule tables: `d1` is extended monotonically to `d2`. -/
def DynInterner.Extends (d1 d2 : DynInterner) : Prop :=
  ∀ (k : Nat) (decls : List CssDecl), d1.rules[k]? = some decls → d2.rules[k]? = some decls

theorem DynInterner.extends_refl (d : DynInterner) : d.Extends d :=
  fun _ _ h => h

theorem DynInterner.extends_trans {d1 d2 d3 : DynInterner}
    (h12 : d1.Extends d2) (h23 : d2.Extends d3) : d1.Extends d3 :=
  fun k decls hk => h23 k decls (h12 k decls hk)

theorem DynInterner.lookup_intern_self (d : DynInterner) (decls : List CssDecl) :
    let (idx, d') := d.intern decls
    d'.rules[idx]? = some decls := by
  dsimp [DynInterner.intern]
  cases h : findRuleIdx d.rules decls with
  | some idx => exact findRuleIdx_spec h
  | none => simp

theorem DynInterner.extends_intern (d : DynInterner) (decls : List CssDecl) :
    d.Extends (d.intern decls).2 := by
  intro k old hk
  dsimp [DynInterner.intern]
  cases findRuleIdx d.rules decls with
  | some _ => exact hk
  | none =>
    have hlt : k < d.rules.length := (List.getElem?_eq_some_iff.mp hk).1
    rw [List.getElem?_append_left hlt]
    exact hk

/-! ## Abstract DOM Tree, Two-Pass Serve, and Single-Pass Runtime -/

/-- One HTML attribute `(name, value)`. -/
structure DomAttr where
  name : String
  value : String
  deriving DecidableEq, Repr

/-- Compiled view-node specification evaluated under a checkpoint state:
HTML tag, optional static class (`c_<hash8>`), attributes, evaluated dynamic
style declarations, optional text content, and children. -/
inductive SpecNode where
  | elem
      (tag : String)
      (staticClass : Option String)
      (attrs : List DomAttr)
      (dynDecls : List CssDecl)
      (text : Option String)
      (children : List SpecNode)

/-- Lower a rendered `Contract.VNode` into a `SpecNode` using compiled static
classes and evaluated dynamic declarations per node. -/
def SpecNode.ofVNode (staticClassOf : VNode → Option String)
    (dynDeclsOf : VNode → List CssDecl) : VNode → SpecNode
  | v@(.mk tag testId text _ _ _ _ _ _ children) =>
    let attrs : List DomAttr := match testId with
      | some tid => [{ name := "data-testid", value := tid }]
      | none => []
    .elem tag (staticClassOf v) attrs (dynDeclsOf v) text
      (children.map (SpecNode.ofVNode staticClassOf dynDeclsOf))

/-- Intermediate Pass-1 node produced by `host/web/src/document.rs` before
`for_runtime_pair` strips class-covered declarations: holds the optional
static class (`c_<hash8>`) and optional raw `.xdN` index into Pass 1's sheet. -/
inductive RawDomNode where
  | elem
      (tag : String)
      (staticClass : Option String)
      (rawXd : Option Nat)
      (attrs : List DomAttr)
      (text : Option String)
      (children : List RawDomNode)

/-- Concrete DOM node representation. Includes an explicit `inlineStyle` field
so that zero-inline-style invariants (`inlineStyle = []`) are proven properties
rather than omitted from the model. -/
inductive DomNode where
  | elem
      (tag : String)
      (classes : List String)
      (attrs : List DomAttr)
      (inlineStyle : List CssDecl)
      (text : Option String)
      (children : List DomNode)

/-- A served or runtime-adopted document: root DOM forest plus the deduplicated
`<style data-exact-dyn>` stylesheet. -/
structure DomDoc where
  roots : List DomNode
  dynSheet : DynInterner

/-- Strip any inline `"style"` attribute entry; all style declarations flow
through static `c_<hash8>` classes and interned `.xdN` classes. -/
def stripStyleAttrs (attrs : List DomAttr) : List DomAttr :=
  attrs.filter fun a => a.name != "style"

theorem stripStyleAttrs_no_style (attrs : List DomAttr) :
    ∀ a ∈ stripStyleAttrs attrs, a.name ≠ "style" := by
  intro a ha
  simp only [stripStyleAttrs, List.mem_filter, bne_iff_ne] at ha
  exact ha.2

/-- Static declarations carried by `staticClass` under `staticMap`. -/
def carriedOf (staticMap : StaticClassMap) (staticClass : Option String) : List CssDecl :=
  match staticClass with
  | some cls => staticMap cls
  | none => []

mutual
  /-- Pass 1 (`host/web/src/document.rs` + `document_styles.rs`): interns the
  element's full style (`carried ++ dynDecls`) into a raw `.xdN` rule table. -/
  def rawServeNode (staticMap : StaticClassMap) (rawInt : DynInterner) :
      SpecNode → RawDomNode × DynInterner
    | .elem tag staticClass attrs dynDecls text children =>
      let full := carriedOf staticMap staticClass ++ dynDecls
      let (rawXd, rawInt1) :=
        if full.isEmpty then
          (none, rawInt)
        else
          let (idx, rawInt1) := rawInt.intern full
          (some idx, rawInt1)
      let (kids, rawInt2) := rawServeList staticMap rawInt1 children
      (.elem tag staticClass rawXd (stripStyleAttrs attrs) text kids, rawInt2)

  def rawServeList (staticMap : StaticClassMap) (rawInt : DynInterner) :
      List SpecNode → List RawDomNode × DynInterner
    | [] => ([], rawInt)
    | n :: ns =>
      let (dn, rawInt1) := rawServeNode staticMap rawInt n
      let (dns, rawInt2) := rawServeList staticMap rawInt1 ns
      (dn :: dns, rawInt2)
end

mutual
  theorem rawServeNode_extends (staticMap : StaticClassMap) (rawInt : DynInterner) :
      ∀ (n : SpecNode), rawInt.Extends (rawServeNode staticMap rawInt n).2
    | .elem _ staticClass _ dynDecls _ children => by
      unfold rawServeNode
      dsimp only []
      split
      · exact rawServeList_extends staticMap rawInt children
      · exact DynInterner.extends_trans (DynInterner.extends_intern rawInt _)
          (rawServeList_extends staticMap _ children)

  theorem rawServeList_extends (staticMap : StaticClassMap) (rawInt : DynInterner) :
      ∀ (ns : List SpecNode), rawInt.Extends (rawServeList staticMap rawInt ns).2
    | [] => DynInterner.extends_refl rawInt
    | n :: ns => by
      unfold rawServeList
      have h1 := rawServeNode_extends staticMap rawInt n
      cases hp : rawServeNode staticMap rawInt n with
      | mk dn d1 =>
        rw [hp] at h1
        exact DynInterner.extends_trans h1 (rawServeList_extends staticMap d1 ns)
end

mutual
  /-- Pass 2 (`host/render/src/page_dyn.rs` `for_runtime_pair`): resolves each
  raw `.xdN` against `rawSheet`, strips declarations covered by `staticClass`,
  and re-interns only non-empty residual declarations into `newInt`. -/
  def forRuntimeNode (staticMap : StaticClassMap) (rawSheet : DynInterner) (newInt : DynInterner) :
      RawDomNode → DomNode × DynInterner
    | .elem tag staticClass rawXd attrs text children =>
      let rawDecls := match rawXd with
        | some idx => (rawSheet.rules[idx]?).getD []
        | none => []
      let residual := residualDecls (carriedOf staticMap staticClass) rawDecls
      let (classes, newInt1) :=
        if residual.isEmpty then
          (staticClass.toList, newInt)
        else
          let (idx, newInt1) := newInt.intern residual
          (staticClass.toList ++ [xdName idx], newInt1)
      let (kids, newInt2) := forRuntimeList staticMap rawSheet newInt1 children
      (.elem tag classes attrs [] text kids, newInt2)

  def forRuntimeList (staticMap : StaticClassMap) (rawSheet : DynInterner) (newInt : DynInterner) :
      List RawDomNode → List DomNode × DynInterner
    | [] => ([], newInt)
    | n :: ns =>
      let (dn, newInt1) := forRuntimeNode staticMap rawSheet newInt n
      let (dns, newInt2) := forRuntimeList staticMap rawSheet newInt1 ns
      (dn :: dns, newInt2)
end

/-- Full two-pass served document (`document.rs` followed by `page_dyn.rs`
`for_runtime_pair`). -/
def serve (staticMap : StaticClassMap) (roots : List SpecNode) : DomDoc :=
  let (rawRoots, rawSheet) := rawServeList staticMap {} roots
  let (domRoots, finalSheet) := forRuntimeList staticMap rawSheet {} rawRoots
  { roots := domRoots, dynSheet := finalSheet }

mutual
  /-- Single-pass JS runtime initialization (`host/web-js/tree.js` `h()` +
  `css()` + `dynRuleFor()`): emits `staticClass` and interns only the dynamic
  residual declarations directly without going through a raw full-style pass. -/
  def runtimeNode (staticMap : StaticClassMap) (interner : DynInterner) :
      SpecNode → DomNode × DynInterner
    | .elem tag staticClass attrs dynDecls text children =>
      let residual := residualDecls (carriedOf staticMap staticClass) dynDecls
      let (classes, interner1) :=
        if residual.isEmpty then
          (staticClass.toList, interner)
        else
          let (idx, interner1) := interner.intern residual
          (staticClass.toList ++ [xdName idx], interner1)
      let (kids, interner2) := runtimeList staticMap interner1 children
      (.elem tag classes (stripStyleAttrs attrs) [] text kids, interner2)

  def runtimeList (staticMap : StaticClassMap) (interner : DynInterner) :
      List SpecNode → List DomNode × DynInterner
    | [] => ([], interner)
    | n :: ns =>
      let (dn, interner1) := runtimeNode staticMap interner n
      let (dns, interner2) := runtimeList staticMap interner1 ns
      (dn :: dns, interner2)
end

/-- Runtime initial DOM document under the checkpoint state. -/
def runtimeInit (staticMap : StaticClassMap) (roots : List SpecNode) : DomDoc :=
  let (domRoots, sheet) := runtimeList staticMap {} roots
  { roots := domRoots, dynSheet := sheet }

mutual
  /-- Key multi-pass coherence lemma: whenever `rawSheet` monotonically extends
  Pass 1's final interner after `rawServeNode`, Pass 2 (`forRuntimeNode`) produces
  the exact same `(DomNode, DynInterner)` as single-pass `runtimeNode`. -/
  theorem forRuntimeNode_rawServeNode (staticMap : StaticClassMap) (rawSheet : DynInterner) :
      ∀ (n : SpecNode) (rawInt newInt : DynInterner),
        (rawServeNode staticMap rawInt n).2.Extends rawSheet →
        forRuntimeNode staticMap rawSheet newInt (rawServeNode staticMap rawInt n).1 =
          runtimeNode staticMap newInt n
    | .elem tag staticClass attrs dynDecls text children, rawInt, newInt, hext => by
      unfold rawServeNode at hext ⊢
      unfold runtimeNode
      dsimp only [] at hext ⊢
      let carried := carriedOf staticMap staticClass
      let full := carried ++ dynDecls
      by_cases hfull : full.isEmpty
      · simp only [full, carried, hfull, ↓reduceIte] at hext ⊢
        have hfullNil : full = [] := List.isEmpty_iff.mp hfull
        have hdynNil : dynDecls = [] := (List.append_eq_nil_iff.mp hfullNil).2
        unfold forRuntimeNode
        simp only [hdynNil, residualDecls, List.filter_nil, List.isEmpty_nil, ↓reduceIte]
        have hkidsEq := forRuntimeList_rawServeList staticMap rawSheet children rawInt newInt hext
        cases hr : rawServeList staticMap rawInt children with
        | mk rkids rfin =>
          rw [hr] at hkidsEq
          dsimp only [] at hkidsEq ⊢
          rw [hkidsEq]
      · simp only [full, carried, hfull, Bool.false_eq_true, ↓reduceIte] at hext ⊢
        have hself := DynInterner.lookup_intern_self rawInt full
        cases hi : rawInt.intern full with
        | mk idx rawInt1 =>
          simp only [full, carried] at hi hself
          rw [hi] at hself hext
          dsimp only [] at hself hext ⊢
          have hlookup : rawSheet.rules[idx]? = some full :=
            hext idx full (rawServeList_extends staticMap rawInt1 children idx full hself)
          unfold forRuntimeNode
          simp only [hlookup, Option.getD_some, full, carried, residualDecls_append_carried]
          cases hr : rawServeList staticMap rawInt1 children with
          | mk rkids rfin =>
            dsimp only []
            split
            · have hkidsEq := forRuntimeList_rawServeList staticMap rawSheet children rawInt1 newInt hext
              rw [hr] at hkidsEq
              dsimp only [] at hkidsEq
              rw [hkidsEq]
            · cases newInt.intern (residualDecls carried dynDecls) with
              | mk nidx n1 =>
                dsimp only []
                have hkidsEq := forRuntimeList_rawServeList staticMap rawSheet children rawInt1 n1 hext
                rw [hr] at hkidsEq
                dsimp only [] at hkidsEq
                rw [hkidsEq]

  theorem forRuntimeList_rawServeList (staticMap : StaticClassMap) (rawSheet : DynInterner) :
      ∀ (ns : List SpecNode) (rawInt newInt : DynInterner),
        (rawServeList staticMap rawInt ns).2.Extends rawSheet →
        forRuntimeList staticMap rawSheet newInt (rawServeList staticMap rawInt ns).1 =
          runtimeList staticMap newInt ns
    | [], _, _, _ => rfl
    | n :: ns, rawInt, newInt, hext => by
      unfold rawServeList at hext ⊢
      unfold runtimeList
      cases hp1 : rawServeNode staticMap rawInt n with
      | mk dn d1 =>
        rw [hp1] at hext
        dsimp only [] at hext ⊢
        have hext_n : (rawServeNode staticMap rawInt n).2.Extends rawSheet := by
          rw [hp1]
          exact DynInterner.extends_trans (rawServeList_extends staticMap d1 ns) hext
        have hhead := forRuntimeNode_rawServeNode staticMap rawSheet n rawInt newInt hext_n
        rw [hp1] at hhead
        dsimp only [] at hhead
        unfold forRuntimeList
        rw [hhead]
        cases hp2 : runtimeNode staticMap newInt n with
        | mk rdn n1 =>
          dsimp only []
          rw [forRuntimeList_rawServeList staticMap rawSheet ns d1 n1 hext]
end

/-- Serve-to-runtime structural equivalence: running the two-pass SSR pipeline
(`document.rs` -> `page_dyn.rs` `for_runtime_pair`) produces the exact same
DOM tree, attributes, CSS class sets, and `.xdN` dynamic stylesheet as
single-pass `runtimeInit` (`host/web-js`). -/
theorem serve_eq_runtime_init (staticMap : StaticClassMap) (roots : List SpecNode) :
    serve staticMap roots = runtimeInit staticMap roots := by
  unfold serve runtimeInit
  cases h : rawServeList staticMap {} roots with
  | mk rawRoots rawSheet =>
    dsimp only []
    have hEq := forRuntimeList_rawServeList staticMap rawSheet roots {} {}
      (by rw [h]; exact DynInterner.extends_refl rawSheet)
    rw [h] at hEq
    dsimp only [] at hEq
    rw [hEq]

/-! ## Adoption Walk and Zero-Write Theorem -/

/-- A corrective DOM or attribute write performed during adoption. -/
inductive Mutation where
  | replaceNode
  | setClass (classes : List String)
  | setAttrs (attrs : List DomAttr)
  | setInlineStyle (decls : List CssDecl)
  | setText (text : Option String)
  | setDynSheet
  deriving DecidableEq, Repr

/-- Outcome of adopting a served document against a runtime target. -/
structure AdoptResult where
  doc : DomDoc
  mutations : List Mutation

mutual
  /-- Adopt a served `DomNode` against a runtime target `DomNode`
  (`host/web-js/tree.js` `adopt()` + `shows()`), recording every corrective
  DOM or attribute write. -/
  def adoptNode : DomNode → DomNode → DomNode × List Mutation
    | .elem tag1 cls1 attrs1 st1 txt1 kids1, .elem tag2 cls2 attrs2 st2 txt2 kids2 =>
      if tag1 ≠ tag2 ∨ kids1.length ≠ kids2.length then
        (.elem tag2 cls2 attrs2 st2 txt2 kids2, [.replaceNode])
      else
        let mCls := if cls1 = cls2 then [] else [.setClass cls2]
        let mAttrs := if attrs1 = attrs2 then [] else [.setAttrs attrs2]
        let mStyle := if st1 = st2 then [] else [.setInlineStyle st2]
        let mText := if txt1 = txt2 then [] else [.setText txt2]
        let (kids', mKids) := adoptList kids1 kids2
        (.elem tag2 cls2 attrs2 st2 txt2 kids', mCls ++ mAttrs ++ mStyle ++ mText ++ mKids)

  def adoptList : List DomNode → List DomNode → List DomNode × List Mutation
    | [], [] => ([], [])
    | n1 :: ns1, n2 :: ns2 =>
      let (n', mn) := adoptNode n1 n2
      let (ns', mns) := adoptList ns1 ns2
      (n' :: ns', mn ++ mns)
    | _, ns2 => (ns2, [.replaceNode])
end

/-- Adopt a full served `DomDoc` against a runtime target `DomDoc`. -/
def adopt (served target : DomDoc) : AdoptResult :=
  let mSheet := if served.dynSheet = target.dynSheet then [] else [.setDynSheet]
  let (roots', mRoots) := adoptList served.roots target.roots
  { doc := { roots := roots', dynSheet := target.dynSheet },
    mutations := mSheet ++ mRoots }

mutual
  theorem adoptNode_self : ∀ (n : DomNode), adoptNode n n = (n, [])
    | .elem _ _ _ _ _ kids => by
      unfold adoptNode
      simp [adoptList_self kids]

  theorem adoptList_self : ∀ (ns : List DomNode), adoptList ns ns = (ns, [])
    | [] => rfl
    | n :: ns => by
      unfold adoptList
      rw [adoptNode_self n, adoptList_self ns]
      rfl
end

/-- Zero-write adoption: whenever the served document is structurally
equivalent to the runtime target, adopting it performs zero corrective DOM or
attribute mutations and leaves the served document untouched. -/
theorem adopt_zero_writes_of_equiv (served target : DomDoc) (h : served = target) :
    (adopt served target).mutations = [] ∧ (adopt served target).doc = served := by
  subst h
  unfold adopt
  simp [adoptList_self]

/-- End-to-end corollary: adopting a freshly served document under its own
checkpoint state produces zero DOM/attribute mutations. -/
theorem serve_adopt_zero_writes (staticMap : StaticClassMap) (roots : List SpecNode) :
    let served := serve staticMap roots
    let target := runtimeInit staticMap roots
    (adopt served target).mutations = [] ∧ (adopt served target).doc = served :=
  adopt_zero_writes_of_equiv _ _ (serve_eq_runtime_init staticMap roots)

/-! ## HTML/CSS Escaping and Strict CSP (`style-src-attr 'none'`) Soundness -/

/-- HTML text character escaper (`host/web/src/document_keys.rs` `escape(..., false)`). -/
def escapeTextChar : Char → List Char
  | '&' => ['&', 'a', 'm', 'p', ';']
  | '<' => ['&', 'l', 't', ';']
  | '>' => ['&', 'g', 't', ';']
  | c => [c]

/-- HTML quoted attribute value escaper (`document_keys.rs`, `page.rs` `escape_attr`). -/
def escapeAttrChar : Char → List Char
  | '&' => ['&', 'a', 'm', 'p', ';']
  | '"' => ['&', 'q', 'u', 'o', 't', ';']
  | '<' => ['&', 'l', 't', ';']
  | '>' => ['&', 'g', 't', ';']
  | '\r' => ['&', '#', '1', '3', ';']
  | c => [c]

def escapeTextChars (cs : List Char) : List Char :=
  cs.flatMap escapeTextChar

def escapeAttrChars (cs : List Char) : List Char :=
  cs.flatMap escapeAttrChar

def escapeText (s : String) : String :=
  String.ofList (escapeTextChars s.toList)

def escapeAttr (s : String) : String :=
  String.ofList (escapeAttrChars s.toList)

/-- CSS raw-text escaper for `<style data-exact-dyn>`: replaces every `</`
with `<\/` (`document_styles.rs` `PageStyles::css`, `page_dyn.rs` `DynInterner::write_style`). -/
def escapeCssChars : List Char → List Char
  | [] => []
  | '<' :: '/' :: rest => '<' :: '\\' :: '/' :: escapeCssChars rest
  | c :: rest => c :: escapeCssChars rest

/-- Whether `needle` occurs as a contiguous sublist of `haystack`. -/
def ContainsSublist {α : Type} (needle haystack : List α) : Prop :=
  ∃ p s, haystack = p ++ needle ++ s

theorem escapeTextChar_no_lt_gt (c : Char) :
    '<' ∉ escapeTextChar c ∧ '>' ∉ escapeTextChar c := by
  by_cases h1 : c = '&'
  · subst h1; decide
  · by_cases h2 : c = '<'
    · subst h2; decide
    · by_cases h3 : c = '>'
      · subst h3; decide
      · have hdef : escapeTextChar c = [c] := by
          unfold escapeTextChar
          split <;> first | exact absurd rfl h1 | exact absurd rfl h2 | exact absurd rfl h3 | rfl
        rw [hdef]
        simp only [List.mem_singleton]
        exact ⟨Ne.symm h2, Ne.symm h3⟩

theorem escapeTextChars_no_lt_gt (cs : List Char) :
    '<' ∉ escapeTextChars cs ∧ '>' ∉ escapeTextChars cs := by
  induction cs with
  | nil => simp [escapeTextChars]
  | cons c rest ih =>
    simp only [escapeTextChars, List.flatMap_cons, List.mem_append, not_or]
    exact ⟨⟨(escapeTextChar_no_lt_gt c).1, ih.1⟩, ⟨(escapeTextChar_no_lt_gt c).2, ih.2⟩⟩

/-- For arbitrary untrusted oracle text `s`, `escapeText s` contains neither
`'<'` nor `'>'`, preventing any `<script>`/`<style>`/element tag injection. -/
theorem escaped_text_injects_no_tag (s : String) :
    '<' ∉ (escapeText s).toList ∧ '>' ∉ (escapeText s).toList := by
  simp only [escapeText, String.toList_ofList]
  exact escapeTextChars_no_lt_gt s.toList

theorem escaped_text_no_open_tag_sublist (s : String) (tag : List Char) :
    ¬ ContainsSublist ('<' :: tag) (escapeText s).toList := by
  rintro ⟨p, suf, h⟩
  have hmem : '<' ∈ (escapeText s).toList := by
    rw [h]
    simp
  exact (escaped_text_injects_no_tag s).1 hmem

theorem escapeAttrChar_no_quote_lt_gt (c : Char) :
    '"' ∉ escapeAttrChar c ∧ '<' ∉ escapeAttrChar c ∧ '>' ∉ escapeAttrChar c := by
  by_cases h1 : c = '&'
  · subst h1; decide
  · by_cases h2 : c = '"'
    · subst h2; decide
    · by_cases h3 : c = '<'
      · subst h3; decide
      · by_cases h4 : c = '>'
        · subst h4; decide
        · by_cases h5 : c = '\r'
          · subst h5; decide
          · have hdef : escapeAttrChar c = [c] := by
              unfold escapeAttrChar
              split <;> first
                | exact absurd rfl h1 | exact absurd rfl h2 | exact absurd rfl h3
                | exact absurd rfl h4 | exact absurd rfl h5 | rfl
            rw [hdef]
            simp only [List.mem_singleton]
            exact ⟨Ne.symm h2, Ne.symm h3, Ne.symm h4⟩

theorem escapeAttrChars_no_quote_lt_gt (cs : List Char) :
    '"' ∉ escapeAttrChars cs ∧ '<' ∉ escapeAttrChars cs ∧ '>' ∉ escapeAttrChars cs := by
  induction cs with
  | nil => simp [escapeAttrChars]
  | cons c rest ih =>
    simp only [escapeAttrChars, List.flatMap_cons, List.mem_append, not_or]
    have hc := escapeAttrChar_no_quote_lt_gt c
    exact ⟨⟨hc.1, ih.1⟩, ⟨hc.2.1, ih.2.1⟩, ⟨hc.2.2, ih.2.2⟩⟩

theorem escaped_attr_no_quote_or_tag (s : String) :
    '"' ∉ (escapeAttr s).toList ∧ '<' ∉ (escapeAttr s).toList ∧ '>' ∉ (escapeAttr s).toList := by
  simp only [escapeAttr, String.toList_ofList]
  exact escapeAttrChars_no_quote_lt_gt s.toList

/-- Head character lemma for `escapeCssChars`: the first character of
`escapeCssChars (d :: rest)` is always `d`. -/
theorem escapeCssChars_head_eq (d : Char) (rest : List Char) :
    ∃ tail, escapeCssChars (d :: rest) = d :: tail := by
  cases rest with
  | nil => exact ⟨[], by simp [escapeCssChars]⟩
  | cons e es =>
    by_cases h : d = '<' ∧ e = '/'
    · obtain ⟨rfl, rfl⟩ := h
      exact ⟨'\\' :: '/' :: escapeCssChars es, rfl⟩
    · refine ⟨escapeCssChars (e :: es), ?_⟩
      by_cases hd : d = '<'
      · subst hd
        have he : e ≠ '/' := fun heq => h ⟨rfl, heq⟩
        simp [escapeCssChars, he]
      · simp [escapeCssChars, hd]

/-- For arbitrary untrusted CSS text inside `<style data-exact-dyn>`,
`escapeCssChars` never contains the contiguous sequence `"</"`, so no raw
`<style>` breakout (`</style><script>...`) can occur. -/
theorem escaped_css_no_style_close (cs : List Char) :
    ¬ ContainsSublist ['<', '/'] (escapeCssChars cs) := by
  match cs with
  | [] =>
    rintro ⟨p, s, h⟩
    cases p <;> simp [escapeCssChars] at h
  | [c] =>
    rintro ⟨p, s, h⟩
    rcases p with _ | ⟨a, _ | ⟨b, p'⟩⟩ <;> simp [escapeCssChars] at h
  | c :: d :: rest =>
    by_cases hcd : c = '<' ∧ d = '/'
    · obtain ⟨rfl, rfl⟩ := hcd
      rintro ⟨p, s, h⟩
      simp only [escapeCssChars] at h
      rcases p with _ | ⟨a, _ | ⟨b, _ | ⟨e, p'⟩⟩⟩
      · simp at h
      · simp at h
      · simp at h
      · simp only [List.cons_append, List.cons.injEq] at h
        exact escaped_css_no_style_close rest ⟨p', s, h.2.2.2⟩
    · have hstep : escapeCssChars (c :: d :: rest) = c :: escapeCssChars (d :: rest) := by
        by_cases hc : c = '<'
        · subst hc
          have hd : d ≠ '/' := fun heq => hcd ⟨rfl, heq⟩
          simp [escapeCssChars, hd]
        · simp [escapeCssChars, hc]
      rintro ⟨p, s, h⟩
      rw [hstep] at h
      cases p with
      | nil =>
        simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
        obtain ⟨rfl, htail⟩ := h
        obtain ⟨tail, ht⟩ := escapeCssChars_head_eq d rest
        rw [ht] at htail
        simp only [List.cons.injEq] at htail
        exact hcd ⟨rfl, htail.1⟩
      | cons a p' =>
        simp only [List.cons_append, List.cons.injEq] at h
        exact escaped_css_no_style_close (d :: rest) ⟨p', s, h.2⟩
termination_by cs.length

/-- Syntactically valid HTML attribute name that is never `"style"`. -/
def SafeAttrName (name : String) : Prop :=
  name ≠ "" ∧ name ≠ "style" ∧
    ∀ c ∈ name.toList, c ≠ ' ' ∧ c ≠ '=' ∧ c ≠ '"' ∧ c ≠ '<' ∧ c ≠ '>'

/-- Render one quoted attribute (` name="escaped"`). -/
def renderAttrChars (a : DomAttr) : List Char :=
  ' ' :: a.name.toList ++ ['=', '"'] ++ escapeAttrChars a.value.toList ++ ['"']

/-- Render a list of attributes in a start tag. -/
def renderAttrsChars : List DomAttr → List Char
  | [] => []
  | a :: rest => renderAttrChars a ++ renderAttrsChars rest

/-- Drop characters up to and including the first `delim`, returning `(prefix, rest)`. -/
def splitAtChar (delim : Char) : List Char → List Char × List Char
  | [] => ([], [])
  | c :: cs =>
    if c = delim then ([], cs)
    else
      let (pre, suf) := splitAtChar delim cs
      (c :: pre, suf)

theorem splitAtChar_snd_length_le (delim : Char) (l : List Char) :
    (splitAtChar delim l).2.length ≤ l.length := by
  induction l with
  | nil => simp [splitAtChar]
  | cons x xs ih =>
    simp only [splitAtChar]
    split <;> simp <;> omega

theorem splitAtChar_append_left {delim : Char} {pre suf : List Char}
    (hpre : delim ∉ pre) :
    splitAtChar delim (pre ++ delim :: suf) = (pre, suf) := by
  induction pre with
  | nil => simp [splitAtChar]
  | cons c cs ih =>
    simp only [List.mem_cons, not_or] at hpre
    simp only [List.cons_append, splitAtChar, Ne.symm hpre.1, ↓reduceIte]
    rw [ih hpre.2]

/-- Parse attribute names from a serialized start-tag attribute sequence
(` name="val" ...`). -/
def parseAttrNames : List Char → List String
  | [] => []
  | ' ' :: rest =>
    match _h1 : splitAtChar '=' rest with
    | (nameChars, '"' :: afterOpenQuote) =>
      match _h2 : splitAtChar '"' afterOpenQuote with
      | (_, afterCloseQuote) =>
        String.ofList nameChars :: parseAttrNames afterCloseQuote
    | (nameChars, _) => [String.ofList nameChars]
  | _ :: rest => parseAttrNames rest
termination_by cs => cs.length
decreasing_by
  · have hle1 := splitAtChar_snd_length_le '=' rest
    rw [_h1] at hle1
    have hle2 := splitAtChar_snd_length_le '"' afterOpenQuote
    rw [_h2] at hle2
    dsimp only [] at hle1 hle2
    simp only [List.length_cons] at hle1 ⊢
    omega
  · simp_wf

theorem parseAttrNames_renderAttrs (attrs : List DomAttr)
    (hsafe : ∀ a ∈ attrs, SafeAttrName a.name) :
    parseAttrNames (renderAttrsChars attrs) = attrs.map DomAttr.name := by
  induction attrs with
  | nil => simp [parseAttrNames, renderAttrsChars]
  | cons a rest ih =>
    have ha : SafeAttrName a.name := hsafe a (List.mem_cons_self ..)
    have hrest : ∀ b ∈ rest, SafeAttrName b.name :=
      fun b hb => hsafe b (List.mem_cons_of_mem _ hb)
    have hnoEq : '=' ∉ a.name.toList := fun h => (ha.2.2 '=' h).2.1 rfl
    have hnoQ : '"' ∉ escapeAttrChars a.value.toList :=
      (escapeAttrChars_no_quote_lt_gt a.value.toList).1
    have hrew : renderAttrsChars (a :: rest) =
        ' ' :: (a.name.toList ++ '=' :: ('"' :: (escapeAttrChars a.value.toList ++ '"' :: renderAttrsChars rest))) := by
      simp [renderAttrsChars, renderAttrChars, List.append_assoc]
    rw [hrew, parseAttrNames]
    split
    · rename_i nameChars afterOpenQuote heq
      rw [splitAtChar_append_left hnoEq] at heq
      cases heq
      rw [splitAtChar_append_left hnoQ]
      dsimp only []
      rw [String.ofList_toList, ih hrest]
      rfl
    · rename_i nameChars snd hne heq
      rw [splitAtChar_append_left hnoEq] at heq
      cases heq
      exact (hne _ rfl).elim

/-- Start-tag attributes emitted for a `DomNode` (combining `class` with
`attrs` and any residual `inlineStyle` if non-empty). -/
def startTagAttrs (n : DomNode) : List DomAttr :=
  match n with
  | .elem _ classes attrs inlineStyle _ _ =>
    let classAttr :=
      if classes.isEmpty then []
      else [{ name := "class", value := String.intercalate " " classes }]
    let styleAttr :=
      if inlineStyle.isEmpty then []
      else [{ name := "style", value := "" }]
    classAttr ++ attrs ++ styleAttr

theorem safe_class_attr_name : SafeAttrName "class" := by
  refine ⟨by decide, by decide, ?_⟩
  intro c hc
  have hcl : "class".toList = ['c', 'l', 'a', 's', 's'] := by decide
  rw [hcl] at hc
  simp only [List.mem_cons, List.not_mem_nil, or_false] at hc
  rcases hc with rfl | rfl | rfl | rfl | rfl <;> decide

/-- HTML escaping soundness: for any `DomNode` with `inlineStyle = []` and
safe non-`style` attribute names (carrying arbitrary untrusted oracle string
values), parsing the serialized HTML start tag yields zero `"style"` attributes. -/
theorem escaped_html_no_style_attr (n : DomNode)
    (hnoInline : match n with | .elem _ _ _ st _ _ => st = [])
    (hsafe : match n with | .elem _ _ attrs _ _ _ => ∀ a ∈ attrs, SafeAttrName a.name) :
    "style" ∉ parseAttrNames (renderAttrsChars (startTagAttrs n)) := by
  cases n with
  | elem tag classes attrs st txt kids =>
    dsimp only [] at hnoInline hsafe
    subst hnoInline
    have hall : ∀ a ∈ startTagAttrs (.elem tag classes attrs [] txt kids), SafeAttrName a.name := by
      intro a ha
      simp only [startTagAttrs, List.isEmpty_nil, ↓reduceIte, List.append_nil, List.mem_append] at ha
      rcases ha with hcls | hattr
      · split at hcls
        · cases hcls
        · simp only [List.mem_singleton] at hcls
          subst hcls
          exact safe_class_attr_name
      · exact hsafe a hattr
    rw [parseAttrNames_renderAttrs _ hall]
    intro hmem
    simp only [List.mem_map] at hmem
    obtain ⟨a, ha, heq⟩ := hmem
    exact (hall a ha).2.1 heq

/-- Recursive strict CSP `style-src-attr 'none'` safety predicate on a DOM tree:
every node at every depth has empty `inlineStyle`, no `"style"` attribute, and
its serialized HTML start tag parses zero `"style"` attributes. -/
def CspAttrNoneSafeNode : DomNode → Prop
  | n@(.elem _ _ attrs st _ kids) =>
    st = [] ∧
    (∀ a ∈ attrs, a.name ≠ "style") ∧
    "style" ∉ parseAttrNames (renderAttrsChars (startTagAttrs n)) ∧
    ∀ k ∈ kids, CspAttrNoneSafeNode k

/-- Strict CSP `style-src-attr 'none'` safety on a whole `DomDoc`. -/
def satisfiesCspAttrNone (doc : DomDoc) : Prop :=
  ∀ r ∈ doc.roots, CspAttrNoneSafeNode r

/-- Well-formedness of authored attribute names on a `SpecNode` (every non-`"style"`
attribute has a valid HTML attribute name; any `"style"` attribute is stripped by
`serve`; attribute values, text contents, and CSS declarations are completely
unrestricted untrusted strings). -/
def SafeSpecAttrs : SpecNode → Prop
  | .elem _ _ attrs _ _ kids =>
    (∀ a ∈ attrs, a.name ≠ "style" → SafeAttrName a.name) ∧
    ∀ k ∈ kids, SafeSpecAttrs k

mutual
  theorem runtimeNode_csp_safe (staticMap : StaticClassMap) :
      ∀ (n : SpecNode) (interner : DynInterner),
        SafeSpecAttrs n →
        CspAttrNoneSafeNode (runtimeNode staticMap interner n).1
    | .elem tag staticClass attrs dynDecls text children, interner, hsafe => by
      simp only [SafeSpecAttrs] at hsafe
      obtain ⟨hattrs, hkids⟩ := hsafe
      have hstrippedSafe : ∀ a ∈ stripStyleAttrs attrs, SafeAttrName a.name := by
        intro a ha
        simp only [stripStyleAttrs, List.mem_filter, bne_iff_ne] at ha
        exact hattrs a ha.1 ha.2
      unfold runtimeNode
      dsimp only []
      split
      · unfold CspAttrNoneSafeNode
        refine ⟨rfl, stripStyleAttrs_no_style attrs, ?_,
          runtimeList_csp_safe staticMap children interner hkids⟩
        exact escaped_html_no_style_attr _ rfl hstrippedSafe
      · unfold CspAttrNoneSafeNode
        refine ⟨rfl, stripStyleAttrs_no_style attrs, ?_,
          runtimeList_csp_safe staticMap children _ hkids⟩
        exact escaped_html_no_style_attr _ rfl hstrippedSafe

  theorem runtimeList_csp_safe (staticMap : StaticClassMap) :
      ∀ (ns : List SpecNode) (interner : DynInterner),
        (∀ r ∈ ns, SafeSpecAttrs r) →
        ∀ r ∈ (runtimeList staticMap interner ns).1, CspAttrNoneSafeNode r
    | [], _, _, _, hr => by cases hr
    | n :: ns, interner, hsafe, r, hr => by
      unfold runtimeList at hr
      have hn := runtimeNode_csp_safe staticMap n interner (hsafe n (List.mem_cons_self ..))
      have hns : ∀ m ∈ ns, SafeSpecAttrs m :=
        fun m hm => hsafe m (List.mem_cons_of_mem _ hm)
      cases h1 : runtimeNode staticMap interner n with
      | mk dn d1 =>
        rw [h1] at hn hr
        dsimp only [] at hn hr
        cases h2 : runtimeList staticMap d1 ns with
        | mk dns d2 =>
          rw [h2] at hr
          dsimp only [] at hr
          simp only [List.mem_cons] at hr
          rcases hr with rfl | hr'
          · exact hn
          · have hrest := runtimeList_csp_safe staticMap ns d1 hns r
            rw [h2] at hrest
            exact hrest hr'
end

theorem runtimeInit_csp_safe (staticMap : StaticClassMap) (roots : List SpecNode)
    (hsafe : ∀ r ∈ roots, SafeSpecAttrs r) :
    satisfiesCspAttrNone (runtimeInit staticMap roots) :=
  runtimeList_csp_safe staticMap roots {} hsafe

/-- Strict CSP `style-src-attr 'none'` soundness: for any static class table
and any view forest with syntactically valid attribute names and arbitrary
untrusted attribute values, text contents, and CSS declarations, the document
emitted by the two-pass `serve` pipeline satisfies `style-src-attr 'none'` at
every node. -/
theorem csp_attr_none_safe (staticMap : StaticClassMap) (roots : List SpecNode)
    (hsafe : ∀ r ∈ roots, SafeSpecAttrs r) :
    satisfiesCspAttrNone (serve staticMap roots) := by
  rw [serve_eq_runtime_init]
  exact runtimeInit_csp_safe staticMap roots hsafe

end Contract.ServeEquiv
