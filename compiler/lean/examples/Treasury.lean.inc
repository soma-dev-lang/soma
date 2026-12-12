-- Append to the certificate for treasury/app.cell. See compiler/lean/README.md.
-- States 0, 1, 2, 3 and 5 are authorized, paid, pending_signoff, proposed
-- and signed_off. Declaration 0 is the direct authorization guard.

open Machine1

/-- Without sign-off, the same id must have a committed authorization for
    an integer amount at most 500. No hypothesis on the supplied amount. -/
theorem unsignedPaymentLimit (batches : List Batch) (id : Key)
    (paid : machine.status batches id = 1)
    (unsigned : machine.visited [5] (machine.history batches id) = false) :
    ∃ (s : Nat) (c : Call) (amount : Int), c.frame.id = id ∧ machine.Took (machine.history batches id) s c 0 ∧
      scope s c.target c.frame (utf8 "amount") = .num amount ∧ amount ≤ 500 := by
  obtain ⟨i, hi, s, c, same, took, _⟩ := bypass1_1 batches id paid unsigned
  obtain rfl : i = 0 := by simpa using hi
  have limit := guard0 (s := s) (t := c.target) (frame := c.frame)
    (other := c.other) (expected := c.expected) took.2.1 took.2.2
  change compareValues .le (scope s c.target c.frame (utf8 "amount")) (.num 500) = .flag true at limit
  cases value : scope s c.target c.frame (utf8 "amount") with
  | num n =>
    exact ⟨s, c, n, same, took, value, by simpa [value, compareValues, compareInt] using limit⟩
  | _ => simp [value, compareValues, equality] at limit

#print axioms unsignedPaymentLimit

#print axioms Machine.rollback
#print axioms Machine.nested
#print axioms Machine.projection
#print axioms Machine.replayPrefix
#print axioms committedConditional1_1

def a := utf8 "A"
def b := utf8 "B"
def move (id : Key) (target : Nat) : Call := {frame := {id}, target}
def authorize (id : Key) (amount : Int) : Call :=
  {frame := {id, locals := fun name => if name == utf8 "amount" then some (.num amount) else none},
   target := 0}

-- A first fails the guard. Abort a batch that updates both ids repeatedly.
def finishBoth := [move a 5, authorize b 500, authorize a 501, move b 1, move a 1]
def startA := [authorize a 501, move a 2]
def beforeRetry : List Batch :=
  [{calls := startA}, {calls := finishBoth, commit := false}]
def retried : List Batch := beforeRetry ++ [{calls := move a 1 :: finishBoth}]

-- A successful inner try is undone by an enclosing failure. The earlier
-- write to A and its undo entry survive, so even that write can be undone.
def nestedTry := Block.seq (.calls startA) (.savepoint (.savepoint (.calls finishBoth) true) false)
def afterTry := machine.execute {store := fun _ => none} nestedTry
example : afterTry.store a = some 2 := by decide +kernel
example : afterTry.store b = none := by decide +kernel
example : afterTry.undo = [(a, none)] := by decide +kernel
example : afterTry.rollback a = none := by decide +kernel

example : machine.run beforeRetry a = some 2 := by decide +kernel
example : machine.run beforeRetry b = none := by decide +kernel
example : machine.visited [5] (machine.history beforeRetry a) = false := by decide +kernel
example : machine.status retried a = 1 := by decide +kernel
example : machine.status retried b = 1 := by decide +kernel
example : (machine.history retried a).map Call.target = [1, 0, 5, 2] := by decide +kernel
example : (machine.history retried b).map Call.target = [1, 0] := by decide +kernel
-- Just before settlement, B's earlier call alone reconstructs authorized.
example : machine.run [{calls := [authorize b 500]}] b = some 0 :=
  (machine.replayPrefix (batches := retried) (id := b) (later := [move b 1])
    (earlier := [authorize b 500]) rfl).2
example : machine.visited [5] (machine.history retried a) = true :=
  committedConditional1_1 retried a (by decide +kernel) (by decide +kernel)
example : machine.respects assumption1 [0] (machine.history retried b) = false := by decide +kernel
example : machine.visited [5] (machine.history retried b) = false := by decide +kernel
