# 0039: The Keyboard Bit looks, and asks the window in front to switch

## Decision

- **The service looks at the layout every 300 ms, only while the Bit shows.** A look is two calls (the list of layouts and
  the layout of the thread being typed in) and nothing is drawn unless the answer changed. Names are read once per change
  of the list.
- **Switching posts `WM_INPUTLANGCHANGEREQUEST` to the window being typed in,** as Windows' own switcher does. While that
  is one of Mochi's, such as the Bit's popover, the app behind it is asked as well.
- **`keyboard.next`, `keyboard.previous` and `keyboard.use`** run in the controller, so a shortcut works without the Bit.

## Turned down

Tried with a switch each way (Windows build 26300) while listening:

- **Waiting for news of a change.** Windows sends `WM_INPUTLANGCHANGE` only to the window being typed in. No shell hook
  message came, and nothing changed under `Software\Microsoft\CTF`, `Keyboard Layout` or `Control Panel\International`.
- **`ITfInputProcessorProfileMgr::ActivateProfile` for the session.** It succeeds, but changed only the calling program.
- **Following Win+Space with the keyboard hook.** It would miss Alt+Shift set another way, apps that switch themselves
  and Windows' own list.

## Limits

- A program running as administrator does not take the request; the command says so.
- Several input methods of one language share a handle, so they count as one.
