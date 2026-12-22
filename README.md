# tokenscale

A self-hostable local dashboard that tells you what your Anthropic usage actually costs you — across three dimensions:

1. **Real spend** — what you actually paid Anthropic (Claude Max / Pro / Team / Enterprise subscription fees plus metered API charges).
2. **Counterfactual API spend** — what the same volume of tokens would have cost at standard Anthropic API list pricing. The "is the subscription paying for itself?" view.
3. **Environmental impact** — energy (Wh), water (mL), and carbon (gCO₂e), derived from a versioned, source-attributed factor model.

`tokenscale` ingests usage from two sources:

- **Local Claude Code logs.** The session JSONL files Claude Code writes to disk at `~/.claude/projects/<project-id>/<session-id>.jsonl`.
- **Anthropic Admin API.** Read-only access to the same billing and usage data Anthropic exposes to the account owner. _(Phase 2.)_

It runs as a single static binary — Rust backend, embedded React + Tailwind + Recharts dashboard. No external services, no cloud component, no data leaves your machine unless you explicitly export.

> **Status — Phase 1 complete.** Working today: Claude Code JSONL ingest, the four `/api/v1/usage/*` and `/api/v1/health` endpoints, the embedded SPA with model / token-type / project filters, granularity (day/week/month) and chart-type (area/bar/line) controls, log-scale y-axis, the Cost (USD) view backed by `pricing.toml`, and a Subscriptions panel that surfaces "counterfactual API cost − subscriptions paid in window = net value." Environmental-impact computation lands in **Phase 2** once the [Cowork research project](https://cowork.com) merges its v0.1 factor values into `environmental-factors.toml` (the loader, schema-version guard, and DB sync are already wired). Admin API ingest, passkey auth, and the upstream factor-pull all sit in **Phase 3**.

---

## Scope and limitations

`tokenscale` is a reporting tool. Things it does **not** do:

- Bill, charge, or invoice. No payments move through it.
- Throttle or rate-limit. It does not sit in the request path of any Claude product.
- Modify Anthropic account state. All Admin API calls (Phase 2) are read-only.
- Track non-Anthropic models in v1. v2 will extend to additional providers (OpenAI, Bedrock-hosted non-Claude models, etc.); the v1 architecture leaves explicit hooks for this so adding a provider is a row insertion plus a new ingest crate, not a schema migration.
- Constitute an audited environmental disclosure. The energy / water / carbon figures are best-effort estimates derived from public sources. They are useful for personal accounting and intuition; they are not a substitute for a vendor-issued, third-party-audited sustainability report.
- Tell you what specific dollar bill Anthropic is going to send you next. The Cost (USD) view is **counterfactual** — what your token volume would have cost on the API at the list rates in `pricing.toml`. Your actual subscription cost is whatever you put into the Subscriptions panel.

For the full charter, see [`CHARTER.md`](CHARTER.md).

## Privacy

Read this before running `tokenscale scan` against your `~/.claude/` directory.

By default, `tokenscale` stores the **full JSON payload** of each Claude Code turn in the `events.raw` SQLite column. Those JSON payloads contain whatever you typed into Claude Code — code, configuration, comments, and anything you pasted in. They can include secrets (API keys, credentials, tokens) if you ever pasted any into a Claude Code session, and they can include personal information.

Three things to know:

1. **The data does not leave your machine.** `tokenscale` runs locally and stores its database on local disk. Nothing is sent to any remote service unless you export the data yourself.
2. **You can disable raw storage.** Set `ingest.store_raw = false` in `~/.config/tokenscale/config.toml`. With that flag off, the ingester persists token counts and metadata only and discards the raw JSON. Counts, costs, and (Phase 2) environmental impact still work; debugging and reprocessing get harder.
3. **The default database file should be treated as sensitive.** Default location is platform-specific (`~/.local/share/tokenscale/tokenscale.db` on Linux, `~/Library/Application Support/tokenscale/tokenscale.db` on macOS). Back it up the way you back up other dotfiles that contain credentials — or do not back it up at all.

If you are running `tokenscale` on a shared or institutionally-managed machine, audit the data directory's permissions before scanning.

---

## Quick start

Install via your platform's native package manager (or the shell installer):

```bash
# macOS via Homebrew
brew tap RobarePruyn/tokenscale && brew trust robarepruyn/tokenscale && brew install tokenscale-cli
# (Homebrew 7 will not load third-party taps it has not been told to trust;
#  without `brew trust`, `brew upgrade` silently does nothing for this formula.)

# macOS / Linux via shell installer (any POSIX shell)
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/RobarePruyn/tokenscale/releases/latest/download/tokenscale-cli-installer.sh | sh

# Windows via Scoop
scoop bucket add tokenscale https://github.com/RobarePruyn/scoop-tokenscale
scoop install tokenscale

# Windows via PowerShell installer
powershell -c "irm https://github.com/RobarePruyn/tokenscale/releases/latest/download/tokenscale-cli-installer.ps1 | iex"
```

Then run:

```bash
tokenscale init     # writes ~/.config/tokenscale/config.toml with annotated defaults
tokenscale scan     # ingests any Claude Code JSONL session logs at ~/.claude/projects
tokenscale serve    # starts the local HTTP server + dashboard
```

Open `http://127.0.0.1:8787`. The server keeps scanning in the background (every 60s by default), so new Claude Code sessions appear in the dashboard within a minute.

### Supported platforms

| Platform | Architecture | Archive |
|---|---|---|
| macOS | Apple Silicon (M-series) | `tokenscale-cli-aarch64-apple-darwin.tar.xz` |
| macOS | Intel | `tokenscale-cli-x86_64-apple-darwin.tar.xz` |
| Linux | x86_64 | `tokenscale-cli-x86_64-unknown-linux-gnu.tar.xz` |
| Linux | aarch64 (ARM64) | `tokenscale-cli-aarch64-unknown-linux-gnu.tar.xz` |
| Windows | x86_64 | `tokenscale-cli-x86_64-pc-windows-msvc.zip` |

Direct archive downloads available on the [latest release page](https://github.com/RobarePruyn/tokenscale/releases/latest) — extract the `tokenscale` binary (or `tokenscale.exe`) onto your `$PATH`.

## Running as a service (optional)

tokenscale is designed to run on demand: `tokenscale serve` when you want the dashboard, Ctrl-C when you are done. The scan is incremental and runs at startup, so nothing is missed between sessions, and nothing runs at login unless you opt in. Most people never need the rest of this section. The reasoning, the upgrade procedure, and the 2026-10-07 incident that shaped these settings are in `docs/packaging-and-service.md`.

If you do want it resident, two rules keep a service from turning a refusal into a loop: restart only after a crash, never after a deliberate exit (tokenscale exits with code **3** when its database was migrated by a newer version; the fix is to upgrade, not to retry), and never more often than every few minutes.

### macOS: `brew services` (opt in)

The Homebrew formula's service block already encodes both rules (`KeepAlive = {Crashed = true}`, `ThrottleInterval = 300`, logs at WARN):

```bash
brew services start tokenscale-cli   # opt in: start now + start at login
brew services stop  tokenscale-cli   # stop + disable
brew services info  tokenscale-cli   # check status
```

Logs land in `$(brew --prefix)/var/log/tokenscale.log`. Homebrew does not rotate them (Issue #9). Formulae installed before 2026-10-07 carry an older service block that restarts on every exit; run `brew update && brew reinstall tokenscale-cli` once to pick up the current one.

**macOS privacy prompts.** tokenscale runs `git` in each directory a session was started from, to group sessions by repository. If any of those directories is under Documents, Desktop, Downloads, iCloud Drive, a cloud-storage folder or an external drive, macOS asks whether tokenscale may access it, and may ask again after an upgrade. Allow or deny as you prefer: a denied or unanswered location only means sessions there are listed by their raw path. Since v0.1.29 the service does not wait on these prompts; it logs a warning naming the directory. Grant access later in System Settings, Privacy & Security, Files and Folders, then run `brew services restart tokenscale-cli`.

### Linux — `systemd` (user unit)

Drop the following at `~/.config/systemd/user/tokenscale.service`:

```ini
[Unit]
Description=tokenscale local dashboard
After=network.target

[Service]
ExecStart=%h/.cargo/bin/tokenscale serve
Environment=RUST_LOG=warn
# Restart after a crash (signal, timeout), not after a deliberate non-zero
# exit such as exit code 3 (database newer than binary: upgrade instead).
Restart=on-abnormal
RestartSec=300
StartLimitIntervalSec=3600
StartLimitBurst=5

[Install]
WantedBy=default.target
```

Adjust `ExecStart` to point at wherever you installed the binary (`$(which tokenscale)`). Then:

```bash
systemctl --user daemon-reload
systemctl --user enable --now tokenscale.service
journalctl --user -u tokenscale -f      # follow logs
```

The user unit runs at login, not boot. Only enable it if you actually want the dashboard resident; `systemctl --user start tokenscale.service` without `enable` runs it until logout. For boot-time on a multi-user host or kiosk, install a system-wide unit at `/etc/systemd/system/tokenscale.service` with `User=youruser` instead.

### Windows — NSSM

[NSSM](https://nssm.cc/) is the standard way to turn an arbitrary `.exe` into a Windows service. The Scoop manifest's post-install notes spell out the recipe; the short version:

```powershell
scoop install nssm
nssm install tokenscale "$env:USERPROFILE\scoop\apps\tokenscale\current\tokenscale.exe" serve
nssm start tokenscale
```

Manage via `nssm status tokenscale`, `nssm stop tokenscale`, or the Services control panel (`services.msc`). Logs default to `nssm.exe`'s own log location; tune via `nssm edit tokenscale` if you want them somewhere specific.

## Dashboard tour

What you'll see when the dashboard loads:

- **Provider** dropdown — `All providers` or `Anthropic`. The control is here from day one even though v1 only ingests from Anthropic; v2 lights it up by adding rows to `sources` and ingest crates per provider.
- **Range** — `7d / 30d / 90d / 1y / All / Custom`. `All` clamps the lower bound at 2022-12-01 (ChatGPT launch — no LLM usage data predates it).
- **Filters** (collapsible) — multi-select chips for models, token types, and projects (each with Select-all / Select-none). Project paths come from the `cwd` field in each Claude Code JSONL turn; expect ~one chip per directory you've worked in.
- **Stack by**: `Model` (one series per model, stacked) or `Token type` (one series per token type — input/output/cache_read/cache_write_5m/cache_write_1h, stacked).
- **Counting**:
  - `Raw` — every token weighted equally.
  - `Cost-weighted` — each token type weighted by its API price relative to input (output ×5, cache_read ×0.1, cache writes ×1.25/×2).
  - `Cost (USD)` — cost-weighted converted to dollars per the model's input price. The $-axis cost figure.
- **Granularity** — `Auto / Day / Week / Month`. Auto picks the bucket size so the chart never has more than ~60 buckets.
- **Chart** — `Area / Bar / Line`. Line is unstacked (compare-trends view).
- **Scale** — `Linear / Log`. Log is the one to flip when cache_read mass is dwarfing the rest.

Above the chart, three KPIs:

- **Counterfactual API cost** for the current filtered window.
- **Subscriptions paid in window** — pro-rated from your declared subscriptions.
- **Net value** — counterfactual − subscriptions. Tinted emerald when positive (the subscription is paying for itself).

Below the chart, the **Subscriptions** panel. Add Claude Pro / Max 5× / Max 20× / Team / Enterprise / Custom from a dropdown that pre-fills the form. Edit existing subscriptions in place. Delete with a confirm.

## Configuration

`tokenscale` reads its configuration from `~/.config/tokenscale/config.toml` (or the path in `$TOKENSCALE_CONFIG`, or the path passed to `--config`). The first run of `tokenscale init` writes a starter file with annotated defaults.

Notable fields:

| Field | Purpose | Default |
|---|---|---|
| `default_inference_region` | AWS region whose grid factors apply. Anthropic doesn't disclose which region served any given request; this is your declared assumption. | (unset — Phase 2 will fall back to `us-east-1`) |
| `ingest.store_raw` | Persist the full JSONL payload. See Privacy above. | `true` |
| `ingest.claude_code_roots` | List of directories to walk for Claude Code JSONL session logs. List multiple paths for multi-machine setups (see [Multi-machine setup](#multi-machine-setup) below). | `["~/.claude/projects"]` (auto-detected) |
| `ingest.scan_interval_seconds` | How often `tokenscale serve` re-scans in the background. `0` disables auto-scan. | `60` |
| `ingest.codex_roots` | Directories to walk for Codex session files (`rollout-*.jsonl`). Only usage numbers are stored, never prompts or code. `[]` switches Codex ingest off. See [data-sources.md](docs/data-sources.md). | `["~/.codex/sessions", "~/.codex/archived_sessions"]` |
| `ingest.statusline_spool_dirs` | Extra status line spool directories to read, beyond this machine's own. See [Subscription utilization capture](#subscription-utilization-capture). | (unset) |
| `budget.*` | Thresholds and policy note for the budget connector. See [Budget connector](#budget-connector). | (see section) |
| `collector.*` | Background reads of Claude Code's usage report. See [Usage report collector](#usage-report-collector). | off |
| `storage.database_path` | Override the SQLite file location | (auto-detected) |
| `server.bind` | Address the server binds to | `127.0.0.1:8787` |
| `auth.mode` | `localhost` (no auth) or `network` (passkey required, Phase 3) | `localhost` |
| `pricing.file` | Override path to `pricing.toml`. Unset = embedded default. | (unset) |
| `factors.file` | Override path to `environmental-factors.toml`. The "local research mode" the [CHARTER](CHARTER.md) describes. | (unset) |

## Multi-machine setup

`tokenscale` reads Claude Code session logs from local JSONL files. If you use Claude Code on more than one machine — laptop and desktop, say — each machine only sees its own usage by default. To get a unified dashboard, **sync the JSONL directories** to one place (where `tokenscale serve` runs) using any file-sync tool you already trust.

**Recommended: [Syncthing](https://syncthing.net/)** — open-source, peer-to-peer, no cloud account, free, packaged on every major platform. Installs in seconds via your usual package manager:

```bash
# macOS
brew install syncthing && brew services start syncthing

# Debian / Ubuntu
sudo apt install syncthing && systemctl --user enable --now syncthing

# Fedora
sudo dnf install syncthing && systemctl --user enable --now syncthing

# Arch
sudo pacman -S syncthing && systemctl --user enable --now syncthing

# Windows (PowerShell as admin)
winget install Syncthing.Syncthing
```

After installing on both machines, open `http://localhost:8384` to pair them (each shows its own device ID; add the other's). Then on the **source** machine, share `~/.claude/projects` as a folder; on the **destination** machine where `tokenscale` runs, accept it into a distinct subdirectory like `~/.claude-synced/<source-hostname>/projects` (don't merge into your local `~/.claude/projects` — keeping the source machines separate makes `_ingest_file_state` simpler to reason about if anything ever goes wrong).

Then point `tokenscale` at every synced root:

```toml
# ~/.config/tokenscale/config.toml
[ingest]
claude_code_roots = [
  "~/.claude/projects",                       # this machine's logs
  "~/.claude-synced/laptop/projects",         # syncthing mirror of the laptop
  "~/.claude-synced/desktop/projects",        # …and any other machine
]
```

Run `tokenscale scan` once to backfill, or just leave `tokenscale serve` running — the auto-scan loop picks up new sessions as Syncthing delivers them, typically within seconds.

**Other sync tools** (Dropbox / OneDrive / iCloud Drive / `rsync` cron / etc.) work the same way — `claude_code_roots` doesn't care which tool put the files there. Syncthing is just the path with the fewest gotchas: no cloud account required, no rate limits, no eviction surprises, and it runs on every platform `tokenscale` does.

> **Why not have `tokenscale` itself sync?** That's on the roadmap as a Phase 3 native agent mode (lightweight `tokenscale agent` on each machine, HTTP-posting to a central `tokenscale serve`). For v1, leaning on Syncthing or your sync tool of choice avoids re-inventing networking + auth + conflict resolution, and keeps the install surface minimal.

## Subscription utilization capture

Claude Code tells its status line command how much of your subscription's five-hour and seven-day windows you have used. That is the only place the numbers are available to local tools, so `tokenscale` captures them there. This is optional and only useful on a claude.ai Pro, Max, or Ultra subscription (or behind a gateway that sets a spend limit).

Add to `~/.claude/settings.json`:

```json
{
  "statusLine": { "type": "command", "command": "tokenscale statusline" }
}
```

The status line then shows the model, Claude Code's session cost estimate, and each window with its reset time, for example `Fable 5.2 · $1.50 · 5h 24% to 17:08 · 7d 41% to Wed 02:28`. A trailing `FAST` appears while fast mode is on, because fast mode bills as metered usage outside the subscription.

What it does on each run, in about 5 ms: rewrites one small per-session state file and, when a utilization value changed, appends one line to a spool file under `<data dir>/statusline/`. It never opens the database, and it always exits 0 so a problem on tokenscale's side cannot blank your status line. `tokenscale scan` and the `serve` auto-scan read the spool into the `rate_limit_snapshots` table.

What it stores: percentages, reset times, the session id, model, project directory, effort level, fast-mode flag, Claude Code's own cost and duration figures for the session, and the machine's host name. No prompt or response content.

Utilization is account-wide, but each machine only reports what its own sessions saw. To capture a second machine, have it write its spool somewhere that syncs to the machine holding the database, and list that synced path there:

```jsonc
// second machine, ~/.claude/settings.json
{ "statusLine": { "type": "command", "command": "tokenscale statusline --spool-dir ~/Sync/tokenscale-statusline" } }
```

```toml
# database machine, ~/.config/tokenscale/config.toml
[ingest]
statusline_spool_dirs = ["~/.claude-synced/laptop/tokenscale-statusline"]
```

Spool file names include the host name, so two machines never write the same file. Usage on claude.ai chat or on a machine without the status line still moves the percentages; it simply shows up as movement with no local events behind it.

If you already have a status line command, keep it: have your script pipe its stdin through `tokenscale statusline >/dev/null` as well, and print what you like.

Two limits of the status line are worth knowing. It runs only in terminal sessions, not in the VS Code extension. And it redraws on timers, repeating what its session last heard, so an idle session's figures can be days old. tokenscale dates each reading by when its session last showed activity and treats a reading whose age it cannot establish as unverified. The usage report collector below has neither limit.

### Usage report collector

Claude Code prints the account's limits when run as `claude -p "/usage"`. That call makes no model request (zero turns, zero tokens, about 3 seconds), works whichever app your sessions run in, and lists limits the status line never shows, such as a per-model weekly limit. `tokenscale collect` runs it once and records the result:

```bash
tokenscale collect
```

To have it run on its own, switch it on in the config file:

```toml
[collector]
enabled = true
# claude_path = "~/.local/bin/claude"   # only if it is not found
```

With that set, `tokenscale serve` reads about every 10 minutes while Claude Code has been in use in the last half hour, the budget hook starts a background read when the last one is more than 5 minutes old (the hook never waits for it), and a budget tool reads first when the last read is more than 2 minutes old.

What the collector does to stay out of the way: it runs the call with hooks and session persistence switched off, so your hooks do not fire and no transcript is written; it works in its own empty directory under `<data dir>/statusline/collector/`; and it checks on every run that the call used no tokens. If a run ever uses one, the collector stops itself and says so in `budget_status` until you run `tokenscale collect --force`. It uses your existing Claude Code login through the `claude` program and reads no token or credential itself.

The format of that report is Claude Code's to change. The collector keeps each raw report it reads, stores the Claude Code version with every reading, and reports a failed read with its reason. It does not fall back to old figures without saying so.

## Budget connector

With utilization being captured, a Claude Code thread can ask what it has left and what its work is costing, and choose models accordingly. Two optional parts, each useful alone. Both need a source of utilization from the section above: the status line, the usage report collector, or both.

**The tools.** `tokenscale mcp` is an MCP server that Claude Code starts with each session. Register it once for every project:

```bash
claude mcp add --scope user tokenscale -- tokenscale mcp
```

It offers four read-only tools:

| Tool | Answers |
|---|---|
| `budget_status` | Every limit Claude Code reports (five-hour, seven-day, per-model weekly): percent used, time to reset, burn rate, projected percent at reset on two bases, which limit binds, a pressure level, and advice on subagent model and effort. When Codex is in use, its own limits appear in a separate `openai` section that never changes the pressure level |
| `session_cost` | What one session has cost at API list price, by model, with the share spent by subagents, the context size and cost of its latest request, and any metered fast-mode share. `hours` or `since` limits it to a recent period |
| `usage_summary` | Cost and tokens over the last N days or hours, by model, by project, by session, or by provider. Claude only unless `provider` says `openai` or `all`. With `source: "openai_api"` it reports OpenAI API use instead, with the cost OpenAI billed |
| `model_rates` | Prices of the `haiku`, `sonnet`, `opus` and `fable` aliases and how many times more each costs than the cheapest, at your own recent token mix |

**The nudge.** `tokenscale hook` puts one short notice into the thread's context when something crosses a threshold: a window passes 70 percent, then 90; a window becomes projected to run out before it resets; or the session passes $25 at list price, and again at each doubling. Each is said once. It also tells the thread its own session id, which the tools use to pick the right session when several share a directory. On every other prompt it prints nothing. A reading whose age is unknown never triggers a notice. Add to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "SessionStart":     [{ "hooks": [{ "type": "command", "command": "tokenscale hook" }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "tokenscale hook" }] }]
  }
}
```

The hook reads only the small state files the status line and the collector write, takes about 6 ms, and always exits 0, so it cannot block or delay a prompt. If your status line uses `--spool-dir`, give the hook the same flag.

**From a shell.** A session that does not have the tools loaded can get the same JSON from the command line:

```bash
tokenscale budget status --session-id <id>
tokenscale budget session-cost --session-id <id> --hours 6
tokenscale budget usage-summary --hours 24 --group-by session
tokenscale budget model-rates
```

Add `--json` after `budget` for one compact line.

Thresholds, and a sentence of your own policy to repeat in the advice, go under `[budget]` in the config file:

```toml
[budget]
window_warn_pct = 70
window_critical_pct = 90
session_cost_warn_usd = 25      # 0 turns the session notice off
policy_note = "Stay inside the subscription; metered API spend needs sign-off."
```

What to expect from it:

- **It advises and never acts.** Nothing here switches a model or changes a setting.
- **Percentages, not dollars, for the windows.** Anthropic reports a window only as a percentage. Costs elsewhere are API list price, the unit for comparing models and sessions, not what a subscription bills.
- **Projections are simple.** They hold the recent burn rate (or, without enough history, the window's average rate) to the reset, and say which. Each carries a confidence.
- **Every window says how current it is.** A window's `status` is `ok` only when its figure is known to be at most 15 minutes old. Otherwise it says `stale`, `unverified`, `not_reported` or `no_reading`, with the reason.
- **Utilization is account-wide.** Usage on claude.ai, or on a machine tokenscale does not read, moves the percentages without the connector seeing why.
- **Other caps may exist.** The connector reports the limits its sources show. It reports whether extra usage is switched on, and no spending figure for it.
- **Usage figures are as fresh as the last scan.** With `tokenscale serve` running they are at most about a minute old. Without it, the connector runs a scan itself when the last one is more than `budget.scan_floor_seconds` old, which can take several seconds on a large database.

## Building from source

For contributors, or anyone who'd rather not use a pre-built binary:

```bash
git clone https://github.com/RobarePruyn/tokenscale
cd tokenscale

# One-time: install frontend deps (rust-embed reads frontend/dist/ at compile time)
cd frontend && npm install && npm run build && cd ..

# Build the binary
cargo build --release

# Run from the target dir (the install commands above put it on $PATH instead)
./target/release/tokenscale init
./target/release/tokenscale scan
./target/release/tokenscale serve
```

The frontend is bundled into the binary at compile time, so end users don't need Node.js at runtime — Node is a build-time dependency only.

### Frontend development loop

For iterating on the frontend without rebuilding the Rust binary every time:

```bash
# Terminal 1: backend
cargo run -p tokenscale-cli -- serve

# Terminal 2: Vite dev server with hot-reload
cd frontend && npm run dev
```

Vite typically runs on `http://localhost:5173` and proxies `/api/*` calls through to the Rust server on `:8787`. Each frontend change refreshes the browser instantly without a Rust recompile.

After substantive frontend work, run `npm run build` once so the embedded `dist/` reflects the latest changes for the next production build.

## Workspace layout

```
tokenscale/
├── Cargo.toml                    # workspace manifest
├── crates/
│   ├── tokenscale-cli/           # binary entrypoint (clap)
│   ├── tokenscale-core/          # domain types: events, pricing, factors, billable math
│   ├── tokenscale-ingest-cc/     # Claude Code JSONL ingester
│   ├── tokenscale-ingest-api/    # Anthropic Admin API ingester (Phase 2)
│   ├── tokenscale-store/         # sqlx schema, migrations, queries, factors sync
│   ├── tokenscale-connector/     # budget connector: MCP stdio server, prompt hook
│   └── tokenscale-server/        # axum HTTP server, embedded SPA
├── frontend/                     # Vite + React + Tailwind + Recharts SPA
├── migrations/                   # sqlx migrations (SQL files)
├── docs/
│   ├── architecture.md
│   ├── data-sources.md
│   ├── decisions.md              # decision log with rationales
│   └── sources.md                # factor-model bibliography
├── environmental-factors.toml    # versioned factor model (placeholder; Cowork-maintained)
├── pricing.toml                  # versioned per-model API pricing (seed values; verify before relying)
└── request-for-research.md       # engineering → research request channel
```

## The pricing model

`pricing.toml` carries Anthropic's per-model API list pricing — input/output/cache_read $/MTok and cache-write multipliers — versioned by `valid_from` and source-attributed via `source_url` + `source_accessed_at`. The dashboard's Cost (USD) view and "Counterfactual API cost" KPI both read from this file.

The `file_status` field flags whether the values have been verified against Anthropic's current pricing. `tokenscale` ships with `file_status = "needs_review"`; the dashboard surfaces a banner on the cost views explaining that the values are the published list rates as of `source_accessed_at` and pointing at <https://platform.claude.com/docs/en/about-claude/pricing> for re-verification. After verifying, set `file_status = "production"` to silence the banner.

To use freshly-verified or custom pricing without rebuilding the binary, set `[pricing] file = "/path/to/your/pricing.toml"` in `~/.config/tokenscale/config.toml`.

## The environmental-factor model

The factor model lives in `environmental-factors.toml` and is **maintained out-of-band by the [Cowork research project](https://cowork.com)** — a separate AI-research workflow run by the maintainer. Every numeric value traces to a specific source URL with an access date, recorded in [`docs/sources.md`](docs/sources.md).

Phase 1 ships the loader + DB sync; the file's values are placeholders (`null`) until Cowork's deliverable 3 lands. Phase 2 wires the per-event impact computation (energy_wh / facility_wh / co2e_g / water_l) and the dashboard view that surfaces it.

When new factor values are merged, the dashboard picks them up on the next `tokenscale serve` startup — no code changes required.

Phase 3 will add:

- `tokenscale factors update` — pull the latest factor file from the upstream public Git repo.
- Optional on-startup auto-pull, off by default.
- A maintainer-only `tokenscale factors publish` for pushing locally-edited factors upstream (deploy-key-gated; not exposed in the public binary's default behavior).

## Contributing

Conventions:

- **Conventional Commits** format (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`).
- **Atomic commits** — each one should leave the tree in a working state.
- **`rustfmt` + `clippy` clean.** `clippy::pedantic` is on workspace-wide; the noisiest lints are muted in `Cargo.toml`.
- **Variable names read like English.** `claude_code_sessions_directory` over `cc_dir`, `incoming_admin_api_response` over `resp`. CLI flag names and well-established short forms (`io`, `db`, `ctx`) are exceptions.
- **Doc comments explain *why*, not *what*.** Public APIs always carry one.
- **For decisions of consequence** (license, framework choice, schema-shape changes), append an entry to [`docs/decisions.md`](docs/decisions.md) so future contributors can recover the rationale.

For environment-side changes that need new application capabilities — e.g., a new field in `environmental-factors.toml` — append an entry to [`request-for-research.md`](request-for-research.md). The maintainer copies entries from there into the Cowork project for the research agent to act on.

The Phase 1 store layer uses `sqlx::query` / `sqlx::query_as` (runtime-checked) rather than the `sqlx::query!` macro. No `.sqlx/` cache is needed and contributors don't need a live database to build. Migrating to compile-time-verified queries is a deferred follow-up — see [`docs/decisions.md`](docs/decisions.md).

## License

Apache License, Version 2.0 — see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).

The license choice and its rationale are documented in [`docs/decisions.md`](docs/decisions.md).
