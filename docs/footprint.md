# Footprint

Measurements of `mochi.exe` against the budgets in [ROADMAP.md](../ROADMAP.md#rules-for-every-change). Rows are
appended by `scripts/measure.ps1 -Record`; keep measurement notes above the table.

- **Memory**: private working set (Task Manager's "Memory" column), sampled after the process has been idle.
- **Processor**: average over the sample, as a share of all logical processors.
- **Start**: process creation to the first composed frame, as reported by `mochi.exe` itself.

The first Pocket run was measured with a game running beside it. Pocket adds one sleeping thread and reads
`pocket.txt` at start-up. The first Puff run includes the volume keyboard hook, whose thread wakes every 5 s
to check the hook and reinstalls it every 30 s (decision 0003).

| Date | Commit | Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- | --- | --- |
| 2026-12-16 | 051ad42-dirty | `shell` | 1.2 MB | 0.000 % | 0.37 MB | 37 ms |
| 2026-12-16 | 051ad42-dirty | `blob` | 1.2 MB | 0.000 % | 0.37 MB | 32 ms |
| 2026-12-16 | edd4bd1-dirty | `shell` | 14.6 MB | 0.010 % | 0.94 MB | 353 ms |
| 2026-12-16 | 6713994-dirty | `shell` (defaults: Bar and Blob) | 15.3 MB | 0.018 % | 1.03 MB | 377 ms |
| 2026-12-16 | 6713994-dirty | `shell` (defaults: Bar, Blob with Media, Calendar, Timers, Clipboard) | 15.5 MB | 0.010 % | 1.21 MB | 398 ms |
| 2026-12-16 | 4d0994a-dirty | `shell` (defaults: Bar, Blob with Media, Calendar, Timers, Clipboard, Pocket) | 15.9 MB | 0.010 % | 1.28 MB | 710 ms |
| 2026-12-17 | 4d0994a-dirty | `shell` (defaults: Bar, Blob with five tabs, Puff with the volume keys) | 16.3 MB | 0.026 % | 1.34 MB | 583 ms |
| 2026-12-23 | 35965c8-dirty | `shell` (defaults: Bar with tasks, tray and status on two screens, Blob with home, Puff, Pop, Flip, Box, Spread, Snap) | 27.5 MB | 0.036 % | 3.41 MB | 910 ms |
| 2026-12-24 | 663bcd4 | `shell` (defaults, two screens) | 29.7 MB | 0.044 % | 3.96 MB | 1032 ms |
| 2026-12-24 | 663bcd4 | `shell` (defaults, two screens, second run) | 30.1 MB | 0.055 % | 3.96 MB | 1087 ms |
