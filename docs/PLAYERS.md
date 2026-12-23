# Playing STAGE TOUR with mods

Patchbay installs mods for STAGE TOUR and starts the game with them. If you start the game in Steam as
always, it is the unchanged game.

**The state of things:** this is version 0.1. Nobody has tried a real party with mods yet, so that part of
this guide says how it is meant to work.

## Install

You need Windows, Steam, and STAGE TOUR installed in Steam.

1. Download `Patchbay.exe` of the
   [newest version](https://github.com/TwoPlayz/Patchbay-Launcher/releases/latest). This one file is all you need.
   Put it where it can stay, for example into `C:\Games`. `Patchbay-Dev.zip` is only for people who
   [make mods](MODDING.md).
2. Open it. See [below](#what-windows-may-say) if Windows warns you.
3. Patchbay finds the game and shows you three short pages. On the last one, add Patchbay to the game.

This puts two files next to the game: `version.dll` and `patchbay.ini`. No file of the game is changed.
Everything else that Patchbay needs, it unpacks into its own folder `%LOCALAPPDATA%\Patchbay`, about 80 MB. Your
mods are there too.

If the game folder already has a `version.dll` from another program, Patchbay does not touch it and tells
you. If BepInEx or MelonLoader is installed for the game, remove it first. They do not work together, and
their mods do not work in Patchbay.

### What Windows may say

Patchbay is not signed, so Windows cannot tell who made it.

- **"Windows protected your PC".** Go on only if you got the file from the page of Patchbay itself: click "More
  info", then "Run anyway".
- **A virus scanner takes a file away.** Patchbay loads mods into another program, as harmful programs do too, and
  some scanners do not like that. Patchbay then says that files are missing. Look at the history of the scanner.
- **"Smart App Control"** of Windows 11 can block programs that are not signed, and has no exceptions. Patchbay
  may not work on such a computer.

### Updates of Patchbay

Patchbay looks for a newer version of itself when you open it, and every few hours while it is open. If there is
one, it shows you what is new and asks, but never while the game runs. "Update now" downloads it, puts it in the
place of the old one and opens it. "Later" asks again the next time you open Patchbay. Until then you find the update
on the page "About". If an update does not work, the old version stays, and Patchbay says why. The most common reason
is a folder that belongs to an administrator, such as `C:\Program Files`. Then move `Patchbay.exe` into a folder of
your own. Patchbay gets updates from GitHub, which sees the version you have and, like every website, your internet
address. Nothing else about you is sent.

## Add a mod

Choose an instance, which is a set of mods. At first there is only one. Then:

- **From the list:** click "Manage mods" and then "Add mods", choose a mod and install it. The list comes from
  the internet. If you have the mod already, because another instance uses it, the button says "Add to instance".
  Then nothing is downloaded. "On this PC" shows only these mods.
- **From a file:** click "Manage mods" and then "Add a file", or drop a `.patchbay` file on the window.

Before anything is installed, you see what will change, which other mods come with it and which sites on the
internet a mod connects to. If an update adds a site, you see that too. Patchbay looks into a
mod from a file first, and does not install it if it reaches for something outside of the game. If it cannot do
that yet, for example because it has not looked at the game, it tells you, and looks before the game starts.

If a mod from a file needs another mod that is not in the list, Patchbay tells you which one. Add the file of
that other mod first. If you have it, but it is switched off, switch it on first.

**Mods from the list are always up to date.** Patchbay looks for new versions when you open it and installs them in
all your instances. While the game runs it waits. A few things stay as they are until you decide:

- a mod whose new version connects to more sites on the internet. Patchbay tells you, and "Update" asks you
- a mod of which you chose an older version yourself, on its page under "Versions"
- a mod whose new version your game would not start with

Mods from files are not updated by themselves. Add the newer file in the same way. There is one exception: if
Patchbay refuses a mod and there is a newer file with the same name in the same place, it uses that one and tells
you. If the newer one connects to more sites on the internet, it asks you first.

With "Manage mods" you switch mods on and off, update them and remove them. The settings of a mod stay when you
remove it. A mod that is only there because another one needs it comes and goes with that one. If you added
both yourself, switch off the one that needs the other first, and switch it on last.

Patchbay shows who needs a mod. In lists there is only a symbol, one person or several. Rest the mouse on it, or
open the page of the mod, to see the words:

- **"Only you need it"**: looks, sounds, menus, tools.
- **"Everyone in the party needs it"**: it changes what is played, for example notes, scoring or speed. In
  this guide it is called a lobby mod.

## Instances

An instance is a set of mods with its own settings and saves of these mods. You can have one for every day,
one for parties and one to try things out.

"Instances" is the first page of Patchbay. Click one to choose it. At the right you can play it, manage its mods,
open its log, rename it, copy it, share it and delete it. Deleting also deletes the settings and saves of its
mods. Your scores in the game stay. While the game runs with an instance, you cannot rename or delete it.

Every mod is on your disk only once, also if all your instances use it. Patchbay deletes old versions by itself.
Mods that no instance uses any more stay, so that you can add them again at once. To get rid of them, click
"Delete unused mods" in the settings.

You can share an instance as a text or a file. A friend imports it and gets the same mods. Mods that you
added from a file, your settings and your saves are not part of it.

## Play

Click "Play", or double-click an instance. Patchbay checks your mods, and Steam starts the game. If something does
not fit, you see it below the instances before the game starts, often with a button that solves it.

While the game runs, "Stop" is in the place of "Play". It closes the game like the cross of its window. If the game
does not react within 8 seconds, Patchbay ends it, and what the game has not saved is lost.

Before the first start with mods, and after each update of the game, Patchbay has to look at the game once.
"Play" does this for you: the game starts for a moment, closes, and starts again. This is normal. After an
update of Patchbay the game does not have to start for this. It takes a few seconds when you open Patchbay.

### With a controller

Patchbay works with every controller that Windows sees as an Xbox controller, also with guitars of this kind. It
shows at the bottom what the buttons do:

- The left stick or the D-pad moves, A selects, B goes back.
- On the page "Instances", A or the menu button plays the chosen instance, Y opens its mods and X its log.
- LB and RB change the tab, LT and RT and the right stick scroll.
- To type, press A on a field. Letters appear on the screen.
- On a guitar, strum to move. Green selects, red goes back, orange changes the tab.

Windows that belong to Windows itself, for example to choose a file, need a mouse or a keyboard.

### Without mods

"Play without mods" starts the unchanged game. So does Steam. "Play" always starts it with Patchbay, also if
no mod is on, so that you can join friends who play with mods.

## The Mods menu in the game

The main menu has an entry "Mods". It opens a page like the game's settings. On the left are your mods with
their icons, and if each one is running, switched off, off in this party, or failed. On the right is the mod
you have chosen: what it does, and its settings.

You switch mods on and off in Patchbay, before you start the game.

Some settings, for example texts, can only be changed in a file while the game is closed. The page says
which file.

If a mod could not be loaded, a short message tells you at the start.

## With friends

Everybody starts the game with "Play" in Patchbay. Then choose "Party" in the main menu:

- **Create party** opens your party. "Show code" shows its join code. A click on the code copies it, so that
  you can send it to your friends.
- **Join party** asks for the code of a friend.

You can also invite friends from the game's list of friends or from Steam, and join them there, as always.
The code belongs to one party. When the party is over, the code is too. Whoever has it can try to join, so
only give it to friends.

What happens with your mods depends on the kind of mod.

**Mods that only you need** work in every party. Your friends need nothing. But if such a mod needs a lobby
mod, it goes off together with it.

**Lobby mods** are on in a party only if everybody has them. This is what everybody needs:

- Patchbay, and the game started with it
- the same lobby mod, in the same version and from the same file. The mods it needs count too
- the host as a friend on Steam. The others do not have to be friends of each other

**If you do not have a lobby mod of the host**, the game asks you when you join. "Install" gets it from the
store, and you can play with it without starting the game again. If the store does not have it, the host has a
local mod: ask them for the file. You can also stay without it, or leave the party.

As long as somebody does not have the mod, it is off for the whole party, and the party goes on without it. A
friend without Patchbay is welcome too, and then no lobby mod is on.

**The host decides the settings** of lobby mods. They count for everybody, except what is only personal,
such as colours. If you are a guest, "(from the host)" is next to such a setting and you cannot change it.
Your own values come back after the party. If you are the host, you can change a setting at any time. It
counts for everybody after about a quarter of a minute, and never during a song. "(waiting)" means that not
all others have it yet.

**What you are told.** If a mod goes off or on because of the party, a message appears at the top of the
screen. It says why, for example that a friend does not have the mod or has another version. You can also
read it in the Mods menu.

Good to know:

- After the last friend has joined, lobby mods need up to about half a minute. Look in the Mods menu, and
  start the song when they are running. A mod that is off when a song starts stays off for this song.
- Lobby mods go on and off only between songs. Somebody who joins during a song plays it like the
  others if he has their mods. If not, he plays it without them and is told.
- If a song starts at the very moment when mods are switched, two players may play it differently. The next
  song is right again.

**Not tried yet:** all of this was tested with simulated parties, never with real friends in the real game.
"Install" only finds mods that are on the public list. For any other mod, ask the host for the file.
We also do not know if friends without mods get their official score when the host plays with mods.

## What is different with mods

In every game that you start with "Play":

- Patchbay blocks the game's score upload. Your scores are saved on your own computer and you see them as
  always.
- You get no achievements.
- Patchbay switches off the search for strangers. Parties with friends work.
- Your friends in a party see your score, as always.

This is also true if every mod is only a new colour. For rankings and achievements, click "Play without mods",
switch all mods off, or start the game in Steam.

If Patchbay cannot block the upload or the achievements, for example after an update of the game, it loads no
mods. A message in the main menu tells you, if Patchbay can still show one in this version of the game. The
reason is also below the instances in Patchbay until you start the game again, and in the log.
If only the search for strangers cannot be switched off, mods run, and the log has a warning.

Patchbay does not unlock anything you have not bought, and mods may not do it either.

## How safe is it?

**Mods run in a sandbox. They can change the game, but they cannot open your files, start programs or reach
anything else on your PC. A mod can only use the internet for the sites it lists.** A mod keeps its own files in
a folder of its own. This is true for every mod, and you cannot switch it off.

A mod that shows the chat of your stream has to connect to the site of the chat. Patchbay shows you these sites
before you install it: "It connects to irc-ws.chat.twitch.tv." If a mod has no such line, it does not use the
internet. Mods cannot see your login or your friend code. But a mod with a site could tell it what happens in the
game, who is in your party and what you type into the game. If a site has nothing to do with the mod, do not
install it.

Patchbay makes sure of this by reading the whole code of a mod before the game starts. One mod that tries to get
out is enough, and the game does not start until you switch it off. No program is without mistakes, and this
one is not either. So it is still better to install mods from people you trust.

A mod can still be bad: it can crash the game, or change your settings and scores in the game. These labels
help you to decide:

- **"Reviewed"** means that a person has read this version. That finds a lot, but it is no guarantee.
- **"Checked"** means that only the automatic checks looked at it.
- **"Local"** means that the mod comes from a file on your computer. The automatic checks look at it, but nobody
  has read it.

If you use a registry, it can withdraw a harmful mod. Patchbay does
not start it any more as soon as it has got the new list from the internet. Without a registry you do not
have this protection.

## If something goes wrong

- **Files of Patchbay are missing.** Close Patchbay and open it again. It has all its files inside and puts them
  back. If they go missing again, look at the history of your virus scanner.
- **Windows does not let Patchbay start at all.** See [What Windows may say](#what-windows-may-say).
- **The game does not appear.** Look at the window of Steam for a login, an update or a question. Then click
  "Stop" in Patchbay and try again.
- **The game starts, but without mods.** Start it from Patchbay, not from Steam. If Steam has repaired the
  game files, the `version.dll` of Patchbay may be gone. Patchbay shows this and can add it again.
- **No mod is loaded after an update of the game.** You may need a newer Patchbay. Replace `Patchbay.exe`, start
  it, and add it to the game again if it asks. Your mods and settings stay.
- **A mod does not fit any more after an update of the game.** Look for an update of the mod, or switch it
  off until there is one.
- **Patchbay refuses a mod.** One refused mod stops the start with all mods. Switch it off or remove it, and
  the others start. Tell its author. If Patchbay says "is not allowed", the mod wanted to reach something outside
  of the game that no mod may reach. Remove it.
- **The game crashes or behaves strangely.** Try "Play without mods". If the game is fine then, switch off
  half of your mods and try again, until you have found the one. Tell its author, not the makers of the game.
- **A mod has bad settings.** Choose "Default settings" for this mod in the Mods menu. If you do not get so
  far, close the game, click "Manage mods" and the folder next to the mod, and delete `settings.toml`.

**The log** says what happened at the last start. "Open the log" next to an instance shows it. For a report, click "Copy" there. It
copies the whole log, also the lines that the page hides. Or send the files. They are in
`%LOCALAPPDATA%\Patchbay\logs`: one with the name of the instance, for example `main.log`, and
`bootstrap.log`, which has the reason if Patchbay could not even begin. The page shows both. Read a log before
you post it. It can have paths with the name of your Windows account.

## Remove Patchbay

Close the game first.

1. In the settings, click "Remove Patchbay from the game". This deletes `version.dll` and `patchbay.ini`.
   The game folder is then as before. Links on websites do not open Patchbay any more either.
2. Close Patchbay and delete `Patchbay.exe`.
3. Delete the folder `%LOCALAPPDATA%\Patchbay`. You can paste this into the address line of the Windows
   Explorer. **All your mods, their settings and their saves are in it.** Keep it if you may come back.

Scores you made with mods stay in the game, because the game itself has saved them.

If you have deleted Patchbay already, delete `version.dll` and `patchbay.ini` in the game folder by hand. In
Steam, right-click the game and choose "Manage", "Browse local files" to find it.

## Licences

Patchbay contains .NET, which is by Microsoft and others, and further libraries. On the page "About", "Licences of
the parts" shows the licences of all of them.
