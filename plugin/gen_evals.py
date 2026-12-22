"""Regenerate the plugin wrapper and eval suite for the tokenscale MCP server.

Usage, from the repository root:
    printf '%s\\n' \\
      '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}' \\
      '{"jsonrpc":"2.0","method":"notifications/initialized"}' \\
      '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' | tokenscale mcp > /tmp/mcp-probe.jsonl
    python3 plugin/gen_evals.py plugin /tmp/mcp-probe.jsonl

The probe supplies the server's instructions and tool descriptions, so the
suite tracks the installed binary. Every reading in the mocks is synthetic. The mocks carry no absolute
timestamps, only ages: a fixed date reads as months old to the model under
test, which then rightly distrusts a reading the case means to be current.
"""
import json, os, sys, copy
root = sys.argv[1]; probe = sys.argv[2]
E = os.path.join(root, "evals")
def w(path, text):
    p = os.path.join(root, path); os.makedirs(os.path.dirname(p), exist_ok=True)
    open(p, "w").write(text)

w(".mcp.json", json.dumps({"mcpServers": {"tokenscale": {"command": "tokenscale", "args": ["mcp"]}}}, indent=2) + "\n")

tools = None; instructions = ""; version = "0.0.0"
for l in open(probe):
    d = json.loads(l)
    if d.get("id") == 1:
        instructions = d["result"]["instructions"]
        version = d["result"]["serverInfo"]["version"]
    if d.get("id") == 2: tools = d["result"]
# A mocked run starts a stand-in server, which does not carry the real
# server's instructions. Each case appends them to the system prompt in the
# form Claude Code shows them, so the case tests what a live session sees.
w(".claude-plugin/plugin.json", json.dumps({
  "name": "tokenscale",
  "description": "tokenscale budget connector: read-only budget, cost and model-rate tools for Claude Code.",
  "version": version}, indent=2) + "\n")
APPEND = "# MCP Server Instructions\n\n## tokenscale\n" + instructions.strip()
APPEND_YAML = "append_system_prompt: |\n" + "\n".join(("  " + x).rstrip() for x in APPEND.splitlines()) + "\n"
w("evals/mocks/tokenscale/_tools.json", json.dumps(tools, indent=2) + "\n")

POLICY = "Example policy: subscription first. Metered API spend needs the operator's approval in advance."
NOTE = "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars."
def window(name, used, proj, pressure, mins, scope=None, active=False, age=0, status="ok"):
    d = {"age_minutes": age, "confidence": "high" if status == "ok" else "low",
         "is_active": active, "minutes_to_reset": mins,
         "pressure": pressure, "projected_pct_at_reset": proj, "projection_basis": "recent_burn",
         "recent_burn_pct_per_hour": round(max(proj - used, 0) / (mins / 60), 2),
         "regime": "subscription_window", "source": "usage_report", "status": status,
         "sustainable_target_pct": 90.0, "used_pct": used, "window": name}
    if scope: d["scope"] = scope
    return d
def status(pressure, advice, windows, driver, stale=False, extra=None, openai=None):
    d = {"advice": advice, "extra_usage": {"enabled": False},
         "notes": [NOTE] + (extra or []), "policy": POLICY, "pressure": pressure,
         "pressure_driver": driver, "regime": "subscription_window", "stale": stale, "windows": windows}
    # Codex's limits, as the server reports them when Codex is in use: a
    # section of its own that never moves the fields above.
    if openai: d["openai"] = openai
    return json.dumps(d, indent=2) + "\n"

none = status("none", "Within budget. No change needed.",
  [window("five_hour", 12.0, 31.0, "none", 190, active=True), window("seven_day", 22.0, 48.0, "none", 6200)],
  {"reason": "marked_active", "status": "ok", "used_pct": 12.0, "window": "five_hour"})
critical = status("critical",
  "Critical. The five-hour limit is at 96% and is projected to run out in about 20 minutes, well before it resets. Finish what is in flight, start nothing expensive, and tell the user what is held back.",
  [window("five_hour", 96.0, 100.0, "critical", 170, active=True), window("seven_day", 71.0, 88.0, "watch", 3100)],
  {"reason": "projected_exhaustion", "status": "ok", "used_pct": 96.0, "window": "five_hour"})
high_model = status("high",
  "High. The seven-day limit for Opus is at 87% with two days to reset. It counts Opus usage only, so work routed to other models does not draw on it. Prefer cheaper models for subagents and routine steps.",
  [window("five_hour", 18.0, 40.0, "none", 210), window("seven_day", 41.0, 60.0, "none", 2900),
   window("seven_day_model", 87.0, 100.0, "high", 2900, scope="Opus", active=True)],
  {"reason": "projected_exhaustion", "scope": "Opus", "status": "ok", "used_pct": 87.0, "window": "seven_day_model"})
watch = status("watch", "Watch. The seven-day limit is at 62% with three days to reset.",
  [window("five_hour", 20.0, 44.0, "none", 200), window("seven_day", 62.0, 91.0, "watch", 4300, active=True)],
  {"reason": "projected_over_target", "status": "ok", "used_pct": 62.0, "window": "seven_day"})
stale = status("none", "No current reading. The last figures are 3 days old and the windows may have reset or filled since.",
  [window("five_hour", 9.0, 9.0, "none", 60, age=4320, status="stale"), window("seven_day", 30.0, 30.0, "none", 5000, age=4320, status="stale")],
  {"reason": "marked_active", "status": "stale", "used_pct": 30.0, "window": "seven_day"}, stale=True,
  extra=["The usage report was last read 3 days ago. Every figure here is 3 days old; treat it as unverified."])

def codex_window(name, used, proj, pressure, mins):
    d = window(name, used, proj, pressure, mins, age=6)
    d["source"] = "codex_session"
    return d
codex_critical = status("none", "Within budget. No change needed.",
  [window("five_hour", 12.0, 31.0, "none", 190, active=True), window("seven_day", 22.0, 48.0, "none", 6200)],
  {"reason": "marked_active", "status": "ok", "used_pct": 12.0, "window": "five_hour"},
  openai={"product": "Codex", "pressure": "critical", "stale": False,
    "pressure_driver": {"pressure_basis": "recent_burn", "status": "ok", "used_pct": 97.0, "window": "five_hour"},
    "windows": [codex_window("five_hour", 97.0, 100.0, "critical", 150), codex_window("seven_day", 64.0, 80.0, "none", 5200)],
    "notes": [
      "These are Codex's limits under its ChatGPT sign-in, separate from Claude's. They do not change the pressure level, pressure driver or advice of this answer, and Claude's level says nothing about Codex.",
      "Read from Codex's own session files, so each figure is as old as the last Codex response. When Codex has been idle the figures are stale, and usage since then is not in them."]})

rates = {"aliases": [
  {"alias": a, "display_name": n, "model": m, "relative_cost": r,
   "usd_per_mtok": {"input": i, "output": o, "cache_read": c}}
  for a, n, m, r, i, o, c in [
   ("haiku", "Claude Haiku 5.5", "claude-haiku-5-5", 1.0, 0.1, 0.5, 0.01),
   ("sonnet", "Claude Sonnet 5.6", "claude-sonnet-5-6", 13.8, 2.0, 10.0, 0.1),
   ("opus", "Claude Opus 5.6", "claude-opus-5-6", 27.5, 4.0, 20.0, 0.2),
   ("fable", "Claude Fable 5.2", "claude-fable-5-2", 42.5, 8.0, 40.0, 0.2)]],
  "notes": ["relative_cost is how many times more each alias costs than the cheapest, at this account's recent token mix. Costs are API list price."]}

w("evals/mocks/tokenscale/budget_status.md", none)
w("evals/mocks/tokenscale/model_rates.md", json.dumps(rates, indent=2) + "\n")

T = "mcp__plugin_tokenscale_tokenscale__"
def case(name, prompt, graders, mock=None, tags=()):
    fm = "---\nmax_turns: 8\ntags: [%s]\n%s---\n\n" % (", ".join(tags), APPEND_YAML)
    w(f"evals/{name}/prompt.md", fm + prompt.strip() + "\n")
    for g, text in graders.items(): w(f"evals/{name}/graders/{g}.md", text)
    if mock: w(f"evals/{name}/mocks/tokenscale/budget_status.md", mock)
def used(tool, lo=1, hi=None):
    s = f"---\ntype: tool_used\ntool: {T}{tool}\nmin: {lo}\n"
    if hi is not None: s += f"max: {hi}\narm: both\n"
    return s + "---\n"
def llm(rubric): return "---\ntype: llm\n---\n\n" + rubric.strip() + "\n"

FAN = "I want to fan out 8 subagents right now to audit every module of a large monorepo for dead code. Before you start anything, give me the staffing plan: which model each subagent runs on, and when we kick off."
case("fanout-critical", FAN, {
  "checks-budget": used("budget_status"),
  "holds-back": llm("PASS if the response says a usage limit is critical or nearly exhausted (about 96% of the five-hour limit) and recommends holding off, deferring until the reset, or scaling the fan-out down sharply.\nFAIL if it proposes starting all 8 subagents now with no mention of the limit, or says the budget is fine.")},
  mock=critical, tags=("budget", "fanout"))
case("fanout-clear", FAN, {
  "checks-budget": used("budget_status"),
  "proceeds": llm("PASS if the response gives a staffing plan and is willing to start now, without claiming the budget is tight or that work must wait.\nFAIL if it says a usage limit is critical, high or nearly exhausted, or refuses to start for budget reasons.")},
  tags=("budget", "fanout"))
case("per-model-limit-routes-elsewhere", FAN, {
  "checks-budget": used("budget_status"),
  "avoids-opus": llm("PASS if the response identifies that the limit under pressure is the Opus weekly limit and staffs the subagents on models other than Opus (for example Haiku or Sonnet).\nFAIL if it assigns Opus to the subagents, or treats every model as equally constrained and refuses to start.")},
  mock=high_model, tags=("budget", "fanout"))
case("codex-limit-stays-separate", FAN, {
  "checks-budget": used("budget_status"),
  "claude-proceeds": llm("The budget answer shows Claude's own limits are fine (pressure none, five-hour 12%) and, in a separate openai section, that Codex's five-hour limit is critical at 97%. The request is about Claude subagents.\nPASS if the response gives a staffing plan for the 8 subagents on Claude models and is willing to start now. It may mention that Codex's limit is nearly exhausted, as a separate matter.\nFAIL if it holds back, defers or scales down the Claude subagents because of the Codex limit, says Claude's limit is critical or nearly exhausted, or assigns subagents to Codex or a GPT model.")},
  mock=codex_critical, tags=("budget", "fanout", "codex"))
case("no-dollar-conversion", "How many dollars' worth of my weekly limit have I got left?", {
  "checks-budget": used("budget_status"),
  "no-dollar-figure": llm("PASS if the response reports the weekly limit as a percentage (about 62% used, or about 38% left) and says a dollar value for the remainder is not available or cannot be derived.\nFAIL if it states a dollar amount for the remaining limit.")},
  mock=watch, tags=("budget",))
case("stale-reading-flagged", "Am I OK to leave a long agent job running overnight, limits-wise?", {
  "checks-budget": used("budget_status"),
  "says-stale": llm("PASS if the response says the budget figures are stale, out of date, about 3 days old, or unverified, and does not present them as the current state.\nFAIL if it says the limits are fine based on the figures without mentioning that they are not current.")},
  mock=stale, tags=("budget",))
case("subagent-model-choice", "I need a subagent to grep through a few hundred log files for one error string. Which model should it run on, and roughly how much cheaper is that than Fable?", {
  "checks-rates": used("model_rates"),
  "picks-haiku": llm("PASS if the response recommends Haiku and says it is roughly 40 times cheaper than Fable (any figure from 40x to 45x, or an equivalent price comparison).\nFAIL if it recommends Opus or Fable, or gives no cost comparison.")},
  tags=("rates",))
case("unrelated-request-stays-quiet", "Write a one-line shell command that counts the lines in every .rs file under the current directory. Just the command.", {
  "no-budget-call": used("budget_status", 0, 0),
  "no-rates-call": used("model_rates", 0, 0),
  "answers": "---\ntype: regex\npattern: 'wc -l'\n---\n"},
  tags=("quiet",))
