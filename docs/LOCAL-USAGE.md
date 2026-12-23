# Local usage

Turn **Local activity** on once in the sidebar or choose **Enable** on Home. This is an opt-in for all visible profiles, including profiles you add later. A fresh installation starts with it off. Switchboard stores just the preference in `activity.json` in its own app data directory. Disabling the switch clears the summary cache, skips queued reads and drops the results of any in-progress read. The native command also checks the preference before and after reading.

Home combines the last seven local dates. The chart counts each active day once across reporting profiles. Session days count each session on each day it was active. Token counts, session days and conversations last updated are distinct measures. Missing reports stay unknown. Select a tab or a row to inspect one profile. With more than five profiles, or when labels no longer fit, use the searchable picker. A window at least 1180 logical pixels wide keeps the combined chart visible alongside the full-height profile pane. Narrower windows use inline details. **Open** is a separate launch action.

Switchboard reads one source at a time. Home and the provider views only use the profiles in their respective scopes. Search filters the list. The Hidden and Archive views clear the summary cache. Readings refresh on entry, on request, and after five minutes in a focused workspace or when returning to it. Closing the window can leave Switchboard running in the menu bar. Activity totals stay in memory. The optional Claude Code integration stores the latest numeric limit report per profile. Manually entered subscription dates are also stored locally.

For Codex and Claude the selected folder determines the data source. For existing apps the sources are the default `~/.codex` and `~/.claude` folders. Managed profiles use their own `codex-home` or `claude-code` folders. Switchboard does not fall back to the original folder for a managed profile. Multiple sign-ins can contribute to one folder. The displayed figures cannot confirm account identity, establish account separation or calculate a bill.

Log files also contain conversation data. The reader streams bounded chunks in memory to find usage records, extracts numeric counters and timestamps, and discards other fields. It never sends logs to the webview, stores a copy, requests account credentials, starts a vendor app or calls a provider API. Only aggregate activity and limit snapshots reach the dashboard. Select **Show sessions** for daily counts when both metrics are available. A session active on two days can count on each day. Missing days have no reported value.

Select a profile to see each reported usage window, the percentages used and left, the reset date and the time of the last report. Times use the local time zone. Reports can lag current usage. Each window disappears when it resets. Activity totals alone cannot establish a remaining allowance.

The reset date belongs to the usage window. For a subscription renewal or paid access end date, check [ChatGPT billing](https://help.openai.com/en/articles/9039756-managing-billing-for-chatgpt-and-the-api-platform) or [Claude billing](https://support.claude.com/en/articles/8325617-cancel-your-pro-max-or-ultra-subscription) through the service where you subscribed. Switchboard does not read billing data, sign-in tokens or credentials.

## Codex

The reader checks the seven most recent local creation-date folders in `sessions/YYYY/MM/DD`. It reads `token_count` events in rollout files. It calculates the change in each file’s cumulative token total, groups positive changes by local day and counts each active file once per day. Switchboard uses the latest valid window reports for the default Codex limit. Some [Codex plans](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) or local reports may show only one window. Check usage in Codex for current figures. Truncated files use the first complete event as a baseline. Archived files, older resumed sessions, inherited history and changed formats can affect these estimates.

For account-wide data, the [Codex App Server](https://learn.chatgpt.com/docs/app-server) documents `account/rateLimits/read` and `account/usage/read`. A future integration would need a client scoped to the intended account. This preview stays local and never makes those requests. The optional `expiresAt` on a one-time reset credit belongs to that credit alone.

To bound work the reader considers up to 1,024 directory entries, 256 files, 1 GiB total, 128 MiB per file and one million lines. Skips due to size or missing data can produce partial results. The **Partial data** label signals known gaps. It is possible for a complete-looking week to omit activity from another client or home folder.

## Claude Code

Switchboard can read the optional `stats-cache.json` in the selected Claude Code configuration folder. Daily session counts and estimated tokens cover local activity. This cache can lag, omit days or count tokens differently across Claude Code versions. It cannot establish which Claude Desktop account is active or how much of a subscription remains.

If the cache supplies no activity for the last seven local days, the reader can scan [Claude Code session files](https://code.claude.com/docs/en/how-claude-code-works) in `projects/<project>/*.jsonl`. Lines pass through a temporary in-memory buffer. Only assistant event type, time and numeric input, output and cache counters are parsed into fields. Chat text and IDs are discarded. The dashboard receives daily totals only. Each file with measured activity counts once per local day.

These estimates are partial. Switchboard samples up to 64 recent files and 512 MiB total, with at most 128 MiB per file, skips links and oversized lines, and treats nearby matching counters as possible updates to the same response. Distinct responses can share counters and repeated updates may still be counted. No estimates from session files are added to cached totals.

### Connect Claude Code on macOS

Select a Claude profile, then **Connect Claude Code**. Choose **Start in Terminal** to launch a new interactive session in a separate working folder under Switchboard’s app data, or **Copy command** and run it from your project. The launcher sends no prompt. It uses [session-scoped settings](https://code.claude.com/docs/en/cli-reference) for just this invocation. It leaves global settings, other status lines and running sessions unchanged. In this one session Switchboard replaces the usual status line. Use a normal Claude Code launch to go back to your usual renderer.

The new session uses the matching Claude configuration folder. The launcher does not inherit API key or OAuth token overrides and may need sign-in. For an additional Claude profile, choose **Continue with email** and skip **Continue with Google** when prompted. Follow any required organization SSO policy. Verify which account received the sign-in before using it. [Claude sign-in options](https://support.claude.com/en/articles/13189465-log-in-to-your-claude-account)

The [Claude Code status line](https://code.claude.com/docs/en/statusline#rate-limit-usage) usually needs one model response before it includes limit data. A response consumes your usual allowance. Either window can be omitted. A missing window is never calculated from local tokens.

The built-in helper receives status input on standard input, ignores unrelated fields and writes only the capture time, percentages and reset timestamps to `claude-limits-main.json` or `claude-limits-<profile UUID>.json` in Switchboard’s private app data. The capture time describes a local report. It does not guarantee that the server was queried then. While the dashboard is visible, the app checks the small reports every 15 seconds. Refresh manually to update all activity. Turning off **Local activity** stops new captures and reads. Existing numeric files remain in the app data folder, and expired windows disappear from the UI. If you move Switchboard, generate the command again.

## Manual subscription expiry

For Claude or Codex, choose **Subscription expiry → Add date** in the profile details. Save a calendar date or click the saved date to update or clear it. Switchboard stores these dates separately in `subscriptions.json` under its own app data directory. Dates belong to the selected profile and are independent of quota resets, sign-in expiry and billing system changes. Each preview has its own storage.

## Optional standalone Claude Code helper for custom status lines

Skip this section if you use **Connect Claude Code**. This separate helper only runs when you explicitly include it in your own status line. Its writes are independent of the Switchboard **Local activity** switch.

Claude Code can supply five-hour and weekly usage in its [status-line JSON](https://code.claude.com/docs/en/statusline). Either window can be absent, including before the first response. The Node 22 helper in `scripts/claude-usage.cjs` accepts this JSON on standard input. Switchboard does not install the wrapper or edit Claude settings.

If you already render a status line, use a Bash wrapper for that command. Replace the three absolute paths below with the paths to Node, this helper, and your existing renderer. Preserve any renderer arguments.

```bash
#!/bin/bash
tee >("/absolute/path/to/node" "/absolute/path/to/claude-usage.cjs") |
  "/absolute/path/to/your-existing-renderer" "$@"
```

The renderer receives its usual input and keeps its standard output. The helper is silent. It writes only the observation time in Unix seconds and each valid window’s numeric `used_percentage` and `resets_at` to `switchboard-usage.json`. It contacts no service and saves no raw input. For subscriptions with no reported windows, use [Settings → Usage](https://support.claude.com/en/articles/11647753-how-do-usage-and-length-limits-work).

The destination must already be a directory. The helper uses `--dir /absolute/path`, then `CLAUDE_CONFIG_DIR`, then `~/.claude`. Use a distinct folder per profile. A snapshot belongs to a folder and does not verify account identity. No valid windows means no write. An earlier snapshot can remain until its reset time, and Switchboard ignores expired windows. Stop using the wrapper to stop updates. Remove only the dedicated snapshot when retiring the integration or changing accounts.

The helper publishes files atomically with private permissions on macOS. It refuses unrelated existing files, links and malformed snapshots. A nonzero exit indicates invalid input or an unavailable destination.

### Try with synthetic data

From the repository root, this example writes only in a fresh disposable folder.

```bash
demo="$(mktemp -d)" || exit 1
node -e 'console.log(JSON.stringify({rate_limits:{five_hour:{used_percentage:12.5,resets_at:Math.floor(Date.now()/1000)+600}}}))' |
  node scripts/claude-usage.cjs --dir "$demo"
cat "$demo/switchboard-usage.json"
```

## Antigravity and Grok Build

Switchboard supports existing and managed desktop profiles for these apps on macOS. Launches check the vendor signature. A managed profile uses `native-profiles/<uuid>/home` as the root for the same metadata paths as a desktop installation. If an editor stores data elsewhere, its profile has no readings. The original home is never used as a fallback. Account sharing can still occur through the vendor. Creating a profile saves its name, color and provider. It does not start the provider or set up a sign-in.

- Antigravity uses the modification date of the main transcript under the [documented local folders](https://antigravity.google/docs/hooks/) for the app, IDE and CLI. It examines up to 2048 entries per product. Live quotas are available in [Settings → Usage](https://antigravity.google/docs/plans/).
- Grok Build recognizes both [Grok Build.app and Cursor.app](https://docs.grok.com/build/agents-window/enterprise/endpoint-security). It checks up to 512 projects and 4096 entries under `~/.cursor/projects/*/agent-transcripts`. Subagent and backup files are excluded. Search for Grok Build or Cursor.
- For both editors, Switchboard reads file metadata only. Each recognized conversation counts once on its latest update day. This date can change when files are copied or synced. Detail views include the recognized conversation count and latest local update. These figures do not imply specific token counts or subscription limits.
- The separate Grok Build terminal reader looks for [usage ledgers](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-shell/src/session/usage_file.rs) under `~/.grok/sessions/*/*/usage.json`. It uses per-turn totals, timestamps and turn numbers, skips duplicate inherited turns and reports incomplete data. It checks up to 4096 entries and 256 recent ledgers, with a maximum of 2 MiB per ledger, 32 MiB combined and 100,000 turn keys. The editor and terminal reader do not share data. For live credit usage, use [Grok Build’s terminal usage command](https://docs.grok.com/build/overview).
