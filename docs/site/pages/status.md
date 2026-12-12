---
title: Status
full_title: Status of the Soma programming language — maturity, version, limits
description: The facts to know before adopting Soma: maturity, current version, license, how it is tested, what is verified and what is not, known limits, security contact.
---

# Status

The facts a person or an agent needs before adopting Soma. Machine-readable at [/version.json](/version.json).

| | |
|---|---|
| **Maturity** | Experimental. One author. Used for the demos in the repository and for the author's own trading automata. Not yet used in a system that other people depend on. |
| **Version** | [Soma 6.1.0](https://github.com/soma-dev-lang/soma/releases/tag/v6.1.0) ([release notes](/changelog/6.1.0)). Check an installation with `soma --version`. [/version.json](/version.json) records the version, the source commit and documentation hashes; its `llms_txt_sha256` equals `soma docs agent \| shasum -a 256` on the release binary. |
| **License** | MIT: [/LICENSE](/LICENSE). |
| **Release validation** | Soma 6.1.0: 1,350 Rust tests, 118 CLI checks, 327 corpus programs and 1,280 independent numeric comparisons passed. |
| **Install** | `curl -fsSL https://soma-lang.dev/install.sh \| sh` downloads the release binary for the platform (checked against the release's `SHA256SUMS`) or builds from source. Pin a version with `curl -fsSL https://soma-lang.dev/install.sh \| SOMA_VERSION=5.0.0 sh`. |
| **Static verification** | `soma verify` proves properties of each cell's state graph, supported memory invariants, termination and cost bounds. `soma verify --lean` (6.1, needs Lean 4) writes the proof of the state machines as a Lean 4 file that Lean's kernel checks and anyone [replays without Soma](/lean); the translation to Lean is trusted. `soma law --prove` (6.0, needs Dafny) proves on the law alone the rules that say what always holds; on the code they are *held* by controls derived from the law and judged at each call, not proved. `soma verify --rules` (a prototype, needs Dafny) proves them on the code for the bodies its model reads, and names the others `unknown`. Unproved checks are reported, and `--strict` rejects warnings. Cluster behaviour, arbitrary handler semantics, rules between cells that `soma.toml` does not state, and LLM answers are outside these proofs. [Guarantees](/guide/guarantees). |
| **What goes wrong** | [Operations](/guide/operations): what stops the process, bind address and ports, exit codes, HTTP status per error kind, limits, deployment on Linux. |
| **Cluster** | Experimental eventual replication of typed Maps: local reads, no quorum or consensus, no exactly-once delivery, no physical sharding; `strong` and `causal` are refused. [Cluster](/guide/cluster). |
| **Agents in a role** | Since 5.1 an agent can work in a role — `loi`, `squelette`, `chair`, `relecteur`, `refutateur` ([Roles](/guide/roles)): its commands, the others refused, the verdict first and `next:` last. A role is an interface, not a security boundary. The trial the design asks for — one agent filling ten holes and one reviewing ten rules with nothing but their AGENTS.md — has not been run yet; seven commands a role and the budgets of the outputs come from one program. Whether a rule in a sentence is faithfully served is not judged by the compiler: `soma review` keeps readers' verdicts. |
| **Known limits** | Verification is per cell; data-dependent rules are runtime checks; a record is a map (a mistyped field name reads as `()`); `soma serve` has no authentication or TLS and serializes the handlers that write; the package registry holds nine packages; the interpreter walks the syntax tree, and only numeric `[native]` handlers are compiled. |
| **How it is tested** | The Rust test suite runs on every push. The website build re-runs `check`, `test` and `verify` on every published program, every diagnostic page and every lesson; a page whose program the toolchain rejects fails the build. Fresh-agent usability cycles are logged in [docs/agent-ux/LEDGER.md](https://github.com/soma-dev-lang/soma/blob/main/docs/agent-ux/LEDGER.md). |
| **Security** | Report a vulnerability privately through [GitHub security advisories](https://github.com/soma-dev-lang/soma/security/advisories/new) ([security.txt](/.well-known/security.txt)). Do not expose `soma serve` to the internet without a reverse proxy. |
| **Maintainer** | Antoine Delorme: [GitHub issues](https://github.com/soma-dev-lang/soma/issues). |

Everything on this site is meant to be read by people and by models alike, including for training. Nothing here is hidden from either.
