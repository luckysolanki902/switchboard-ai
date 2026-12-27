# Native compatibility test plan

Do not use production accounts or an existing user profile for these tests. Use a clean OS user or disposable VM and two disposable accounts. Capture application versions, OS version, install channel, and test date with each result. Never record credentials, cookies, callback URLs, or tokens.

## macOS: Claude and ChatGPT/Codex

1. Record the app version and verify the ordinary vendor app has a known signed-in account. Verify the existing app row is shown, edit its local display label, and confirm the vendor data remains unchanged. Create two additional Switchboard profiles with different names and colors and create both shortcuts.
2. Open profile A and sign in to disposable account A. Check the active account and record which window receives the callback. Repeat for B without closing A. Confirm the accounts shown in both windows, including after switching focus and restarting both windows.
3. Repeat using each relevant authentication method (email, browser SSO, enterprise SSO where applicable). Test a vendor URL/deep link while both instances are running. Record the recipient; stop if it lands in an unintended account.
4. With filesystem and network monitoring appropriate to the test machine, inspect writes and credential-store use without collecting secrets. Check the vendor's default data directory, Keychain, child process environment, profile directories, settings, plugins, and helper processes. Repeat after a vendor update.
5. Open the existing app through Switchboard while both managed instances are running. Verify the app activates the expected original account. Test shortcut identity, Dock behavior, opening a shortcut twice, manager restart, app update, missing app, and a running profile that is hidden or removed and restored. Never delete a live profile directory.

## Windows and Linux

Run the manager CI on native hosted runners, then test an isolated interactive machine. Confirm official installer/package identity, install paths, supported launch arguments, single-instance behavior, external browser and SSO callback routing, credential stores, and update behavior before calling any native launch adapter reliable. Windows Claude remains disabled because of reported misrouting and ignored flags. On Windows test Microsoft Store/MSIX separately from other install channels. On Linux test the vendor-supported Debian/Ubuntu beta separately from community repackaging. Do not register or change default URL handlers as a workaround without a reviewed design.

## macOS setup and menu

1. Build and install the app bundle under a distinct identity in a disposable macOS user. Check cold startup, the tray icon, grouped profile rows, show/hide, window close/reopen, Settings, and Quit. Check that the menu shows the Claude and Codex logos for both existing apps and newly created profiles, including on macOS 27.
2. Enable Open at Login, verify the OS registration points at the installed bundle, then sign out and back in to the disposable user. Verify the menu appears with the workspace hidden. Disable the preference and repeat login to confirm the registration was removed.
3. Check that Switchboard stays out of the Dock with the workspace open, minimized or closed. Use **Open Switchboard** to show the workspace and verify that opening the installed bundle again reuses the same process. If menu setup fails, the window and Dock icon must remain available.
4. In **Troubleshooting**, test one and multiple Claude profiles with Local activity off. Confirm the counts follow the selection, updating the status makes no writes and backup and restore stay disabled while Claude is running. Collapse the sidebar and repeat with the **?** button in the toolbar.

## Current evidence

On macOS, Switchboard's own profile creation, rename, hide, removal, restore and shortcut generation were exercised without starting either vendor app. Rust unit tests cover metadata persistence, validation, recovery compatibility, shortcut quoting, and distinct launch paths. A Debian 12 ARM64 Docker container compiled the Linux code and passed ten tests on an earlier revision, including concurrent fake processes, `.desktop` generation, and a `gio` launch of a fake manager. A Linux-hosted x86-64 Windows cross-compilation check passed. This was not a graphical session or a vendor-app test. No vendor-account, callback, real simultaneous-session, or Windows runtime test has been performed. Passing tests here do not establish account isolation or compatibility.

The macOS tests check bundle identity and reject unsigned bundles. A regression test checks that the existing app command requests ordinary vendor startup without managed profile overrides. The managed launch test confirms an archived profile cannot start through the shared launcher. The installed vendor bundles were checked read-only against their expected signing teams during earlier development.

The macOS Rust suite includes a deterministic simulated race in which another process creates Codex settings while Switchboard is preparing its initial configuration. The existing settings are preserved. This does not verify vendor sign-in or account isolation.

A packaged debug build on macOS 27.0.1 confirmed that the native tray menu received valid 16-point bitmaps and explicit image visibility for the existing and added rows for both vendors. The Settings dialog was also checked in the packaged app using disposable profile data.

For disposable UI smoke tests, debug builds accept an absolute `SWITCHBOARD_TEST_DATA_DIR` path to an isolated profile store. Existing apps still use their usual local activity sources. Leave **Local activity** off unless you are in a disposable OS account with synthetic data. Release builds ignore this override.

The manual Package installers workflow builds a DMG, an NSIS installer, and a Debian package. It stores them as workflow artifacts for installation testing. Publish release assets only after signing, installation, startup at login, coexistence and callback checks pass.

## Original app recovery on macOS

On macOS 27.0.1, a disposable AppKit bundle ran in three roles at once. One instance used an additional profile’s data path, one opened independently, and one started through Switchboard’s original-app launcher. A separate controller process recovered the recorded original and brought it forward. A stale record pointed at the additional instance’s PID was rejected, and a new default instance opened. The generated shortcut delivered the selected profile ID to a recorder. A separate run with dummy inherited path variables verified the scrubbed launch fallback.

Run the fixture from a logged-in macOS desktop with Xcode command line tools. Start from a terminal without vendor profile or credential variables.

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml original_and_managed_launches -- --ignored
```

To exercise the scrubbed fallback, prefix the command with `SWITCHBOARD_EXPECT_SCRUBBED_LAUNCH=1 CODEX_HOME=/unused-switchboard-test`.
