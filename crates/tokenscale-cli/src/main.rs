//! tokenscale — command-line entrypoint.
//!
//! `tokenscale` is a self-hostable local dashboard that reconciles Anthropic
//! usage across two ingest paths: local Claude Code JSONL logs and the
//! Anthropic Admin API. It computes real cost, counterfactual API cost, and
//! environmental impact (energy, water, CO2e) per query and over time.
//!
//! Phase 1 surface:
//!
//! - `tokenscale init`            — create the config file and the database.
//! - `tokenscale scan`            — ingest Claude Code JSONL session logs.
//! - `tokenscale serve`           — start the local HTTP server (Phase 1 next step).
//! - `tokenscale statusline`      — Claude Code status line command; records
//!   subscription utilization snapshots (v0.1.27).
//! - `tokenscale backfill captures` — fill v0.1.27 event columns from stored
//!   raw payloads.
//! - `tokenscale mcp`             — budget connector: MCP stdio server for a
//!   Claude Code session (v0.1.28).
//! - `tokenscale hook`            — budget connector: prompt hook that speaks
//!   when a budget threshold is crossed (v0.1.28).
//! - `tokenscale collect`:         budget connector: read Claude Code's usage
//!   report once (v0.1.30).
//! - `tokenscale budget ...`:      budget connector: the MCP tools from a
//!   shell (v0.1.30).
//! - `tokenscale factors update`  — Phase 3 — reserved no-op.
//! - `tokenscale factors publish` — Phase 3 — reserved no-op.

mod config;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokenscale_connector::tools::{
    call_tool, ToolError, TOOL_BUDGET_STATUS, TOOL_MODEL_RATES, TOOL_SESSION_COST,
    TOOL_USAGE_SUMMARY,
};
use tokenscale_connector::{
    run_hook, BudgetThresholds, HookSettings, LocalSource, LocalSourceSettings, McpServer,
    ToolContext,
};
use tokenscale_core::{EnvironmentalFactorsFile, PricingFile};
use tokenscale_ingest_cc::collector::{
    is_collection_due, run_collector, spawn_detached, CollectorMode, CollectorOutcome,
    CollectorRun, CollectorSettings, PROBE_ENV,
};
use tokenscale_ingest_cc::statusline::{
    ingest_statusline_spool, record_snapshot, render_status_line, StatuslineSnapshot,
};
use tokenscale_ingest_cc::{
    backfill_captures, backfill_usage, run_scan_multi, ScanSummary, DEFAULT_BACKFILL_BATCH_SIZE,
};
use tokenscale_ingest_codex::{run_codex_scan, CodexScanSummary, SOURCE_KIND as CODEX_SOURCE};
use tokenscale_server::{serve, AppState};
use tokenscale_store::{
    audit_pricing_launch_dates, clear_file_state_for_source, delete_events_for_source,
    delete_file_snapshots_for_source, delete_session_commits_for_source,
    delete_tool_results_for_source, delete_tool_uses_for_source,
    reset_commit_extraction_progress, sync_environmental_factors,
    sync_pricing, Database, MigrationPolicy, PricingLaunchDateAuditRow, StoreError,
};

/// Source-kind constant the scan paths key off — mirrors the constant
/// inside `tokenscale-ingest-cc::scan`. Kept here too so `--rescan` /
/// `--rebuild` know which rows to clear without dragging the ingest
/// crate's internals into the CLI.
const CLAUDE_CODE_SOURCE: &str = "claude_code";

/// How the user asked us to scan — surfaces three modes the same way
/// `git checkout` exposes `--detach` etc. Keeping this in CLI-land (not
/// the ingest crate) so the ingest API stays idempotent and the
/// destructive operations are gated at the user-facing layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    /// Default — Layer-1 (mtime+len) skip, Layer-2 dedup as usual.
    Incremental,
    /// Forget file_state, re-parse every file. Events stay; dedup
    /// handles re-inserts.
    Rescan,
    /// Wipe events + file_state for the source, then re-parse. Used
    /// when prior parser output is known-bad. Requires `--yes`.
    Rebuild,
}
use tracing::{info, warn};

use crate::config::{resolve_config_path, Config};

/// Self-hostable Anthropic usage and impact dashboard.
#[derive(Parser, Debug)]
#[command(name = "tokenscale", version, about, long_about = None)]
struct CommandLineArguments {
    /// Path to the configuration TOML. Overrides $TOKENSCALE_CONFIG and the
    /// default at ~/.config/tokenscale/config.toml.
    #[arg(long, env = "TOKENSCALE_CONFIG", global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: TopLevelCommand,
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum TopLevelCommand {
    /// Initialize the local data directory, configuration file, and SQLite schema.
    Init,

    /// Incrementally ingest Claude Code JSONL session logs from ~/.claude/projects/.
    /// Idempotent: re-runs against unchanged files cost only a stat() per file.
    Scan {
        /// Forget Layer-1 file_state (mtime + len) for this source so every
        /// file gets re-parsed. Layer-2 dedup at the events table
        /// (UNIQUE source, request_id) prevents double-inserts. Useful
        /// when you suspect mtime is lying — e.g., cloud-FS sync drift.
        #[arg(long, conflicts_with = "rebuild")]
        rescan: bool,

        /// Wipe both file_state AND every event for this source, then
        /// re-parse from scratch. Destructive: only appropriate when a
        /// prior parser version emitted bad data. Requires --yes.
        #[arg(long, requires = "yes", conflicts_with = "rescan")]
        rebuild: bool,

        /// Confirms the destructive flag (`--rebuild`). No effect without
        /// it.
        #[arg(long)]
        yes: bool,
    },

    /// Bring the database schema up to this version and exit. Writes a
    /// backup first (see [storage] backup_before_migrate). `serve` and
    /// `scan` do the same when they start; other commands never change
    /// the schema and ask for this one instead.
    Migrate,

    /// Start the local HTTP server and dashboard.
    Serve {
        /// Address to bind. Defaults to localhost-only.
        #[arg(long)]
        bind: Option<String>,
    },

    /// Claude Code status line command. Reads the status line JSON on
    /// stdin, records subscription utilization (five-hour and seven-day
    /// windows) to a local spool that `scan` ingests, and prints one
    /// line: model, session cost, each window with its reset time.
    /// Never opens the database and always exits 0.
    ///
    /// Configure in ~/.claude/settings.json:
    /// {"statusLine": {"type": "command", "command": "tokenscale statusline"}}
    Statusline {
        /// Directory to write the spool to. Defaults to
        /// `<data dir>/statusline`. Point this somewhere that syncs to
        /// the machine holding the database to capture a second machine,
        /// and list that synced path under `[ingest].statusline_spool_dirs`
        /// there.
        #[arg(long)]
        spool_dir: Option<PathBuf>,
    },

    /// Budget connector: an MCP server on stdin/stdout for one Claude
    /// Code session. Read-only tools: budget_status, session_cost,
    /// usage_summary, model_rates. Claude Code starts and stops it.
    ///
    /// Register once for every project:
    /// claude mcp add --scope user tokenscale -- tokenscale mcp
    Mcp,

    /// Budget connector: Claude Code hook for the SessionStart and
    /// UserPromptSubmit events. Reads the hook JSON on stdin and prints
    /// a short budget notice into the thread's context only when a
    /// threshold is crossed, plus the session id once per session.
    /// Never opens the database, never blocks a prompt, always exits 0.
    ///
    /// Configure in ~/.claude/settings.json under "hooks", for both
    /// events: {"hooks": [{"type": "command", "command": "tokenscale hook"}]}
    Hook {
        /// Status line spool directory to read, when the status line
        /// was configured with `--spool-dir`. Defaults to the
        /// directories the config file resolves to.
        #[arg(long)]
        spool_dir: Option<PathBuf>,
    },

    /// Budget connector: read Claude Code's usage report once and
    /// record it. Runs `claude -p "/usage"` with hooks and session
    /// persistence off; that call makes no model request. Writes to the
    /// status line spool and never opens the database. `tokenscale
    /// serve` and the hook run this on their own when
    /// `[collector] enabled = true`; by hand it works either way.
    /// Prints the collector's status as JSON. Exits 1 when the read
    /// failed or the collector is suspended.
    ///
    /// `tokenscale collect openai-api` is a different read: OpenAI's
    /// organization usage and costs, into the database.
    Collect {
        #[command(subcommand)]
        target: Option<CollectTarget>,

        /// Run now even if the collector suspended itself, and clear
        /// the suspension if this read uses no tokens.
        #[arg(long, conflicts_with = "min_interval")]
        force: bool,

        /// Skip the read when the last attempt is newer than this many
        /// seconds.
        #[arg(long)]
        min_interval: Option<u64>,

        /// Print nothing. For background use.
        #[arg(long)]
        quiet: bool,
    },

    /// Budget connector from a shell: the same four read-only tools
    /// `tokenscale mcp` serves, printing the same JSON. The fallback
    /// for a session that does not have the tools loaded.
    Budget {
        /// Print one compact line instead of indented JSON.
        #[arg(long, global = true)]
        json: bool,

        #[command(subcommand)]
        action: BudgetAction,
    },

    /// One-time data backfills that a schema migration deliberately
    /// leaves to the operator.
    Backfill {
        #[command(subcommand)]
        action: BackfillAction,
    },

    /// Manage the environmental-factor model. Reserved — Phase 3 surface.
    Factors {
        #[command(subcommand)]
        action: FactorsAction,
    },

    /// Read-only audits over the ingested data. Used by release-checklist
    /// gates and by operators investigating dashboard discrepancies.
    Audit {
        #[command(subcommand)]
        action: AuditAction,
    },
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum BudgetAction {
    /// The budget_status tool: every limit, one pressure level, advice.
    Status {
        /// The Claude Code session asking. The hook prints it into
        /// context at session start.
        #[arg(long)]
        session_id: Option<String>,
    },
    /// The session_cost tool: what one session has cost.
    SessionCost {
        #[arg(long)]
        session_id: Option<String>,
        /// Only the last N hours.
        #[arg(long, conflicts_with = "since")]
        hours: Option<u64>,
        /// Only since this RFC 3339 timestamp.
        #[arg(long)]
        since: Option<String>,
    },
    /// The usage_summary tool: cost over a period by model, project,
    /// session, or provider.
    UsageSummary {
        #[arg(long, conflicts_with_all = ["hours", "since"])]
        days: Option<u64>,
        #[arg(long, conflicts_with = "since")]
        hours: Option<u64>,
        #[arg(long)]
        since: Option<String>,
        /// model, project, session, or provider.
        #[arg(long)]
        group_by: Option<String>,
        /// anthropic (the default), openai, or all.
        #[arg(long)]
        provider: Option<String>,
        /// openai_api: report OpenAI API use (billed cost, list-price
        /// check) instead. Then --group-by is model, project, key or day.
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        limit: Option<u64>,
    },
    /// The model_rates tool: alias prices and relative cost.
    ModelRates {
        /// Full model ids to include beside the aliases.
        models: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum AuditAction {
    /// Report how many ingested events predate the earliest
    /// `pricing.toml` `valid_from` for their `(provider, model)`. Such
    /// events have no time-anchored cost — the Cost (USD) view renders
    /// "—" for them. v0.1.13 ships this as the Section 4 release-gate:
    /// the audit's overall pre-launch count must be zero before tagging
    /// a release that changes pricing launch dates. Non-zero count
    /// exits non-zero so CI can gate on it.
    PricingLaunchDates,
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum BackfillAction {
    /// Fill the v0.1.27 event columns (effort, speed, service tier,
    /// requested model, thinking tokens, sidechain flag, entrypoint)
    /// for events ingested before v0.1.27, from each event's stored raw
    /// payload. Rewrites every such row, so expect minutes on a
    /// multi-gigabyte database. Resumable, and a no-op once complete.
    /// Needs `store_raw = true` at original ingest; otherwise use
    /// `tokenscale scan --rebuild`.
    ///
    /// Since v0.1.31 it also fills the usage columns (inference geo,
    /// server tool counts, iterations, fallback credit) and applies the
    /// cache-write rule where a line's breakdown disagrees with its
    /// total, on a cursor of its own. Partial output counts are
    /// corrected by `tokenscale scan --rescan`, which rereads the
    /// transcripts still on disk.
    Captures,
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum FactorsAction {
    /// Pull the upstream factor model from the public Git repo.
    /// Phase 3 — not yet implemented.
    Update,

    /// Publish a locally-edited factor model upstream (maintainer-only).
    /// Phase 3 — not yet implemented.
    Publish,
}

#[derive(Subcommand, Debug)]
#[command(rename_all = "kebab-case")]
enum CollectTarget {
    /// Read OpenAI's organization usage and costs endpoints and store
    /// hourly usage totals and daily billed cost. Needs an admin key in
    /// the environment variable OPENAI_ADMIN_KEY, read from nowhere
    /// else and stored nowhere; run it under something that supplies
    /// the variable, e.g. `op-env --strict --tpl <file> -- tokenscale
    /// collect openai-api`. Each run re-reads the last 48 hours of
    /// usage and 7 days of cost and replaces them. Prints a summary as
    /// JSON. Exits 2 when no key is set, 1 when the read failed.
    OpenaiApi {
        /// Read this many days back instead, for a first run or to
        /// fill a gap. Up to 180.
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..=180))]
        days: Option<i64>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let arguments = CommandLineArguments::parse();

    // The status line command owns stdout (Claude Code displays whatever
    // it prints) and must not fail, so it runs before tracing is set up
    // and before any config or database work.
    if let TopLevelCommand::Statusline { spool_dir } = &arguments.command {
        command_statusline(spool_dir.as_deref());
        return Ok(());
    }

    // The hook's stdout goes into the thread's context and it must not
    // fail a prompt, so it too runs before tracing and never errors.
    if let TopLevelCommand::Hook { spool_dir } = &arguments.command {
        command_hook(arguments.config.as_deref(), spool_dir.as_deref());
        return Ok(());
    }

    // The collector writes spool files only and may be started by the
    // hook, so like the hook it runs before tracing and never opens the
    // database.
    if let TopLevelCommand::Collect {
        target: Some(CollectTarget::OpenaiApi { days }),
        ..
    } = &arguments.command
    {
        initialize_tracing_to_stderr();
        let config_path = resolve_config_path(arguments.config.as_deref())?;
        let code = command_collect_openai_api(&config_path, *days).await;
        std::process::exit(code);
    }
    if let TopLevelCommand::Collect {
        force,
        min_interval,
        quiet,
        ..
    } = &arguments.command
    {
        let ok = command_collect(arguments.config.as_deref(), *force, *min_interval, *quiet);
        std::process::exit(i32::from(!ok));
    }

    // The MCP server's stdout carries protocol messages only, so its
    // logging goes to stderr. The shell form of the same tools prints
    // one JSON document and logs the same way.
    if matches!(arguments.command, TopLevelCommand::Mcp) {
        initialize_tracing_to_stderr();
        let config_path = resolve_config_path(arguments.config.as_deref())?;
        return command_mcp(&config_path).await;
    }
    if let TopLevelCommand::Budget { json, action } = &arguments.command {
        initialize_tracing_to_stderr();
        let config_path = resolve_config_path(arguments.config.as_deref())?;
        return command_budget(&config_path, action, *json).await;
    }

    initialize_tracing();
    let config_path = resolve_config_path(arguments.config.as_deref())?;

    match arguments.command {
        TopLevelCommand::Init => command_init(&config_path).await,
        TopLevelCommand::Scan {
            rescan,
            rebuild,
            yes: _yes,
        } => {
            let mode = if rebuild {
                ScanMode::Rebuild
            } else if rescan {
                ScanMode::Rescan
            } else {
                ScanMode::Incremental
            };
            command_scan(&config_path, mode).await
        }
        TopLevelCommand::Serve { bind } => command_serve(&config_path, bind).await,
        TopLevelCommand::Migrate => command_migrate(&config_path).await,
        TopLevelCommand::Statusline { .. }
        | TopLevelCommand::Hook { .. }
        | TopLevelCommand::Collect { .. }
        | TopLevelCommand::Budget { .. }
        | TopLevelCommand::Mcp => unreachable!("handled before tracing setup"),
        TopLevelCommand::Backfill { action } => match action {
            BackfillAction::Captures => command_backfill_captures(&config_path).await,
        },
        TopLevelCommand::Factors { action } => match action {
            FactorsAction::Update | FactorsAction::Publish => {
                println!("Phase 3 — not yet implemented");
                Ok(())
            }
        },
        TopLevelCommand::Audit { action } => match action {
            AuditAction::PricingLaunchDates => {
                command_audit_pricing_launch_dates(&config_path).await
            }
        },
    }
}

/// Configure the tracing subscriber. Honors `RUST_LOG`; defaults to `info`.
fn initialize_tracing() {
    use tracing_subscriber::EnvFilter;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_target(false)
        .init();
}

/// Tracing for `tokenscale mcp`: stderr only, and `warn` unless
/// `RUST_LOG` says otherwise, since Claude Code keeps a server's stderr
/// in its logs and every tool call runs a scan that logs at `info`.
fn initialize_tracing_to_stderr() {
    use tracing_subscriber::EnvFilter;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
}

/// Exit code when the database schema is newer than this binary. Distinct
/// from a generic failure (1) so service managers configured to restart
/// only on crashes leave a deliberate refusal alone, and so operators can
/// recognise the condition from the code alone.
pub const EXIT_CODE_SCHEMA_NEWER_THAN_BINARY: i32 = 3;

/// The policy for the commands that may change the schema (D35):
/// `serve`, `scan`, `init` and `migrate`.
fn migrating(config: &Config) -> MigrationPolicy {
    MigrationPolicy::Apply {
        backup: config.storage.backup_before_migrate,
    }
}

/// Open the database, or refuse clearly when a newer tokenscale migrated
/// it. Every command that touches the database goes through here so the
/// refusal message and exit code are uniform. `policy` says whether this
/// command may apply a pending migration.
async fn open_database_or_refuse(
    database_path: &std::path::Path,
    policy: MigrationPolicy,
) -> Result<Database> {
    match Database::open(database_path, policy).await {
        Ok(database) => Ok(database),
        Err(StoreError::SchemaNewerThanBinary {
            migration,
            migrated_by,
            binary_version,
        }) => {
            let migrated_by =
                migrated_by.unwrap_or_else(|| "a newer version (not recorded)".to_owned());
            eprintln!(
                "tokenscale {binary_version}: refusing to open {}\n\
                 \n\
                 This database was migrated by tokenscale {migrated_by} and contains migration \
                 {migration}, which this build does not know. Opening it could corrupt data, so \
                 nothing was changed.\n\
                 \n\
                 Fix: upgrade tokenscale to {migrated_by} or later (for Homebrew: brew upgrade \
                 tokenscale-cli), then run this command again. To keep using this build instead, \
                 point [storage].database_path in the config at a different file.\n\
                 \n\
                 Exit code {EXIT_CODE_SCHEMA_NEWER_THAN_BINARY} is reserved for this condition.",
                database_path.display()
            );
            std::process::exit(EXIT_CODE_SCHEMA_NEWER_THAN_BINARY);
        }
        Err(other) => {
            Err(other).with_context(|| format!("opening database at {}", database_path.display()))
        }
    }
}

/// Implementation of `tokenscale init`.
///
/// Idempotent: re-running on a configured machine will (a) write a default
/// config only if no file exists, and (b) open the database, which applies
/// any new migrations and is a no-op when the schema is already current.
async fn command_init(config_path: &std::path::Path) -> Result<()> {
    if config_path.exists() {
        info!(path = %config_path.display(), "configuration already present, leaving as-is");
        println!("Config already exists at {}", config_path.display());
    } else {
        if let Some(parent_directory) = config_path.parent() {
            tokio::fs::create_dir_all(parent_directory)
                .await
                .with_context(|| format!("creating {}", parent_directory.display()))?;
        }
        let serialized = render_starter_config();
        tokio::fs::write(config_path, serialized)
            .await
            .with_context(|| format!("writing {}", config_path.display()))?;
        info!(path = %config_path.display(), "wrote default configuration");
        println!("Wrote default config to {}", config_path.display());
    }

    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, migrating(&config)).await?;
    drop(database);
    info!(path = %database_path.display(), "database initialized");
    println!("Database initialized at {}", database_path.display());
    Ok(())
}

/// Implementation of `tokenscale migrate`: bring the schema current,
/// with a backup first, and say what was done.
async fn command_migrate(config_path: &std::path::Path) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, migrating(&config)).await?;
    let report = database.open_report();
    if report.migrations_applied == 0 {
        println!(
            "Schema is current for tokenscale {}; nothing to migrate.",
            env!("CARGO_PKG_VERSION")
        );
    } else {
        if let Some(backup) = &report.backup {
            println!("Backup written to {}", backup.display());
        }
        println!(
            "Applied {} migration(s); schema is current for tokenscale {}.",
            report.migrations_applied,
            env!("CARGO_PKG_VERSION")
        );
    }
    Ok(())
}

/// A newer tokenscale has migrated the database under this running
/// `serve` (D34). Stop writing and get out of the way, in a manner that
/// leaves the new version running where that is possible.
///
/// The process replaces itself with the program it was started as
/// (`argv[0]`, which under the Homebrew service is the `opt` link and so
/// now names the upgraded binary). That restarts the server on the new
/// version under launchd, under systemd and in a terminal alike, with no
/// dependence on a service manager's restart rules: the Homebrew plist
/// restarts only on a crash signal, never on an exit code. It cannot
/// loop: if the program found there is no newer, it refuses the database
/// at startup with exit code 3, and that refusal does not come back
/// here. Where the replacement cannot be started, exit with code 3.
fn restart_for_newer_schema(migration: i64) -> ! {
    warn!(
        migration,
        running = env!("CARGO_PKG_VERSION"),
        "a newer tokenscale has migrated the database; this process stops writing and restarts"
    );
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut arguments = std::env::args_os();
        if let Some(program) = arguments.next() {
            // `exec` returns only when it failed.
            let error = std::process::Command::new(&program).args(arguments).exec();
            warn!(program = %program.to_string_lossy(), %error, "could not restart; exiting");
        }
    }
    eprintln!(
        "tokenscale {}: the database now contains migration {migration}, applied by a newer \
         tokenscale. This server has stopped; start it again with the upgraded version (for \
         Homebrew: brew services restart tokenscale-cli).",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(EXIT_CODE_SCHEMA_NEWER_THAN_BINARY);
}

/// Implementation of `tokenscale serve`.
///
/// Bind precedence: `--bind` flag > config `[server].bind` > built-in default
/// `127.0.0.1:8787`. The default is loopback-only because the Phase 1 build
/// has no auth.
async fn command_serve(config_path: &std::path::Path, bind_override: Option<String>) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, migrating(&config)).await?;

    let pricing = load_pricing(&config)?;
    // Hard gate: pricing must be production-verified and no row may
    // still carry a seed / assumption marker. v0.1.0–v0.1.10 shipped
    // wrong Opus + Haiku rates because `file_status = "needs_review"`
    // only emitted a warning and could be ignored. v0.1.11 makes the
    // gate refuse to start. See docs/cost-methodology.md and the
    // `has_seed_markers` doc comment for the marker list.
    if pricing.is_review_pending() {
        anyhow::bail!(
            "pricing.toml file_status = {:?} (not \"production\"). Refusing to start with \
             unverified pricing — the dashboard's billable / Cost (USD) / counterfactual / \
             net-value views would be wrong. After verifying every model row against \
             https://platform.claude.com/docs/en/about-claude/pricing, set \
             file_status = \"production\" in pricing.toml.",
            pricing.file_status,
        );
    }
    if pricing.has_seed_markers() {
        anyhow::bail!(
            "pricing.toml contains a row whose `notes` field still has a seed / assumption \
             marker (one of the exact phrases: \"seed value\", \"assumed unchanged\", \
             \"needs_review\", \"unverified\"). This is the v0.1.0–v0.1.10 failure mode — \
             the file shipped with verified-looking file_status but unverified per-row \
             data. Verify each flagged row against Anthropic's pricing page, then rewrite \
             or remove the notes field before starting. (Bare \"assumed\", \"verify\", or \
             \"seed\" do NOT trip the gate; legitimate methodology prose may use them.)"
        );
    }
    // D1 (v0.1.20): an alias whose raw key is also a model row key would
    // make model-ID resolution self-referential. Refuse to serve rather
    // than let the alias table silently shadow (or be shadowed by) a row.
    let alias_conflicts = pricing.alias_conflicts();
    if !alias_conflicts.is_empty() {
        anyhow::bail!(
            "pricing.toml [providers.<provider>.aliases] maps a raw ID that is ALSO a model \
             row key ({}). An alias key must not be a canonical row; remove either the alias \
             or the row before starting.",
            alias_conflicts.join(", ")
        );
    }
    // v0.1.13: pricing also lives in a DB table now (the table was
    // provisioned in v0.1.0's initial migration but never populated).
    // pricing_sync rewrites the table from pricing.toml on every start,
    // same idempotent replace-on-startup pattern as the env side. This
    // is also the v0.1.13 recovery path for any wrong launch date —
    // edit pricing.toml, restart, sync rewrites the table. Done BEFORE
    // wrapping in Arc so we can pass &PricingFile directly.
    let pricing_sync_summary = sync_pricing(&database, &pricing)
        .await
        .context("syncing pricing into the database")?;
    info!(?pricing_sync_summary, "synced pricing into the database");
    let pricing = Arc::new(pricing);

    let factors = load_factors(&config)?;
    info!(
        schema_version = factors.schema_version,
        file_status = %factors.file_status,
        models = factors.model_count(),
        regions = factors.region_count(),
        "loaded environmental-factors.toml"
    );
    if factors.is_placeholder() {
        anyhow::bail!(
            "environmental-factors.toml is a placeholder — every numeric value is null. \
             The environmental-impact view requires real factor data. Run the factor sweep \
             (see docs/research-cadence.md) and ship a production factor file before \
             starting the server."
        );
    }
    if factors.has_seed_markers() {
        anyhow::bail!(
            "environmental-factors.toml contains a row whose `notes` field still has a seed \
             / assumption marker. Same gate as pricing.toml — verify each flagged row \
             against its cited source, then rewrite or remove the notes field before starting."
        );
    }
    let sync_summary = sync_environmental_factors(&database, &factors)
        .await
        .context("syncing environmental factors into the database")?;
    info!(
        ?sync_summary,
        "synced environmental factors into the database"
    );
    let factors = Arc::new(factors);

    let bind_string = bind_override.unwrap_or_else(|| config.server.bind.clone());
    let bind_address: SocketAddr = bind_string
        .parse()
        .with_context(|| format!("parsing bind address {bind_string:?}"))?;

    let inference_region = config.effective_inference_region().to_owned();

    // Spawn the background scan loop before starting the HTTP server so
    // (a) the server can bind and accept requests immediately even if
    // the first scan is slow, and (b) the loop is a tokio task that
    // outlives any single request.
    let scan_handle = spawn_auto_scan_loop(
        database.clone(),
        config.effective_claude_code_roots()?,
        config.effective_codex_roots()?,
        config.effective_statusline_spool_dirs()?,
        config.ingest.store_raw,
        config.ingest.scan_interval_seconds,
    );

    // The usage report collector's timer lives here: `serve` is the
    // process a service manager (launchd, systemd) already keeps
    // running, so the timer needs no second job.
    let collector_handle = if config.collector.enabled {
        Some(spawn_collector_loop(
            database.clone(),
            collector_settings(&config)?,
            config.collector.interval_seconds,
            config.collector.active_within_minutes,
        ))
    } else {
        None
    };

    info!(
        region = %inference_region,
        address = %bind_address,
        scan_interval_seconds = config.ingest.scan_interval_seconds,
        usage_report_collector = config.collector.enabled,
        "starting tokenscale server"
    );
    // Dismissal state for in-app release notices lives alongside config.toml.
    let dismissed_notices_path = config_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("dismissed-notices.toml");
    let dismissal_store = Arc::new(tokenscale_server::notices::DismissalStore::new(
        dismissed_notices_path,
    ));

    // cwd → git toplevel resolver (granular-attribution Phase 1B-i,
    // v0.1.15). The server starts with an empty resolver and the real
    // one is built in the background, so the listener binds at once
    // (v0.1.29, Issue #16: a git probe waiting on a macOS privacy prompt
    // used to keep the port closed). Until the build lands, project
    // names show as raw paths, the pre-v0.1.15 behavior. Resolution
    // failures fall back to raw cwd the same way. See
    // docs/roadmap-1b-cwd-resolution.md § D1.
    let app_state = AppState::new(
        database.clone(),
        pricing,
        factors,
        inference_region,
        dismissal_store,
        Arc::new(tokenscale_server::cwd_resolver::CwdResolver::empty()),
    );
    let resolver_handle = spawn_cwd_resolver_build(database, app_state.cwd_resolver.clone());

    let serve_result = serve(app_state, bind_address).await;

    resolver_handle.abort();
    // Best-effort task teardown — abort then ignore. The OS would clean
    // up regardless when the process exits, but explicit abort means
    // tests and graceful-shutdown flows don't leak the task.
    if let Some(handle) = scan_handle {
        handle.abort();
    }
    if let Some(handle) = collector_handle {
        handle.abort();
    }
    serve_result
}

/// First DNS label of this machine's name. macOS reports `name.local`
/// on one network and a fully qualified name on another; the first
/// label is the part that stays put, and it is what names the spool
/// file.
fn local_host_label() -> String {
    whoami::fallible::hostname()
        .ok()
        .and_then(|name| name.split('.').next().map(str::to_lowercase))
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| "unknown-host".to_owned())
}

/// What the usage report collector needs, from the config.
fn collector_settings(config: &Config) -> Result<CollectorSettings> {
    Ok(CollectorSettings {
        spool_dir: config::default_statusline_spool_dir()?,
        claude_path: config
            .collector
            .claude_path
            .clone()
            .map(config::expand_tilde)
            .transpose()?,
        timeout: std::time::Duration::from_secs(config.collector.timeout_seconds.max(5)),
        host: local_host_label(),
    })
}

/// Read the usage report on a timer, but only while Claude Code is in
/// use on this machine: when the newest transcript change the scanner
/// has seen is older than `active_within_minutes`, the tick does
/// nothing. A session that starts later is covered at once by the hook,
/// which starts a read of its own.
///
/// A failed read is logged and recorded in the collector's status; the
/// loop goes on.
fn spawn_collector_loop(
    database: Database,
    settings: CollectorSettings,
    interval_seconds: u64,
    active_within_minutes: u64,
) -> tokio::task::JoinHandle<()> {
    let interval = std::time::Duration::from_secs(interval_seconds.max(60));
    let active_within =
        chrono::Duration::minutes(i64::try_from(active_within_minutes).unwrap_or(i64::MAX));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let last_activity = tokenscale_store::most_recent_scan_at(&database, "claude_code")
                .await
                .ok()
                .flatten();
            let active = last_activity
                .is_some_and(|last| chrono::Utc::now() - last <= active_within);
            if !active {
                tracing::debug!("usage report collector: no recent Claude Code activity, skipping");
                continue;
            }
            let settings = settings.clone();
            // Half the interval: a read the hook started a moment ago
            // is recent enough.
            let mode = CollectorMode::Throttled {
                min_interval: interval / 2,
            };
            match tokio::task::spawn_blocking(move || run_collector(&settings, mode)).await {
                Ok(CollectorRun::Ran(status)) if status.outcome == CollectorOutcome::Ok => {
                    tracing::debug!(duration_ms = ?status.duration_ms, "usage report collector: read");
                }
                Ok(CollectorRun::Ran(status)) => {
                    warn!(
                        outcome = ?status.outcome,
                        reason = status.reason.as_deref().unwrap_or(""),
                        "usage report collector: read did not succeed"
                    );
                }
                Ok(CollectorRun::Skipped(why)) => {
                    tracing::debug!(why, "usage report collector: skipped");
                }
                Err(error) => warn!(%error, "usage report collector: task failed"),
            }
        }
    })
}

/// Build the cwd resolver in the background and put it in force when it
/// is ready. Never fails the server: on error the empty resolver stays
/// and project names show as raw paths.
fn spawn_cwd_resolver_build(
    database: Database,
    shared_resolver: tokenscale_server::cwd_resolver::SharedCwdResolver,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        match tokenscale_server::cwd_resolver::build_resolver_from_db(&database).await {
            Ok(resolver) => {
                info!(
                    raw_cwd_count = resolver.raw_cwd_count(),
                    resolved_project_count = resolver.resolved_project_count(),
                    elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    "built cwd resolver",
                );
                shared_resolver.replace(resolver);
            }
            Err(error) => {
                warn!(?error, "could not build the cwd resolver; project names stay unresolved");
            }
        }
    })
}

/// Spawn the auto-scan loop. Returns `None` (no task) when
/// `scan_interval_seconds == 0` — the user-opt-out, equivalent to
/// running `tokenscale scan` manually whenever they want fresh data.
///
/// The loop logs scan failures but never propagates them — a transient
/// IO error shouldn't take the dashboard offline. The first scan runs
/// immediately at startup (catching the user up since their last
/// interactive session); subsequent scans run on the configured
/// interval with `MissedTickBehavior::Delay` so back-to-back ticks
/// don't pile up if a scan ever takes longer than the interval.
fn spawn_auto_scan_loop(
    database: Database,
    claude_code_roots: Vec<std::path::PathBuf>,
    codex_roots: Vec<std::path::PathBuf>,
    statusline_spool_dirs: Vec<std::path::PathBuf>,
    capture_raw_payloads: bool,
    interval_seconds: u64,
) -> Option<tokio::task::JoinHandle<()>> {
    if interval_seconds == 0 {
        info!("auto-scan disabled (scan_interval_seconds = 0)");
        return None;
    }

    let host = local_host_label();
    let handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(interval_seconds));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            // D34: checked before every batch of writes, not only when
            // the process opened the file. The scans check again
            // themselves, for the callers that are not this loop.
            if let Ok(Some(migration)) = database.newer_schema().await {
                restart_for_newer_schema(migration);
            }
            match run_scan_multi(&database, &claude_code_roots, capture_raw_payloads).await {
                Ok(summary) if summary.events_inserted > 0 || summary.files_parsed > 0 => {
                    info!(?summary, "auto-scan ingested fresh data");
                }
                Ok(_) => {
                    // Steady state — every file unchanged. Drop to
                    // debug so the per-minute tick doesn't spam logs.
                    tracing::debug!("auto-scan: no new data");
                }
                Err(error) => {
                    warn!(?error, "auto-scan failed; will retry on next interval");
                }
            }
            // Codex session files (v0.1.33): independent of the Claude
            // Code scan, so a failure in either does not starve the other.
            if let Err(error) = run_codex_scan(&database, &codex_roots, &host).await {
                warn!(?error, "codex scan failed; will retry on next interval");
            }
            // Status line spool: independent of the transcript scan, so a
            // failure in either does not starve the other.
            match ingest_statusline_spool(&database, &statusline_spool_dirs).await {
                Ok(spool) if spool.readings_inserted > 0 => {
                    info!(?spool, "auto-scan ingested status line snapshots");
                }
                Ok(_) => {}
                Err(error) => {
                    warn!(?error, "status line spool ingest failed; will retry on next interval");
                }
            }
        }
    });
    Some(handle)
}

/// Render the starter config that `tokenscale init` writes to disk.
/// We hand-author this rather than serializing `Config::default()` so the
/// file leads with a commented field reference — the user can read it
/// without cross-referencing the README to find every override.
#[allow(clippy::too_many_lines)]
fn render_starter_config() -> String {
    "# tokenscale configuration file.
# Generated by `tokenscale init`. Override any value below — anything left
# commented out resolves to its built-in default. The README and
# docs/architecture.md carry the full reference.

[inference]
# Region whose grid factors apply to your usage. Anthropic does not disclose
# which region served any given request — this is your declared assumption,
# surfaced prominently in the dashboard's environmental view. Common values:
# \"us-east-1\" (default — eGRID SRVC), \"us-east-2\" (RFCW), \"us-west-2\" (NWPP).
# default_inference_region = \"us-east-1\"

[ingest]
# Persist the full JSONL payload in events.raw. Disable to keep token counts
# and metadata only — see Privacy in the README.
store_raw = true
# One or more directories to scan for Claude Code JSONL session logs.
# Defaults to the platform-standard ~/.claude/projects when unset. List
# multiple paths when you sync sessions from other machines (Syncthing,
# Dropbox, etc.) — the scan walks each in turn and de-dupes by content.
# claude_code_roots = [
#   \"~/.claude/projects\",
#   \"~/SyncedCode/laptop/.claude/projects\",
# ]
# Extra status line spool directories to read, beyond this machine's own.
# Use when another machine runs `tokenscale statusline --spool-dir <synced
# path>` and that path syncs here.
# statusline_spool_dirs = [\"~/SyncedCode/laptop/tokenscale-statusline\"]
# Codex session folders to scan (usage numbers only; prompts and code are
# never stored). Defaults to ~/.codex/sessions and ~/.codex/archived_sessions.
# Set to [] to switch Codex ingest off.
# codex_roots = [\"~/.codex/sessions\", \"~/.codex-synced/laptop/sessions\"]
# How often `tokenscale serve` re-runs an incremental scan in the background,
# in seconds. The first scan runs at startup; the interval governs subsequent
# runs. Set to 0 to disable auto-scan and run `tokenscale scan` manually.
scan_interval_seconds = 60

[storage]
# Override for the SQLite database path. Default: platform-specific —
# ~/.local/share/tokenscale/tokenscale.db on Linux,
# ~/Library/Application Support/tokenscale/tokenscale.db on macOS.
# database_path = \"/path/to/tokenscale.db\"
# Before a schema migration, `serve`, `scan`, `init` and `migrate` copy the
# database to backups/auto-pre-<version>-<time>.db beside it and keep the two
# newest copies. Needs free disk the size of the database. Set to false to
# migrate without a copy.
# backup_before_migrate = true

[server]
bind = \"127.0.0.1:8787\"

[auth]
# `localhost` (no auth, loopback bind) or `network` (passkey required).
# `network` is Phase 3.
mode = \"localhost\"

[pricing]
# Override path to pricing.toml. Unset = use the copy embedded in the
# binary at compile time. Set this to a local file to ship custom or
# freshly-verified prices without rebuilding.
# file = \"/path/to/pricing.toml\"

[factors]
# Override path to environmental-factors.toml. Same pattern as pricing —
# unset = embedded copy. The CHARTER's \"local research mode\" power-user
# workflow points this at a working copy.
# file = \"/path/to/environmental-factors.toml\"

[openai_api]
# OpenAI API usage is read by `tokenscale collect openai-api`, which takes
# an admin key from the environment variable OPENAI_ADMIN_KEY and from
# nowhere else. There is no key setting here on purpose. Your own names for
# projects, shown in `tokenscale budget usage-summary --source openai_api`:
# project_labels = { \"proj_abc123\" = \"Batch jobs\" }

[budget]
# Thresholds for the budget connector (`tokenscale mcp`, `tokenscale hook`).
# A subscription window at or above window_warn_pct is under pressure; at or
# above window_critical_pct it is nearly gone.
# window_warn_pct = 70
# window_critical_pct = 90
# Session cost (Claude Code's list-price estimate, USD) at which the hook
# speaks, and again at each doubling. 0 turns it off.
# session_cost_warn_usd = 25
# One sentence of your operating policy, repeated in budget advice.
# policy_note = \"Stay inside the subscription; metered API spend needs sign-off.\"
# How old the last scan may be, in seconds, before `tokenscale mcp` scans
# itself. Keep above [ingest].scan_interval_seconds so a running
# `tokenscale serve` always satisfies it.
# scan_floor_seconds = 120

[collector]
# Read Claude Code's own usage report in the background, so the budget
# connector has current figures whichever app the work happens in (the
# status line does not run in the VS Code extension), including per-model
# weekly limits the status line never shows. It runs `claude -p \"/usage\"`
# with hooks and session persistence off; that call makes no model request.
# Off unless you switch it on. `tokenscale collect` reads once by hand.
# enabled = false
# Path to the claude executable. Unset searches PATH and the usual places.
# claude_path = \"~/.local/bin/claude\"
# Seconds between timer reads inside `tokenscale serve`, and how recently a
# transcript must have changed for the timer to read at all.
# interval_seconds = 600
# active_within_minutes = 30
# A hook starts a background read when the last one is this old (seconds).
# hook_min_interval_seconds = 300
# A budget tool reads first when the last read is this old (seconds).
# refresh_floor_seconds = 120
# timeout_seconds = 60
"
    .to_owned()
}

/// Resolve and load the pricing file. Precedence: `[pricing].file` in the
/// config wins; otherwise the embedded copy ships with the binary.
fn load_pricing(config: &Config) -> Result<PricingFile> {
    if let Some(override_path) = config.pricing.file.as_ref() {
        info!(path = %override_path.display(), "loading pricing from configured override");
        return PricingFile::load_from_path(override_path)
            .with_context(|| format!("loading pricing from {}", override_path.display()));
    }
    info!("loading embedded pricing.toml shipped with this build");
    PricingFile::embedded_default().context("parsing embedded pricing.toml")
}

/// Resolve and load the environmental factor file. Same precedence rules
/// as `load_pricing`. The "local research mode" power-user workflow from
/// the CHARTER points `[factors].file` at a working copy.
fn load_factors(config: &Config) -> Result<EnvironmentalFactorsFile> {
    if let Some(override_path) = config.factors.file.as_ref() {
        info!(path = %override_path.display(), "loading environmental factors from configured override");
        return EnvironmentalFactorsFile::load_from_path(override_path).with_context(|| {
            format!(
                "loading environmental factors from {}",
                override_path.display()
            )
        });
    }
    info!("loading embedded environmental-factors.toml shipped with this build");
    EnvironmentalFactorsFile::embedded_default()
        .context("parsing embedded environmental-factors.toml")
}

/// Implementation of `tokenscale scan` — incremental by default, with
/// `--rescan` (forget file_state) and `--rebuild` (forget file_state +
/// drop events) escape hatches.
async fn command_scan(config_path: &std::path::Path, mode: ScanMode) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, migrating(&config)).await?;

    if matches!(mode, ScanMode::Rebuild) {
        // v0.1.18 / Issue #6 fix: the wipe set now covers all five
        // CC-source tables. v0.1.17 only wiped events + file_state,
        // which left stale rows in tool_uses / tool_results /
        // file_snapshots after rebuild (UNIQUE-keyed; INSERT OR
        // IGNORE silently kept the doubled-up state). Extending the
        // wipe set is the cleanup path; the v0.1.17 CHANGELOG points
        // users at re-running --rebuild after upgrading to recover.
        let deleted_events = delete_events_for_source(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("deleting events for rebuild")?;
        let deleted_tool_uses = delete_tool_uses_for_source(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("deleting tool_uses for rebuild")?;
        let deleted_tool_results = delete_tool_results_for_source(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("deleting tool_results for rebuild")?;
        let deleted_file_snapshots =
            delete_file_snapshots_for_source(&database, CLAUDE_CODE_SOURCE)
                .await
                .context("deleting file_snapshots for rebuild")?;
        let deleted_session_commits =
            delete_session_commits_for_source(&database, CLAUDE_CODE_SOURCE)
                .await
                .context("deleting session_commits for rebuild")?;
        let cleared = clear_file_state_for_source(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("clearing file_state for rebuild")?;
        let deleted_codex_events = reset_codex_source(&database, true).await?;
        warn!(
            deleted_events,
            deleted_tool_uses,
            deleted_tool_results,
            deleted_file_snapshots,
            deleted_session_commits,
            deleted_codex_events,
            cleared_file_state_rows = cleared,
            "--rebuild: all CC-source tables wiped; re-parsing from scratch"
        );
    } else if matches!(mode, ScanMode::Rescan) {
        let cleared = clear_file_state_for_source(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("clearing file_state for rescan")?;
        reset_codex_source(&database, false).await?;
        // Re-parsing every file is also the moment to re-read every
        // Bash tool_use for commits (the pre-v0.1.29 behavior on each
        // scan), so a rescan repairs anything an incremental pass missed.
        reset_commit_extraction_progress(&database, CLAUDE_CODE_SOURCE)
            .await
            .context("resetting commit extraction progress for rescan")?;
        info!(
            cleared_file_state_rows = cleared,
            "--rescan: file_state for source={CLAUDE_CODE_SOURCE} cleared; every file will be re-parsed"
        );
    }

    let claude_code_roots = config.effective_claude_code_roots()?;
    let summary: ScanSummary =
        run_scan_multi(&database, &claude_code_roots, config.ingest.store_raw)
            .await
            .context("running Claude Code scan")?;

    // v0.1.16: conditional "(including N uuid duplicates — see logs)"
    // clause appears only when the count is non-zero. Steady-state
    // value is zero per Phase 0; a non-zero number is the loud signal
    // that Claude Code's behavior may have changed.
    let uuid_dup_clause = if summary.uuid_duplicates_skipped > 0 {
        format!(
            " (including {} uuid duplicates — see logs)",
            summary.uuid_duplicates_skipped
        )
    } else {
        String::new()
    };
    println!(
        "Scan complete: {} files seen, {} parsed, {} unchanged. {} new events, {} duplicates skipped{}. {} non-assistant lines, {} malformed.",
        summary.files_seen,
        summary.files_parsed,
        summary.files_unchanged,
        summary.events_inserted,
        summary.events_duplicates,
        uuid_dup_clause,
        summary.lines_skipped,
        summary.lines_malformed
    );
    // v0.1.31: corrections and links happen on a rescan of transcripts
    // ingested by an older binary; silent when there were none.
    if summary.events_corrected > 0 || summary.tool_uses_linked > 0 {
        println!(
            "Corrected {} event(s) whose stored output count was a partial, mid-stream value; linked {} tool call(s) to their request.",
            summary.events_corrected, summary.tool_uses_linked
        );
    }

    let codex: CodexScanSummary = run_codex_scan(&database, &config.effective_codex_roots()?, &local_host_label())
        .await
        .context("running Codex scan")?;
    print_codex_summary(&codex);

    let spool_dirs = config.effective_statusline_spool_dirs()?;
    let spool = ingest_statusline_spool(&database, &spool_dirs)
        .await
        .context("ingesting status line spool")?;
    if spool.files_seen > 0 {
        println!(
            "Status line spool: {} file(s) seen, {} parsed. {} new utilization reading(s), {} unreadable line(s).",
            spool.files_seen, spool.files_parsed, spool.readings_inserted, spool.lines_malformed
        );
    }
    Ok(())
}

/// `--rescan` and `--rebuild` for the Codex source: forget which files
/// were read, and on a rebuild also delete its events. Codex events
/// carry no raw line, so a rebuild restores only the responses whose
/// session files are still on disk. Returns the events deleted.
async fn reset_codex_source(database: &Database, delete_events: bool) -> Result<u64> {
    let deleted = if delete_events {
        delete_events_for_source(database, CODEX_SOURCE)
            .await
            .context("deleting codex events")?
    } else {
        0
    };
    clear_file_state_for_source(database, CODEX_SOURCE)
        .await
        .context("clearing codex file_state")?;
    Ok(deleted)
}

/// One line for `tokenscale scan` about Codex; silent on a machine
/// with no Codex session files.
fn print_codex_summary(codex: &CodexScanSummary) {
    if codex.files_seen == 0 {
        return;
    }
    let problems = if codex.records_rejected > 0
        || codex.lines_malformed > 0
        || codex.limit_readings_rejected > 0
    {
        format!(
            "; {} usage record(s) refused, {} limit reading(s) refused, {} unreadable line(s)",
            codex.records_rejected, codex.limit_readings_rejected, codex.lines_malformed
        )
    } else {
        String::new()
    };
    println!(
        "Codex: {} session file(s) seen, {} parsed. {} new response(s), {} duplicates skipped, {} fork(s) linked, {} new limit reading(s){problems}.",
        codex.files_seen,
        codex.files_parsed,
        codex.events_inserted,
        codex.events_duplicates,
        codex.forks_linked,
        codex.limit_readings_inserted,
    );
}

/// Implementation of `tokenscale statusline`.
///
/// Contract with Claude Code: print the line, exit 0, be quick. Any
/// failure to record degrades to still printing a line; nothing here
/// returns an error or writes to stdout other than the line itself.
fn command_statusline(spool_dir_override: Option<&std::path::Path>) {
    use std::io::Read;

    // Inside the collector's own probe: record nothing. The probe is
    // not a session.
    if std::env::var_os(PROBE_ENV).is_some() {
        println!("tokenscale");
        return;
    }

    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        println!("tokenscale");
        return;
    }

    let host = local_host_label();

    let Some(snapshot) =
        StatuslineSnapshot::from_claude_code_json(&input, &host, chrono::Utc::now())
    else {
        println!("tokenscale");
        return;
    };

    let spool_dir = spool_dir_override
        .map(std::path::Path::to_path_buf)
        .or_else(|| config::default_statusline_spool_dir().ok());
    if let Some(spool_dir) = spool_dir {
        if let Err(error) = record_snapshot(&spool_dir, &snapshot) {
            // stderr is not shown in the status line; it is there for
            // someone running the command by hand to see why nothing
            // is being recorded.
            eprintln!(
                "tokenscale statusline: could not record snapshot in {}: {error}",
                spool_dir.display()
            );
        }
    }

    println!("{}", render_status_line(&snapshot, &chrono::Local));
}

fn budget_thresholds(config: &Config) -> BudgetThresholds {
    BudgetThresholds {
        window_warn_pct: config.budget.window_warn_pct,
        window_critical_pct: config.budget.window_critical_pct,
        session_cost_warn_usd: (config.budget.session_cost_warn_usd > 0.0)
            .then_some(config.budget.session_cost_warn_usd),
        policy_note: config
            .budget
            .policy_note
            .clone()
            .filter(|note| !note.trim().is_empty()),
    }
}

/// Implementation of `tokenscale hook`.
///
/// Contract with Claude Code: exit 0 whatever happens (exit 2 would
/// block the user's prompt), and print either nothing or one JSON
/// object. A config file that fails to load degrades to defaults.
fn command_hook(config_override: Option<&std::path::Path>, spool_dir_override: Option<&std::path::Path>) {
    use std::io::Read;

    // Inside the collector's own probe: say nothing and start nothing.
    // The probe runs with hooks disabled; this is the second guard, so
    // that a Claude Code which ignored that could still not make the
    // collector start itself.
    if std::env::var_os(PROBE_ENV).is_some() {
        return;
    }

    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let config = resolve_config_path(config_override)
        .and_then(|path| Config::load_or_default(&path))
        .unwrap_or_default();
    let statusline_spool_dirs = match spool_dir_override {
        Some(spool_dir) => vec![spool_dir.to_path_buf()],
        None => config.effective_statusline_spool_dirs().unwrap_or_default(),
    };
    let settings = HookSettings {
        statusline_spool_dirs,
        thresholds: budget_thresholds(&config),
    };
    if let Some(output) = run_hook(&input, &settings, chrono::Utc::now()) {
        println!("{output}");
    }
    kick_collector(&config, config_override);
}

/// Start a usage report read in the background when one is due, and
/// return at once. The hook never waits for it: the child is detached,
/// holds none of the hook's pipes, and writes only spool files, so the
/// rule that a hook does not open the database holds at one remove
/// too. Whatever the read finds is there for the next prompt.
fn kick_collector(config: &Config, config_override: Option<&std::path::Path>) {
    if !config.collector.enabled {
        return;
    }
    let Ok(spool_dir) = config::default_statusline_spool_dir() else {
        return;
    };
    let min_interval = std::time::Duration::from_secs(config.collector.hook_min_interval_seconds);
    if !is_collection_due(&spool_dir, min_interval, chrono::Utc::now()) {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let seconds = config.collector.hook_min_interval_seconds.to_string();
    let mut arguments: Vec<&str> = Vec::new();
    let config_path = config_override.and_then(std::path::Path::to_str);
    if let Some(path) = config_path {
        arguments.extend(["--config", path]);
    }
    arguments.extend(["collect", "--quiet", "--min-interval", seconds.as_str()]);
    let _ = spawn_detached(&program, &arguments);
}

/// Implementation of `tokenscale collect`. Returns whether the read
/// succeeded (or was skipped as not due).
fn command_collect(
    config_override: Option<&std::path::Path>,
    force: bool,
    min_interval: Option<u64>,
    quiet: bool,
) -> bool {
    let config = match resolve_config_path(config_override).and_then(|path| Config::load_or_default(&path)) {
        Ok(config) => config,
        Err(error) => {
            if !quiet {
                eprintln!("tokenscale collect: {error:#}");
            }
            return false;
        }
    };
    let settings = match collector_settings(&config) {
        Ok(settings) => settings,
        Err(error) => {
            if !quiet {
                eprintln!("tokenscale collect: {error:#}");
            }
            return false;
        }
    };
    let mode = if force {
        CollectorMode::Forced
    } else {
        CollectorMode::Throttled {
            min_interval: std::time::Duration::from_secs(min_interval.unwrap_or(0)),
        }
    };
    match run_collector(&settings, mode) {
        CollectorRun::Ran(status) => {
            if !quiet {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).unwrap_or_else(|_| "{}".to_owned())
                );
            }
            status.outcome == CollectorOutcome::Ok
        }
        CollectorRun::Skipped(why) => {
            if !quiet {
                println!("{}", serde_json::json!({ "skipped": why }));
            }
            // "Read recently" and "another read is in progress" are not
            // failures. A suspension is.
            !why.starts_with("suspended")
        }
    }
}

/// Implementation of `tokenscale collect openai-api` (D39). Returns the
/// exit code: 0 read and stored, 2 no key in the environment, 1 anything
/// else. The key is read here, from the environment, and goes no
/// further than the HTTPS requests; nothing printed or logged holds it.
async fn command_collect_openai_api(config_path: &std::path::Path, days: Option<i64>) -> i32 {
    use tokenscale_ingest_openai_api::{collect_openai_api, CollectError, CollectWindow, HttpFetch};

    // The key first: with none set, nothing else is opened or changed.
    let fetch = match HttpFetch::from_environment() {
        Ok(fetch) => fetch,
        Err(error) => {
            eprintln!("tokenscale collect openai-api: {error}");
            return if matches!(error, CollectError::NoKey) { 2 } else { 1 };
        }
    };
    let opened = async {
        let config = Config::load_or_default(config_path)?;
        let database_path = config.effective_database_path()?;
        // Not a migrating command (D35).
        open_database_or_refuse(&database_path, MigrationPolicy::RequireCurrent).await
    };
    let database = match opened.await {
        Ok(database) => database,
        Err(error) => {
            eprintln!("tokenscale collect openai-api: {error:#}");
            return 1;
        }
    };
    let window = days.map_or_else(CollectWindow::default, CollectWindow::days);
    match collect_openai_api(&database, &fetch, chrono::Utc::now(), window).await {
        Ok(summary) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&summary).unwrap_or_else(|_| "{}".to_owned())
            );
            0
        }
        Err(error) => {
            eprintln!("tokenscale collect openai-api: {error}");
            1
        }
    }
}

/// Open the database and build the local budget source, as both
/// `tokenscale mcp` and `tokenscale budget` need it.
async fn open_budget_source(config: &Config) -> Result<LocalSource> {
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, MigrationPolicy::RequireCurrent).await?;

    // Costs come from the `pricing` table, which `serve` fills at
    // startup. Someone who only scans never ran that, so the connector
    // syncs it too, under the same refusals `serve` applies.
    let pricing = load_pricing(config)?;
    if pricing.is_review_pending() || pricing.has_seed_markers() {
        anyhow::bail!(
            "pricing.toml is not production-verified (file_status = {:?}, or a row carries a \
             seed marker). Refusing to report costs from unverified prices; see `tokenscale \
             serve` for the full explanation.",
            pricing.file_status,
        );
    }
    let alias_conflicts = pricing.alias_conflicts();
    if !alias_conflicts.is_empty() {
        anyhow::bail!(
            "pricing.toml maps an alias that is also a model row key ({}).",
            alias_conflicts.join(", ")
        );
    }
    sync_pricing(&database, &pricing)
        .await
        .context("syncing pricing into the database")?;

    Ok(LocalSource::new(
        database,
        pricing,
        LocalSourceSettings {
            claude_code_roots: config.effective_claude_code_roots()?,
            capture_raw_payloads: config.ingest.store_raw,
            statusline_spool_dirs: config.effective_statusline_spool_dirs()?,
            scan_floor: std::time::Duration::from_secs(config.budget.scan_floor_seconds),
            collector: if config.collector.enabled {
                Some(collector_settings(config)?)
            } else {
                None
            },
            collector_floor: std::time::Duration::from_secs(config.collector.refresh_floor_seconds),
            codex_roots: config.effective_codex_roots()?,
            host: local_host_label(),
            api_project_labels: config.openai_api.project_labels.clone(),
        },
    ))
}

/// Implementation of `tokenscale mcp`.
async fn command_mcp(config_path: &std::path::Path) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let context = ToolContext {
        project_dir: std::env::var("CLAUDE_PROJECT_DIR")
            .ok()
            .filter(|dir| !dir.is_empty()),
        thresholds: budget_thresholds(&config),
        now: chrono::Utc::now(),
    };
    let server = match open_budget_source(&config).await {
        Ok(source) => McpServer::new(source, context),
        // D35: a session start never changes the schema. The server
        // still starts, each tool call says what to run, and the first
        // call after the migration opens the database without a restart.
        Err(error)
            if matches!(
                error.downcast_ref::<StoreError>(),
                Some(StoreError::MigrationPending { .. })
            ) =>
        {
            warn!(%error, "budget connector: the database needs a migration; tools will say so until it is applied");
            McpServer::deferred(
                move || {
                    let config = config.clone();
                    async move {
                        open_budget_source(&config)
                            .await
                            .map_err(|error| format!("{error:#}"))
                    }
                },
                context,
            )
        }
        Err(error) => return Err(error),
    };
    server
        .serve(
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
        )
        .await
        .context("serving MCP over stdio")
}

/// Implementation of `tokenscale budget`: one tool call from a shell.
/// Prints the tool's JSON on stdout. An argument the tool rejects is
/// printed on stderr with exit code 2.
async fn command_budget(config_path: &std::path::Path, action: &BudgetAction, compact: bool) -> Result<()> {
    use serde_json::{json, Map, Value};

    let config = Config::load_or_default(config_path)?;
    let source = open_budget_source(&config).await?;
    // Session inference needs the asking session's project directory:
    // Claude Code sets it for commands a session runs, and a person at
    // a prompt is usually standing in it.
    let project_dir = std::env::var("CLAUDE_PROJECT_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|dir| dir.display().to_string())
        });
    let context = ToolContext {
        project_dir,
        thresholds: budget_thresholds(&config),
        now: chrono::Utc::now(),
    };

    let mut arguments = Map::new();
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            arguments.insert(key.to_owned(), value);
        }
    };
    let tool = match action {
        BudgetAction::Status { session_id } => {
            set("session_id", session_id.clone().map(Value::from));
            TOOL_BUDGET_STATUS
        }
        BudgetAction::SessionCost {
            session_id,
            hours,
            since,
        } => {
            set("session_id", session_id.clone().map(Value::from));
            set("hours", hours.map(Value::from));
            set("since", since.clone().map(Value::from));
            TOOL_SESSION_COST
        }
        BudgetAction::UsageSummary {
            days,
            hours,
            since,
            group_by,
            provider,
            source,
            project,
            limit,
        } => {
            set("source", source.clone().map(Value::from));
            set("days", days.map(Value::from));
            set("hours", hours.map(Value::from));
            set("since", since.clone().map(Value::from));
            set("group_by", group_by.clone().map(Value::from));
            set("provider", provider.clone().map(Value::from));
            set("project", project.clone().map(Value::from));
            set("limit", limit.map(Value::from));
            TOOL_USAGE_SUMMARY
        }
        BudgetAction::ModelRates { models } => {
            set("models", (!models.is_empty()).then(|| json!(models)));
            TOOL_MODEL_RATES
        }
    };

    match call_tool(&source, &context, tool, &Value::Object(arguments)).await {
        Ok(result) => {
            let text = if compact {
                result.to_string()
            } else {
                serde_json::to_string_pretty(&result).unwrap_or_else(|_| result.to_string())
            };
            println!("{text}");
            Ok(())
        }
        Err(error @ ToolError::InvalidArgument(_)) => {
            eprintln!("tokenscale budget: {error}");
            std::process::exit(2);
        }
        Err(error) => Err(anyhow::anyhow!(error.to_string())),
    }
}

/// Implementation of `tokenscale backfill captures`.
async fn command_backfill_captures(config_path: &std::path::Path) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, MigrationPolicy::RequireCurrent).await?;

    println!(
        "Backfilling event captures from stored raw payloads in {} ...",
        database_path.display()
    );
    let started = std::time::Instant::now();
    let mut last_report = std::time::Instant::now();
    let summary = backfill_captures(&database, DEFAULT_BACKFILL_BATCH_SIZE, |progress| {
        if last_report.elapsed() >= std::time::Duration::from_secs(5) {
            println!(
                "  through event id {}: {} examined, {} updated",
                progress.through_id, progress.rows_examined, progress.rows_updated
            );
            last_report = std::time::Instant::now();
        }
    })
    .await
    .context("backfilling event captures")?;

    if summary.rows_examined == 0 {
        println!("Nothing to backfill: every event with a stored payload already has its captures.");
    } else {
        println!(
            "Backfill complete in {:.1}s: {} event(s) examined, {} updated, {} had no capture fields (older Claude Code versions). Through event id {}.",
            started.elapsed().as_secs_f64(),
            summary.rows_examined,
            summary.rows_updated,
            summary.rows_without_captures,
            summary.through_id
        );
    }

    println!("Backfilling usage fields (v0.1.31) from stored raw payloads ...");
    let started = std::time::Instant::now();
    let mut last_report = std::time::Instant::now();
    let usage = backfill_usage(&database, DEFAULT_BACKFILL_BATCH_SIZE, |progress| {
        if last_report.elapsed() >= std::time::Duration::from_secs(5) {
            println!(
                "  through event id {}: {} examined, {} captured",
                progress.through_id, progress.rows_examined, progress.rows_captured
            );
            last_report = std::time::Instant::now();
        }
    })
    .await
    .context("backfilling usage fields")?;
    if usage.rows_examined == 0 {
        println!("Nothing to backfill: the usage fields are already filled.");
    } else {
        println!(
            "Usage backfill complete in {:.1}s: {} event(s) examined, {} with usage fields, {} cache-write split(s) corrected. Through event id {}.",
            started.elapsed().as_secs_f64(),
            usage.rows_examined,
            usage.rows_captured,
            usage.rows_cache_writes_corrected,
            usage.through_id
        );
    }
    Ok(())
}

/// Implementation of `tokenscale audit pricing-launch-dates`.
///
/// Loads `pricing.toml` (same precedence as `serve` — config override or
/// embedded), syncs it into the DB so the audit query sees the rows the
/// next `serve` would see, then runs the audit and prints a table. Exit
/// status is non-zero when ANY pair has events_pre_launch > 0, so CI
/// scripts and release-checklist gates can use this as a hard fail.
async fn command_audit_pricing_launch_dates(config_path: &std::path::Path) -> Result<()> {
    let config = Config::load_or_default(config_path)?;
    let database_path = config.effective_database_path()?;
    let database = open_database_or_refuse(&database_path, MigrationPolicy::RequireCurrent).await?;

    // Sync pricing first so the audit reflects the on-disk pricing.toml,
    // not whatever the last `serve` happened to load.
    let pricing = load_pricing(&config)?;
    sync_pricing(&database, &pricing)
        .await
        .context("syncing pricing into the database")?;

    let rows = audit_pricing_launch_dates(&database)
        .await
        .context("running pricing-launch-dates audit")?;

    print_pricing_launch_audit(&rows);

    // Two distinct failure modes, two separate totals:
    //   (a) Priced models with events whose date predates `valid_from`.
    //       This is the wrong-launch-date regression we're gating on.
    //   (b) Models with NO pricing row at all (e.g. the `<synthetic>`
    //       admin-API aggregate, or a new model that hasn't been added
    //       to pricing.toml yet). The Cost (USD) view also shows "—"
    //       for these, but it's "unpriced model" rather than "wrong
    //       launch date" — a separate concern not gated here.
    let priced_pre_launch: i64 = rows
        .iter()
        .filter(|row| row.earliest_valid_from.is_some())
        .map(|row| row.events_pre_launch)
        .sum();
    let unpriced_events: i64 = rows
        .iter()
        .filter(|row| row.earliest_valid_from.is_none())
        .map(|row| row.events_pre_launch)
        .sum();
    let total_events: i64 = rows.iter().map(|row| row.events_total).sum();
    let priced_pair_count = rows
        .iter()
        .filter(|row| row.earliest_valid_from.is_some())
        .count();
    let unpriced_pair_count = rows.len() - priced_pair_count;

    println!();
    println!(
        "Total events: {total_events} across {} pair(s).",
        rows.len()
    );
    println!(
        "  Priced pairs ({priced_pair_count}): {priced_pre_launch} event(s) predate their pair's earliest valid_from."
    );
    if unpriced_pair_count > 0 {
        println!(
            "  Unpriced pairs ({unpriced_pair_count}): {unpriced_events} event(s) belong to models with no pricing row (e.g. `<synthetic>` admin-API aggregates)."
        );
    }

    if priced_pre_launch > 0 {
        anyhow::bail!(
            "audit failed: {priced_pre_launch} event(s) predate their pair's earliest \
             pricing.valid_from on a model that HAS a pricing row. The Cost (USD) \
             view would render \"—\" for these. Either correct the affected \
             pricing.toml `valid_from` dates (D3 rule: bias earlier than best guess \
             when uncertain, never later) or accept that those events will not be \
             priced."
        );
    }
    Ok(())
}

/// Render the audit as a fixed-width table.
fn print_pricing_launch_audit(rows: &[PricingLaunchDateAuditRow]) {
    if rows.is_empty() {
        println!("No events in the database. Run `tokenscale scan` first if this is unexpected.");
        return;
    }
    println!(
        "{:<10} {:<24} {:>10} {:>14} {:<12} {:<12}",
        "provider", "model", "events", "pre_launch", "earliest_ev", "valid_from"
    );
    for row in rows {
        let valid_from = row.earliest_valid_from.as_deref().unwrap_or("<none>");
        println!(
            "{:<10} {:<24} {:>10} {:>14} {:<12} {:<12}",
            row.provider,
            row.model,
            row.events_total,
            row.events_pre_launch,
            row.earliest_event_date,
            valid_from,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_config_parses_cleanly_back_to_a_config() {
        // The starter we write should always be a valid Config — otherwise
        // a fresh `tokenscale init` followed by any other command would
        // fail to load the file we just produced.
        let starter = render_starter_config();
        let parsed: Config =
            toml::from_str(&starter).expect("starter config must parse as a Config");
        assert!(parsed.ingest.store_raw);
        assert_eq!(parsed.server.bind, "127.0.0.1:8787");
        assert_eq!(parsed.auth.mode, "localhost");
        // Override paths are commented out by default.
        assert!(parsed.pricing.file.is_none());
        assert!(parsed.factors.file.is_none());
    }
}
