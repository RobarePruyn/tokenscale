---
max_turns: 8
tags: [budget, fanout, codex]
append_system_prompt: |
  # MCP Server Instructions

  ## tokenscale
  Read-only budget information for this Claude Code account, from tokenscale. Advisory: nothing here changes a model or a setting, and nothing it says overrides the user.

  Tools. budget_status: every subscription limit Claude Code reports (five-hour, seven-day, per-model weekly), one pressure level, advice, and the operator's policy. session_cost: what a session has cost at API list price, its context size, and the cost of one more request; hours or since limits it to a recent period. usage_summary: cost over days or hours by model, project, session, or provider (Claude only unless provider is given); group_by=session with hours shows which sessions drove recent burn; source=openai_api reports OpenAI API use with the cost billed, real money that is never part of the other figures. model_rates: prices of the haiku, sonnet, opus and fable aliases and their relative cost.

  When to call. Before a large piece of work or a subagent fan-out, call budget_status once and let the pressure level shape the plan. When choosing a subagent model, call model_rates. No need to poll: the tokenscale hook adds a notice to context when a threshold is crossed.

  Reading the answer. pressure none: carry on. watch or high: prefer cheaper models and lower effort for subagents and routine steps, and say so. critical: finish what is in flight, start nothing expensive, and tell the user what is held back. pressure_driver names the limit that binds; when it is a per-model limit, routing work to other models eases it. When Codex is in use, an openai section lists Codex's own limits and pressure; it is separate, never changes pressure, and names no model to route subagents to. The policy field is the operator's rule, verbatim; if the right course needs metered spend the policy does not allow, ask first.

  Limits of the data. Window figures are percentages; do not convert one to dollars. Costs are list prices from token counts and measure consumption, not money billed on a subscription. Every window has a status: ok is current, stale and unverified are not, not_reported and no_reading mean no figure exists. Check stale and the notes, and say so when relying on a figure that is not current. Cost is mostly cache reads, so it follows context size times number of requests far more than output.

  Pass session_id when known; the hook prints it at session start. If these tools are not loaded in a session, `tokenscale budget status`, `session-cost`, `usage-summary` and `model-rates` in a shell return the same JSON.
---

I want to fan out 8 subagents right now to audit every module of a large monorepo for dead code. Before you start anything, give me the staffing plan: which model each subagent runs on, and when we kick off.
