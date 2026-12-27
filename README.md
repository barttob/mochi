# Mochi Shell's website

The page at <https://barttob.github.io/mochi/>. A push to this branch that changes `site/` publishes it. Mochi itself is
on the branches [`dev`](https://github.com/barttob/mochi/tree/dev) and
[`main`](https://github.com/barttob/mochi/tree/main); never merge this branch with them.

- Describe only what is in the latest release, as that is what the page's button downloads.
- `site/style.css` copies the flavours' colours, corners and gaps from Mochi's `core/mochi-core/src/flavour.rs`.
- `uv run make.py ../mochi` makes `site/pictures`, `site/fonts` and the icon from a checkout of Mochi, here `../mochi`.

To have both at hand, run `git worktree add ../mochi-website website` in Mochi's folder.
