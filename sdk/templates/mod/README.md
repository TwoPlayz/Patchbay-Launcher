# {{title}}

Says hello when the game starts. Players read this text before they install the mod, so tell them
what it does and what its settings are for.

## Building

```
patchbay build     compiles the mod and checks it
patchbay run       starts the game with it
patchbay pack      makes the .patchbay file for players
```

Files in a folder `content` become part of the package. The mod class reads them with
`ReadContentText("words.txt")` or `ReadContentBytes`. For files the mod writes itself there are
`WriteDataText`, `WriteDataBytes`, `ReadDataText` and `ReadDataBytes`; they are kept when the mod is
updated. Mods run in a sandbox, so other files, programs and `HttpClient` are not possible. For the internet
there is `Internet`, with the sites listed in patchbay.toml.

The game cannot create classes of a mod, so do not derive any from `MonoBehaviour`. `Events.Update`
and `StartCoroutine` of the mod class do the same.
