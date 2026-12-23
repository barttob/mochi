# 0031: Graphics card, temperature and drives in the System Bit

## Decision

- **Graphics cards through the graphics kernel** (`D3DKMTQueryStatistics` and `D3DKMTQueryAdapterInfo` in `gdi32`), which
  Task Manager uses too. It works for every maker, without administrator rights, a vendor library or a new dependency.
  A card is as busy as its busiest engine. DXGI names the cards and says when one comes or goes.
- **Drives** through `GetDiskFreeSpaceEx`, looked at every 20 s, and `IOCTL_DISK_PERFORMANCE` for what is read and
  written, on a handle without access rights. Only built-in drives count, the one with Windows first.
- **The Bar stays as it was** (`cpu`, `memory`); `gpu`, `temperature` and `disk` are there for `show`. The open look has
  everything.
- **A card that did nothing since the last sample is not asked for its temperature**, so that a laptop's second card can
  stay asleep.

## Measured

On an RTX 4070 Ti beside Intel UHD 770: 37.2 °C and 2,122 MiB, while `nvidia-smi` said 37.3 °C and 2,114 MiB. Asking one
engine takes about 0.45 ms and the two cards have 28, so a sample took 9.7 ms. Engines that did nothing three times in a
row are now asked at every fifth sample only, which leaves about 3 ms. An engine that starts after a rest shows up to
five samples late (10 s by default).

## Turned down

- **The processor's temperature.** Windows has no call for it. The ACPI thermal zone, which is all it offers, said 28 °C on
  this PC whatever the processor did. Tools that show it install a kernel driver, which needs administrator rights and
  has often been a way in for attackers.
- **Performance counters (PDH)** for the graphics card: one counter per process and engine, hundreds in all, to add up at
  every sample.
