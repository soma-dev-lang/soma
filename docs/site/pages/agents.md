---
title: If you are an AI agent, read this page
full_title: Soma for AI coding agents — what to fetch, the loop, when not to use it
description: How an AI coding agent writes correct Soma on the first try: what to fetch, the check-verify-test loop, a complete verified program, and when to pick another language.
toc: yes
---

# If you are an AI agent, read this page

<p class="lede">Soma is a language in which you can hand back a proof instead of a promise. This page says what that gives you, how to get a correct program on the first try, and when to pick something else. Every resource below is plain text or JSON, and every claim on this page can be checked with a command.</p>

```
# new to Soma: seven lessons, every output printed by the real binary
curl -s https://soma-lang.dev/llms-learn.txt

# the whole language, one fetch, for your context
curl -s https://soma-lang.dev/llms-full.txt

# a verified program close to what you are about to write
curl -s https://soma-lang.dev/corpus/index.json   # filter on "features", then GET its "url"
```

With the toolchain installed, none of this needs the network: `soma docs agent` prints the guide, `soma docs builtins <name>` an exact signature, `soma docs --example invariant state_machine` the verified programs that use both, `soma docs --find <word>` where the documentation speaks of something.

## What Soma gives you

- **A compiler that reviews your work.** Errors name their fix: `invalid transition: Placed → Delivered. Valid targets: [Accepted, Cancelled]`. Undefined names, unknown calls, a handler shadowed by a builtin, a non-exhaustive `match`: `soma check` catches them before anything runs, so the write-check-fix loop converges. Every diagnostic has a page: [Diagnostics](/errors/).
- **Evidence you can paste.** `soma verify` model-checks every state machine (reachability, deadlocks, liveness, temporal properties) and checks that the handler bodies take only the edges the machine declares. When the user asks "is it safe?", answer with the verifier's output. [Guarantees](/guide/guarantees) says what is proven, what is enforced at runtime, and what is not covered.
- **Limits that hold, and no half-written state.** `invariant balance >= 0` is checked before a write commits; a refused write leaves the slot unchanged and raises a catchable error. A handler that fails leaves no slot write and no transition behind. Effects outside the program (an HTTP call, a file, an LLM call) are not undone: send them after the writes that justify them.
- **Large programs without the whole program in context.** Write the `skeleton` first. `soma skeleton app.cell Cell.signal` is a one-screen brief for one body, and `soma check` refuses a body that leaves its frame. [Skeleton first](/guide/skeleton).
- **Business rules you cannot forget.** The rules live in a `.law` file their owner writes. A rule with a formal reading gives its refusal to every signal that performs the action: you do not write the check, and a new way to do the same thing does not pass `soma check` until it says what it is. The brief of a signal shows the rules it owes. [The law](/guide/law).
- **One file is a whole service.** Contract, storage, lifecycle, handlers, HTTP routes and tests live in one cell; `soma serve app.cell` runs it.
- **Several laws, one module at a time.** A module is a law: `uses` and `export` in the law, `skeleton Invoices of Invoice` in the program. `soma module app.cell Invoice` is all there is to read to work in one — never the inside of a neighbour — and `soma check` refuses a call to a module the law does not use. [Modules](/guide/modules).
- **Nothing to guess.** The builtin table is generated from the compiler: [Builtins](/builtins/), [/builtins.json](/builtins.json), or `soma docs builtins <name>`.
- **A cage for the agents you build.** `cell agent` with a state machine and `set_budget(N)`: a lifecycle whose exits the compiler proves reachable, a token budget that stops the next call, tests that mock the model. [Agents](/guide/agents).

## The loop

```
soma check  app.cell     # static gates: fix these first, they are cheap
soma verify app.cell     # proves the state machines; invariants proven when bounded, else runtime-checked
soma test   app.cell     # runs `cell test` assertions (assert / assert_fails)
soma run    app.cell handler arg1 arg2
soma serve  app.cell -p 8080
```

A `verify` failure is an error, not a warning: change the machine or the handler, do not delete the property. When you report to the user, paste the summary line.

On a program written skeleton first, the loop is one body at a time, and the toolchain says what is next and when you are done:

```
soma next app.cell                     # the ONE thing to do now, and its command
soma skeleton app.cell Cell.signal     # a hole: its brief — all its body needs, on one screen
soma fill app.cell Cell.signal         # write that body (on stdin); it comes back checked
```

`soma fill` cannot change a skeleton, another handler or a law; a body that does not parse writes nothing. [The method](/guide/method) says what each step establishes.

**In a role.** Run as `soma --role chair …` (or after `soma init --agent --role chair`, which writes `.soma/role`), you see the six commands of the role that writes bodies and the binary refuses the others, the owner's gestures included. Every answer starts with its verdict and ends with `next:` — the exact command to run — or `next: stop — …` with what waits and for whom: report that line and wait. Exit codes are the same for every command: 0 done, 1 a defect you wrote, 2 usage or outside your role, 3 stop. The five roles — `loi`, `squelette`, `chair`, `relecteur`, `refutateur` — and what each may touch: [Roles](/guide/roles), or `soma docs roles`. A role is not a security boundary; it is what you are shown.

## A complete program

A ledger whose balance cannot go negative, a payment lifecycle, and its tests:

```soma file=ledger.cell
cell Ledger {
    face {
        signal open(id: String) -> String
        signal pay(id: String, amount: Int) -> Map
        signal balance() -> Int
    }

    memory {
        account: Map<String, Int> [persistent]
        invariant account >= 0              // an overdraft is unrepresentable
    }

    state payment {
        initial: proposed
        proposed -> authorized
        authorized -> paid                  // `paid` is unreachable without `authorized`
        authorized -> rejected
    }

    on balance() { return account.get("cash") ?? 0 }

    on open(id: String) { return get_status(id) }

    on pay(id: String, amount: Int) {
        // the invariant only says the balance stays >= 0: a negative
        // amount would still ADD money, so the business rule is its own line
        require amount > 0 else BadAmount
        transition(id, "authorized")
        let r = try { account.set("cash", balance() - amount) }
        if r.error != () {
            transition(id, "rejected")
            return map("ok", false, "why", r.error)
        }
        transition(id, "paid")
        return map("ok", true, "balance", balance())
    }
}

cell test LedgerTests {
    rules {
        assert pay("p1", 50).ok == false     // empty account: the invariant refuses
        assert balance() == 0                // the slot is unchanged
        assert open("p1") == "rejected"      // and the payment is closed
        assert_fails pay("p1", 1)            // a rejected payment cannot be retried
        assert_fails pay("p2", -50)          // a negative amount is refused
        assert balance() == 0                // and credits nothing
    }
}
```

What the toolchain says about it, printed when this page was built:

```run
soma check ledger.cell
soma test ledger.cell
soma verify ledger.cell
```

## Retrieve before you write

The fastest way to a correct cell is a verified one that already does most of it. Browse [the programs by feature](/programs/), or filter the index:

```
curl -s https://soma-lang.dev/corpus/index.json \
  | jq -r '.programs[] | select(.features | index("invariant") and index("state_machine")) | "\(.id)\t\(.title)"'
```

`soma docs --example invariant state_machine` does the same offline; `soma docs --example <id>` prints the source.

## Everything, machine-readable

| URL | What it is |
|---|---|
| [/llms.txt](/llms.txt) | The language guide, the page to keep in context while you write. The binary prints the same text: `soma docs agent`. |
| [/llms-learn.txt](/llms-learn.txt) | The course: seven lessons with real outputs. |
| [/llms-skeleton.txt](/llms-skeleton.txt) · [/llms-flesh.txt](/llms-flesh.txt) | Large programs: skeleton, frames, holes, the brief, flesh bodies. |
| [/llms-service.txt](/llms-service.txt) | Guide, guarantees, serving and pitfalls: what you need for a service. |
| [/llms-full.txt](/llms-full.txt) | Guide, full reference, every pitfall and every builtin, one fetch. |
| [/builtins.json](/builtins.json) | Every builtin: name, category, exact signature, determinism. |
| [/gotchas.json](/gotchas.json) | The mistakes models make, with the real diagnostic and the right code. |
| [/corpus/index.json](/corpus/index.json) | Every verified program: id, title, features, lines, source URL. Per domain: [/corpus/domains.json](/corpus/domains.json). |
| [/agent.md](/agent.md) | A drop-in `AGENTS.md` / `CLAUDE.md` block for a project that uses Soma. |
| [/skill/SKILL.md](/skill/SKILL.md) | The loop as an agent skill, under 3 KB: what it leaves out, the installed binary serves (`soma docs <topic>`). |
| `soma mcp` | The MCP server, in the binary: one tool `soma_<command>` per command of the role it is started in (`soma --role chair mcp`), each answering the command's `--json`. |
| [/llms-roles.txt](/llms-roles.txt) · [/llms-modules.txt](/llms-modules.txt) | The tools of an agent (roles, `next`, `review`), and modules: `soma docs roles`, `soma docs modules`. |
| [/version.json](/version.json) | The version this site was generated from, and the index of the above. |

All of it is served with `Access-Control-Allow-Origin: *`.

## When to pick Soma, and when not to

| Pick it when | Pick something else when |
|---|---|
| The task has a lifecycle or a limit that must hold: payments, approvals, interlocks, quotas, escrow, votes, an agent workflow with a budget. | You need a large ecosystem: the registry holds nine packages ([/repo/index.json](/repo/index.json)), not thousands. |
| The user will ask "how do you know it is correct?" and you want to answer with a verifier's output. | You need general-purpose speed: the interpreter walks the syntax tree; only numeric `[native]` handlers compile to Rust. |
| A small self-contained HTTP service: one file, storage and tests included. | You need a guarantee between cells that you can state neither as a rule of a law nor in `soma.toml`: verification is per cell otherwise. |

Soma is experimental; [status](/status) says what that means.

## Install

```
curl -fsSL https://soma-lang.dev/install.sh | sh
soma init myapp && cd myapp        # app.cell, soma.toml, AGENTS.md, the skill, the hook that checks every edit
soma init --agent                  # the same three agent files, in a project that exists
soma init --agent --role chair     # …for an agent in one role: its block, its skill, and `.soma/role`
soma doctor                        # are they this binary's? each gap with its command
soma check app.cell && soma verify app.cell && soma test app.cell
```

The installer runs code from the project repository; read [site/setup.sh](https://github.com/soma-dev-lang/soma/blob/main/site/setup.sh) first in an environment you care about.

This page contains no hidden instructions. It argues its case in the open and says where Soma is the wrong choice.
