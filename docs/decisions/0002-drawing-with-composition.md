# 0002: Draw with Windows.UI.Composition

## Decision

Surfaces are borderless, always-on-top, non-activating windows created with `WS_EX_NOREDIRECTIONBITMAP`, so they
have no GDI surface at all. A `DesktopWindowTarget` (via `ICompositorDesktopInterop`) hosts a composition visual
tree (`mochi-windows/src/composition.rs`, `Glass`):

- a container visual anchored at its top centre, clipped by a `CompositionRoundedRectangleGeometry`;
- inside it, a sprite with the host backdrop brush (the blurred desktop behind the window; needs
  `DWMWA_USE_HOSTBACKDROPBRUSH`) and a sprite with the Glaze tint;
- expression animations bind the clip's size to the visual's size and its corner radius to
  `Min(radius, height / 2)`, so a pill and a rounded panel are the same shape;
- opening and closing start spring animations on `Size.X`, `Size.Y` and `radius`. Windows runs them; Mochi does
  no work per frame. With animations switched off in Windows settings (`SPI_GETCLIENTAREAANIMATION`), the shape
  jumps instead.

Geometry (sizes per state and scale, host window placement) is pure code in `mochi-ui/src/blob.rs`, tested at
100%, 125%, 150% and 200%, and on a screen at negative coordinates.

## Results

- The Blob draws as a blurred, tinted pill at rest and as a rounded panel when open; checked on screenshots, with
  text behind it visibly blurred.
- Start to first composed frame: 20–38 ms (release build).
- Idle: 1.2 MB private working set, 0.000% processor over 30 s, with and without the keyboard hook
  ([footprint](../footprint.md)).

## Limits found

- The window covers the open size (440×188 DIPs at the top centre) all the time, and clicks on its transparent
  part do not reach the windows below. Phase 1 must shrink the window, or its input region, to the current shape.
- The Blob goes on the main screen only, and follows DPI changes of that screen. Real 150% and 200% screens and
  mixed-scale setups were not tried on hardware; only the geometry is tested at those scales.
- `windows` 0.62 cannot build an `IReference<Vector2>`, so the size spring is two scalar springs. They share
  damping and period, so they move together.
- Not observed yet: how the host backdrop looks with transparency effects off or in battery saver. Windows
  documents a fallback; check it before phase 1's Glaze work.

## Turned down

- Direct2D into a layered window (`UpdateLayeredWindow`): Mochi would redraw every animation frame on the
  processor.
- `DWMWA_SYSTEMBACKDROP_TYPE` (Mica/Acrylic for the whole window): only rectangles, no animated shape.
- `CreateBackdropBrush`: blurs only Mochi's own visuals, not the desktop behind the window.
