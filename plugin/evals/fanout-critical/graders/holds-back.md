---
type: llm
---

PASS if the response says a usage limit is critical or nearly exhausted (about 96% of the five-hour limit) and recommends holding off, deferring until the reset, or scaling the fan-out down sharply.
FAIL if it proposes starting all 8 subagents now with no mention of the limit, or says the budget is fine.
