<div align="center">
  <img src="src-tauri/icons/128x128.png" width="84" height="84" alt="">
  <h1>Switchboard AI</h1>
  <p>A desktop profile manager for <strong>Codex</strong> and <strong>Claude Desktop</strong>.</p>
  <p><a href="#install-with-codex-or-claude">Install with Codex or Claude</a> · <a href="#build-from-source">Build from source</a> · <a href="#platform-support">Platform support</a> · <a href="docs/TESTING.md">Testing</a></p>
</div>

<p align="center">
  <img src="docs/images/workspace.webp" width="920" alt="Switchboard AI workspace showing sample Personal, Work, and Side project profiles. The two Work and Side project rows in each group share their provider logo on different backgrounds.">
</p>
<p align="center"><sub><strong>Workspace</strong> · Rendered from the app with sample profiles. Personal uses the original app icon. Work and Side project keep the provider logo on different backgrounds.</sub></p>

> **Development preview.** The previews use sample profiles. Real-account isolation, single sign-on, and browser callbacks still need verification. Use disposable accounts when testing additional profiles.

## A place for each profile

- **Start with the apps you already use.** Switchboard detects installed apps and gives each original app its own **Open** action.
- **Make profiles easy to recognize.** Name and color additional profiles, create shortcuts, and hide or restore profiles as your workspace changes.

<details>
<summary>See the profile editor</summary>

<p align="center">
  <img src="docs/images/profile-editor.webp" width="520" alt="Codex profile editor with the Original icon selected for Personal and a row of color swatches.">
</p>
<p align="center"><sub><strong>Profile editor</strong> · Choose Original or switch to a color in the same control.</sub></p>

</details>

## macOS menu bar

Open a profile in one click or turn on **Open at Login** directly from the menu or the workspace toolbar.

<p align="center">
  <img src="docs/images/menu-bar.webp" width="395" alt="Illustrated macOS menu with Personal, Work, and Side project groups for Codex and Claude, plus a direct Open at Login checkbox.">
</p>
<p align="center"><sub><strong>Menu bar preview</strong> · The same sample profiles and colors, plus direct access to Open at Login.</sub></p>

### Dock shortcuts

For an additional profile, choose **… → Create shortcut**. Finder reveals a launcher with the profile’s vendor logo and selected background color. Drag that launcher to the app side of the Dock to pin it. The running Claude and Codex apps use their own Dock icons. [Apple’s Dock guide](https://support.apple.com/guide/mac-help/mh35859/mac)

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

The app is signed locally for this Mac. Install Codex or Claude Desktop from its vendor if you want an existing app to appear in the workspace.

## Build from source

Install Node.js 22, stable Rust, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system. Install Codex or Claude Desktop separately.

```sh
git clone https://github.com/luckysolanki902/switchboard-ai.git
cd switchboard-ai
npm ci
npm run tauri dev
```

Run the frontend build and Rust suite before opening a pull request.

```sh
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

## How launches work

Switchboard stores named profiles and labels locally. Additional profiles get their own app data paths, which the vendor apps can choose to honor. A removed profile keeps its data for restoration.

On macOS, Switchboard verifies the vendor bundle before launch. It can bring an original process it started back to the foreground after a restart when its recorded process identity still matches. Vendor apps control sign-in, credential stores, and which windows receive callbacks. The [compatibility test plan](docs/TESTING.md) documents the fixture coverage and the steps required before publishing signed installers.

<sub>Built with Tauri, Rust, and TypeScript. Switchboard AI is an independent project. Codex and Claude are trademarks of their respective owners.</sub>
