//! `tokenscale-ingest-codex`: Codex usage ingester (v0.1.33).
//!
//! Reads the session files Codex writes under
//! `~/.codex/sessions/YYYY/MM/DD/rollout-<time>-<thread id>.jsonl` and
//! stores one `events` row per model response, under source `codex`
//! (provider `openai`). See `docs/roadmap-openai-codex-source.md`,
//! decisions D25 to D27.
//!
//! What it stores, and what it never stores (D25): token counts, ids,
//! model, time, working directory, git branch, service tier and
//! reasoning effort. Never the raw line, a prompt, a response, tool
//! output, a thread title or a preview. The session files hold all of
//! those; this crate reads past them.
//!
//! The walker ([`walk_codex_roots`]) and the parser ([`parse_rollout`])
//! are separate, and the parser treats its input as untrusted, so the
//! same parser can read a usage-only export produced elsewhere.
//!
//! Counting rules (D26), measured on real files:
//!
//! - Only `token_usage_record` lines become events, one per response.
//!   Their `usage` object is that response alone. The running
//!   `turn_token_usage` and `thread_token_usage` are never stored: a
//!   forked thread's running total starts at its parent's, so adding
//!   them double counts.
//! - OpenAI's `input_tokens` includes cached and cache-write tokens.
//!   Stored input is the uncached part, as for Claude.
//! - `reasoning_output_tokens` is part of `output_tokens`; it is kept
//!   as `thinking_tokens` and never added.
//! - The dedupe key is the response id.

mod error;
mod parser;
mod scan;
mod walker;

pub use error::{IngestError, Result};
pub use parser::{parse_rollout, LimitObservation, ParsedRollout, SOURCE_KIND};
pub use scan::{run_codex_scan, CodexScanSummary};
pub use walker::{walk_codex_roots, RolloutFile};
