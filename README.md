<div align="center">
  <img src="src-tauri/icons/128x128.png" width="84" height="84" alt="">
  <h1>Switchboard AI</h1>
  <p>A desktop profile manager for <strong>Codex</strong> and <strong>Claude Desktop</strong>.</p>
  <p><a href="#build-from-source">Build from source</a> · <a href="#platform-support">Platform support</a> · <a href="docs/TESTING.md">Testing</a></p>
</div>

<p align="center">
  <img src="docs/images/workspace.png" width="1040" alt="Switchboard AI showing existing Codex and Claude apps alongside color-coded profiles for Studio, Personal, Research, and Writing">
</p>

> **Development preview.** The screens show sample profiles. Real-account isolation, single sign-on, and browser callbacks still need verification. Use disposable accounts when testing additional profiles.

## A place for each profile

- **Start with the apps you already use.** Switchboard detects installed apps and gives each original app its own **Open** action.
- **Make profiles easy to recognize.** Name and color additional profiles, create shortcuts, and hide or restore profiles as your workspace changes.

<details>
<summary>See the profile editor</summary>

<p align="center">
  <img src="docs/images/profile-editor.png" width="445" alt="The Add a Codex profile dialog showing the sample name Side projects and six icon colors">
</p>

</details>

## macOS menu bar

Open a profile in one click, browse hidden profiles, or open Settings to turn on **Open at Login**.

<p align="center">
  <img src="docs/images/menu-bar.png" width="355" alt="Illustration of the Switchboard menu bar grouping Codex Main and Codex Studio above Claude Personal and Claude Work">
</p>

<p align="center"><sub>Menu illustration with fictional profile names.</sub></p>

## Platform support

| Platform | Current scope |
| --- | --- |
| **macOS** | Primary development platform. Original app activation, additional profile launch paths, shortcuts, and the menu bar have been exercised with disposable fixtures. |
| **Windows** | Codex additional profiles are experimental. Claude stays available as an original app when detected. Additional Claude profiles are disabled. |
| **Linux** | Experimental adapters for supported Codex and Claude desktop packages. Interactive desktop and account tests are pending. |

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
