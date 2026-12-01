# Safe Ratio Presets

Rustatio presets emulate a torrent client. They should look plausible and avoid
traffic patterns that are obviously abusive or likely to get an account banned.

## Baseline ranges

| Setting | Recommended | Hard ceiling |
| --- | --- | --- |
| `uploadRate` | 10–1,000 KB/s | 1,000,000 |
| `downloadRate` | 0 for seeding; only above 0 when downloading | 1,000,000 |
| `stopAtRatio` | 0.5–2.0 | 10 for normal use |
| `completionPercent` | 100 | 0–100 |
| `randomRangePercent` | 10–20 | 100 |
| `stopAtSeedTimeHours` | 1–24 | 8,760 |
| `progressiveDurationHours` | 1–24 | 8,760 |

## Ratio direction

Ratio is uploaded divided by downloaded. Uploading builds ratio; downloading
consumes it. For a seed or ratio-building preset, set `downloadRate` to `0`.
Only use a non-zero download rate when the user intentionally wants to download
an incomplete torrent, and keep it below `uploadRate` so the ratio still moves
in the right direction.

## Rules

- Match the rates to the connection and the tracker's rules.
- Set `downloadRate` to `0` for ratio building. A download rate above the upload
  rate will lower the ratio instead of building it.
- Keep `stopAtRatio` conservative. A ratio of 2 is already a healthy target.
- Use 100% completion unless the user explicitly needs partial-torrent behavior.
- Prefer `idle` or `stop_seeding` as the post-stop action. `delete_instance` is
  destructive and should be opt-in.
- Avoid simultaneous high rates across many instances.
- Before saving, call the MCP `get_preset_guidelines` tool; its values are the
  canonical runtime guidance.
- If a requested value is outside the recommended range, explain the risk and
  suggest a safer value before saving.

## Example

A safe long-running seed preset:

```json
{
  "name": "Balanced seed",
  "description": "Conservative everyday ratio preset",
  "settings": {
    "uploadRate": 50,
    "downloadRate": 0,
    "completionPercent": 100,
    "randomizeRates": true,
    "randomRangePercent": 20,
    "stopAtRatioEnabled": true,
    "stopAtRatio": 2,
    "postStopAction": "idle"
  }
}
```
