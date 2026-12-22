# Reviewing a pull request

The workflow "Files" has made sure that only maintainers touch more than `authors.toml` and the files
of mods. If it is green, the workflow "Check" is the real one, and has made sure that the hash is
right, that the author may use this id, that the mod follows the technical rules, stays in the
sandbox, and works with a known build of the game. The rest needs a person.

If a pull request changes `.github`, green checks prove nothing: it may have brought its own.

## Every pull request

- [ ] It changes only files of the author's own mods. Changes to `.github`, `reviewed.toml`,
      `advisories`, `games` and other people's lines in `authors.toml` come from maintainers only.
- [ ] A new name in `authors.toml` does not pretend to be somebody else.
- [ ] Neither do the names in the line "New" of the summary. Players see those, not the id, and
      anybody can write anything there. Look closely at a line with "ATTENTION".
- [ ] Name, description and readme say what the mod does, and are fit for everybody.
- [ ] No unlocks, achievements, leaderboards or music of others.
- [ ] If the summary says "It connects to", the mod needs every one of these sites for what it does, and they
      belong to who the readme says. Look at each letter of the names. Be careful with sites where anybody can
      collect or leave data, and with a site that an update adds.

## Before adding a hash to `reviewed.toml`

"Reviewed" tells players that a person has read this version. Read it completely, not only what
changed since the last one, unless you read that one yourself.

- [ ] The source is public, and you built it or opened the DLL in a decompiler. A public source
      alone proves nothing about the DLL.
- [ ] You know what every library in the package is for, and it is the original.
- [ ] It does what the readme says, and changes no scores or settings of the game without saying so.
- [ ] It sends to its sites only what they need, and nothing about the player or friends that the readme does
      not name.
- [ ] Nothing is hidden: no code in pictures or texts, no names put together from pieces. Look twice at
      everything that hands a text of the mod to the game: the sandbox knows the game only by names.
- [ ] The hash is the one from the pull request.

Do not run a mod to find out whether it is harmful. If you want to try it, use a computer or a
virtual machine without anything of value.

## If something is wrong with a published mod

1. `patchbay registry advisory <id> "<versions>" --severity critical --reason "..."` and merge it
   at once. Clients refuse to start these versions after their next look at the registry.
2. Remove its hashes from `reviewed.toml`.
3. Tell the author. If the account may have been taken over, write `zoe = {}` in `authors.toml` first:
   then nobody can submit mods of `zoe`. Do not remove the line: it keeps the name taken.
