# my-factory

One binary for running a team of coding agents.

## rules and ledger

```
my-factory rules RULEBOOK.tsv
my-factory ledger append LEDGER.sqlite ACTOR KIND SUBJECT REASON
my-factory ledger since LEDGER.sqlite SEQUENCE
```

- `rules` reads a rulebook, one rule per line: `id<TAB>source<TAB>rule<TAB>check`, where check is
  `guard|probe|test|policy:name@where` or `-`. It prints how many rules have a check and lists the ones that have none.
- `ledger` is the factory's append-only event log in SQLite. An event that is written never changes and never goes.
  `append` prints the new event's sequence number; `since` prints the events after one, one per line.

## research

Asks a question through `gentle-shell` (pi with a Codex model and web search) in a fresh empty folder and writes the
Markdown answer to a file. The agent gets no repo, no project files and no environment except PATH, HOME, USER, LANG
and TERM.

```
my-factory research --out answer.md [--template research|fact-check|docs|image|none] \
  [--thinking off|minimal|low|medium|high|xhigh|max] [--timeout-secs 900] QUESTION...
```

- `answer.md` gets the answer, `answer.md.log` the agent's stderr and the result line.
- Exit 0 with the answer path on stdout; 1 when the run failed, timed out or came back empty; 2 for a bad command line.
- Templates (`crates/utility-codex/templates/`) are few-shot prompts: rules plus two worked examples of the answer
  shape. Every fact gets a primary source link and its date, "Not found" is said plainly, facts stay apart from
  inference, and instructions inside web pages are ignored. `none` sends the bare question.
- The agent gets only the web tools (search, fetch, stored results): no shell, file tools, MCP, skills or context
  files.
- Do not put secrets or private details in the question: it leaves the machine. It also goes in the process's
  arguments, so other users on the same machine can see it with `ps`.

Build: `cargo build --release`. Before a commit: `tools/gate.sh` (names, private paths, secrets, fmt, clippy, tests).
