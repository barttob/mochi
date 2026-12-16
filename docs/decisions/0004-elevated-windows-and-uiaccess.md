# 0004: Windows of programs running as administrator

## Decision

Accept the gaps for now: Mochi runs at medium integrity, as the user. Fix them later with a signed UIAccess build
installed in Program Files, which `scripts/uiaccess.ps1` sets up for testing. `mochi elevated` lists what fails
against every window of a more trusted process; `--activate` also brings each one to the front and injects a key,
and `--watch-seconds N` counts the keys the hook sees per window in front while a person types.

## Results

Against Task Manager (high integrity), from Mochi at medium integrity without UIAccess:

| Operation | Result |
| --- | --- |
| Read its integrity level | allowed (`high`) |
| Post or send `WM_NULL` | allowed |
| `SetWindowPos` without changes | **blocked**, access denied |
| Live preview (`DwmRegisterThumbnail`) | allowed |
| Bring to front (`SetForegroundWindow`) | allowed |
| Keys injected while it is in front | **blocked**: hook saw 0/2 |
| Injected Win tap while it is in front | **blocked**: not caught, so the Blob test could not run |
| Close it (`WM_CLOSE` from PowerShell at medium) | **blocked** |

A UIAccess build (`MOCHI_UIACCESS=1`) that is not signed and not in a secure folder refuses to start: "The requested
operation requires elevation" from a shell, "A referral was returned from the server" from `Start-Process`.

## Consequences

- Flip and Spread can show and switch to elevated windows, but Snap cannot move or resize them.
- Keys pressed while an elevated window has focus go to Windows, not Mochi: Windows' own Alt+Tab and Start appear
  there, as the project description expects.

## Still to run

- `mochi elevated --watch-seconds 30` with a person typing into an elevated window, to confirm that real (not
  injected) keys do not reach the hook.
- `scripts/uiaccess.ps1` from an elevated PowerShell, then the same watch from the installed copy, to confirm
  UIAccess closes the gap. This needs administrator rights this session did not have.
