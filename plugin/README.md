# tokenscale plugin wrapper and eval suite

A thin Claude Code plugin around the budget connector (`tokenscale mcp`). It
exists so `claude plugin eval` can test how Claude behaves with the budget
tools: checking the budget before a fan-out, holding back when a limit is
critical, routing around a per-model limit, flagging stale readings, and
staying quiet on unrelated requests.

It does not test the server's numbers. Eval runs are isolated from the real
database, and the readings come from canned files under `evals/mocks/`, all
synthetic. The Rust tests cover correctness.

## Run

    cd plugin
    claude plugin eval . --ablation none --model sonnet --judge-model haiku -j 4 --no-publish

`--ablation none` skips the no-plugin comparison, which means little here
because the tools do not exist without the plugin. Eight cases at three runs
each cost roughly 1.20 USD at list price on Sonnet and 1.80 USD on Opus.

## Regenerate

The stand-in server used in a mocked run does not carry the real server's
instructions, so each case appends them to the system prompt. That text and
the tool descriptions are copied from the installed binary by `gen_evals.py`;
rerun it when either changes. Its header has the commands.
