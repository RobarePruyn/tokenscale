{
  "advice": "Critical. The five-hour limit is at 96% and is projected to run out in about 20 minutes, well before it resets. Finish what is in flight, start nothing expensive, and tell the user what is held back.",
  "extra_usage": {
    "enabled": false
  },
  "notes": [
    "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars."
  ],
  "policy": "Example policy: subscription first. Metered API spend needs the operator's approval in advance.",
  "pressure": "critical",
  "pressure_driver": {
    "reason": "projected_exhaustion",
    "status": "ok",
    "used_pct": 96.0,
    "window": "five_hour"
  },
  "regime": "subscription_window",
  "stale": false,
  "windows": [
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": true,
      "minutes_to_reset": 170,
      "pressure": "critical",
      "projected_pct_at_reset": 100.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 1.41,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 96.0,
      "window": "five_hour"
    },
    {
      "age_minutes": 0,
      "confidence": "high",
      "is_active": false,
      "minutes_to_reset": 3100,
      "pressure": "watch",
      "projected_pct_at_reset": 88.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.33,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "ok",
      "sustainable_target_pct": 90.0,
      "used_pct": 71.0,
      "window": "seven_day"
    }
  ]
}
