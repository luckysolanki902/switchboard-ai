<div align="center">
  <a href="docs/BRANDING.md"><img src="src-tauri/icons/128x128@2x.png" width="96" height="96" alt="Switchboard AI brand assets"></a>
  <h1>Switchboard AI</h1>
  <p>A desktop profile manager for <strong>Codex</strong>, <strong>Claude Desktop</strong> and, on macOS, <strong>Antigravity</strong> and <strong>Grok Build</strong>.</p>
  <p><a href="#install-with-codex-or-claude">Install with Codex or Claude</a> · <a href="#build-from-source">Build from source</a> · <a href="#usage-resets-and-subscription-expiry">Usage and resets</a> · <a href="#platform-support">Platform support</a> · <a href="docs/TESTING.md">Testing</a></p>
</div>

<p align="center">
  <img src="docs/images/workspace.webp" width="920" alt="Home with a combined seven-day chart, six profiles across four apps and a full-height Codex pane showing usage limits and reset dates.">
</p>
<p align="center"><sub>The screenshots use sample profiles, activity and dates. Select a profile to see its usage alongside the combined chart.</sub></p>

> **Development preview.** The previews use sample profiles. Real-account isolation, single sign-on, and browser callbacks still need verification. Use disposable accounts when testing additional profiles.

## A place for each profile

- **Start with the apps you already use.** Switchboard detects installed apps and gives each original app its own **Open** action.
- **Make profiles easy to recognize.** Choose **New profile**. The menu beside the name lists installed apps that support profiles. Choose one of ten colors below the name. Changing apps keeps the name and any color you picked.

- **Keep your 1.x profiles.** On macOS, profiles you added in Switchboard 1.x appear automatically and open with their existing folders, sign-ins and sessions. The 1.x data stays where it is, so keep `~/Library/Application Support/Switchboard`.

<details>
<summary>See the profile editor</summary>

<p align="center">
  <img src="docs/images/profile-editor.webp" width="458" alt="The app dropdown beside the profile name, with ten icon colors below.">
</p>
<p align="center"><sub><strong>Profile editor</strong> · Renaming a saved profile keeps its current app and color.</sub></p>

</details>

### Signing in to an additional Claude profile

1. Open the new Claude profile from Switchboard. Enter the intended account’s email address and choose **Continue with email**. Skip **Continue with Google** for this setup.
2. Follow the [emailed sign-in instructions](https://support.claude.com/en/articles/13189465-log-in-to-your-claude-account). If your organization requires SSO, follow its policy.
3. Check the account shown in each Claude window before starting work. If the sign-in returns to the wrong window, stop and check both accounts.

Email sign-in helps you choose the intended address. The browser or operating system can still send a callback to a different window. Switchboard cannot guarantee account separation.

### Keep Claude Code history on macOS

Reopen the **same saved profile** after an update or sign-in. If it is hidden or archived, use **Hidden → Show profile** or **Archive → Restore**. Creating another profile with the same name gives it a new folder. Switchboard warns before you do that.

Open **Troubleshooting** in the dashboard sidebar or use the **?** button when the sidebar is collapsed. Choose a managed Claude profile to compare backup files with local Desktop records. The check works while Claude is running and does not read transcript contents. A match tells you that an entry exists on disk. Claude still controls what appears in its sidebar.

You can also open **… → Session history** on a profile. Finish your work and quit Claude before backing up or restoring.

1. **Before signing out or updating**, choose **Back up**. Check the saved and skipped counts.
2. **If sessions are missing afterward**, verify the account and workspace in the original profile, quit Claude, then choose **Restore missing**. Open that profile again and check Code. Existing records stay in place.

<p align="center">
  <img src="docs/images/claude-history.webp" width="560" alt="Troubleshooting with four sample backups, three matching Desktop records and separate backup and restore controls.">
</p>

Backups are manual and contain unencrypted transcripts that can include secrets. This feature requires the original profile folders and a single recognized account and workspace. It excludes Chat, Cowork, terminal-only sessions and linked 1.x profiles. See [storage, cleanup and recovery limits](docs/CLAUDE-HISTORY.md).

## Usage, resets and subscription expiry

Turn on **Local activity** once to see the last seven days across visible profiles. It starts off. Choose a profile tab, or use the searchable picker when there are more than five profiles or the tabs run out of room. Details appear beside the dashboard in wide windows and inline in smaller ones.

| App | What the dashboard can show | What can be missing |
| --- | --- | --- |
| Codex | Local token estimates, session days and the latest reported usage windows | A report can contain only a weekly window or no limits. Older sessions and usage on other devices can be absent. |
| Claude | Claude Code activity and, on macOS, reported five-hour and weekly limits | Claude Desktop sign-in alone supplies no limit report. Either window can be absent. |
| Antigravity and Grok Build (Cursor) | Local conversation updates for the app or editor | Conversation timestamps give no token or remaining quota information. |

**Claude limits on macOS.** Select the Claude profile and choose **Connect Claude Code**. Start a new Terminal session or copy the command into your project. Only the new session uses Switchboard’s status line. Global settings and running sessions stay unchanged. The [first eligible response](https://code.claude.com/docs/en/statusline#rate-limit-usage) can populate a report and uses your normal allowance. Switchboard sends no prompt.

<p align="center">
  <img src="docs/images/claude-usage.webp" width="692" alt="Sample Claude Code activity with five-hour and weekly percentages, distinct reset and report times, and a manually saved subscription date.">
</p>

- **Resets** apply to individual usage windows. **Reported** tells you when Switchboard’s source recorded the figures. Times use your local time zone. Each window disappears at its reset until a new report arrives. Missing data means the allowance is unknown. Check the provider’s usage page for current limits.
- **Subscription expiry** is a manual calendar date for each Claude or Codex profile. Choose **Add date**, then select the saved date to edit or clear it. Switchboard does not fetch billing or renewal dates, infer expiry from a reset, or track sign-in expiration.
- **Privacy and accuracy** depend on the local folder. Logs can contain chat text. Switchboard processes them locally for counters and timestamps, keeps activity totals in memory and stores only percentages and timestamps for Claude limit reports. Multiple sign-ins can contribute to the same folder. See [data sources, storage and limitations](docs/LOCAL-USAGE.md).

## macOS menu bar

Switchboard runs in the macOS menu bar without a Dock icon. Closing the window keeps it available. Choose **Open Switchboard** from the menu bar to bring the dashboard back, or **Quit Switchboard** to exit. If the menu cannot start, Switchboard opens a regular window with a Dock icon so you can still reach it.

Open profiles directly from the menu. Turn on **Open at Login** there or in the workspace sidebar to start with the window hidden.

<p align="center">
  <img src="docs/images/menu-bar.webp" width="395" alt="Illustrated macOS menu with Personal, Work, and Side project groups for Codex and Claude, plus a direct Open at Login checkbox.">
</p>
<p align="center"><sub><strong>Menu bar preview</strong> · Illustration of grouped profiles and Open at Login.</sub></p>

### Dock shortcuts

For an additional profile, choose **… → Create shortcut**. Finder reveals a launcher with the profile’s vendor logo. All four apps use the selected profile color as the background behind the logo. Drag that launcher to the app side of the Dock to pin it. Running apps use their own Dock icons. [Apple’s Dock guide](https://support.apple.com/guide/mac-help/mh35859/mac)

## Platform support

| Platform | Current scope |
| --- | --- |
| **macOS** | Primary development platform. Original app activation, additional profile launch paths, shortcuts, and the menu bar have been exercised with disposable fixtures. |
| **Windows** | Codex additional profiles are experimental. Claude stays available as an original app when detected. Additional Claude profiles are disabled. |
| **Linux** | Experimental adapters for supported Codex and Claude desktop packages. Interactive desktop and account tests are pending. |

## Install with Codex or Claude

Copy this prompt into Codex or Claude Code on the Mac where you want to install Switchboard AI.

```text
Install and open Switchboard AI from https://github.com/luckysolanki902/switchboard-ai
on this Mac. Use a fresh checkout and follow its README.

1. Check for Git, Node.js 22 (with npm), stable Rust (with Cargo), and the Xcode
   Command Line Tools. Use official sources for missing prerequisites and pause
   if macOS needs my approval to install a system tool.
2. Clone https://github.com/luckysolanki902/switchboard-ai.git into a new folder.
   Run npm ci, then npm run tauri build -- --bundles app.
3. Verify the local .app bundle, copy it to ~/Applications, and open
   ~/Applications/Switchboard AI.app. Preserve an existing installation and
   its profile data. If the destination exists, stop before replacing it.
4. Confirm the Switchboard AI workspace opened and tell me where it is
   installed. Leave any existing Claude and Codex windows and sessions alone.
```

### Install manually on macOS

Install [Node.js 22](https://nodejs.org/), [stable Rust](https://www.rust-lang.org/tools/install), and the [macOS prerequisites for Tauri](https://v2.tauri.app/start/prerequisites/). Run these commands from a directory where you want to keep the checkout.

```sh
(
set -e
git clone https://github.com/luckysolanki902/switchboard-ai.git
cd switchboard-ai
npm ci
npm run tauri build -- --bundles app

bundle="src-tauri/target/release/bundle/macos/Switchboard AI.app"
destination="$HOME/Applications/Switchboard AI.app"
if [ -e "$destination" ] || [ -L "$destination" ]; then
  printf 'Switchboard AI already exists at %s\n' "$destination"
  exit 1
fi
codesign --force --sign - "$bundle"
codesign --verify --deep --strict "$bundle"
mkdir -p "$HOME/Applications"
ditto "$bundle" "$destination"
open "$destination"
)
```

The app is signed locally for this Mac. Install supported desktop apps from their vendors.

## Build from source

Install Node.js 22, stable Rust, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system. Install supported desktop apps separately.

```sh
git clone https://github.com/luckysolanki902/switchboard-ai.git
cd switchboard-ai
npm ci
npm run tauri dev
```

Run the frontend build and Rust suite before opening a pull request.

```sh
npm run build
node --test scripts/test-activity.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

## How launches work

Switchboard stores named profiles and labels locally. Additional profiles get their own app data paths, which the vendor apps can choose to honor. A removed profile keeps its data for restoration.

On macOS, **Grok Build** also recognizes an upgraded `Cursor.app`. **Antigravity** prefers the standalone app and uses Antigravity IDE when the standalone app is absent. The app requests profile-specific home and user data folders. For Grok Build and Antigravity IDE it also requests a separate extensions folder. Editor sign-in, macOS Keychain access and vendor behavior still need testing with disposable accounts. [Google documents shared local sign-in](https://antigravity.google/docs/install/). Do not rely on these settings for account isolation.

On macOS, Switchboard verifies the vendor bundle before launch. It can bring an original process it started back to the foreground after a restart when its recorded process identity still matches. Vendor apps control sign-in, credential stores, and which windows receive callbacks. The [compatibility test plan](docs/TESTING.md) documents the fixture coverage and the steps required before publishing signed installers.

<sub>Built with Tauri, Rust, and TypeScript. <a href="docs/BRANDING.md">Switchboard AI logos and icons</a> · Switchboard AI is an independent project. All product names and logos belong to their respective owners.</sub>
