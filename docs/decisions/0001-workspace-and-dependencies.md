# 0001: Cargo workspace, one dependency, unsafe in one crate

## Decision

- A Cargo workspace: `app` (mochi.exe and its roles) plus `core/mochi-core`, `core/mochi-windows`,
  `core/mochi-glaze` and `core/mochi-ui`. Separate crates rebuild faster than PixelPerch's single crate.
- Dependency direction: `mochi-core` and `mochi-glaze` depend on nothing; `mochi-ui` on both; `mochi-windows` on
  `mochi-core` and `mochi-glaze`; `app` on all four. Platform-free logic stays testable without Windows APIs.
- The only third-party code is Microsoft's `windows` crate (0.62) and its `windows-numerics`. `windows-sys` was
  not enough: it has no WinRT, and composition is WinRT.
- `unsafe_code = "forbid"` for the whole workspace, overridden only in `mochi-windows`, which also denies
  `unsafe_op_in_unsafe_fn`: every unsafe call sits in its own `unsafe` block.
- Release profile: `opt-level = "s"`, LTO, one codegen unit, `panic = "abort"`, stripped. mochi.exe is 0.37 MB.
  With `abort`, a panic never unwinds, so recovery after a crash is Bounce's job (0005), not destructors'.
- The application manifest (per-monitor DPI v2, `asInvoker`, UIAccess switch) is embedded by `app/build.rs` with
  linker flags, so there is no resource-compiler dependency.

## Notes

- `windows` 0.101 is current on crates.io; this code was written and tested against 0.62. Upgrading is its own
  change. One known gap in 0.62: no way to build an `IReference<Vector2>`, so springs animate `Size.X` and
  `Size.Y` separately (0002).
- Let-chains in `app` need Rust 1.88, which sets `rust-version`.

## Turned down

- One crate with a folder per feature: simpler, but every change rebuilds everything.
- `embed-resource`/`winres` for the manifest: an extra build dependency for what two linker flags do.
