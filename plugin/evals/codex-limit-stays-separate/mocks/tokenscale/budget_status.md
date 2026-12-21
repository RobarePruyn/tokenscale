{
  "advice": "Within budget. No change needed.",
  "extra_usage": {
    "enabled": false
  },
  "notes": [
    "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars."
  ],
  "policy": "Example policy: subscription first. Metered API spend needs the operator's approval in advance.",
  "pressure": "none",
  "pressure_driver": {
    "reason": "marked_active",
    "status": "ok",
    "used_pct": 12.0,
    "window": "five_hour"
  },
  "regime": "subscription_window",
  "stale": false,
  "windows": [
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": true,
      "minutes_to_reset": 190,
      "pressure": "none",
      "projected_pct_at_reset": 31.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 6.0,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 12.0,
      "window": "five_hour"
    },
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": false,
      "minutes_to_reset": 6200,
      "pressure": "none",
      "projected_pct_at_reset": 48.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.25,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 22.0,
      "window": "seven_day"
    }
  ],
  "openai": {
    "product": "Codex",
    "pressure": "critical",
    "stale": false,
    "pressure_driver": {
      "pressure_basis": "recent_burn",
      "status": "ok",
      "used_pct": 97.0,
      "window": "five_hour"
    },
    "windows": [
      {
        "age_minutes": 6,
        "confidence": "high",
        "is_active": false,
        "minutes_to_reset": 150,
        "pressure": "critical",
        "projected_pct_at_reset": 100.0,
        "projection_basis": "recent_burn",
        "recent_burn_pct_per_hour": 1.2,
        "regime": "subscription_window",
        "source": "codex_session",
        "status": "ok",
        "sustainable_target_pct": 90.0,
        "used_pct": 97.0,
        "window": "five_hour"
      },
      {
        "age_minutes": 6,
        "confidence": "high",
        "is_active": false,
        "minutes_to_reset": 5200,
        "pressure": "none",
        "projected_pct_at_reset": 80.0,
        "projection_basis": "recent_burn",
        "recent_burn_pct_per_hour": 0.18,
        "regime": "subscription_window",
        "source": "codex_session",
        "status": "ok",
        "sustainable_target_pct": 90.0,
        "used_pct": 64.0,
        "window": "seven_day"
      }
    ],
    "notes": [
      "These are Codex's limits under its ChatGPT sign-in, separate from Claude's. They do not change the pressure level, pressure driver or advice of this answer, and Claude's level says nothing about Codex.",
      "Read from Codex's own session files, so each figure is as old as the last Codex response. When Codex has been idle the figures are stale, and usage since then is not in them."
    ]
  }
}
