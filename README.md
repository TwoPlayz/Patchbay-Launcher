# Patchbay

Patchbay is a mod platform for the PC game STAGE TOUR, made by fans. Players install mods with a launcher and
start the game with them; a normal start from Steam stays the unchanged game. Authors write mods in C# and
get told about most mistakes before the game starts.

Patchbay has nothing to do with the makers of the game. They have neither approved nor tested it.

## State

Version 0.1, in development.

- It runs in the real game: loading mods, patches, the events for songs, notes and scores, and the Mods menu.
- **[The Patchbay website](https://twoplayz.github.io/PatchbaySite/)**: download, all mods, and help
- [Download the newest version](https://github.com/TwoPlayz/Patchbay-Launcher/releases/latest). `Patchbay.exe` is all
  you need to play. `Patchbay-Dev.zip` is for people who make mods. Both are for 64-bit Windows and STAGE TOUR from
  Steam. You can also [build it yourself](#building-it-yourself).
- The list of mods is online: [patchbay-mods](https://github.com/TwoPlayz/patchbay-mods). GitHub Pages holds the
  list, GitHub Releases hold the files. It was made from the [template](registry-template) here.
- Nobody has tested real parties yet. Playing with friends was only tested in a simulation.
- A licence has not been chosen yet.

## Guides

- [docs/PLAYERS.md](docs/PLAYERS.md): install, add mods, play with friends, remove it again
- [docs/MODDING.md](docs/MODDING.md): make a mod, from nothing to a file for others
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how the parts work together, for people who change Patchbay
- [examples](examples): three small mods
- [patchbay-mods](https://github.com/TwoPlayz/patchbay-mods): submit a mod
- [registry-template](registry-template): start a registry of your own

## Building it yourself

You need 64-bit Windows and [Rust](https://rustup.rs) 1.90 or newer with the C++ build tools of Visual Studio. You do
not need the game.

1. Get the .NET SDK. The script puts it into the folder `.dotnet` of this repository. It tells you what it
   downloads and asks first. It also looks for Rust. With `-Build` it compiles everything for development.

   ```
   powershell -ExecutionPolicy Bypass -File scripts\setup.ps1
   ```

2. Make the program for players in `dist\Patchbay`:

   ```
   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
   ```

Start `Patchbay.exe` there. It contains everything players need. The other files are for authors, whose program is
`tools\patchbay.exe`. `scripts\release.ps1` makes the two files of a release, `Patchbay.exe` and `Patchbay-Dev.zip`.

Tests: `cargo test`, and `.dotnet\dotnet.exe run --project managed\Patchbay.Tests`. GitHub runs them for every
change. It also makes the releases, see [docs/RELEASING.md](docs/RELEASING.md).

If you want to change what Patchbay does in the game, make `StageTour.dll`, a C# view of your whole game. We may not
give it away, because it is made from the game. [managed/StageTour.txt](managed/StageTour.txt) only names what
Patchbay uses already.

```
cargo build --release
target\release\patchbay.exe bindings
```

The second command puts `version.dll` and `patchbay.ini` into the folder of the game and starts the game for a
moment, without a window. Then it shows where `StageTour.dll` is. Copy it to `.dev\StageTour.dll`, where
`managed\Patchbay.Game` looks for it. `target\release\patchbay.exe uninstall` takes the two files out of the game again.

## What it never does

- It changes no file of the game. It adds `version.dll` and `patchbay.ini` next to the game, and removes them
  again when you ask.
- It does not help anybody in the rankings. In every game you start with "Play", Patchbay blocks the game's
  score upload and the achievements, also if all mods are off. Scores are saved on your computer as always.
- It does not surprise strangers. Patchbay switches off the search for matches with them. Parties with
  friends work.
- It unlocks no paid content and takes no songs out of the game.
- It does not hide from the game.
- It gives away nothing that belongs to the game.
- It lets no mod out of the game. Mods run in a sandbox. They can change the game, but they cannot open your
  files, start programs or reach anything else on your PC. A mod can only use the internet for the sites it
  lists, and you see them before you install it. Patchbay reads the whole code of a mod to make sure of it. How
  that works, and what it cannot promise, is in [ARCHITECTURE](docs/ARCHITECTURE.md#sandbox).
