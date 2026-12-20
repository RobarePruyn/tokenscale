{
  "aliases": [
    {
      "alias": "haiku",
      "display_name": "Claude Haiku 5.5",
      "model": "claude-haiku-5-5",
      "relative_cost": 1.0,
      "usd_per_mtok": {
        "input": 0.1,
        "output": 0.5,
        "cache_read": 0.01
      }
    },
    {
      "alias": "sonnet",
      "display_name": "Claude Sonnet 5.5",
      "model": "claude-sonnet-5-5",
      "relative_cost": 13.8,
      "usd_per_mtok": {
        "input": 2.0,
        "output": 10.0,
        "cache_read": 0.1
      }
    },
    {
      "alias": "opus",
      "display_name": "Claude Opus 5.5",
      "model": "claude-opus-5-5",
      "relative_cost": 27.5,
      "usd_per_mtok": {
        "input": 4.0,
        "output": 20.0,
        "cache_read": 0.2
      }
    },
    {
      "alias": "fable",
      "display_name": "Claude Fable 5.2",
      "model": "claude-fable-5-2",
      "relative_cost": 42.5,
      "usd_per_mtok": {
        "input": 8.0,
        "output": 40.0,
        "cache_read": 0.2
      }
    }
  ],
  "notes": [
    "relative_cost is how many times more each alias costs than the cheapest, at this account's recent token mix. Costs are API list price."
  ]
}
