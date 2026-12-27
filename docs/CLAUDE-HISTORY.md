# Claude Desktop Code history on macOS

## Which profile to open

A profile has a stable ID. Switchboard uses that ID for the Claude Desktop data folder and Claude Code configuration folder. [Claude Code stores session history under its configuration directory](https://code.claude.com/docs/en/settings). Renaming, hiding, archiving or restoring an existing profile preserves its ID. Recreating the same name or running a separate preview build can point at different folders even if the same person signs in. Switchboard never merges histories by display name.

Use the original profile and verify the Claude account and workspace. In Code, check the session filters and [archived sessions](https://code.claude.com/docs/en/desktop) before attempting recovery. This feature cannot verify which account is signed in.

## Check a profile without interrupting work

Choose **Troubleshooting** at the bottom of the dashboard sidebar, or **?** in the toolbar if the sidebar is collapsed. Select the saved Claude profile. This works with **Local activity** off.

- **Backups** counts local backup files for the profile’s current account and workspace folders. **Matching Desktop records** counts those with a corresponding Desktop entry. The check looks at file names and metadata. It does not read the conversation, validate its transcript or verify visibility in Claude.
- If entries match but appear missing, finish your work, quit Claude, then reopen the same saved profile from Switchboard. Check Code and Archived. You can stay signed in.
- Use **Check again** to refresh the status. Backup and restore are disabled while Claude Desktop is running. Opening Troubleshooting never starts or stops Claude.

## Make a local backup

1. Finish your work and quit Claude Desktop. Stop any terminal work using that profile before making changes.
2. In Switchboard, open the saved Claude profile’s **… → Session history** menu and choose **Back up**.
3. Check how many sessions were saved. Missing or unsupported records can be skipped. A conflict means a file could not be read, verified or safely written. Keep the original profile and check available disk space.
4. Repeat before changing accounts, signing out or updating. No scheduled or background copy runs. The **Local activity** switch is independent of this command.

The command matches a local Desktop Code entry to a transcript by ID and project folder. It saves a small set of fields including title, project path, identifiers and timestamps plus a byte-for-byte copy of the transcript. A later backup can extend a saved session when the existing transcript is an exact prefix. A shorter or divergent transcript cannot replace it. A missing session stays in the backup even if it has since been deleted in Claude.

## Restore missing sessions

After signing back in with the same account and workspace, open Code once in the same profile, verify the account and quit Claude. Choose **… → Session history → Restore missing**. Reopen the saved profile to check the Code list.

- Switchboard checks the profile ID and the pair of account and workspace folder IDs. It refuses an ambiguous layout. Folder IDs alone cannot guarantee account identity.
- It restores missing transcripts first, then missing Desktop records. It leaves existing files intact, including newer turns. If an operation is interrupted, run it again with Claude closed. Restoring all missing sessions may also bring back previously deleted sessions.
- No sign-in files, session permission grants, connector configuration or separate tool artifacts are restored. Some attachments, tool results or session-specific preferences may be unavailable.

## Privacy and limits

Backups stay in `~/Library/Application Support/ai.switchboard.desktop/claude-history/<profile UUID>/`. Each local file is readable and writable by its owner only. **The backup is unencrypted.** Transcripts can include chat text, tool output, source code and secrets. Keep these files out of commits and shared folders. To retire a backup, quit Switchboard and move only the intended backup folder under `claude-history` to the Trash. Leave `native-profiles` in place.

The feature covers Switchboard-created Claude profiles with one recognizable local Desktop Code account and workspace. It does not import browser chats, Cowork tasks, cloud sessions, terminal-only logs, the original Claude app or linked 1.x profiles. It supports matching local Code records up to 2 MiB and transcripts up to 128 MiB with standard project folder names. Changes in Claude’s on-disk format can prevent a match. A successful file restore cannot guarantee a particular Claude version will display the entry.

After a managed launch or reporting setup, Switchboard remembers which profile directories it initialized. If an expected folder disappears it stops before starting with an empty replacement. The guard cannot identify a folder that disappeared before it was first recorded. If the entire profile, account folders or application data were removed, recover the original folders from a separate Mac backup first. Keep the same Switchboard application identity when upgrading.
