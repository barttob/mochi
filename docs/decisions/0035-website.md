# 0035: The website is one static page in this repository

## Decision

- **`site/` is the website**: one page, one stylesheet and one small script, with no framework and no build step.
  GitHub Pages serves it at `https://barttob.github.io/mochi/`, so its links to its own files are relative.
- **It loads nothing from elsewhere** and has no analytics or cookies, as Mochi itself promises. Fonts come from
  `assets/fonts`, pictures from `docs/screenshots`; `uv run assets/site.py` makes both.
- **A push to `dev` that changes `site/` publishes it** (`.github/workflows/site.yml`). `ci.yml` skips pushes that change
  only `site/`, so a corrected word makes no preview and no release (0034).
- **The page's Bar shows the flavours.** Their colours, radii and gaps in `site/style.css` are copied from
  `core/mochi-core/src/flavour.rs` and the palette rules; change them together.

## Turned down

- **Publishing from `main`.** Correcting the page would wait for a release.

## Limits

- The page can be ahead of the released version, so it must describe only what is released.
- The `github-pages` environment must allow the branch `dev`; by default it allows only the default branch.
