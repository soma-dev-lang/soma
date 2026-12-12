-- Append to the warehouse_reservations.cell certificate with the example
-- policy. State 0 is held and state 5 is shipped. The holding guard uses
-- qty <= 100 || supervisor != "".

open Machine1

/-- A shipment has a committed hold for its own ID. If the supervisor
    field at that earlier move was the empty string, it held at most 100. -/
theorem shipmentHold (batches : List Batch) (id : Key)
    (shipped : machine.status batches id = 5) :
    ∃ (s : Nat) (c : Call), c.frame.id = id ∧ c.target = 0 ∧
      machine.Took (machine.history batches id) s c 0 ∧
      (scope s 0 c.frame (utf8 "supervisor") = .text [] →
        ∃ qty : Int, scope s 0 c.frame (utf8 "qty") = .num qty ∧ qty ≤ 100) := by
  have held := committedProperty2 batches id shipped
  obtain ⟨s, c, key, target, took, ok⟩ := visit0 batches id held
  refine ⟨s, c, key, target, took, ?_⟩
  intro blank
  rcases either_true ok with small | signed
  · change compareValues .le (scope s 0 c.frame (utf8 "qty")) (.num 100) = .flag true at small
    cases q : scope s 0 c.frame (utf8 "qty") with
    | num n => exact ⟨n, rfl, by simpa [q, compareValues, compareInt] using small⟩
    | _ => simp [q, compareValues, equality] at small
  · change compareValues .ne (scope s 0 c.frame (utf8 "supervisor")) (.text []) = .flag true at signed
    simp [blank, compareValues] at signed

#print axioms shipmentHold

def hold (qty : Int) (supervisor : String) : Call :=
  {frame := {id := utf8 "w", locals := fun key =>
     [(utf8 "qty", GuardValue.num qty), (utf8 "supervisor", .text (utf8 supervisor))].lookup key},
   target := 0}

example : machine.permitted 4 (hold 100 "") = true := by decide +kernel
example : machine.permitted 4 (hold 101 "") = false := by decide +kernel
example : machine.permitted 4 (hold 101 "Léa") = true := by decide +kernel

example : machine.status [{calls := [hold 101 "Léa",
    {frame := {id := utf8 "w"}, target := 1},
    {frame := {id := utf8 "w"}, target := 5}]}] (utf8 "w") = 5 := by decide +kernel
