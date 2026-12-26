# Scheduling `splatno run-due`

`splatno run-due` runs whatever is due and exits: first it creates drafts
from recurring templates, then the daily backup (once per UTC day, only if a
backup folder is set), so the backup includes the new drafts. Then it lists
invoices that are overdue or due today or tomorrow (`payments: ...` lines)
and the tax and insurance deadlines of the next 7 days from the obligations
watchdog (`obligations: <kind> for <period> due <date> [amount]` lines, where
`<kind>` is a code such as `social_advance`, `health_advance` or
`tax_return_electronic`). Deadlines are listed only after the obligation
settings have been saved (Settings → Odvody a daně), and the flat-tax
registration deadline only in the flat-tax regime; listing never fails the run.
Last it downloads new movements of connected bank accounts (at most once an hour
per account, see [bank-sync.md](bank-sync.md)): the keychain may ask for
permission and wait without a limit, and nothing else should wait with it. The
next backup includes those movements. Running it more often than needed is
harmless, so schedule it once or twice a day. The desktop app does the same work
on start, which catches up after days the computer was off, and shows the
overdue and soon-due invoices as a system notification.

Use the absolute path of the binary in every scheduler: none of them uses
your shell's `PATH`. The examples use `/usr/local/bin/splatno`,
`/Applications/Splatno.app/Contents/MacOS/splatno` and
`C:\Program Files\Splatno\splatno.exe`; replace them with yours (`which
splatno` or `where splatno`). Add `--db PATH` if your database is not in the
default data folder.

`run-due` prints what it did; it exits non-zero if a step failed, which every
scheduler below records.

## Bank sync and the keychain

Only if a Fio account is connected: the scheduled run reads its token from the
system keychain, so it must run as your user while the keychain is unlocked.
Otherwise the bank step fails with `keychain_unavailable` or `keychain_locked`,
the other steps still run, and the run exits non-zero.

- **Linux:** use the systemd user timer below. A cron job usually has no
  desktop session, so it cannot reach the Secret Service. If the keyring is
  locked, the system shows its unlock prompt and `run-due` waits until you
  answer it: there is no time limit. The backup is done by then.
- **macOS:** the CLI is a different program from the app, so macOS may ask for
  access on the first scheduled run and again after an update. A refused or
  impossible prompt is `keychain_locked`.
- **Windows:** run the task as your own user.

This has not been tested on real systems yet.

## Linux: systemd user timer (recommended for laptops)

With `Persistent=true`, systemd starts a missed run as soon as the computer is
on again (systemd.timer(5),
<https://www.freedesktop.org/software/systemd/man/latest/systemd.timer.html>).

`~/.config/systemd/user/splatno-run-due.service`:

```ini
[Unit]
Description=Splatno scheduled work (drafts, backup, bank)

[Service]
Type=oneshot
ExecStart=/usr/local/bin/splatno run-due
```

`~/.config/systemd/user/splatno-run-due.timer`:

```ini
[Unit]
Description=Run Splatno scheduled work daily

[Timer]
OnCalendar=*-*-* 09:15
Persistent=true

[Install]
WantedBy=timers.target
```

```sh
systemctl --user daemon-reload
systemctl --user enable --now splatno-run-due.timer
systemctl --user list-timers splatno-run-due.timer   # next run
journalctl --user -u splatno-run-due.service         # output of past runs
```

## Linux: cron

cron skips runs while the computer is off (crontab(5)), so prefer the timer
above on a laptop. `crontab -e`:

```cron
15 9 * * * /usr/local/bin/splatno run-due >> "$HOME/.local/state/splatno-run-due.log" 2>&1
```

## macOS: launchd

`~/Library/LaunchAgents/cz.splatno.run-due.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>cz.splatno.run-due</string>
    <key>ProgramArguments</key>
    <array>
        <string>/Applications/Splatno.app/Contents/MacOS/splatno</string>
        <string>run-due</string>
    </array>
    <key>StartCalendarInterval</key>
    <dict>
        <key>Hour</key>
        <integer>9</integer>
        <key>Minute</key>
        <integer>15</integer>
    </dict>
    <key>StandardOutPath</key>
    <string>/tmp/splatno-run-due.log</string>
    <key>StandardErrorPath</key>
    <string>/tmp/splatno-run-due.log</string>
</dict>
</plist>
```

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/cz.splatno.run-due.plist
launchctl kickstart gui/$(id -u)/cz.splatno.run-due     # run once now to test
launchctl bootout gui/$(id -u)/cz.splatno.run-due       # remove
```

A `StartCalendarInterval` job that was missed while the Mac slept runs when
it wakes (launchd.plist(5)). If the backup folder is on an external disk or
in a cloud folder, macOS may ask once to allow access for `splatno`.

## Windows: Task Scheduler

In PowerShell (no administrator rights needed for your own user):

```powershell
$action   = New-ScheduledTaskAction -Execute "C:\Program Files\Splatno\splatno.exe" -Argument "run-due"
$trigger  = New-ScheduledTaskTrigger -Daily -At 09:15
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable
Register-ScheduledTask -TaskName "Splatno run-due" -Action $action -Trigger $trigger -Settings $settings
```

`-StartWhenAvailable` runs a missed start as soon as possible
([Microsoft docs, New-ScheduledTaskSettingsSet](https://learn.microsoft.com/powershell/module/scheduledtasks/new-scheduledtasksettingsset)).
Test and inspect it with:

```powershell
Start-ScheduledTask -TaskName "Splatno run-due"
Get-ScheduledTaskInfo -TaskName "Splatno run-due"     # LastTaskResult 0 = success
Unregister-ScheduledTask -TaskName "Splatno run-due"  # remove
```

The same with `schtasks` (without the catch-up setting):

```bat
schtasks /Create /TN "Splatno run-due" /SC DAILY /ST 09:15 /TR "\"C:\Program Files\Splatno\splatno.exe\" run-due"
```

The task briefly opens a console window while it runs.
