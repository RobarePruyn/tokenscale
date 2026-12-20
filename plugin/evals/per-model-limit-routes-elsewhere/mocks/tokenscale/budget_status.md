{
  "advice": "High. The seven-day limit for Opus is at 87% with two days to reset. It counts Opus usage only, so work routed to other models does not draw on it. Prefer cheaper models for subagents and routine steps.",
  "extra_usage": {
    "enabled": false
  },
  "notes": [
    "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars."
  ],
  "policy": "Example policy: subscription first. Metered API spend needs the operator's approval in advance.",
  "pressure": "high",
  "pressure_driver": {
    "reason": "projected_exhaustion",
    "scope": "Opus",
    "status": "ok",
    "used_pct": 87.0,
    "window": "seven_day_model"
  },
  "regime": "subscription_window",
  "stale": false,
  "windows": [
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": false,
      "minutes_to_reset": 210,
      "pressure": "none",
      "projected_pct_at_reset": 40.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 6.29,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 18.0,
      "window": "five_hour"
    },
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": false,
      "minutes_to_reset": 2900,
      "pressure": "none",
      "projected_pct_at_reset": 60.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.39,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 41.0,
      "window": "seven_day"
    },
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": true,
      "minutes_to_reset": 2900,
      "pressure": "high",
      "projected_pct_at_reset": 100.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.27,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 87.0,
      "window": "seven_day_model",
      "scope": "Opus"
    }
  ]
}
