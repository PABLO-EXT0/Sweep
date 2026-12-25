# Releasing

Run **Actions, Sweep release, Run workflow** on `main`.

- `publish` unticked, or any pull request: builds unsigned packages for Linux
  and Android. Nothing is signed.
- `publish` ticked: after the builds, the `release` job stops at **Review
  deployments**. Only that job sees the signing secrets and the feed's deploy
  key.

Once approved it signs the packages, creates the release `sweep-v<version>` and
commits `latest.json` to the `feed` branch, which the app reads at
`https://raw.githubusercontent.com/PABLO-EXT0/Sweep/refs/heads/feed/latest.json`.
The first release takes the version in `src-tauri/tauri.conf.json`; later ones
add one to the patch number.

The `release` environment (the owner as required reviewer, no admin bypass,
`main` only), its secrets and the lock on the `feed` branch are already set up.
The `feed` branch is made by the first release, never by hand. The job refuses
to publish if any of that protection is missing, or if `main` has moved on since
the run started.

Before approving, read what changed in `.github/` and `scripts/` since the last
release: the approved job runs what the commit says, with the secrets.
