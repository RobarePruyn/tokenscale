//! `tokenscale-connector`: the budget connector (phase 2 of
//! `docs/roadmap-budget-connector.md`).
//!
//! Three pieces, each usable alone:
//!
//! - [`tools`]: four read-only tools (`budget_status`, `session_cost`,
//!   `usage_summary`, `model_rates`) written against the
//!   [`source::BudgetDataSource`] trait, so the same tools can later sit
//!   over the engineering cost service (D12).
//! - [`server`]: an MCP stdio server exposing those tools to a Claude
//!   Code session (`tokenscale mcp`).
//! - [`hook`]: a prompt hook that speaks only when a budget threshold is
//!   crossed, and gives the thread its session id (`tokenscale hook`).
//!
//! [`budget`] holds the arithmetic all three share, and [`local`] is the
//! data source over the local database and status line spool.
//!
//! Advisory only: nothing in this crate changes a model, a setting, or
//! any data beyond the ordinary incremental scan.

pub mod budget;
pub mod hook;
pub mod local;
pub mod server;
pub mod source;
pub mod tools;

pub use budget::BudgetThresholds;
pub use hook::{run_hook, HookSettings};
pub use local::{LocalSource, LocalSourceSettings};
pub use server::McpServer;
pub use source::BudgetDataSource;
pub use tools::ToolContext;
