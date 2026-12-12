/-
  Soma graph certificates. Only Lean's prelude is needed. The search for
  witnesses is untrusted. Each exported theorem checks its finite premises
  by kernel reduction and concludes a statement about *unbounded* paths.

  Each machine provides its transition declarations, the interpreter's
  ordered candidates and the checker's adjacency list. Modeled guards are
  evaluated in a scope built for each move. Other guard outcomes are arbitrary.
  The status journal models sequential calls, commits and rollbacks.
  It assumes reliable storage and supplied handler frames.
-/

namespace Soma

abbrev Graph := List (List Nat)

def next (g : Graph) (s : Nat) : List Nat := g[s]?.getD []

/-- A finite path, possibly of length zero, avoiding every state in skip.
    Both endpoints count. Ordinary reachability has an empty skip list. -/
inductive Path (g : Graph) (start : Nat) (skip : List Nat) : Nat → Prop where
  | startHere : start ∉ skip → Path g start skip start
  | step {s t} : Path g start skip s → t ∈ next g s → t ∉ skip → Path g start skip t

abbrev Reach (g : Graph) (start : Nat) := Path g start []

/-- Discovery order, last discovery first. Every non-root vertex must have
    a predecessor discovered strictly earlier, ruling out circular evidence. -/
def discovered (g : Graph) (root : Nat) : List Nat → Bool
  | [] => true
  | s :: rest =>
    (s == root || rest.any (fun p => (next g p).contains s)) && discovered g root rest

theorem discovered_sound {g : Graph} {root : Nat} {xs : List Nat}
    (h : discovered g root xs = true) : ∀ s ∈ xs, Reach g root s := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    simp only [discovered, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq,
      List.any_eq_true, List.contains_iff_mem] at h
    intro s hs
    rcases List.mem_cons.mp hs with rfl | hs
    · rcases h.1 with rfl | ⟨p, hp, edge⟩
      · exact .startHere (by simp)
      · exact .step (ih h.2 p hp) edge (by simp)
    · exact ih h.2 s hs

/-- An inductive invariant for paths which have not visited a required state. -/
def closed (g : Graph) (root : Nat) (skip inv : List Nat) : Bool :=
  let ok := fun s => skip.contains s || inv.contains s
  ok root && inv.all (fun s => (next g s).all ok)

theorem closed_sound {g : Graph} {root : Nat} {skip inv : List Nat}
    (h : closed g root skip inv = true) {s : Nat} (path : Path g root skip s) :
    s ∈ inv := by
  simp only [closed, Bool.and_eq_true, Bool.or_eq_true, List.contains_iff_mem,
    List.all_eq_true] at h
  induction path with
  | startHere hn => exact h.1.resolve_left hn
  | step _ edge hn ih => exact (h.2 _ ih _ edge).resolve_left hn

theorem alwaysIn (g : Graph) (root : Nat) (allowed : List Nat)
    (h : closed g root [] allowed = true) : ∀ s, Reach g root s → s ∈ allowed :=
  fun _ path => closed_sound h path

/-- Every row can be reached, and no path can leave the table. -/
theorem exactReach (g : Graph) (root : Nat) (xs : List Nat)
    (h : discovered g root xs = true)
    (cover : (List.range g.length).all (fun s => xs.contains s) = true)
    (bounded : closed g root [] (List.range g.length) = true) :
    ∀ s, Reach g root s ↔ s < g.length := by
  intro s
  constructor
  · intro path
    exact List.mem_range.mp (closed_sound bounded path)
  · intro hs
    exact discovered_sound h s (List.contains_iff_mem.mp
      (List.all_eq_true.mp cover s (List.mem_range.mpr hs)))

/-- With skip = [] this proves 'never'. With a nonempty skip it proves
    'requires': there is no path to target avoiding all required states. -/
theorem excluded (g : Graph) (root target : Nat) (skip inv : List Nat)
    (h : closed g root skip inv = true) (absent : target ∉ inv) :
    ¬ Path g root skip target :=
  fun path => absent (closed_sound h path)

/-- 'After ... never' counts at least one step, even when trigger = banned. -/
theorem afterNever (g : Graph) (trigger banned : Nat) (inv : List Nat)
    (h : closed g trigger [] inv = true)
    (safe : inv.all (fun s => !(next g s).contains banned) = true) :
    ∀ s, Reach g trigger s → banned ∉ next g s := by
  intro s path
  have hs := List.all_eq_true.mp safe s (closed_sound h path)
  simpa using hs

/-- A maximal path is infinite, repeating its last state at a dead end.
    Stuttering at a nonterminal requires an actual self-loop. -/
def Run (g : Graph) (r : Nat → Nat) : Prop :=
  ∀ i, r (i+1) ∈ next g (r i) ∨ (next g (r i) = [] ∧ r (i+1) = r i)

def Eventually (g : Graph) (start : Nat) (goal : List Nat) : Prop :=
  ∀ r, Run g r → r 0 = start → ∃ i, r i ∈ goal

/-- Each non-goal must make progress on EVERY edge. The tail is a
    strictly smaller certificate, so a cycle cannot support itself. -/
def ranked (g : Graph) (goal : List Nat) : List Nat → Bool
  | [] => true
  | s :: rest =>
    (goal.contains s || (!(next g s).isEmpty &&
      (next g s).all (fun t => rest.contains t))) && ranked g goal rest

theorem ranked_sound {g : Graph} {goal xs : List Nat}
    (h : ranked g goal xs = true) : ∀ s ∈ xs, Eventually g s goal := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    simp only [ranked, Bool.and_eq_true, Bool.or_eq_true, List.contains_iff_mem,
      List.all_eq_true] at h
    intro s hs
    rcases List.mem_cons.mp hs with rfl | hs
    · intro r run start
      subst s
      rcases h.1 with hit | ⟨nonempty, progress⟩
      · exact ⟨0, hit⟩
      · have edge : r 1 ∈ next g (r 0) := by
          rcases run 0 with edge | ⟨dead, _⟩
          · exact edge
          · simp [dead] at nonempty
        obtain ⟨i, hit⟩ := ih h.2 _ (progress _ edge) (fun n => r (n+1))
          (fun n => run (n+1)) rfl
        exact ⟨i+1, hit⟩
    · exact ih h.2 s hs

theorem inevitable (g : Graph) (start : Nat) (goal xs : List Nat)
    (h : ranked g goal xs = true) (member : start ∈ xs) :
    Eventually g start goal :=
  ranked_sound h start member

/- Runtime dispatch. The first matching declaration selects the guard.
   Graph adjacency forgets order and duplicate targets, so we check the
   ordered list against the declarations before comparing edge sets. -/
structure Rule where
  source : Option Nat  -- none denotes the wildcard
  target : Nat
  exceptStates : List Nat

abbrev Row := List (Nat × Nat)  -- (target, zero-based declaration index)
abbrev Dispatch := List Row

def row (d : Dispatch) (s : Nat) : Row := d[s]?.getD []

def expand (rules : List Rule) (s : Nat) : Row :=
  rules.zipIdx.filterMap fun (rule, i) =>
    let matchesSource := match rule.source with
      | some src => src == s
      | none => s != rule.target && !rule.exceptStates.contains s
    if matchesSource then some (rule.target, i) else none

def selectEdge (d : Dispatch) (s t : Nat) : Option (Nat × Nat) :=
  (row d s).find? fun p => p.1 == t

def aligned (g : Graph) (rules : List Rule) (d : Dispatch) : Bool :=
  d.length == g.length && (List.range g.length).all fun s =>
    row d s == expand rules s &&
    (row d s).all (fun p => (next g s).contains p.1) &&
    (next g s).all (fun t => (selectEdge d s t).isSome)

structure Agreement (g : Graph) (rules : List Rule) (d : Dispatch) : Prop where
  ordered : ∀ s, row d s = if s < g.length then expand rules s else []
  edges : ∀ s t, (selectEdge d s t).isSome = true ↔ t ∈ next g s

theorem dispatch_sound (g : Graph) (rules : List Rule) (d : Dispatch)
    (h : aligned g rules d = true) : Agreement g rules d := by
  simp only [aligned, Bool.and_eq_true, beq_iff_eq, List.all_eq_true,
    List.contains_iff_mem, List.mem_range] at h
  have outside : ∀ s, g.length ≤ s → row d s = [] := by
    intro s hs
    have le : d.length ≤ s := h.1 ▸ hs
    simp [row, List.getElem?_eq_none le]
  constructor
  · intro s
    split
    · rename_i hs
      exact (h.2 s hs).1.1
    · rename_i hs
      exact outside s (Nat.le_of_not_gt hs)
  · intro s t
    by_cases hs : s < g.length
    · obtain ⟨⟨_, subset⟩, cover⟩ := h.2 s hs
      refine ⟨?_, cover t⟩
      intro chosen
      obtain ⟨p, hp, ht⟩ := List.find?_isSome.mp chosen
      exact (beq_iff_eq.mp ht : p.1 = t) ▸ subset p hp
    · have le := Nat.le_of_not_gt hs
      simp [selectEdge, outside s le, next, List.getElem?_eq_none le]

/-- A call may supply its expected source. Guard and invariant results
    may differ on every call. They can reject the selected edge, but
    cannot redirect the move or fall through to a later declaration. -/
def accepts (d : Dispatch) (s t : Nat) (expected : Option Nat) (allow : Nat → Bool) : Bool :=
  expected.all (· == s) && (selectEdge d s t).any (fun p => allow p.2)

theorem accepted_choice {d s t expected allow} (ok : accepts d s t expected allow = true) :
    ∃ i, selectEdge d s t = some (t, i) ∧ allow i = true := by
  simp only [accepts, Bool.and_eq_true] at ok
  obtain ⟨⟨v, i⟩, chosen⟩ := Option.isSome_iff_exists.mp (show (selectEdge d s t).isSome from by
    cases h : selectEdge d s t <;> simp_all [Option.any])
  have hit := List.find?_some chosen
  have target : v = t := beq_iff_eq.mp hit
  subst v
  exact ⟨i, chosen, by simpa [chosen, Option.any] using ok.2⟩

/-- Every possible source selects the same declaration when it can enter t. -/
def soleEntry (d : Dispatch) (t i : Nat) : Bool :=
  (List.range d.length).all fun s => (selectEdge d s t).all fun p => p.2 == i

theorem soleEntry_sound {d s t i j} (only : soleEntry d t i = true)
    (chosen : selectEdge d s t = some (t, j)) : j = i := by
  have inside : s < d.length := by
    by_cases outside : s < d.length
    · exact outside
    simp [selectEdge, row, List.getElem?_eq_none (Nat.le_of_not_gt outside)] at chosen
  have unique := List.all_eq_true.mp only s (List.mem_range.mpr inside)
  simpa [chosen, Option.all] using unique

theorem step_sound {g : Graph} {rules : List Rule} {d : Dispatch}
    (a : Agreement g rules d) {s t : Nat} {expected : Option Nat} {allow : Nat → Bool}
    (ok : accepts d s t expected allow = true) :
    (expected = none ∨ expected = some s) ∧ t ∈ next g s := by
  simp only [accepts, Bool.and_eq_true] at ok
  obtain ⟨src, chosen⟩ := ok
  constructor
  · cases expected <;> simp_all [Option.all]
  · apply (a.edges s t).mp
    cases e : selectEdge d s t <;> simp_all [Option.any]

/-- Successful moves for one instance. The optional skip list records
    that a trace has avoided certain states, as required for precedence. -/
inductive Execution (d : Dispatch) (start : Nat) (skip : List Nat) : Nat → Prop where
  | fresh : start ∉ skip → Execution d start skip start
  | move {s t expected allow} : Execution d start skip s →
      accepts d s t expected allow = true → t ∉ skip → Execution d start skip t

theorem execution_sound {g : Graph} {rules : List Rule} {d : Dispatch}
    (a : Agreement g rules d) {start : Nat} {skip : List Nat} {s : Nat}
    (trace : Execution d start skip s) : Path g start skip s := by
  induction trace with
  | fresh h => exact .startHere h
  | move _ ok hn ih => exact .step ih (step_sound a ok).2 hn

/-- Progress is an extra assumption. Count successful calls, repeating
    the final state only if there are no candidates. An instance blocked
    forever by guards at a nonterminal does not satisfy this premise. -/
def Progressing (d : Dispatch) (r : Nat → Nat) : Prop :=
  ∀ i, (∃ expected allow, accepts d (r i) (r (i+1)) expected allow = true) ∨
    (row d (r i) = [] ∧ r (i+1) = r i)

theorem progress_sound {g : Graph} {rules : List Rule} {d : Dispatch}
    (a : Agreement g rules d) {r : Nat → Nat} (moves : Progressing d r) : Run g r := by
  intro i
  rcases moves i with ⟨_, _, ok⟩ | ⟨empty, same⟩
  · exact .inl (step_sound a ok).2
  · refine .inr ⟨?_, same⟩
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro t ht
    have chosen := (a.edges _ _).mpr ht
    simp [selectEdge, empty] at chosen

/- Transition guards. Names and strings are UTF-8 bytes, ordered
   lexicographically as in Rust. Keep names in the expression so there is
   no separate numbering of variables to reconcile with the assumption.
   A failed evaluation is different from the absent value (). -/
abbrev Key := List Nat

inductive GuardValue where
  | num (n : Int)
  | text (bytes : List Nat)
  | flag (b : Bool)
  | fields (entries : List (Key × GuardValue))
  | unit
  | error

def passed : GuardValue → Bool
  | .flag b => b
  | _ => false

@[simp] theorem passed_true {v : GuardValue} : passed v = true ↔ v = .flag true := by
  cases v <;> simp [passed]

/- Supplied maps have unique keys. Compare their contents independently
    of insertion order, including any nested maps. -/
mutual
  def sameValue : GuardValue → GuardValue → Bool
    | .num x, .num y => x == y
    | .text x, .text y => x == y
    | .flag x, .flag y => x == y
    | .unit, .unit => true
    | .fields xs, .fields ys => xs.length == ys.length && sameFields xs ys
    | _, _ => false
  def sameFields : List (Key × GuardValue) → List (Key × GuardValue) → Bool
    | [], _ => true
    | (k, v) :: xs, ys => (ys.lookup k).any (sameValue v) && sameFields xs ys
end

abbrev Bindings := Key → GuardValue

structure GuardFrame where
  id : Key
  locals : Key → Option GuardValue := fun _ => none
  slots : Key → Option GuardValue := fun _ => none
  variants : Key → Option GuardValue := fun _ => none

def utf8 (s : String) : List Nat := s.toUTF8.data.toList.map UInt8.toNat

/-- Reserved names come from the move. For other names the interpreter
    checks locals, then slots, variants, and finally bare state names.
    A present binding can contain unit or an error and still shadows later
    sources. The frame supplies the lookup results for slots and variants. -/
def transitionBindings (states : List (List Nat)) (s t : Nat)
    (frame : GuardFrame) : Bindings := fun name =>
  if name == utf8 "_id" then .text frame.id
  else if name == utf8 "_from" then (states[s]?.map GuardValue.text).getD .error
  else if name == utf8 "_to" then (states[t]?.map GuardValue.text).getD .error
  else
    let found := (frame.locals name).orElse fun _ =>
      (frame.slots name).orElse fun _ =>
        (frame.variants name).orElse fun _ =>
          if states.contains name then some (.text name) else none
    found.getD .error

inductive Comparison where
  | lt | gt | le | ge | eq | ne
  deriving DecidableEq

inductive Term where
  | lit (v : GuardValue)
  | var (name : Key)
  | field (parent : Term) (name : Key)
  | coalesce (a b : Term)
  | branch (test yes no : Term)
  | add (a b : Term)
  | sub (a b : Term)
  | mul (maxBits : Nat) (a b : Term)
  | rem (a b : Term)
  | cmp (op : Comparison) (a b : Term)
  | both (a b : Term)
  | either (a b : Term)
  | neg (a : Term)

def compareInt (op : Comparison) (x y : Int) : Bool :=
  match op with
  | .lt => decide (x < y)
  | .gt => decide (x > y)
  | .le => decide (x ≤ y)
  | .ge => decide (x ≥ y)
  | .eq => decide (x = y)
  | .ne => decide (x ≠ y)

def equality (op : Comparison) (same : Bool) : GuardValue :=
  match op with
  | .eq => .flag same
  | .ne => .flag (!same)
  | _ => .error

def compareValues (op : Comparison) : GuardValue → GuardValue → GuardValue
  | .error, _ | _, .error => .error
  | .unit, .unit => equality op true
  | .unit, _ | _, .unit => equality op false
  | .num x, .num y => .flag (compareInt op x y)
  | .text x, .text y => .flag (match op with
    | .lt => decide (x < y)
    | .gt => decide (x > y)
    | .le => decide (x ≤ y)
    | .ge => decide (x ≥ y)
    | .eq => decide (x = y)
    | .ne => decide (x ≠ y))
  | .flag x, .flag y => equality op (x == y)
  | .fields xs, .fields ys => equality op (sameValue (.fields xs) (.fields ys))
  | _, _ => .error

def condition : GuardValue → GuardValue
  | .unit => .flag false
  | .flag b => .flag b
  | _ => .error

def intBits (n : Int) : Nat := if n = 0 then 0 else n.natAbs.log2 + 1

def evaluate (env : Bindings) : Term → GuardValue
  | .lit v => v
  | .var key => env key
  | .field parent key => match evaluate env parent with
    | .fields entries => (entries.lookup key).getD .unit
    | _ => .error
  | .coalesce a b => match evaluate env a with
    | .unit => evaluate env b
    | x => x
  | .branch test yes no => match condition (evaluate env test) with
    | .flag true => evaluate env yes
    | .flag false => evaluate env no
    | _ => .error
  | .add a b => match evaluate env a, evaluate env b with
    | .num x, .num y => .num (x + y)
    | .text x, .text y => .text (x ++ y)
    | _, _ => .error
  | .sub a b => match evaluate env a, evaluate env b with
    | .num x, .num y => .num (x - y)
    | _, _ => .error
  | .mul maxBits a b => match evaluate env a, evaluate env b with
    | .num x, .num y =>
      if intBits x + intBits y > maxBits then .error else .num (x * y)
    | _, _ => .error
  | .rem a b => match evaluate env a, evaluate env b with
    | .num x, .num y => if y = 0 then .error else .num (x.tmod y)
    | _, _ => .error
  | .cmp op a b => compareValues op (evaluate env a) (evaluate env b)
  | .both a b => match condition (evaluate env a) with
    | .flag true => condition (evaluate env b)
    | .flag false => .flag false
    | _ => .error
  | .either a b => match condition (evaluate env a) with
    | .flag true => .flag true
    | .flag false => condition (evaluate env b)
    | _ => .error
  | .neg a => match condition (evaluate env a) with
    | .flag b => .flag (!b)
    | _ => .error

def Holds (env : Bindings) (e : Term) : Prop := evaluate env e = .flag true

theorem both_true {env : Bindings} {a b : Term} :
    Holds env (.both a b) ↔ Holds env a ∧ Holds env b := by
  unfold Holds
  rw [evaluate]
  cases evaluate env a <;> cases evaluate env b <;> simp [condition] <;> split <;> simp_all

/-- Only this direction holds. An error on the left stops evaluation even
    when the right operand on its own would pass. -/
theorem either_true {env : Bindings} {a b : Term} (ok : Holds env (.either a b)) :
    Holds env a ∨ Holds env b := by
  unfold Holds at *
  rw [evaluate] at ok
  cases l : evaluate env a <;> cases r : evaluate env b <;>
    simp [l, r, condition] at ok ⊢ <;> first | assumption | (split at ok <;> simp_all)

/- Necessary integer constraints on a successful evaluation. Keep only
   direct comparisons to integer literals and conjunctions. Forgetting
   other conjuncts weakens the premise and is safe for exclusion proofs.
   Unit != n also succeeds, so != must not force a numeric binding. -/
def number : GuardValue → Int
  | .num n => n
  | _ => 0

def constraints (env : Bindings) : Term → Prop
  | .both a b => constraints env a ∧ constraints env b
  | .cmp op (.var i) (.lit (.num n)) => op = .ne ∨ compareInt op (number (env i)) n = true
  | .cmp op (.lit (.num n)) (.var i) => op = .ne ∨ compareInt op n (number (env i)) = true
  | _ => True

theorem necessary {env : Bindings} {e : Term} (ok : Holds env e) : constraints env e := by
  induction e with
  | both a b ih jh =>
    exact ⟨ih (both_true.mp ok).1, jh (both_true.mp ok).2⟩
  | cmp op a b =>
    unfold constraints
    split
    · contradiction
    · rename_i cmp i n he
      rw [he] at ok
      cases h : env i <;> cases cmp <;>
        simp [Holds, evaluate, compareValues, number, equality, h] at ok ⊢ <;> assumption
    · rename_i cmp n i he
      rw [he] at ok
      cases h : env i <;> cases cmp <;>
        simp [Holds, evaluate, compareValues, number, equality, h] at ok ⊢ <;> assumption
    · trivial
  | _ => trivial

inductive Guard where
  | free
  | external
  | test (expression : Term)

/-- Other checks include invariants and, for an external guard, its
    result. They may veto a move, but cannot override a failed test. -/
def allow (guards : List Guard) (env : Bindings) (other : Nat → Bool) (i : Nat) : Bool :=
  match guards[i]? with
  | some (.test e) => passed (evaluate env e) && other i
  | some .free | some .external => other i
  | none => false

theorem selected_guard {d : Dispatch} {guards : List Guard} {env : Bindings}
    {s t i : Nat} {expected : Option Nat} {other : Nat → Bool} {e : Term}
    (chosen : selectEdge d s t = some (t, i)) (tested : guards[i]? = some (.test e))
    (ok : accepts d s t expected (allow guards env other) = true) : Holds env e := by
  simp [accepts, chosen, Option.any, allow, tested] at ok
  exact ok.2.1

/-- Only the winning declaration can require the premise. For example,
    a settlement call need not bind the amount read by an earlier guard. -/
def meets (d : Dispatch) (s t : Nat) (env : Bindings)
    (premise : Term) (relevant : List Nat) : Bool :=
  (selectEdge d s t).all fun edge =>
    !relevant.contains edge.2 || passed (evaluate env premise)

/-- Resolve the premise and guard in the same scope on a relevant call. -/
inductive GuardedTrace (d : Dispatch) (guards : List Guard)
    (scope : Nat → Nat → GuardFrame → Bindings) (premise : Term)
    (relevant : List Nat) (start : Nat) (skip : List Nat) : Nat → Prop where
  | fresh : start ∉ skip → GuardedTrace d guards scope premise relevant start skip start
  | move {s t expected frame other} : GuardedTrace d guards scope premise relevant start skip s →
      meets d s t (scope s t frame) premise relevant = true →
      accepts d s t expected (allow guards (scope s t frame) other) = true →
      t ∉ skip → GuardedTrace d guards scope premise relevant start skip t

theorem forget_guards {d guards scope premise relevant start skip s}
    (trace : GuardedTrace d guards scope premise relevant start skip s) : Execution d start skip s := by
  induction trace with
  | fresh h => exact .fresh h
  | move _ _ ok hn ih => exact .move ih ok hn

theorem allowed_constraints {guards env other i} (ok : allow guards env other i = true) :
    match guards[i]? with
    | some (.test e) => constraints env e
    | _ => True := by
  unfold allow at ok
  split at ok
  · rename_i e h
    rw [h]
    simp at ok
    exact necessary ok.1
  all_goals simp_all

def Impossible (guards : List Guard) (premise : Term) (blocked : List Nat) : Prop :=
  ∀ i ∈ blocked, ∀ env other, Holds env premise → allow guards env other i = true → False

/-- Keep original row and declaration indices, even if some states
    become unreachable. The graph overapproximates successful calls. -/
def remaining (d : Dispatch) (blocked : List Nat) : Graph :=
  d.map fun xs => (xs.filter fun p => !blocked.contains p.2).map Prod.fst

theorem remaining_sound {d guards scope premise start skip s blocked}
    (removed : Impossible guards premise blocked)
    (trace : GuardedTrace d guards scope premise blocked start skip s) :
    Path (remaining d blocked) start skip s := by
  induction trace with
  | fresh h => exact .startHere h
  | @move u t expected frame other _ holds ok hn ih =>
    refine .step ih ?_ hn
    obtain ⟨i, chosen, passes⟩ := accepted_choice ok
    have mem := List.mem_of_find?_eq_some chosen
    have keep : i ∉ blocked := by
      intro hi
      apply removed i hi (scope u t frame) other _ passes
      simpa [meets, chosen, Option.all, hi, Holds] using holds
    have eq : next (remaining d blocked) u =
        ((row d u).filter fun p => !blocked.contains p.2).map Prod.fst := by
      simp only [next, remaining, row, List.getElem?_map]
      cases d[u]? <;> rfl
    rw [eq]
    exact List.mem_map.mpr ⟨(t, i), List.mem_filter.mpr ⟨mem, by simp [keep]⟩, rfl⟩

/- The status slot of one machine. Absence and a stored initial state
   are different. Both start a transition at the machine's initial state.
   The journal saves the previous *option*, newest write first. -/
abbrev Store := Key → Option Nat

structure Journal where
  store : Store
  undo : List (Key × Option Nat) := []

def put (store : Store) (key : Key) (value : Option Nat) : Store :=
  fun id => if id = key then value else store id

def Journal.write (j : Journal) (key : Key) (target : Nat) : Journal :=
  ⟨put j.store key (some target), (key, j.store key) :: j.undo⟩

/-- Within one transaction a savepoint is the number of earlier writes.
    We count just status writes in the projected journal. -/
def Journal.rewind (j : Journal) (mark : Nat) : Journal :=
  let count := j.undo.length - mark
  ⟨(j.undo.take count).foldl (fun store entry => put store entry.1 entry.2) j.store,
    j.undo.drop count⟩

def Journal.rollback (j : Journal) : Store := (j.rewind 0).store

theorem Journal.undo_write (j : Journal) (key : Key) (target mark : Nat)
    (before : mark ≤ j.undo.length) :
    (j.write key target).rewind mark = j.rewind mark := by
  have restore : put (put j.store key (some target)) key (j.store key) = j.store := by
    funext id
    by_cases h : id = key <;> simp [put, h]
  have count : j.undo.length + 1 - mark = (j.undo.length - mark) + 1 := by omega
  simp only [rewind, write, List.length_cons, count, List.take_succ_cons,
    List.drop_succ_cons, List.foldl_cons, restore]

structure Call where
  frame : GuardFrame
  target : Nat
  expected : Option Nat := none
  other : Nat → Bool := fun _ => true

structure Batch where
  calls : List Call
  commit : Bool := true

/-- A nested try within one transaction. The caller supplies the outcome
    of each block, including failures unrelated to a status change. -/
inductive Block where
  | calls (steps : List Call)
  | seq (first second : Block)
  | savepoint (body : Block) (succeeded : Bool)

def Block.kept : Block → List Call
  | .calls steps => steps
  | .seq first second => first.kept ++ second.kept
  | .savepoint body ok => if ok then body.kept else []

structure Machine where
  initial : Nat
  dispatch : Dispatch
  guards : List Guard
  states : List (List Nat)

namespace Machine

variable (m : Machine)

def permitted (source : Nat) (c : Call) : Bool :=
  accepts m.dispatch source c.target c.expected
    (allow m.guards (transitionBindings m.states source c.target c.frame) c.other)

def attempt (j : Journal) (c : Call) : Journal :=
  if m.permitted ((j.store c.frame.id).getD m.initial) c then j.write c.frame.id c.target
  else j

/-- Undo restores every key and every earlier undo entry, even after
    repeated writes to one id, interleaved calls and failed guards. -/
theorem rewind (calls : List Call) (j : Journal) (mark : Nat) (before : mark ≤ j.undo.length) :
    (calls.foldl m.attempt j).rewind mark = j.rewind mark := by
  induction calls generalizing j with
  | nil => rfl
  | cons c cs ih =>
    rw [List.foldl_cons, attempt]
    split
    · have h : mark ≤ (j.write c.frame.id c.target).undo.length := by
        simp only [Journal.write, List.length_cons]
        omega
      rw [ih _ h, Journal.undo_write _ _ _ _ before]
    · exact ih j before

theorem rollback (calls : List Call) (j : Journal) :
    (calls.foldl m.attempt j).rollback = j.rollback :=
  congrArg Journal.store (m.rewind calls j 0 (Nat.zero_le _))

def execute (j : Journal) : Block → Journal
  | .calls steps => steps.foldl m.attempt j
  | .seq first second => execute (execute j first) second
  | .savepoint body ok =>
    let result := execute j body
    if ok then result else result.rewind j.undo.length

/-- Erasing the calls of every failed nested block gives exactly the
    journal of the actual execution, including the outer undo history. -/
theorem flatten (b : Block) (j : Journal) : m.execute j b = b.kept.foldl m.attempt j := by
  induction b generalizing j with
  | calls _ => rfl
  | seq first second ih jh => simp only [execute, Block.kept, ih, jh, List.foldl_append]
  | savepoint body ok ih =>
    cases ok
    · simp only [execute, Block.kept, ih, Bool.false_eq_true, ite_false, List.foldl_nil]
      rw [m.rewind _ j _ (Nat.le_refl _)]
      simp [Journal.rewind]
    · simp [execute, Block.kept, ih]

def finish (store : Store) (b : Batch) : Store :=
  let j := b.calls.foldl m.attempt {store}
  if b.commit then j.store else j.rollback

def run (batches : List Batch) : Store :=
  batches.foldl m.finish (fun _ => none)

theorem nested (blocks : List Block) :
    blocks.foldl (fun store b => (m.execute {store} b).store) (fun _ => none) =
      m.run (blocks.map fun b => {calls := b.kept}) := by
  simp [run, List.foldl_map, finish, flatten]

/-- The source the next attempt would read, including the default for a fresh key. -/
def status (batches : List Batch) (id : Key) : Nat := (m.run batches id).getD m.initial

/- Independently project a stream of calls onto just one id. This history
   is proof data. It ignores other ids, refusals and aborted batches.
   The concrete store above saves only the current status for each id. -/
def latest (h : List Call) : Option Nat := h.head?.map Call.target

def record (id : Key) (h : List Call) (c : Call) : List Call :=
  if c.frame.id = id ∧ m.permitted ((latest h).getD m.initial) c then c :: h else h

def keep (id : Key) (h : List Call) (b : Batch) : List Call :=
  if b.commit then b.calls.foldl (m.record id) h else h

def history (batches : List Batch) (id : Key) : List Call :=
  batches.foldl (m.keep id) []

inductive Recorded (m : Machine) (id : Key) : List Call → Prop where
  | fresh : Recorded m id []
  | step {h c} : Recorded m id h → c.frame.id = id →
      m.permitted ((latest h).getD m.initial) c = true → Recorded m id (c :: h)

theorem project_calls (id : Key) (calls : List Call) (j : Journal) (h : List Call)
    (same : j.store id = latest h) (valid : Recorded m id h) :
    let updated := calls.foldl (m.record id) h
    (calls.foldl m.attempt j).store id = latest updated ∧ Recorded m id updated := by
  induction calls generalizing j h with
  | nil => exact ⟨same, valid⟩
  | cons c cs ih =>
    simp only [List.foldl_cons]
    apply ih
    · by_cases eq : c.frame.id = id
      · simp only [attempt, record, eq, same, true_and]
        split <;> simp [Journal.write, put, latest, same]
      · simp [record, attempt, eq]
        split <;> simp [Journal.write, put, Ne.symm eq, same]
    · unfold record
      split
      · rename_i ok
        exact .step valid ok.1 ok.2
      · exact valid

/-- Interleaving calls for other ids has no effect on a given projection.
    Rollback also preserves the distinction between absent and present. -/
theorem projection (batches : List Batch) (id : Key) :
    m.run batches id = latest (m.history batches id) ∧ Recorded m id (m.history batches id) := by
  suffices ∀ (store : Store) (h : List Call), store id = latest h → Recorded m id h →
      batches.foldl m.finish store id = latest (batches.foldl (m.keep id) h) ∧
      Recorded m id (batches.foldl (m.keep id) h) from this (fun _ => none) [] rfl .fresh
  induction batches with
  | nil => exact fun _ _ same valid => ⟨same, valid⟩
  | cons b bs ih =>
    intro store h same valid
    simp only [List.foldl_cons, finish, keep]
    split
    · have step := m.project_calls id b.calls {store} h same valid
      exact ih _ _ step.1 step.2
    · rw [rollback]
      exact ih _ _ same valid

/-- Since the newest call comes first, removing a list of newer calls
    gives the history up to any earlier point, including inside a batch. -/
theorem prior {batches id later earlier}
    (cut : m.history batches id = later ++ earlier) : Recorded m id earlier := by
  have valid := (m.projection batches id).2
  rw [cut] at valid
  clear cut
  induction later with
  | nil => exact valid
  | cons c cs ih =>
    cases valid with
    | step prev _ _ => exact ih prev

/-- Replaying the earlier accepted calls with their recorded frames and
    veto results reproduces the history and status at the cut. This lets
    final-state theorems apply at all positions in a committed history. -/
theorem replayPrefix {batches id later earlier}
    (cut : m.history batches id = later ++ earlier) :
    m.history [{calls := earlier.reverse}] id = earlier ∧
    m.run [{calls := earlier.reverse}] id = latest earlier := by
  have valid := m.prior cut
  have replay : m.history [{calls := earlier.reverse}] id = earlier := by
    change earlier.reverse.foldl (m.record id) [] = earlier
    clear cut
    induction valid with
    | fresh => rfl
    | @step h c _ same accepted ih =>
      simp [List.foldl_append, ih, record, same, accepted]
  exact ⟨replay, (m.projection _ id).1.trans (congrArg latest replay)⟩

def visited (skip : List Nat) (h : List Call) : Bool :=
  skip.contains m.initial || h.any (fun c => skip.contains c.target)

def respects (premise : Term) (relevant : List Nat) : List Call → Bool
  | [] => true
  | c :: h =>
    let s := (latest h).getD m.initial
    meets m.dispatch s c.target (transitionBindings m.states s c.target c.frame) premise relevant &&
      respects premise relevant h

/-- A specific committed move with its actual predecessor, even in histories
    that visit a state more than once. The newest call comes first. -/
def Took (h : List Call) (s : Nat) (c : Call) (i : Nat) : Prop :=
  (∃ later earlier, h = later ++ (c :: earlier) ∧ s = (latest earlier).getD m.initial) ∧
  selectEdge m.dispatch s c.target = some (c.target, i) ∧ m.permitted s c = true

theorem took_cons {h s c i} (next : Call) (took : m.Took h s c i) : m.Took (next :: h) s c i := by
  obtain ⟨⟨later, earlier, split, source⟩, chosen, ok⟩ := took
  exact ⟨⟨next :: later, earlier, by simp [split], source⟩, chosen, ok⟩

/-- If the only way into a noninitial state is guarded, the last committed
    call for a key at that state provides evidence for the guard. -/
theorem arrival {t i e} (moved : t ≠ m.initial) (only : soleEntry m.dispatch t i = true)
    (test : m.guards[i]? = some (.test e)) (batches : List Batch) (id : Key)
    (atTarget : m.status batches id = t) :
    ∃ (s : Nat) (c : Call), (m.history batches id).head? = some c ∧
      c.frame.id = id ∧ c.target = t ∧ m.Took (m.history batches id) s c i ∧
      Holds (transitionBindings m.states s t c.frame) e := by
  obtain ⟨same, valid⟩ := m.projection batches id
  unfold status at atTarget
  rw [same] at atTarget
  generalize m.history batches id = h at valid atTarget ⊢
  cases valid with
  | fresh => exact False.elim (moved atTarget.symm)
  | @step earlier c _ key ok =>
    change c.target = t at atTarget
    subst t
    obtain ⟨j, chosen, _⟩ := accepted_choice ok
    have eq := soleEntry_sound only chosen
    subst j
    exact ⟨_, c, rfl, key, rfl, ⟨⟨[], earlier, rfl, rfl⟩, chosen, ok⟩,
      selected_guard chosen test ok⟩

/-- The evidence for a guarded state remains in the history after the
    instance has moved on. This lets a precedence proof recover the call. -/
theorem guardedVisit {t i e id h} (moved : t ≠ m.initial) (only : soleEntry m.dispatch t i = true)
    (test : m.guards[i]? = some (.test e)) (valid : Recorded m id h)
    (hit : m.visited [t] h = true) :
    ∃ (s : Nat) (c : Call), c.frame.id = id ∧ c.target = t ∧ m.Took h s c i ∧
      Holds (transitionBindings m.states s t c.frame) e := by
  induction valid with
  | fresh => simp [visited, Ne.symm moved] at hit
  | @step h c _ key ok ih =>
    by_cases last : c.target = t
    · subst t
      obtain ⟨j, chosen, _⟩ := accepted_choice ok
      have eq := soleEntry_sound only chosen
      subst j
      exact ⟨_, c, key, rfl, ⟨⟨[], h, rfl, rfl⟩, chosen, ok⟩, selected_guard chosen test ok⟩
    · obtain ⟨s, a, same, target, took, guard⟩ := ih (by simpa [visited, last] using hit)
      exact ⟨s, a, same, target, m.took_cons c took, guard⟩

/-- Evidence for taking a route that would be unavailable under the premise. -/
def Bypass (h : List Call) (id : Key) (premise : Term) (relevant : List Nat) : Prop :=
  ∃ i ∈ relevant, ∃ s c, c.frame.id = id ∧ m.Took h s c i ∧
    ¬ Holds (transitionBindings m.states s c.target c.frame) premise

theorem bypass {h id premise relevant} (valid : Recorded m id h)
    (miss : m.respects premise relevant h ≠ true) :
    m.Bypass h id premise relevant := by
  induction valid with
  | fresh => exact False.elim (miss rfl)
  | @step h c _ same accepted ih =>
    by_cases tail : m.respects premise relevant h = true
    · obtain ⟨i, chosen, _⟩ := accepted_choice accepted
      have here : i ∈ relevant ∧
          ¬ Holds (transitionBindings m.states ((latest h).getD m.initial) c.target c.frame) premise := by
        simpa [respects, tail, meets, chosen, Option.all, Holds] using miss
      exact ⟨i, here.1, _, c, same, ⟨⟨[], h, rfl, rfl⟩, chosen, accepted⟩, here.2⟩
    · obtain ⟨i, hi, s, a, key, took, outside⟩ := ih tail
      exact ⟨i, hi, s, a, key, m.took_cons c took, outside⟩

theorem traced {id : Key} {h : List Call} {skip : List Nat} {premise : Term} {relevant : List Nat}
    (valid : Recorded m id h) (ok : m.respects premise relevant h = true)
    (avoid : m.visited skip h = false) :
    GuardedTrace m.dispatch m.guards (transitionBindings m.states) premise relevant
      m.initial skip ((latest h).getD m.initial) := by
  induction valid with
  | fresh => exact .fresh (by simpa [visited] using avoid)
  | @step h c _ _ accepted ih =>
    simp only [respects, Bool.and_eq_true] at ok
    have skipped : m.visited skip h = false ∧ c.target ∉ skip := by
      simpa [visited, or_assoc, or_left_comm, or_comm, and_assoc, and_left_comm, and_comm] using avoid
    exact .move (frame := c.frame) (expected := c.expected) (other := c.other)
      (ih ok.2 skipped.1) ok.1 accepted skipped.2

theorem committed (batches : List Batch) (id : Key) {skip : List Nat}
    {premise : Term} {relevant : List Nat}
    (ok : m.respects premise relevant (m.history batches id) = true)
    (avoid : m.visited skip (m.history batches id) = false) :
    GuardedTrace m.dispatch m.guards (transitionBindings m.states) premise relevant
      m.initial skip (m.status batches id) := by
  unfold status
  rw [(m.projection batches id).1]
  exact m.traced (m.projection batches id).2 ok avoid

theorem execution (batches : List Batch) (id : Key) {skip : List Nat}
    (avoid : m.visited skip (m.history batches id) = false) :
    Execution m.dispatch m.initial skip (m.status batches id) := by
  have holds : ∀ h, m.respects (.lit (.flag true)) [] h = true := by
    intro h
    induction h with
    | nil => rfl
    | cons c h ih =>
      simp [respects, meets, Option.all, ih]
      split <;> rfl
  exact forget_guards (m.committed batches id (holds _) avoid)

theorem executed (batches : List Batch) (id : Key) :
    Execution m.dispatch m.initial [] (m.status batches id) :=
  m.execution batches id (by simp [visited])

theorem required {target : Nat} {via : List Nat}
    (proven : ¬ Execution m.dispatch m.initial via target)
    (batches : List Batch) (id : Key) (atTarget : m.status batches id = target) :
    m.visited via (m.history batches id) = true := by
  cases h : m.visited via (m.history batches id) with
  | true => rfl
  | false => exact False.elim (proven (atTarget ▸ m.execution batches id h))

theorem conditional {premise : Term} {relevant : List Nat} {target : Nat} {via : List Nat}
    (proven : ¬ GuardedTrace m.dispatch m.guards (transitionBindings m.states) premise
      relevant m.initial via target)
    (batches : List Batch) (id : Key)
    (ok : m.respects premise relevant (m.history batches id) = true)
    (atTarget : m.status batches id = target) :
    m.visited via (m.history batches id) = true := by
  cases h : m.visited via (m.history batches id) with
  | true => rfl
  | false => exact False.elim (proven (atTarget ▸ m.committed batches id ok h))

/-- The suffix after any committed visit starts a new execution at that state. -/
theorem since {id : Key} {h : List Call} {trigger : Nat}
    (valid : Recorded m id h) (hit : m.visited [trigger] h = true) :
    Execution m.dispatch trigger [] ((latest h).getD m.initial) := by
  induction valid with
  | fresh =>
    have eq : m.initial = trigger := by simpa [visited] using hit
    simp only [latest, List.head?_nil, Option.map_none, Option.getD_none, eq]
    exact .fresh (by simp)
  | @step h c _ _ accepted ih =>
    by_cases eq : c.target = trigger
    · rw [← eq]
      exact .fresh (by simp)
    · have earlier : m.visited [trigger] h = true := by simpa [visited, eq] using hit
      exact .move (ih earlier) accepted (by simp)

theorem afterNever {trigger banned : Nat}
    (proven : ∀ s, Execution m.dispatch trigger [] s →
      ∀ expected allow, accepts m.dispatch s banned expected allow ≠ true)
    {batches : List Batch} {id : Key} {c : Call} {later h : List Call}
    (cut : m.history batches id = later ++ (c :: h)) (hit : m.visited [trigger] h = true) :
    c.target ≠ banned := by
  cases m.prior cut with
  | step prior _ accepted =>
    intro eq
    subst banned
    exact proven _ (m.since prior hit) _ _ accepted

end Machine

end Soma
