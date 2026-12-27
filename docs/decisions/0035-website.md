# 0035: The website is one static page on a branch of its own

## Decision

- **The branch `website` holds the page** in `site/`, and nothing of Mochi. It is never merged with `dev` or `main`: the
  page changes at its own pace, and must not be ahead of the release its button downloads. Until 0.2.1 it was in `dev`,
  where every new look had to wait for a release or go online too early.
- **One page, one stylesheet and one small script**, with no framework and no build step. GitHub Pages serves it at
  `https://barttob.github.io/mochi/`, so its links to its own files are relative.
- **It loads nothing from elsewhere** and has no analytics or cookies, as Mochi itself promises. Fonts come from
  `assets/fonts`, pictures from `docs/screenshots`; `uv run make.py ../mochi` on that branch makes both.
- **A push to `website` that changes `site/` publishes it** (`.github/workflows/site.yml` there). The branch has no
  `ci.yml`, so a corrected word makes no preview and no release (0034).
- **The page's Bar shows the flavours.** Their colours, radii and gaps in `site/style.css` are copied from
  `core/mochi-core/src/flavour.rs` and the palette rules; change them once the release with the new ones is out.

## Turned down

- **Publishing from `main` or `dev`.** On `main`, correcting the page would wait for a release or cause one. On `dev`, the
  page would show what nobody can download yet.

## Limits

- Nothing checks that the page and the release agree.
- The `github-pages` environment must allow the branch `website`; by default it allows only the default branch.
