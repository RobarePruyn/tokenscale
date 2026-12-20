{
  "advice": "Watch. The seven-day limit is at 62% with three days to reset.",
  "extra_usage": {
    "enabled": false
  },
  "notes": [
    "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars."
  ],
  "policy": "Example policy: subscription first. Metered API spend needs the operator's approval in advance.",
  "pressure": "watch",
  "pressure_driver": {
    "reason": "projected_over_target",
    "status": "ok",
    "used_pct": 62.0,
    "window": "seven_day"
  },
  "regime": "subscription_window",
  "stale": false,
  "windows": [
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": false,
      "minutes_to_reset": 200,
      "pressure": "none",
      "projected_pct_at_reset": 44.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 7.2,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 20.0,
      "window": "five_hour"
    },
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": true,
      "minutes_to_reset": 4300,
      "pressure": "watch",
      "projected_pct_at_reset": 91.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.4,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 62.0,
      "window": "seven_day"
    }
  ]
}
