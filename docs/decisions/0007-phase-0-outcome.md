# 0007: Phase 0 outcome

## Decision

Go on with phase 1 as planned. None of the roadmap's fallbacks apply.

| Roadmap question | Result | Fallback needed |
| --- | --- | --- |
| Does the taskbar always return? | 20/20 forced crashes (0005) | No |
| Can Win be caught reliably? | Yes, with Start suppressed and Win+key shortcuts intact; not inside elevated windows (0003, 0004) | No |
| Can Alt+Tab be caught reliably? | Yes, with Windows' switcher suppressed; not inside elevated windows | No |
| Is idle memory under 25 MB? | 1.2 MB private working set with the Blob and the hook (0002) | No |

## Carry into phase 1

- Shrink the Blob's window or its input region to the current shape (0002).
- Hide the taskbar after the Bar is on screen, since it adds about 630 ms at start (0005).
- Nothing slow ever runs on the keyboard hook thread (0003).
- Before the alpha: run the UIAccess experiment with administrator rights, and the elevated-window typing check
  with a person at the keyboard (0004).
- Try real 150% and 200% screens and a mixed-scale pair; only the geometry is tested at those scales so far.
