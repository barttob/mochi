# 0019: Pings: Windows' notification listener, a signed identity package, peeks in the Blob

## Decision

- **Pings reads notifications through Windows' own `UserNotificationListener`** (`mochi_windows::notifications`),
  in the Pings service (`services/pings/`), which runs only while a pings Bit is on screen. It lists the toasts in
  Windows' notification centre (app, title, text, arrival), dismisses one or all
  (`RemoveNotification` for each, see the known limits), and asks Windows once for access (`RequestAccessAsync`, answered in Settings › Privacy &
  security › Notifications).
  - The service runs a message loop on its own thread (a single-threaded apartment, as the access request wants a
    UI thread); the access answer and change notes only wake that loop.
  - `NotificationChanged` fails to register for this desktop app, so the service reads the list every 2 s while it
    runs, and sends a state only when it differs.
  - History merges each read: notifications still there keep their id, gone ones become history, at most `keep`
    are kept, matched across runs by app, Windows id and arrival time. With `save` the history is kept in
    `pings.bin`, encrypted for the user (DPAPI); rules (`quiet`, `hide`) always in `pings.txt`.
- **A small identity package** (`tools/fresh/identity.rs`): a package with external location named
  `MochiShell.Identity`, holding only Mochi's picture (0033) and its manifest (capabilities `runFullTrust`,
  `unvirtualizedResources`, `userNotificationListener`; `AppListEntry="none"`), and an `<msix>` element in
  mochi.exe's manifest that ties the exe to it.
  - Mochi writes the .msix itself (a plain ZIP with stored entries, its block map and content types), so building
    one needs no SDK: `mochi identity pack FILE`.
  - `scripts/release.ps1 -Certificate <thumbprint>` builds with the certificate's subject as publisher
    (`MOCHI_IDENTITY_PUBLISHER`), packs, signs with signtool and builds again with the signed package embedded
    (`MOCHI_IDENTITY_PACKAGE`). Without a certificate the release carries no package, and says so.
  - `mochi install` registers the embedded package for the install folder (per user, no administrator rights) and
    never fails because of it; uninstall removes it. `mochi identity` shows the state; `identity register
    [--package FILE]` and `identity remove` are for development.
- **Login codes** (`mochi_core::pings::login_code`): 4 to 8 digits (or two groups of 3 or 4), or 5 to 10 capitals
  and digits, in a text that mentions a code in one of several languages; times, dates, amounts, years and phone
  numbers are not codes. The list and the peek get a Copy button (`text.copy`).
- **Quiet:** the Bit decides peeks. A manual switch, `quiet_hours`, a focus session's focus phase and a fullscreen
  app (Windows' `SHQueryUserNotificationState`, read when a state is sent) each stop them. Focus comes from the
  Timers Bit through a new `Bit::focusing`, which the controller turns into `Event::Focus` for every Bit.
- **A button inside a button takes its own clicks** (`Laid::hit_at` returns the innermost hit), so a peek's Copy
  button works although the peek itself opens its tab.

## Found

- On build 26300 an unpackaged, unelevated process can read notifications: `GetAccessStatus` is Allowed and the
  list comes back in about 16 ms. So Pings tries the listener with or without identity, and reports "needs the
  identity package" only when reading fails without it. Builds or policies that require identity need the package.
- One read costs about 3–4 ms of processor time (14–18 ms wall, the first about 30 ms) with 2 toasts: about 0.02 % on
  8 cores at one read every 2 s. `busy()` takes 35 µs.
- **Unsigned packages cannot give mochi.exe identity.** Windows 11's unsigned packages need the publisher
  `OID.2.25.311729368913984317654407730594956997722=1`, and with exactly that attribute in the exe's `<msix>`
  element Windows refuses to start the exe ("The msix publisher must be valid according to MSIX packaging rules",
  SideBySide). Other OIDs, values and lengths start fine. Unsigned packages with an executable also need
  administrator rights. So the default publisher is `CN=Mochi Shell`, and identity needs a signed package.
- **Per-user registration needs a certificate the machine trusts.** A self-signed certificate in
  `CurrentUser\TrustedPeople` is refused (0x800B0109); in `LocalMachine\TrustedPeople` (one administrator step) it
  works. Real users need a release signed by a certificate from a trusted authority (Azure Trusted Signing or a
  code-signing certificate), which this project does not have yet.

## Turned down

- **Reading `wpndatabase.db`** (Windows' notification database, readable by the user, and Mochi already has a SQLite
  reader): undocumented, read-only (no dismissing), and the listener works.
- **Unsigned or self-signed packages for users:** the first cannot work (above), the second would change machine
  trust.
- **A background task for `UserNotificationChangedTrigger`:** needs COM activation registered in the package;
  polling costs less than that machinery is worth now.
- **Hiding Windows' own banners:** there is no public switch; Settings › System › Notifications turns them off per
  app while keeping them in the notification centre, which is what Pings reads.

## Limits

- The signed release flow is written but has not run with a real certificate; `release.ps1` was checked in Windows
  PowerShell 5.1 only.
- Clicking a notification opens its app (`shell:AppsFolder\<id>`), not the notification's own target: the listener
  does not give its launch arguments.
- Notifications without app information (Windows shows some) have no app to give a rule, and group under "Other".
- Peeks come from the Bit only when Pings is a Blob tab; on a Bar it lists and counts.
- Do not disturb set in the open look lasts until mochi.toml is applied again.
- A notification that arrives and goes within one read (2 s) is never seen.
- "Clear all" first used `ClearNotifications`, and was reported not to work in an install without identity. It now
  calls `RemoveNotification` for each one, which removed three test toasts live, without identity, and left the others.
- Not tried live: an access request answered in Settings, and whether identity makes `NotificationChanged` work.

## Measured

| Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- |
| `shell`, `[blob] bits = ["pings", "timers"]`, 3 notifications | 18.8 MB | 0.047 % | 2.50 MB | 383 ms |

## Checked on the desktop

Main screen at 100 %, build 26300, with the test certificate trusted in `LocalMachine\TrustedPeople` for the test
and removed afterwards:
- `mochi identity pack` made a package `makeappx unpack` read; signed with signtool, `mochi identity register
  --package` registered it for `target\debug` without administrator rights, and `mochi identity` from that folder
  said "has package identity".
- With `[blob] bits = ["pings", "timers"]`, a toast sent from PowerShell ("Your verification code is 482913")
  peeked in the Blob as `Windows PowerShell · Mochi test · ⧉ 482913`, and the Pings tab listed it grouped by app
  with its Copy button, beside the notifications already in Windows' centre (one without app information, under
  "Other"; an older one with its date).
- With do not disturb on (`bit.pings.quiet`), the same toast did not peek.
- `mochi identity remove`, run from the exe that had identity, removed the package but ended its own process
  (Windows ends a package's processes as it removes it). Removal from a process with identity (the uninstaller run
  from the Apps entry) is therefore handed to a hidden PowerShell that removes the package after 3 s; that path has
  not been run live (it needs the test certificate trusted again).
