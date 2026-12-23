# 0030: Weather, to-do and world clock Bits

## Decision

- **Three Bits, none on by default.** `weather`, `todo` and `world` work on a Bar and as tabs of the Blob, with cards on
  its home tab. Tune can add them to either. The default Bar and Blob stay as they were.
- **Weather from Open-Meteo**, which needs no key and no account. Nothing is asked until mochi.toml has a `place`: then
  its name goes to their search once, and its coordinates, rounded to two decimals (about a kilometre), to their
  forecast every `every`. Coordinates in `place` skip the search. The open look names the source, as their licence
  (CC BY 4.0) asks. Their free service is for non-commercial use, so a paid Mochi would need another arrangement.
- **No new network code.** The Bit asks through `Need::Output` with a URL. The key names what was asked, so an answer
  kept from an earlier place is never shown for the new one. The Output service now asks again after a failed request in
  1, 2, 4 … minutes instead of the full interval, which also helps calendar links after starting offline.
- **Only gzip for web requests.** Windows' `HttpClient` also offers `deflate` by itself, and failed to decode Open-Meteo's
  correct answer in it (`0x80072f8f`, which reads like a TLS error but is not one). Mochi now asks every server for gzip.
- **To-dos in a text file** of their own (`todo.txt`) with their own service, apart from reminders: those are about a
  time, and disappear once dealt with.
- **World clock without a timer of its own.** The Zones service answers once, with each zone's offset and its changes in
  the next 400 days, and then sleeps. The Bit works out the times from the minute tick it shares with every clock.
- **Weather icons are emoji**, which Windows draws in colour and the painter already allows.

## Turned down

- **Finding the place from the IP address or Windows' location.** Both tell somebody where you are without your saying
  so.
- **Syncing to-dos** with Microsoft To Do or others: it needs sign-in, and an account is what Mochi promises not to want.
