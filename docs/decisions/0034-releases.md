# 0034: Every merge to main is a release

## Decision

- **Work happens on `dev`; `main` holds what is released.** A push to `main` that passes the checks publishes the next
  version (`.github/workflows/ci.yml`). A push to `dev` publishes a preview installer and removes the previous one.
- **Versions count themselves** (`scripts/version.ps1`). Cargo.toml names the series, the tags say what is out: 0.1.0,
  then 0.1.1, 0.1.2. A new series starts by changing Cargo.toml, for example to 0.2.0. CI writes the version into its
  own copy before building and commits nothing back, so a release never causes another push.
- **Previews are `0.1.2-preview.<run>`**, which sorts after 0.1.1 and before 0.1.2, so someone on a preview is offered
  the release that follows it. Updates never offer a preview: the feed is the latest full release.
- **Commit subjects are the release notes**, on the release page and, the newest three, in Tune. A subject that starts with
  `Internal: ` is left out: it is for changes nobody using Mochi would notice, such as tests, CI or the website.
- **GitHub signs the update manifest.** The key is the secret `MOCHI_UPDATE_KEY` of the `release` environment, which must
  allow only the branch `main`. Only the signing step sees it. `mochi release copy-key` puts it on the clipboard, marked
  so that clipboard histories skip it. The original stays in `%USERPROFILE%\.mochi-release` (0014).
- **The C runtime is in mochi.exe** (`.cargo/config.toml`). Up to 0.2.0 it needed `VCRUNTIME140.dll`, which comes with
  other programs and not with Windows, so on a PC without it neither the setup nor Mochi started. CI looks for it.
- **`mochi release sign` refuses a key other than the one built into Mochi**, since installed copies would refuse the
  update.

## Turned down

- **Signing on the maintainer's PC.** Safer, since the key never leaves it, but each merge would wait for a script to be
  run by hand.
- **Committing the version back to `main`.** It would need a token that may push there, and `dev` would fall behind
  after each release.

## Limits

- Whoever controls the GitHub account, or gets code into `main`, can publish an update that Mochi trusts.
- Changing the key needs a release signed with the old key that carries the new public one, and `sign` refuses that
  today.
- The setup program has no code signing certificate, so SmartScreen may warn, and releases carry no identity package
  (0019).
- When several merges arrive while a release runs, GitHub keeps only the newest waiting; one release then holds them all.
