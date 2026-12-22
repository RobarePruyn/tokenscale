#!/usr/bin/env python3
"""
pricing_drift_check — detect when tokenscale's pricing.toml has drifted
away from Anthropic's published rate card.

Runs nightly under .github/workflows/pricing-drift-check.yml. See
docs/cost-methodology.md "Drift detector" for the user-facing
documentation.

Exit codes — 0 success plus three failure modes (the failure modes
are split deliberately so the wrapping workflow can react differently
to drift vs. detector-degradation):
  0 — pricing.toml matches Anthropic's published rates AND internal
      consistency checks pass. No action needed.
  1 — real drift detected. Workflow fails (red X on main). The wrapping
      workflow also opens a GH Issue with the diff inline.
  2 — parse failure. The page format may have changed. Workflow warns
      loudly but does NOT fail — false-positive risk too high. Detector
      needs an update; opens a "detector-degraded" Issue if persistent.
  3 — network failure. Workflow logs and exits non-zero-non-1 so the
      retry-tomorrow path is obvious.

Design constraints (all locked in v0.1.12 sign-off, do not change without
re-asking):
  * Source URL pinned to https://platform.claude.com/docs/en/about-claude/pricing;
    the detector fetches its markdown source at that path plus ".md" (2026-10-07).
    NOT claude.com/pricing (marketing). NOT models/overview (informational).
  * Parser pinned to the `## Model pricing` table specifically. Fast Mode
    ($30/$150), Batch (50% off), and US Data Residency (1.1x) live in
    separate `### …` subsections under different `##` headings and must
    not contaminate the result.
  * Cache rates: pricing.toml stores cache_read as absolute USD/MTok and
    cache_write_{5m,1h} as multipliers. Detector checks both the absolute
    cache_read value AND that input × multiplier matches Anthropic's
    absolute cache-write columns.
  * Live fetch primary; snapshot at pricing-rate-card.snapshot.json is
    the offline-fallback. Snapshot > 90d emits a "snapshot is stale"
    warning regardless of fetch success.
  * Scope: the models in TRACKED_MODELS (see that constant for the
    current set; it grows as pricing.toml gains live models). Models
    marked status="retired" in pricing.toml are verified while still
    listed on the page and skipped once delisted. Alerting on brand-new
    upstream models (present on the page, absent from pricing.toml
    entirely) remains out of scope.
"""

from __future__ import annotations

import datetime as _dt
import json
import re
import sys
import tomllib  # 3.11+
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path

# ---------------------------------------------------------------------------
# Configuration constants — change these only with the design-decision
# review described in docs/cost-methodology.md "Drift detector".
# ---------------------------------------------------------------------------

PRICING_PAGE_URL = "https://platform.claude.com/docs/en/about-claude/pricing"
# What the detector actually fetches. The docs site serves the page's source
# markdown at the same path plus ".md": the full Model pricing table in the
# documented column order (input, 5m write, 1h write, cache read, output),
# every model including legacy ones, and the same shape as the test fixture.
# The rendered HTML changed on 2026-10-07 to a current-lineup view with a
# two-level header, a description cell between the name and the prices, and
# the columns reordered (input, output, 5m, 1h, reads); parsing that with
# a fixed cell order would mis-assign rates silently, which is worse than a
# parse failure. The human-facing URL stays the one cited in pricing.toml.
PRICING_FETCH_URL = PRICING_PAGE_URL + ".md"
USER_AGENT = "tokenscale-pricing-drift-check/0.1 (+https://github.com/RobarePruyn/tokenscale)"
FETCH_TIMEOUT_SECS = 30
SNAPSHOT_STALE_AFTER_DAYS = 90

# Tracked models — only the rows actually in pricing.toml. Adding a row
# means: (1) update pricing.toml with verified rates, (2) re-capture
# pricing-rate-card.snapshot.json, (3) add the model ID here.
TRACKED_MODELS = {
    # Page-presence is the tracking axis (v0.1.20 D4): every model on the
    # live Model pricing table that pricing.toml prices. Historical models
    # that have left the page are never tracked. Order follows the page.
    "claude-fable-5-2": "Claude Fable 5.2",
    "claude-mythos-5-2": "Claude Mythos 5.2",
    "claude-fable-5-1": "Claude Fable 5.1",
    "claude-mythos-5-1": "Claude Mythos 5.1",
    "claude-fable-5": "Claude Fable 5",
    "claude-opus-5-6": "Claude Opus 5.6",
    "claude-opus-5-5": "Claude Opus 5.5",
    "claude-opus-5": "Claude Opus 5",
    "claude-opus-4-8": "Claude Opus 4.8",
    "claude-opus-4-7": "Claude Opus 4.7",
    "claude-opus-4-6": "Claude Opus 4.6",
    "claude-sonnet-5-6": "Claude Sonnet 5.6",
    "claude-sonnet-5-5": "Claude Sonnet 5.5",
    # Sonnet 5 was deferred in v0.1.20 (D4a) while it carried two-row
    # introductory pricing. Anthropic made the introductory price
    # permanent on 2026-10-07, so it is a single-rate row and tracked.
    "claude-sonnet-5": "Claude Sonnet 5",
    "claude-sonnet-4-6": "Claude Sonnet 4.6",
    # Haiku 5.5 is priced by prompt length and appears twice on the page.
    # The row regex matches the first occurrence in page order, which is
    # the under-100k-token tier that pricing.toml carries (Issue #11).
    "claude-haiku-5-5": "Claude Haiku 5.5",
    "claude-haiku-4-5": "Claude Haiku 4.5",
}

# Anthropic's published cache multipliers (per ### Prompt caching prose).
# The detector validates pricing.toml's stored multipliers match these AND
# that the per-row absolute cache columns equal input × multiplier.
# Models whose cache-read price is not the standard 0.1x of input. Anthropic
# publishes these as footnotes on the Model pricing table (Fable 5.1 and
# Mythos 5.1 at 0.025x; Opus 5.5 and, from 2026-10-08, Sonnet 5.5 at 0.05x). The upstream absolute
# comparison needs no change (pricing.toml stores cache_read as an absolute
# rate); only the internal-consistency check consults this map.
CACHE_READ_MULTIPLIER_OVERRIDES = {
    "claude-fable-5-2": 0.025,
    "claude-mythos-5-2": 0.025,
    "claude-fable-5-1": 0.025,
    "claude-mythos-5-1": 0.025,
    "claude-opus-5-5": 0.05,
    # Sonnet 5.5 moved to 0.05x on 2026-10-08 (Issue #12); footnote 2 now
    # names both Opus 5.5 and Sonnet 5.5.
    "claude-sonnet-5-5": 0.05,
    # Footnote 2 names Opus 5.6 and Sonnet 5.6 too (launched 2026-12-21).
    "claude-opus-5-6": 0.05,
    "claude-sonnet-5-6": 0.05,
}

EXPECTED_CACHE_MULTIPLIERS = {
    "cache_read": 0.1,
    "cache_write_5m": 1.25,
    "cache_write_1h": 2.0,
}

# Repo paths.
REPO_ROOT = Path(__file__).resolve().parent.parent.parent
PRICING_TOML = REPO_ROOT / "pricing.toml"
SNAPSHOT_JSON = REPO_ROOT / "pricing-rate-card.snapshot.json"


# ---------------------------------------------------------------------------
# Parsed-page model.
# ---------------------------------------------------------------------------


@dataclass
class ModelRates:
    """Absolute rates per million tokens, parsed from the `## Model pricing`
    table. All fields are USD/MTok."""
    display_name: str
    base_input: float
    output: float
    cache_read: float
    cache_write_5m: float
    cache_write_1h: float


def _normalize(text: str) -> str:
    """Strip HTML tags, decode entities, drop markdown table delimiters,
    collapse whitespace. Lets the parser run uniformly against either
    the markdown fixture (test path) or the rendered HTML the live
    page actually serves (Mintlify / Next.js — no `<h2>` semantics,
    everything's `<div>` wrappers).

    After normalization both forms reduce to plain text like:

        Model pricing The following table shows ... Claude Opus 4.7 $5 / MTok $6.25 ...
    """
    # Drop footnote markers WITH their digit first: the live page writes
    # cells like `$0.25 / MTok<sup>1</sup>`, and plain tag stripping would
    # leave a stray "1" between cells that breaks the five-cell row match
    # (first seen 2026-10-07).
    stripped = re.sub(r"<sup>.*?</sup>", " ", text, flags=re.DOTALL)
    # Strip remaining HTML tags.
    stripped = re.sub(r"<[^>]+>", " ", stripped)
    # Decode the small set of HTML entities that actually appear in
    # Anthropic's pricing copy. `html.unescape` from stdlib would be
    # more general but adds an import for two characters.
    stripped = stripped.replace("&amp;", "&").replace("&nbsp;", " ").replace("&#x27;", "'")
    # Drop markdown table-cell delimiters so the same regex works on
    # both fixture and live formats.
    stripped = stripped.replace("|", " ")
    # Collapse whitespace.
    return re.sub(r"\s+", " ", stripped).strip()


def parse_anthropic_page(
    markdown_or_html: str, retired_ids: "frozenset[str]" = frozenset()
) -> dict[str, ModelRates]:
    """Parse the page content and extract base-rate rows from the
    Model pricing section only.

    Pinning strategy:
      1. Normalize input through `_normalize` so markdown fixtures and
         live HTML reduce to the same plain-text shape.
      2. Slice the content between the literal phrase "Model pricing"
         (the section heading text) and "Cloud platform pricing" (the
         next major heading). Fast Mode, Batch, and Data Residency
         live AFTER "Cloud platform pricing" so they fall outside the
         slice and cannot contaminate the result.
      3. Within the slice, confirm the expected column header tokens
         ("Base Input Tokens" AND "Output Tokens") are present. Reject
         otherwise — guards against Anthropic restructuring columns.
      4. For each tracked model, find the row by display-name match
         followed by exactly five `$X / MTok` cells. Order is
         input → 5m write → 1h write → cache read → output, matching
         Anthropic's column order.

    Returns a dict keyed by Claude API model ID (e.g. `claude-opus-4-7`).
    Raises `ParseFailure` when any of the pinning steps fail — the
    detector exits with code 2 (warn, don't fail the build) so a page
    restructure doesn't generate a red X.
    """
    normalized = _normalize(markdown_or_html)

    # Step 2: find the Model pricing section.
    start_marker = "Model pricing"
    end_markers = [
        "Cloud platform pricing",
        "Feature-specific pricing",  # backup if Cloud platform section drops
    ]
    start_idx = normalized.find(start_marker)
    if start_idx < 0:
        raise ParseFailure("`Model pricing` heading not found in page")
    end_idx = len(normalized)
    for marker in end_markers:
        candidate = normalized.find(marker, start_idx + len(start_marker))
        if candidate >= 0:
            end_idx = min(end_idx, candidate)
    section = normalized[start_idx:end_idx]

    # Step 3: confirm column headers. Case-insensitive: the page moved from
    # "Base Input Tokens" to "Base input tokens" (observed 2026-10-07), and
    # casing carries no meaning here.
    section_lower = section.lower()
    if "base input tokens" not in section_lower or "output tokens" not in section_lower:
        raise ParseFailure(
            "`Model pricing` table is missing expected column headers "
            "(`Base Input Tokens` and/or `Output Tokens`). "
            "Anthropic may have restructured the page; update the parser."
        )

    # Step 4: extract rows. After normalization, a row reads:
    #   Claude Opus 4.7 $5 / MTok $6.25 / MTok $10 / MTok $0.50 / MTok $25 / MTok
    # Up to a "(deprecated)" / "(retired ...)" suffix between the name and
    # the dollar cells, which we consume non-greedily.
    rates: dict[str, ModelRates] = {}
    for model_id, display_name in TRACKED_MODELS.items():
        pattern = (
            rf"{re.escape(display_name)}(?![.\d])\s*(?:\(.*?\)\s*)?"
            r"\$([\d.]+)\s*/\s*MTok\s*"
            r"\$([\d.]+)\s*/\s*MTok\s*"
            r"\$([\d.]+)\s*/\s*MTok\s*"
            r"\$([\d.]+)\s*/\s*MTok\s*"
            r"\$([\d.]+)\s*/\s*MTok"
        )
        m = re.search(pattern, section)
        if not m:
            if model_id in retired_ids:
                # Retired model (e.g. a pulled model marked status="retired"
                # in pricing.toml) is no longer on the page. Expected, not
                # drift: log and skip rather than failing the build. This is
                # the D5 guard — keeps a delisting from crying wolf (the
                # v0.1.14 "cry-wolf kills trust" lesson).
                print(
                    f"::notice::{display_name} ({model_id}) is marked retired and is "
                    "no longer on the pricing page; skipping (expected, not drift).",
                    file=sys.stderr,
                )
                continue
            raise ParseFailure(
                f"could not find row for {display_name!r} in Model pricing table. "
                "Either the model was removed upstream or the parser regex needs to update."
            )
        rates[model_id] = ModelRates(
            display_name=display_name,
            base_input=float(m.group(1)),
            cache_write_5m=float(m.group(2)),
            cache_write_1h=float(m.group(3)),
            cache_read=float(m.group(4)),
            output=float(m.group(5)),
        )

    return rates


def parse_cache_multipliers(markdown_or_html: str) -> dict[str, float]:
    """Extract the cache multipliers from the Prompt caching prose
    table. Anthropic's wording (after normalization) is:

        5-minute cache write 1.25x base input price Cache valid for 5 minutes
        1-hour cache write   2x   base input price  Cache valid for 1 hour
        Cache read (hit)     0.1x base input price  Same duration ...

    Since 2026-12-18 the cache-read row gives a range, "0.025x to 0.1x
    base input price", with the per-model exceptions in a table below it.
    The upper bound is the default multiplier, so that is what is read;
    the exceptions are already checked per model against the Model pricing
    table and CACHE_READ_MULTIPLIER_OVERRIDES.

    Returns {"cache_read": 0.1, "cache_write_5m": 1.25, "cache_write_1h": 2.0}.
    Raises ParseFailure on missing values.
    """
    normalized = _normalize(markdown_or_html)
    patterns = {
        "cache_write_5m": r"5-minute cache write\s*([\d.]+)x",
        "cache_write_1h": r"1-hour cache write\s*([\d.]+)x",
        "cache_read": r"Cache read\s*\(hit\)\s*(?:[\d.]+x\s+to\s+)?([\d.]+)x",
    }
    result: dict[str, float] = {}
    for key, pat in patterns.items():
        m = re.search(pat, normalized)
        if not m:
            raise ParseFailure(
                f"could not parse Prompt caching multiplier for {key!r}"
            )
        result[key] = float(m.group(1))
    return result


# ---------------------------------------------------------------------------
# Comparison checks.
# ---------------------------------------------------------------------------


class ParseFailure(Exception):
    pass


class NetworkFailure(Exception):
    pass


def fetch_live_page() -> str:
    """Fetch the live pricing page. Raises NetworkFailure on transport
    errors. Parse-failures bubble up separately as ParseFailure from the
    callers."""
    req = urllib.request.Request(
        PRICING_FETCH_URL,
        headers={"User-Agent": USER_AGENT, "Accept": "text/html,*/*"},
    )
    try:
        with urllib.request.urlopen(req, timeout=FETCH_TIMEOUT_SECS) as resp:
            return resp.read().decode("utf-8", errors="replace")
    except urllib.error.URLError as e:
        raise NetworkFailure(f"could not fetch {PRICING_PAGE_URL}: {e}") from e
    except TimeoutError as e:
        raise NetworkFailure(f"timed out fetching {PRICING_PAGE_URL}: {e}") from e


def load_pricing_toml() -> dict[str, dict[str, float]]:
    """Load pricing.toml's tracked rows into a flat {model_id: {field: value}}
    dict. Only the fields the detector compares against.

    Schema-compat note: v0.1.12 stored each model as a single TOML table
    (`[providers.anthropic.models."claude-opus-4-7"]`) so the loader saw
    a dict per model. v0.1.13 introduced multi-row format
    (`[[providers.anthropic.models."claude-opus-4-7"]]`) and tomllib
    parses that as a list of dicts. Anthropic only publishes one rate
    per model, so the detector compares against the row with the latest
    `valid_from` — the rate that's currently live. Older rows in
    pricing.toml are historical and intentionally don't match the live
    page.
    """
    with PRICING_TOML.open("rb") as f:
        data = tomllib.load(f)
    out: dict[str, dict[str, float]] = {}
    for provider_id, provider in data.get("providers", {}).items():
        models = provider.get("models", {})
        # v0.1.20 D1: rows are keyed on the ID real usage emits (dated
        # snapshots before the 4.6 generation), and the undated page name
        # (e.g. claude-haiku-4-5) lives in [providers.<p>.aliases] pointing
        # at the dated row. Resolve tracked IDs through that table so the
        # detector compares the live page against the row that actually
        # prices the model. Without this, claude-haiku-4-5 reported as
        # "missing from pricing.toml" on every run (latent since v0.1.20;
        # unnoticed because the schedule was disabled).
        aliases = provider.get("aliases", {})
        for tracked_id in TRACKED_MODELS:
            row_key = tracked_id if tracked_id in models else aliases.get(tracked_id)
            if row_key is None or row_key not in models:
                continue
            model = models[row_key]
            # Normalize single-table-form (dict) and multi-row-form (list)
            # into the same shape, then pick the row with the latest
            # valid_from. `valid_from` is ISO YYYY-MM-DD so lexical max
            # is correct.
            if isinstance(model, list):
                latest = max(model, key=lambda row: row.get("valid_from", ""))
            else:
                latest = model
            out[tracked_id] = {
                "input": float(latest["input_usd_per_mtok"]),
                "output": float(latest["output_usd_per_mtok"]),
                "cache_read": float(latest["cache_read_usd_per_mtok"]),
                "cache_write_5m_multiplier": float(latest["cache_write_5m_multiplier"]),
                "cache_write_1h_multiplier": float(latest["cache_write_1h_multiplier"]),
            }
    return out


def load_retired_model_ids() -> "frozenset[str]":
    """Model IDs whose latest pricing.toml row carries `status = "retired"`.

    A retired model (a pulled model like Fable 5) may vanish from the live
    pricing page at any time. The detector treats its absence as expected
    rather than as a parse failure — see the guard in parse_anthropic_page.
    Reads the same `status` field the Rust parser ignores (TOML-only
    provenance, like launch_date_source).
    """
    with PRICING_TOML.open("rb") as f:
        data = tomllib.load(f)
    retired: set[str] = set()
    for provider in data.get("providers", {}).values():
        for model_id, model in provider.get("models", {}).items():
            rows = model if isinstance(model, list) else [model]
            latest = max(rows, key=lambda row: row.get("valid_from", ""))
            if latest.get("status") == "retired":
                retired.add(model_id)
    return frozenset(retired)


def load_snapshot() -> dict:
    with SNAPSHOT_JSON.open("r") as f:
        return json.load(f)


def check_drift(
    upstream: dict[str, ModelRates],
    upstream_multipliers: dict[str, float],
    local: dict[str, dict[str, float]],
) -> list[str]:
    """Return a list of drift descriptions. Empty list = no drift."""
    drift: list[str] = []

    # Per-model base-rate comparison.
    for model_id, up in upstream.items():
        if model_id not in local:
            drift.append(
                f"{model_id}: present on Anthropic page but missing from pricing.toml"
            )
            continue
        lo = local[model_id]
        if not _close(up.base_input, lo["input"]):
            drift.append(
                f"{model_id} input: pricing.toml=${lo['input']}, Anthropic=${up.base_input}"
            )
        if not _close(up.output, lo["output"]):
            drift.append(
                f"{model_id} output: pricing.toml=${lo['output']}, Anthropic=${up.output}"
            )
        # cache_read is absolute in pricing.toml — compare directly.
        if not _close(up.cache_read, lo["cache_read"]):
            drift.append(
                f"{model_id} cache_read: pricing.toml=${lo['cache_read']}, "
                f"Anthropic=${up.cache_read}"
            )
        # cache writes are multipliers in pricing.toml; compute the implied
        # absolute and compare against Anthropic's absolute column.
        implied_5m = lo["input"] * lo["cache_write_5m_multiplier"]
        if not _close(up.cache_write_5m, implied_5m):
            drift.append(
                f"{model_id} cache_write_5m: pricing.toml implies ${implied_5m:.2f} "
                f"(input ${lo['input']} × {lo['cache_write_5m_multiplier']}), "
                f"Anthropic publishes ${up.cache_write_5m}"
            )
        implied_1h = lo["input"] * lo["cache_write_1h_multiplier"]
        if not _close(up.cache_write_1h, implied_1h):
            drift.append(
                f"{model_id} cache_write_1h: pricing.toml implies ${implied_1h:.2f} "
                f"(input ${lo['input']} × {lo['cache_write_1h_multiplier']}), "
                f"Anthropic publishes ${up.cache_write_1h}"
            )

        # Internal consistency: cache_read should be the model's published
        # multiple of input (0.1 by default; see CACHE_READ_MULTIPLIER_OVERRIDES).
        read_multiplier = CACHE_READ_MULTIPLIER_OVERRIDES.get(
            model_id, EXPECTED_CACHE_MULTIPLIERS["cache_read"]
        )
        if not _close(lo["cache_read"], lo["input"] * read_multiplier):
            drift.append(
                f"{model_id} INTERNAL: cache_read ${lo['cache_read']} ≠ "
                f"input × {read_multiplier} = ${lo['input'] * read_multiplier:.3f}. "
                "pricing.toml is internally inconsistent."
            )

    # Cache-multiplier prose comparison.
    for key, expected in EXPECTED_CACHE_MULTIPLIERS.items():
        upstream_val = upstream_multipliers.get(key)
        if upstream_val is None:
            drift.append(f"cache multiplier {key} missing from Anthropic page")
            continue
        if not _close(upstream_val, expected):
            drift.append(
                f"cache multiplier {key}: detector expects {expected}x, "
                f"Anthropic publishes {upstream_val}x — convention may have changed"
            )

    return drift


def check_snapshot_age() -> str | None:
    """Returns a warning string if the snapshot fixture is > 90 days old,
    else None. Doesn't fail the check — fall-open is the right posture
    when the live fetch is the primary signal."""
    snapshot = load_snapshot()
    captured = _dt.date.fromisoformat(snapshot["captured_at"])
    age = (_dt.date.today() - captured).days
    if age > SNAPSHOT_STALE_AFTER_DAYS:
        return (
            f"snapshot fixture pricing-rate-card.snapshot.json is {age} days old "
            f"(> {SNAPSHOT_STALE_AFTER_DAYS}). Re-capture from {PRICING_PAGE_URL}."
        )
    return None


def _close(a: float, b: float, tol: float = 0.001) -> bool:
    return abs(a - b) < tol


# ---------------------------------------------------------------------------
# Main entry.
# ---------------------------------------------------------------------------


def main() -> int:
    snapshot_warning = check_snapshot_age()
    if snapshot_warning:
        print(f"::warning::{snapshot_warning}", file=sys.stderr)

    try:
        page = fetch_live_page()
    except NetworkFailure as e:
        print(f"::warning::Network failure: {e}", file=sys.stderr)
        print(
            "::warning::Falling back to snapshot for awareness only; "
            "real drift cannot be detected without a live fetch.",
            file=sys.stderr,
        )
        return 3

    try:
        upstream_rates = parse_anthropic_page(page, load_retired_model_ids())
        upstream_multipliers = parse_cache_multipliers(page)
    except ParseFailure as e:
        print(f"::warning::Parse failure: {e}", file=sys.stderr)
        print(
            "::warning::Anthropic's pricing page format may have changed. "
            "Detector needs an update; not failing the build to avoid false-positive drift alerts.",
            file=sys.stderr,
        )
        return 2

    local = load_pricing_toml()
    drift = check_drift(upstream_rates, upstream_multipliers, local)

    if not drift:
        print("✓ pricing.toml matches Anthropic's published rates for all tracked models.")
        for model_id, up in sorted(upstream_rates.items()):
            print(
                f"  {model_id}: ${up.base_input}/MTok input, ${up.output}/MTok output, "
                f"${up.cache_read}/MTok cache_read"
            )
        return 0

    print("::error::Pricing drift detected — pricing.toml is stale or inconsistent.")
    print()
    for line in drift:
        print(f"  · {line}")
    print()
    print(
        "Action: re-verify against the source URL, update pricing.toml, recapture "
        "pricing-rate-card.snapshot.json, and tag a new release. See "
        "docs/cost-methodology.md → Drift detector for the runbook."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
