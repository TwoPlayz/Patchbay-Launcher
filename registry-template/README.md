# {{name}}

Mods for STAGE TOUR that you can install with Patchbay. This repository is the
list of them. The mods themselves live with their authors.

This is a fan project. It is not connected to the makers of the game.

## Submitting a mod

1. Make the package: `patchbay pack` writes a `.patchbay` file and prints its SHA-256 hash.
2. Upload the file where it stays available under an `https` address, for example as a release on
   GitHub. Never replace it later.
3. Add a file `mods/<id>/<version>.toml`, for example `mods/zoe.glow/1.0.0.toml`:

   ```toml
   url = "https://github.com/zoe/glow/releases/download/v1.0.0/zoe.glow-1.0.0.patchbay"
   sha256 = "the hash that patchbay pack printed"
   published = "2026-12-21T15:00:00Z"
   ```

4. If this is your first mod, add yourself to `authors.toml`. The check tells you the line to write,
   with the number of your account.
5. Open a pull request. The checks run by themselves and say what has to be changed.

For a new version add another file. Published versions never change. To withdraw one, add
`yanked = true` to its file: nobody gets it any more, but whoever has it keeps it.

If your file cannot be downloaded any more, or only very slowly, its version disappears from the list
until it is back.

## Rules

- Mods work in the player's own game, with friends in private parties, and never on the official
  leaderboards. No achievements, no unlocking of paid content, no songs taken out of the game.
- `patchbay.toml` and the readme say what the mod does. No hidden functions.
- The package contains nothing you may not share.
- A mod may change the game and reach nothing else on the PC: no files but its own, no other programs, no
  native code. The check refuses it otherwise, and there are no exceptions.
- A mod that uses the internet lists its sites under `[internet]` in `patchbay.toml`. The readme says what it
  needs each of them for and what it sends there. Players see the list before they install the mod.

Players install mods into a sandbox. "Checked" means that a program made sure of that, but not that a mod
is any good.

## For maintainers

`REVIEWING.md` is the list for reviews. Before you publish this repository, write your account into
`[maintainers]` in `registry.toml`. The settings it needs on GitHub:

- **Branch protection** for `main`, with these rules switched on:
  - Require a pull request before merging, with an approval and a review from code owners.
  - Dismiss stale pull request approvals when new commits are pushed. Otherwise somebody gets an
    approval for one mod and then submits another.
  - Require status checks to pass before merging: `check` and `files`.
  - Require branches to be up to date before merging. Otherwise a check is about an old state, in
    which a name or a version may still have been free.
  - Do not allow bypassing the above settings. GitHub lets nobody approve a pull request of their
    own, so this needs a second maintainer. Alone, leave it off, and bypass the rules for your own
    pull requests only, after both checks are green.
- **Pages**: publish from GitHub Actions.
- **Environment** `registry`: allow only the branch `main`, and add the secret
  `PATCHBAY_REGISTRY_SECRET_KEY` with the key from `patchbay registry keygen`. Keep the key nowhere else
  online.
- **Actions**: require approval for all outside collaborators, and leave the default permissions of
  the token at "read".
- **Actions, Policies**: GitHub blocks `pull_request_target` in public repositories, and without it the check
  "Files" never starts. Make a policy that allows this event for `.github/workflows/files.yml` alone. That is
  safe there, because the workflow reads a list of names and never touches the files of the pull request.
- `.github/patchbay-release.json`: address and SHA-256 hash of the Patchbay tool the workflows use. The sources of
  Patchbay make this zip file with `scripts\registry-tool.ps1`.

If the workflow "Publish" is red in its last job, the website is up to date, but some versions had to
be left out, mostly because their download is gone. The job `build` names them. Tell the author, or
withdraw the version with `patchbay registry yank`.

Useful commands, all of them run on your own computer too:

```
patchbay registry game                      adds the installed build of the game after an update
patchbay registry build                     checks everything and makes the website, unsigned
patchbay registry serve                     shows it on this computer
patchbay registry verify <address> --key <public key>
patchbay registry advisory zoe.glow "<1.2.0" --severity high --reason "..."
```
