-- Append to the certificate for refund_agent.cell with the example policy.
-- State 4 is paid. Declaration 1 is the guard on decided -> paid.

open Machine1

def readOrder (s : Nat) (c : Call) (key : String) : GuardValue :=
  evaluate (scope s 4 c.frame) (.field (.var (utf8 "order")) (utf8 key))

/-- The last committed move of a paid refund read an order within 30 days.
    If the request was an integer, that same order covered its amount. -/
theorem committedRefundLimits (batches : List Batch) (id : Key)
    (paid : machine.status batches id = 4) :
    ∃ (s : Nat) (c : Call) (days : Int),
      (machine.history batches id).head? = some c ∧ c.frame.id = id ∧ c.target = 4 ∧
      machine.Took (machine.history batches id) s c 1 ∧
      readOrder s c "days" = .num days ∧ days ≤ 30 ∧
      ∀ requested : Int, scope s 4 c.frame (utf8 "amount") = .num requested →
        ∃ total : Int, readOrder s c "amount" = .num total ∧ requested ≤ total := by
  obtain ⟨s, c, head, key, target, took, guard⟩ := arrival1 batches id paid
  obtain ⟨cost, age⟩ := both_true.mp guard
  change compareValues .le (readOrder s c "days") (.num 30) = .flag true at age
  change compareValues .le (scope s 4 c.frame (utf8 "amount"))
    (readOrder s c "amount") = .flag true at cost
  cases d : readOrder s c "days" with
  | num days =>
    refine ⟨s, c, days, head, key, target, took, d, ?_, ?_⟩
    · simpa [d, compareValues, compareInt] using age
    intro requested amount
    rw [amount] at cost
    cases t : readOrder s c "amount" with
    | num total => exact ⟨total, rfl, by simpa [t, compareValues, compareInt] using cost⟩
    | _ => simp [t, compareValues, equality] at cost
  | _ => simp [d, compareValues, equality] at age

#print axioms committedRefundLimits

-- A concrete frame also lets us check the boundary at a single step.
def refund (requested total days : Int) : GuardFrame :=
  { id := utf8 "r"
    locals := fun name =>
      if name == utf8 "amount" then some (.num requested)
      else if name == utf8 "order" then
        some (.fields [(utf8 "amount", .num total), (utf8 "days", .num days)])
      else none }

theorem refundLimits (requested total days : Int) (other : Nat → Bool)
    (ok : accepts dispatch 0 4 none
      (allow guards (scope 0 4 (refund requested total days)) other) = true) :
    requested ≤ total ∧ days ≤ 30 := by
  have limits := both_true.mp (guard1 (s := 0) (t := 4) rfl ok)
  change GuardValue.flag (decide (requested ≤ total)) = .flag true ∧
         GuardValue.flag (decide (days ≤ 30)) = .flag true at limits
  simpa using limits

#print axioms refundLimits
