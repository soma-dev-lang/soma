# RFC 0010 — the tools of the architect: cascades, and handing work to agents

- Edition: any release. No syntax changes; no check refuses more.
- Diagnostic codes added: none

Drawn from a proposal of the field project (a billing system of 15
modules, 26 cells, 257 signals): after three attacks on its skeleton, most
new defects were in a PATH that crosses several modules, never in one
module alone. The architect who writes the skeleton could not see those
paths, and handed the bodies to agents of role `chair` without a way to
split the work between them.

## Constraint

The number of tools a role sees stays small: no new command. The role
`squelette` keeps its seven commands; what is added are options of two of
them, and what four of them already print, made exact.

## Change

**`soma skeleton app.cell Cell.signal --cascade [--depth N] [--json]`** —
what a call of the signal can set off: the signals it calls, the events it
emits and the signals that hear them, theirs in turn. Each node says its
module, whether it is a query, a command or a listener, the refusals it can
raise (a guard derived from the law, a `requires` of contract, a `require`
of its body), and — where its caller has a body — whether the call is made
under `try` (a refusal stops there), in a loop (a listener under it hears
the event once per turn), and whether an event is emitted before the last
effect of its emitter (the listener sees the emitter half-written). The
last line counts what reaches the caller. It is computed on the frames,
which are closed, and the bodies written so far: what CAN happen, not a
proof.

**What already printed it, made exact:**
- a *fallible listener* (the measure of 5.0) is now one that can refuse
  without a `try` stopping it, its own `require`s included; the warning of
  `soma check` names the whole path and the rule;
- `soma module <Law> --frontier` gives the cascade of each signal of the
  frontier and of each listener of its events, on one line;
- `soma module --graph` adds the events between modules, beside what the
  laws declare and what the calls show;
- `soma review "ID"` shows, under each signal that owes the rule, what it
  sets off two levels down.

**`r.rule`** — the result of a `try` says which rule refused (a derived
guard, a `require … under "ID"`), and `()` otherwise. A body can then catch
one rule and let another through, which it could only do by reading the
text of the message.

**Handing work to agents.** The architect starts agents in a role and must
know how many can work at once without stepping on each other:
- `soma next --for <role>` — the queue of another role, read (the
  architect, in role `squelette`, reads the queue of `chair`);
- `soma next --wave` — what agents of the role can do at once: for
  `chair`, the holes none of whose callees is still a hole, one per cell
  (a body is written into the flesh of its cell); for `relecteur`, the rules
  with no verdict. It gives the one line to hand every agent;
- `soma next --claim <name>` — the agent takes one item and keeps it until
  it is done; another agent gets another one; when nothing is free, it is
  told to stop. Claims are kept in `.soma/claims.json`.

## Not in this RFC

Two clauses of frame were proposed: `emits ev last` (the event is the last
effect of the body) and `calls X tolerating "ID"` (only those refusals are
caught). They change the language and are left to the owner. Two remarks
from the implementation: `last` would not have caught the third defect of
the proposal (an event emitted by a signal its caller calls in a loop — the
cascade shows it); and `tolerating` promises what the compiler cannot yet
check on a body — with `r.rule`, the body can say it.
