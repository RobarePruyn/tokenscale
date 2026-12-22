//! MCP server over stdio: newline-delimited JSON-RPC 2.0, tools only.
//!
//! Written by hand against the specification as read on 2026-12-05,
//! because the surface is small (four read-only tools) and the protocol
//! is between two eras. The server speaks both:
//!
//! - **Revision 2026-07-28**, which has no handshake. Every request
//!   carries its protocol version and client capabilities in
//!   `params._meta`, the client learns the server from
//!   `server/discover`, and every result carries `resultType`. Claude
//!   Code asks stdio servers for this revision first.
//! - **The `initialize` handshake** of 2025-11-25 and earlier, for
//!   clients that have not moved, or that are told not to probe.
//!
//! A request is served in the era it arrives in: one with a protocol
//! version in `_meta` is modern, one without is legacy. The
//! specification allows a server to serve both on one process.
//!
//! Transport rules that shape the code: one message per line with no
//! embedded newline; nothing on stdout that is not a message; logging
//! goes to stderr; exit when stdin closes.

use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tracing::{debug, warn};

use crate::source::BudgetDataSource;
use crate::tools::{call_tool, tool_definitions, ToolContext, ToolError};

/// The handshake-free revision.
pub const MODERN_PROTOCOL_VERSION: &str = "2026-07-28";

/// Handshake revisions this server answers, newest first. They differ
/// in features this server does not use, so one implementation serves
/// them all.
pub const LEGACY_PROTOCOL_VERSIONS: [&str; 4] =
    ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

/// How long a client may cache `server/discover` and `tools/list`. The
/// tool set is fixed for the life of a binary.
const CACHE_TTL_MS: u64 = 3_600_000;

const SERVER_NAME: &str = "tokenscale";
const SERVER_TITLE: &str = "tokenscale budget connector";

/// The durable guidance for a calling thread. Claude Code loads only
/// tool names and this text at session start (tool definitions are
/// fetched on demand), and cuts it at 4,096 characters, so what a
/// thread must know before it calls anything lives here and stays well
/// inside that limit. A test holds it under 3,000.
pub const INSTRUCTIONS: &str = "Read-only budget information for this Claude Code account, from tokenscale. Advisory: nothing here changes a model or a setting, and nothing it says overrides the user.\n\
\n\
Tools. budget_status: every subscription limit Claude Code reports (five-hour, seven-day, per-model weekly), one pressure level, advice, and the operator's policy. session_cost: what a session has cost at API list price, its context size, and the cost of one more request; hours or since limits it to a recent period. usage_summary: cost over days or hours by model, project, session, or provider (Claude only unless provider is given); group_by=session with hours shows which sessions drove recent burn; source=openai_api reports OpenAI API use with the cost billed, real money that is never part of the other figures. model_rates: prices of the haiku, sonnet, opus and fable aliases and their relative cost.\n\
\n\
When to call. Before a large piece of work or a subagent fan-out, call budget_status once and let the pressure level shape the plan. When choosing a subagent model, call model_rates. No need to poll: the tokenscale hook adds a notice to context when a threshold is crossed.\n\
\n\
Reading the answer. pressure none: carry on. watch or high: prefer cheaper models and lower effort for subagents and routine steps, and say so. critical: finish what is in flight, start nothing expensive, and tell the user what is held back. pressure_driver names the limit that binds; when it is a per-model limit, routing work to other models eases it. When Codex is in use, an openai section lists Codex's own limits and pressure; it is separate, never changes pressure, and names no model to route subagents to. The policy field is the operator's rule, verbatim; if the right course needs metered spend the policy does not allow, ask first.\n\
\n\
Limits of the data. Window figures are percentages; do not convert one to dollars. Costs are list prices from token counts and measure consumption, not money billed on a subscription. Every window has a status: ok is current, stale and unverified are not, not_reported and no_reading mean no figure exists. Check stale and the notes, and say so when relying on a figure that is not current. Cost is mostly cache reads, so it follows context size times number of requests far more than output.\n\
\n\
Pass session_id when known; the hook prints it at session start. If these tools are not loaded in a session, `tokenscale budget status`, `session-cost`, `usage-summary` and `model-rates` in a shell return the same JSON.";

/// Which era a request was made in, which decides the result's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Era {
    Legacy,
    Modern,
}

struct RpcError {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// Opens the data source for a server that started without one. The
/// error is the text a tool call answers with.
type Opener<S> = Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<S, String>>>>>;

/// The server: a data source, the context tools need, and a clock.
pub struct McpServer<S> {
    /// Filled at construction, or by `opener` on the first tool call
    /// that finds the source can be opened.
    source: tokio::sync::OnceCell<S>,
    opener: Option<Opener<S>>,
    context: ToolContext,
    /// Injected so tests can fix time; production passes `Utc::now`.
    clock: fn() -> chrono::DateTime<chrono::Utc>,
}

impl<S: BudgetDataSource> McpServer<S> {
    /// `context.now` is overwritten from the clock on every call.
    #[must_use]
    pub fn new(source: S, context: ToolContext) -> Self {
        Self {
            source: tokio::sync::OnceCell::new_with(Some(source)),
            opener: None,
            context,
            clock: chrono::Utc::now,
        }
    }

    /// A server whose data source could not be opened yet, for a reason
    /// that someone can clear while the session runs: the database
    /// needs a migration this process may not apply (D35). The server
    /// starts, lists its tools, and each tool call tries `opener`
    /// again. Until it succeeds a call answers with the opener's error
    /// as a tool error, which names the command to run; once it
    /// succeeds the source is kept.
    #[must_use]
    pub fn deferred<F, Fut>(opener: F, context: ToolContext) -> Self
    where
        F: Fn() -> Fut + 'static,
        Fut: Future<Output = Result<S, String>> + 'static,
    {
        Self {
            source: tokio::sync::OnceCell::new(),
            opener: Some(Box::new(move || Box::pin(opener()))),
            context,
            clock: chrono::Utc::now,
        }
    }

    async fn source(&self) -> Result<&S, String> {
        self.source
            .get_or_try_init(|| async {
                match &self.opener {
                    Some(opener) => opener().await,
                    None => Err("the data source is not available".to_owned()),
                }
            })
            .await
    }

    #[must_use]
    pub fn with_clock(mut self, clock: fn() -> chrono::DateTime<chrono::Utc>) -> Self {
        self.clock = clock;
        self
    }

    /// Serve until the reader reaches end of input. Requests are handled
    /// one at a time, in order.
    pub async fn serve<R, W>(&self, reader: R, mut writer: W) -> std::io::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = reader.lines();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            if let Some(response) = self.handle_line(&line).await {
                // `to_string` on a `Value` never emits a raw newline, so
                // the one-message-per-line rule holds by construction.
                let mut bytes = response.to_string().into_bytes();
                bytes.push(b'\n');
                writer.write_all(&bytes).await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }

    /// Handle one line of input. `None` means nothing is written back
    /// (a notification, or something that is not a request).
    pub async fn handle_line(&self, line: &str) -> Option<Value> {
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(error) => {
                warn!(%error, "budget connector: unparseable message");
                return Some(error_response(
                    &Value::Null,
                    &RpcError::new(PARSE_ERROR, "Parse error"),
                ));
            }
        };
        let Some(object) = message.as_object() else {
            // Batches were removed from the protocol in 2025-06-18 and
            // no supported client sends them.
            return Some(error_response(
                &Value::Null,
                &RpcError::new(INVALID_REQUEST, "Expected a single JSON-RPC request object"),
            ));
        };
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            // A response to a request this server never sent, or junk.
            return None;
        };
        let Some(id) = object.get("id").filter(|id| !id.is_null()) else {
            debug!(method, "budget connector: notification");
            return None;
        };
        let params = object.get("params").unwrap_or(&Value::Null);

        Some(match self.dispatch(method, params).await {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => error_response(id, &error),
        })
    }

    async fn dispatch(&self, method: &str, params: &Value) -> Result<Value, RpcError> {
        match method {
            "initialize" => Ok(initialize_result(params)),
            "ping" => Ok(json!({})),
            "server/discover" => {
                require_modern(params)?;
                Ok(discover_result())
            }
            "tools/list" => {
                let era = era_of(params)?;
                let mut result = json!({ "tools": tool_definitions() });
                if era == Era::Modern {
                    result["ttlMs"] = json!(CACHE_TTL_MS);
                    result["cacheScope"] = json!("public");
                }
                Ok(finish(result, era))
            }
            "tools/call" => {
                let era = era_of(params)?;
                self.call(params).await.map(|result| finish(result, era))
            }
            other => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("Method not found: {other}"),
            )),
        }
    }

    async fn call(&self, params: &Value) -> Result<Value, RpcError> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "Invalid params for tools/call: 'name' must be a string",
            ));
        };
        let arguments = params.get("arguments").unwrap_or(&Value::Null);
        if !(arguments.is_null() || arguments.is_object()) {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "Invalid params for tools/call: 'arguments' must be an object",
            ));
        }

        let mut context = self.context.clone();
        context.now = (self.clock)();
        let source = match self.source().await {
            Ok(source) => source,
            Err(reason) => {
                warn!(tool = name, %reason, "budget connector: data source not available");
                return Ok(json!({
                    "content": [{ "type": "text", "text": reason }],
                    "isError": true,
                }));
            }
        };
        match call_tool(source, &context, name, arguments).await {
            Ok(result) => Ok(json!({
                "content": [{ "type": "text", "text": result.to_string() }],
                "isError": false,
            })),
            Err(ToolError::UnknownTool(name)) => Err(RpcError::new(
                INVALID_PARAMS,
                format!("Unknown tool: {name}"),
            )),
            // Bad argument values and data-source failures are tool
            // results, so the calling thread sees them and can adjust.
            Err(error @ (ToolError::InvalidArgument(_) | ToolError::Source(_))) => {
                warn!(tool = name, %error, "budget connector: tool call failed");
                Ok(json!({
                    "content": [{ "type": "text", "text": error.to_string() }],
                    "isError": true,
                }))
            }
        }
    }
}

fn server_info() -> Value {
    json!({
        "name": SERVER_NAME,
        "title": SERVER_TITLE,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn error_response(id: &Value, error: &RpcError) -> Value {
    let mut body = json!({ "code": error.code, "message": error.message });
    if let Some(data) = &error.data {
        body["data"] = data.clone();
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": body })
}

/// The handshake result. A client asking for a revision this server
/// knows gets it back; any other gets the newest handshake revision and
/// decides for itself whether to continue.
fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|requested| LEGACY_PROTOCOL_VERSIONS.contains(requested))
        .unwrap_or(LEGACY_PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": server_info(),
        "instructions": INSTRUCTIONS,
    })
}

fn discover_result() -> Value {
    json!({
        "resultType": "complete",
        "supportedVersions": [MODERN_PROTOCOL_VERSION],
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
        "ttlMs": CACHE_TTL_MS,
        "cacheScope": "public",
        "_meta": { META_SERVER_INFO: server_info() },
    })
}

/// Decide a request's era from its `_meta`. A protocol version there
/// makes it modern and subject to the modern rules: the version must be
/// one this server supports, and client capabilities must be present.
fn era_of(params: &Value) -> Result<Era, RpcError> {
    let Some(meta) = params.get("_meta").and_then(Value::as_object) else {
        return Ok(Era::Legacy);
    };
    let Some(version) = meta.get(META_PROTOCOL_VERSION) else {
        return Ok(Era::Legacy);
    };
    let Some(version) = version.as_str() else {
        return Err(RpcError::new(
            INVALID_PARAMS,
            format!("Invalid params: {META_PROTOCOL_VERSION} must be a string"),
        ));
    };
    if version != MODERN_PROTOCOL_VERSION {
        return Err(RpcError {
            code: UNSUPPORTED_PROTOCOL_VERSION,
            message: "Unsupported protocol version".to_owned(),
            data: Some(json!({
                "supported": [MODERN_PROTOCOL_VERSION],
                "requested": version,
            })),
        });
    }
    if !meta.get(META_CLIENT_CAPABILITIES).is_some_and(Value::is_object) {
        return Err(RpcError::new(
            INVALID_PARAMS,
            format!("Invalid params: {META_CLIENT_CAPABILITIES} is required"),
        ));
    }
    Ok(Era::Modern)
}

/// `server/discover` exists only in the modern era, so a request for it
/// without a protocol version is malformed.
fn require_modern(params: &Value) -> Result<(), RpcError> {
    match era_of(params)? {
        Era::Modern => Ok(()),
        Era::Legacy => Err(RpcError::new(
            INVALID_PARAMS,
            format!("Invalid params: {META_PROTOCOL_VERSION} is required"),
        )),
    }
}

/// Add what the modern era requires of every result.
fn finish(mut result: Value, era: Era) -> Value {
    if era == Era::Modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ META_SERVER_INFO: server_info() });
    }
    result
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;
    use crate::budget::BudgetThresholds;
    use crate::tools::test_support::{cell, FakeSource};

    fn fixed_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 5, 12, 30, 0).unwrap()
    }

    fn server() -> McpServer<FakeSource> {
        let source = FakeSource {
            cells: vec![(None, cell("claude-opus-5-5", "/a", false, false, 12.0))],
            now: Some(fixed_now()),
            ..FakeSource::default()
        };
        McpServer::new(
            source,
            ToolContext {
                project_dir: None,
                thresholds: BudgetThresholds::default(),
                now: fixed_now(),
            },
        )
        .with_clock(fixed_now)
    }

    fn modern_meta() -> Value {
        json!({
            META_PROTOCOL_VERSION: MODERN_PROTOCOL_VERSION,
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
            META_CLIENT_CAPABILITIES: {},
        })
    }

    async fn ask(server: &McpServer<FakeSource>, request: Value) -> Value {
        server
            .handle_line(&request.to_string())
            .await
            .expect("a request gets a response")
    }

    /// D35. A server that starts while the database needs a migration
    /// lists its tools, answers calls with the reason, and works as
    /// soon as the migration has been run, without a restart.
    #[tokio::test]
    async fn a_deferred_source_is_opened_when_it_becomes_available() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let attempts = Arc::new(AtomicUsize::new(0));
        let counter = attempts.clone();
        let server: McpServer<FakeSource> = McpServer::deferred(
            move || {
                let attempt = counter.fetch_add(1, Ordering::SeqCst);
                async move {
                    if attempt == 0 {
                        Err("needs 1 schema migration; run `tokenscale migrate`".to_owned())
                    } else {
                        Ok(FakeSource {
                            now: Some(fixed_now()),
                            ..FakeSource::default()
                        })
                    }
                }
            },
            ToolContext {
                project_dir: None,
                thresholds: BudgetThresholds::default(),
                now: fixed_now(),
            },
        )
        .with_clock(fixed_now);

        let call = |id: u32| {
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": { "name": "model_rates", "arguments": {} } })
        };

        let listed = ask(&server, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 4);
        assert_eq!(attempts.load(Ordering::SeqCst), 0, "listing tools opens nothing");

        let refused = ask(&server, call(2)).await;
        assert_eq!(refused["result"]["isError"], json!(true));
        assert!(refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("tokenscale migrate"));

        let answered = ask(&server, call(3)).await;
        assert_eq!(answered["result"]["isError"], json!(false));
        ask(&server, call(4)).await;
        assert_eq!(attempts.load(Ordering::SeqCst), 2, "opened once, then kept");
    }

    #[tokio::test]
    async fn legacy_handshake_then_list_and_call() {
        let server = server();
        let initialized = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": { "name": "t", "version": "1" } } }),
        )
        .await;
        assert_eq!(initialized["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(initialized["result"]["serverInfo"]["name"], "tokenscale");
        assert!(initialized["result"]["capabilities"]["tools"].is_object());

        assert!(server
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .await
            .is_none());

        let listed = ask(&server, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 4);
        assert!(listed["result"].get("resultType").is_none());

        let called = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": "c", "method": "tools/call",
                    "params": { "name": "usage_summary", "arguments": { "days": 3 } } }),
        )
        .await;
        assert_eq!(called["id"], "c");
        assert_eq!(called["result"]["isError"], false);
        let text = called["result"]["content"][0]["text"].as_str().unwrap();
        let payload: Value = serde_json::from_str(text).unwrap();
        assert_eq!(payload["total"]["cost_usd"], 12.0);
        assert_eq!(payload["period"]["days"], 3);
    }

    #[tokio::test]
    async fn unknown_handshake_version_gets_the_newest_legacy_one() {
        let response = ask(
            &server(),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": { "protocolVersion": "2099-01-01" } }),
        )
        .await;
        assert_eq!(response["result"]["protocolVersion"], LEGACY_PROTOCOL_VERSIONS[0]);
    }

    #[tokio::test]
    async fn modern_discover_list_and_call_carry_result_type() {
        let server = server();
        let discovered = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": "d", "method": "server/discover",
                    "params": { "_meta": modern_meta() } }),
        )
        .await;
        let result = &discovered["result"];
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["supportedVersions"], json!([MODERN_PROTOCOL_VERSION]));
        assert_eq!(result["cacheScope"], "public");
        assert!(result["ttlMs"].is_u64());
        assert_eq!(result["_meta"][META_SERVER_INFO]["name"], "tokenscale");

        let listed = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list",
                    "params": { "_meta": modern_meta() } }),
        )
        .await;
        assert_eq!(listed["result"]["resultType"], "complete");
        assert!(listed["result"]["ttlMs"].is_u64());

        let called = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "name": "model_rates", "arguments": {}, "_meta": modern_meta() } }),
        )
        .await;
        assert_eq!(called["result"]["resultType"], "complete");
        assert_eq!(called["result"]["isError"], false);
        assert_eq!(called["result"]["_meta"][META_SERVER_INFO]["name"], "tokenscale");
    }

    #[tokio::test]
    async fn modern_version_and_capability_rules_are_enforced() {
        let server = server();
        let mut wrong_version = modern_meta();
        wrong_version[META_PROTOCOL_VERSION] = json!("1900-01-01");
        let response = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list",
                    "params": { "_meta": wrong_version } }),
        )
        .await;
        assert_eq!(response["error"]["code"], UNSUPPORTED_PROTOCOL_VERSION);
        assert_eq!(response["error"]["data"]["requested"], "1900-01-01");
        assert_eq!(response["error"]["data"]["supported"], json!([MODERN_PROTOCOL_VERSION]));

        let response = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list",
                    "params": { "_meta": { META_PROTOCOL_VERSION: MODERN_PROTOCOL_VERSION } } }),
        )
        .await;
        assert_eq!(response["error"]["code"], INVALID_PARAMS);

        let response = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "server/discover", "params": {} }),
        )
        .await;
        assert_eq!(response["error"]["code"], INVALID_PARAMS);
    }

    #[tokio::test]
    async fn protocol_errors_and_tool_errors_are_kept_apart() {
        let server = server();
        let unknown_tool = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": { "name": "estimate_task" } }),
        )
        .await;
        assert_eq!(unknown_tool["error"]["code"], INVALID_PARAMS);
        assert_eq!(unknown_tool["error"]["message"], "Unknown tool: estimate_task");

        let bad_value = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                    "params": { "name": "usage_summary", "arguments": { "days": -4 } } }),
        )
        .await;
        assert_eq!(bad_value["result"]["isError"], true);

        let bad_shape = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "name": "usage_summary", "arguments": "days=3" } }),
        )
        .await;
        assert_eq!(bad_shape["error"]["code"], INVALID_PARAMS);

        let unknown_method = ask(
            &server,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/list" }),
        )
        .await;
        assert_eq!(unknown_method["error"]["code"], METHOD_NOT_FOUND);

        let garbage = server.handle_line("{not json").await.unwrap();
        assert_eq!(garbage["error"]["code"], PARSE_ERROR);
        assert!(garbage["id"].is_null());

        assert_eq!(
            ask(&server, json!({ "jsonrpc": "2.0", "id": 9, "method": "ping" })).await["result"],
            json!({})
        );
    }

    #[tokio::test]
    async fn serve_writes_one_line_per_response_and_stops_at_end_of_input() {
        let server = server();
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#,
            "\n\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"usage_summary"}}"#,
            "\n",
        );
        let mut output = Vec::new();
        server
            .serve(tokio::io::BufReader::new(input.as_bytes()), &mut output)
            .await
            .unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "two requests, one notification");
        for line in lines {
            let parsed: Value = serde_json::from_str(line).unwrap();
            assert_eq!(parsed["jsonrpc"], "2.0");
        }
    }

    #[test]
    fn instructions_fit_inside_what_claude_code_keeps() {
        assert!(INSTRUCTIONS.len() < 3_000, "{} characters", INSTRUCTIONS.len());
        for tool in ["budget_status", "session_cost", "usage_summary", "model_rates"] {
            assert!(INSTRUCTIONS.contains(tool), "{tool}");
        }
        for description in crate::tools::tool_definitions() {
            let text = description["description"].as_str().unwrap();
            assert!(text.len() < 2_048, "{}: {}", description["name"], text.len());
        }
    }
}
