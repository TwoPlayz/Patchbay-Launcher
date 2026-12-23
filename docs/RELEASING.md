# Releases

GitHub makes the releases, with `.github/workflows/release.yml`. A release has two files: `Patchbay.exe` for players
and `Patchbay-Dev.zip` for people who make mods.

## Make a release

1. Raise the version in these three files, then run `cargo check`, which brings `Cargo.lock` up to date:
   - `Cargo.toml`
   - `managed/Directory.Build.props`
   - `sdk/Patchbay.Sdk.Generator/Patchbay.Sdk.Generator.csproj`
2. Write `docs/releases/<version>.md`. This text appears next to the download.
3. Push to `main`.

If there is no release with this version yet, GitHub compiles and tests everything and publishes it. After every
other push it does nothing. You can also start it by hand: on GitHub under Actions, "Release", "Run workflow".

If a step fails, nothing is published. Correct the mistake and push again, or choose "Re-run failed jobs" if it was
not your fault.

To try the files first, run `scripts\release.ps1`. It puts them into `.dev\release` and publishes nothing.

To take a release back: `gh release delete v<version> --cleanup-tag`. Without `--cleanup-tag` a later release with
this version would still belong to the old commit. The next push to `main` makes the release again if the version and
its text are still there.

## When `managed/StageTour.txt` has to be made again

One part of Patchbay is compiled against a C# view of the game. GitHub does not have the game, so it uses this list of
the names that Patchbay needs. Make the list again:

- when "Check" on GitHub says that something of the game does not exist (`CS0117`, `CS0234`, `CS1061` and similar).
  Then `managed/Patchbay.Game` or an example mod uses something new.
- after an update of the game

This needs a computer with the game and `.dev\StageTour.dll`, see [README](../README.md#building-it-yourself):

```
powershell -ExecutionPolicy Bypass -File scripts\reference.ps1
```

It also proves that the result is the same as with the whole game. Commit the changed file.