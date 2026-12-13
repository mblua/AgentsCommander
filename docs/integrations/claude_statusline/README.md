# Claude Code status line

Install [`statusline.sh`](statusline.sh) so Claude Code shows context usage and subscription limits, and AgentsCommander can display the remaining seven-day quota.

## Install

Copy the script byte-for-byte to `<workspace>/.ac/default.claude/statusline.sh`. With Claude's Config folder set to `.claude`, AC copies this workspace template into each replica as `.claude/statusline.sh` on spawn, unless a higher-priority profile or OS template wins. See [config seeding](../../features/config-seed.md) for precedence.

Merge this entry into `<workspace>/.ac/default.claude/settings.local.json`, preserving your other settings:

```json
{
  "statusLine": {
    "type": "command",
    "command": "bash \"${CLAUDE_PROJECT_DIR:-.}/.claude/statusline.sh\""
  }
}
```

This matches [the RTK settings mirror](../rtk/claude/settings.local.json). For an existing replica, copy the script into its `.claude/` folder and merge the entry into its `.claude/settings.local.json`, or respawn it to apply the selected template. Updating a staging copy alone does not update the workspace template or running replicas.

## Output and quota

Ignoring ANSI colors, a populated status line looks like:

```text
Opus 5.5 · high | ctx 12% | 5h -- | 7d 90% ↻Mon 12:00
```

The `7d N%` segment reports **used** quota from `rate_limits.seven_day.used_percentage`. Its format lets AC find the Claude subscription's remaining seven-day quota: AC's default Claude pattern, `CLAUDE_WEEKLY_QUOTA_REGEX`, captures the used percentage, and the quota display computes `100 - used`. Thus `7d 28%` means 72% remaining.

The pattern in [profile-utils.ts](../../../src/shared/profile-utils.ts) is:

```regex
(?:^|[ |])7d (\d{1,3})%
```

The conversion is in [agent-quota.ts](../../../src/sidebar/components/agent-quota.ts). If Claude omits the seven-day limit, the script omits the segment; it does not invent a quota reading.

## Dependencies and behavior

Run the script with Bash (Git Bash on Windows) and Node on PATH. It reads JSON from stdin and needs no Git, jq or external date command.

The row shows the model, optional effort and all three usage values. Percentages round down. Missing, null or false percentages display `--`. A measured zero displays `0%`. Reset times use the local clock in 24-hour format, with a weekday for the weekly limit.

With `{}` the script prints ` | ctx -- | 5h -- | 7d --`. Malformed JSON or invalid percentages produce empty stdout, one diagnostic on stderr and a nonzero exit.

Upgrade AC before installing this template so the context badge recognizes the new row. AC uses your saved context pattern. Exception: a Claude agent whose saved value is exactly the pre-#5932 suggested pattern is read with the current one. The saved text is unchanged. Any edit is used as written.
