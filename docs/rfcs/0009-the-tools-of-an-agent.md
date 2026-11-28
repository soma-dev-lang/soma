# RFC 0009 — the tools of an agent: a role, one door, a budget

- Edition: any release. The language does not change: no syntax, no check,
  nothing of the execution. With no role taken, every command prints what
  5.0.0 printed and exits as it did.
- Diagnostic codes added: none

Drawn from the specification written on the field project (a billing system
under 14 laws, 419 rules, 252 signals) after its agents were watched using
the tools. Its eight open points were decided by its writer on a mandate of
the owner, who may reverse each.

## Problem

Measured on the field project with 4.1.0: filling ONE hole by following the
loop costs about 27,000 tokens of tool output (`next` 52, the brief 2,400,
`check` 7,500, `test` 17,300), of which under 3,000 concern the hole. The
verdict of `check` and `verify` is on the LAST line. Four questions an agent
asks — what is left, what is wrong, show me the structure, explain — have
five, five, six and five commands that answer. `law --lock`, `skeleton
--freeze` and `--amend` sit beside the commands of whoever writes a body.
And the first thing `soma next` hands out on that project is `soma init
--agent`, which writes into the owner's harness.

## Change

**A role.** `loi`, `squelette`, `chair`, `relecteur`, `refutateur`: what a
role writes, what it does not touch, and the five to seven commands it has.
Taken by `--role <name>`, `SOMA_ROLE`, or the line of `.soma/role`, in that
order. In a role: `soma --help` lists its commands; another command, or a
gesture of the owner, is refused (exit 2) with what to do instead; the first
line of every output names the role in brackets.

**A role is not a security boundary.** An agent with a shell can write a
law. The role removes the temptation and makes the fault visible.

**Eleven commands for agents**, one question each: `next`, `docs`, `law`,
`module`, `skeleton`, `check`, `verify`, `test`, `fill`, `review`, `refute`.
The others are folded under them (`holes` is `next --list`, `explain E0138`
is `docs E0138`, `doctor --program` is `check --unstated`, `law --modules`
is `module`, …); the old names stay through 5.x and say the new one on
stderr. Nothing the binary could do is removed.

**In a role, every output has one shape**: the verdict on the FIRST line
(120 characters at most); what was cut and the command that gives it
(`cut: …`); what was not judged (`not judged: …`); and last, `next:` — the
exact command to run, or `stop` and who the rest waits for. Exit codes are
the same for every command: 0 done, 1 a defect this role wrote and can fix,
2 usage or outside the role, 3 stop: the rest waits for the owner. A hole
is not a defect.

**A budget.** Each output fits a number of estimated tokens (four bytes a
token), by default as measured on the field project, set by `[agent] budget`
in soma.toml or `--budget N`; `--full` lifts it.

**`soma next` goes by role**, and says when to stop. The installation of
the harness is not an agent's task: it is one line (`setup: …`), never the
thing to do.

**`soma review "ID"`**: the page of one rule for a reader who wrote nothing,
and where that reader's verdict is kept (`reviews/`), with the fingerprint
of the skeleton read. A verdict goes stale when the skeleton changes. The
compiler does not judge fidelity; it keeps the accounts of those who do.

**The measure.** Each command adds a line to `.soma/journal.jsonl`: role,
command, options, exit code, size, cut or not. No content of the program,
nothing leaves the machine, `[agent] journal = false` turns it off. `soma
doctor --usage` reads it.

**`soma mcp`**: the MCP server, in the binary, from the same table as the
command line; started in a role it exposes the tools of that role.

## What the binary contradicted in the specification

Surveyed on the published 5.0.0.

1. **The MCP server was not in the repository.** The one in use came from an
   old checkout. It is written anew, in the binary (`soma mcp`). The nine old
   tool names are therefore not kept: there was nothing to keep them in.
2. **A `next:` line with no role** (specification §11) would change the last
   line of `check` and `verify`, which scripts — and the suite of the
   compiler — read as the verdict. The same paragraph says the outputs with
   no role are those of 5.0.0. The `next:` line is printed in a role only.
3. **The envelope of `--json`** is added in a role only, for the same
   reason: `soma.next/1` read by a script stays `soma.next/1`.
4. **The journal is written in a role only.** The specification turns it
   on for every command. With no role the exit code and the size are not
   known (the output is not shaped), and a line a command still created a
   `.soma/` folder in every project a script or a test suite touched —
   sixteen of them in this repository on the first run. So: no role, no
   line, no folder.
   **A folded name says the new one to a terminal only**, and a folder
   given to `check` with no role is still every program under it, for the
   same reason: a script gets what 5.0.0 printed.
5. **`migrate` existed** (data providers, hidden); 5.0.0 added `--modules`
   to it. `soma module` took a file and a name; with no name it is now what
   `law --modules` was.
6. **`[agent]` in soma.toml** is the table of the LLM provider; `budget` and
   `journal` are added to it.
7. **Warnings carry a code in `check --json` only**; the grouping by code is
   built from it.
8. **"After a `fill`, `check` shows that signal only"** needs to know what
   was filled last: `.soma/last_fill`, written by `fill` in a role.
9. **A program with no `entry` and no app.cell** (the field project's is
   killbill.cell) is found from skeleton.lock, else as the one program of
   the folder; and in a role `soma test` with no file runs the tests of
   every file of the project, where they live.
10. **In a role, a body `fill` refuses is not kept** (`--reject-on-error`):
    the program stays what it was, and two refusals for the frame are what
    makes `next` stop and name the architect — "a hole whose frame is
    insufficient" is not something the frames show.
11. **RFC 0005** (the protocol of a harness, not published) also speaks of
   roles, as who may sign a lock. Nothing here decides that: a refusal by
   role is an interface, not an authority.

## Not in this RFC

`next --claim`, `next --wave`, a generated brief for a swarm, requests from
one layer to the one above; the removal of the aliases (6.0, the owner's).
