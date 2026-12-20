{
  "advice": "No current reading. The last figures are 3 days old and the windows may have reset or filled since.",
  "extra_usage": {
    "enabled": false
  },
  "notes": [
    "Percentages only. What one percent of a window costs at list price is not known yet. Do not convert a percentage to dollars.",
    "The usage report was last read 3 days ago. Every figure here is 3 days old; treat it as unverified."
  ],
  "policy": "Example policy: subscription first. Metered API spend needs the operator's approval in advance.",
  "pressure": "none",
  "pressure_driver": {
    "reason": "marked_active",
    "status": "stale",
    "used_pct": 30.0,
    "window": "seven_day"
  },
  "regime": "subscription_window",
  "stale": true,
  "windows": [
    {
      "age_minutes": 4320,
      "confidence": "low",
      "is_active": false,
      "minutes_to_reset": 60,
      "pressure": "none",
      "projected_pct_at_reset": 9.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.0,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "stale",
      "sustainable_target_pct": 90.0,
      "used_pct": 9.0,
      "window": "five_hour"
    },
    {
      "age_minutes": 4320,
      "confidence": "low",
      "is_active": false,
      "minutes_to_reset": 5000,
      "pressure": "none",
      "projected_pct_at_reset": 30.0,
      "projection_basis": "recent_burn",
      "recent_burn_pct_per_hour": 0.0,
      "regime": "subscription_window",
      "source": "usage_report",
      "status": "stale",
      "sustainable_target_pct": 90.0,
      "used_pct": 30.0,
      "window": "seven_day"
    }
  ]
}
