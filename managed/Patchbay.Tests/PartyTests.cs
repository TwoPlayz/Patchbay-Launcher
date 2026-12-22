using Patchbay.Internal;
using Patchbay.Runtime;
using static Patchbay.Tests.PartyWorld;

namespace Patchbay.Tests;

/// <summary>What players with their own Patchbay agree on. <see cref="PartySimulation"/> does the same at random.</summary>
internal static class PartyTests
{
    /// <summary>Long enough to agree on something, and to have it confirmed.</summary>
    const double Settled = 16;

    /// <summary>The first player is the host. The texts need half a second.</summary>
    static PartyWorld World() => new(new Random(1)) { Texts = { LeastDelay = 0.5, MostDelay = 0.5 } };

    static PartyWorld Seat(this PartyWorld world, ulong player, params string[]? mods)
    {
        world.Start(player, mods is null ? null : [.. mods.Select(name => new LobbyMod(name))]);
        return world.Join(player);
    }

    static void ExpectOn(string mods, PartyWorld world, params ulong[] players)
    {
        foreach (ulong player in players) Expect.Equal(mods, world[player].OnIds);
    }

    public static void EverybodyAgreesOnWhatAllHave()
    {
        var world = World().Seat(1, "a.notes@1.0.0", "b.speed@2.0.0").Seat(2, "a.notes@1.0.0", "c.other@1.0.0").Seat(3, "a.notes@1.0.0", "b.speed@2.0.0").Run(5);
        ExpectOn("", world, 1, 2, 3);
        world.Run(Settled);
        ExpectOn("a.notes", world, 1, 2, 3);
        Expect.Equal(new PartyDifference(Member(2), "b.speed", null), world[1].Check!.Differences.Single());
    }

    public static void NobodyElseMeansEverythingIsAllowed()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Run(2);
        ExpectOn("a.notes", world, 1);
        world.Leave(1).Run(2);
        ExpectOn("a.notes", world, 1);
        Expect.True(world.Texts.All(1).Values.All(text => text.Length == 0), "nothing is left behind");
    }

    public static void ModsAreSwitchedOffTogether()
    {
        foreach (ulong one in (ulong[])[1, 2])
        {
            var world = World().Seat(1, "a.notes@1.0.0", "b.speed@1.0.0").Seat(2, "a.notes@1.0.0", "b.speed@1.0.0").Run(Settled);
            var player = world[one];
            // The others still play with it, so a song that starts now has it for everybody.
            player.Toggle(player.Mods[1]);
            ExpectOn("a.notes b.speed", world, 1, 2);
            world.StartSong().Run(3);
            ExpectOn("a.notes b.speed", world, 1, 2);
            world.EndSong().Run(Settled);
            ExpectOn("a.notes", world, 1, 2);
            Expect.Equal(0, player.Check!.Differences.Count);
            Expect.Equal("b.speed", world[3 - one].Check!.Differences.Single().Mod);
            player.Toggle(player.Mods[1]);
            ExpectOn("a.notes", world, 1, 2);
            world.Run(Settled);
            ExpectOn("a.notes b.speed", world, 1, 2);
        }
        // Without others it goes off at once.
        var alone = World().Seat(1, "a.notes@1.0.0").Run(2);
        alone[1].Toggle(alone[1].Mods[0]);
        ExpectOn("", alone, 1);
        alone.Leave(1).Run(1);
        ExpectOn("", alone, 1);
    }

    public static void GuestsSeeWhatTheHostHas()
    {
        var world = World().Seat(1, "a.notes@1.2.0", "b.speed@1.0.0#one").Seat(2).Seat(3, "a.notes@1.2.0", "b.speed@1.0.0#two").Run(5);
        Expect.Sequence(["a.notes 1.2.0", "b.speed 1.0.0"], world[2].Check!.HostOnly.Select(mod => $"{PartyRecord.Id(mod)} {PartyRecord.Version(mod)}"));
        Expect.Sequence(["b.speed"], world[3].Check!.HostOnly.Select(PartyRecord.Id));
        Expect.Equal(0, world[1].Check!.HostOnly.Count);
        world.Host = 2;
        world.PartyChanged();
        world.Run(5);
        Expect.True(world.Players.Values.All(player => player.Check!.HostOnly.Count == 0), "the new host has no mods");
        world.Leave(2).Run(1);
        Expect.Equal(0, world[2].Check!.HostOnly.Count);
    }

    public static void OtherVersionsAndBuildsAreNamed()
    {
        var world = World().Seat(1, "a.notes@1.2.0", "b.speed@1.0.0#one").Seat(2, "a.notes@1.1.0", "b.speed@1.0.0#two").Run(Settled);
        ExpectOn("", world, 1, 2);
        Expect.Sequence(["1.1.0", "1.0.0"], world[1].Check!.Differences.Select(difference => difference.Version));
        Expect.Sequence(["1.2.0", "1.0.0"], world[2].Check!.Differences.Select(difference => difference.Version));
    }

    public static void OnePlayerWithoutPatchbayIsEnough()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
        // Everybody notices right away, not only after the host.
        world.Seat(3, null).Step();
        ExpectOn("", world, 1, 2);
        world.Run(Settled);
        ExpectOn("", world, 1, 2);
        Expect.Sequence(["P3"], world[1].Check!.Silent.Select(member => member.Name));
        world.Leave(3).Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
    }

    public static void GuestsNeedNotBeFriends()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Seat(3, "a.notes@1.0.0");
        world.Texts.Strangers.Add((2, 3));
        world[1].Mods[0].Speed!.Value = 3;
        world.Run(Settled);
        // The new host cannot ask everybody for something new, but what was agreed on stays good for all of them.
        world.Host = 2;
        world.PartyChanged();
        world.Step();
        world[2].Mods[0].Speed!.Value = 2;
        for (int song = 0; song < 3; song++)
        {
            world.Run(Settled).StartSong().Run(3);
            foreach (ulong player in (ulong[])[1, 2, 3]) Expect.Equal("a.notes mode=Easy speed=3", world[player].State);
            world.EndSong();
        }
        Expect.True(world[2].Mods[0].Speed!.IsWaiting, "the host sees that his value does not count");
        world.Leave(3).Run(Settled);
        foreach (ulong player in (ulong[])[1, 2]) Expect.Equal("a.notes mode=Easy speed=2", world[player].State);
    }

    public static void RejoiningWithoutPatchbayIsNoticed()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        var old = world.Texts.All(2);
        // The game crashed and the player comes back at once. Steam goes on showing the old texts.
        world.Leave(2).Step();
        world.Seat(2, null).Step();
        ExpectOn("", world, 1);
        foreach (var (key, text) in old) world.Texts.Write(2, key, text);
        world.Run(Settled * 2);
        ExpectOn("", world, 1);
    }

    public static void AQuickReturnIsNoticed()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        // The host's game stands still while his friend loses the connection and comes back.
        world[1].StandsStillUntil = world.Texts.Now + 1;
        world.Leave(2).Run(0.3).Join(2).Run(4);
        ExpectOn("", world, 1, 2);
        world.Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
    }

    public static void SlowTextsGetMoreTime()
    {
        foreach (double delay in (double[])[2.5, 3, 5])
        {
            var world = World();
            (world.Texts.LeastDelay, world.Texts.MostDelay) = (delay, delay);
            world.Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(60);
            ExpectOn("a.notes", world, 1, 2);
        }
    }

    /// <summary>Two players right before another speed starts to count.</summary>
    static (PartyWorld World, uint Moment) BeforeAMoment()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        world[1].Mods[0].Speed!.Value = 3;
        uint moment = 0;
        for (; moment == 0; world.Step())
            if (world.Texts.All(1)["patchbays0"].Split(';') is [_, var start, ..]) moment = uint.Parse(start);
        return (world.Run(moment - world.Texts.Now - 0.2), moment);
    }

    public static void AMomentIsNotMissedWhileTheGameStandsStill()
    {
        var (world, moment) = BeforeAMoment();
        world[2].StandsStillUntil = moment + 0.3;
        world.Run(0.3).StartSong().Run(2);
        foreach (ulong player in (ulong[])[1, 2]) Expect.Equal("a.notes mode=Easy speed=3", world[player].State);
    }

    public static void NobodySwitchesOnceTheOthersPlay()
    {
        var (world, _) = BeforeAMoment();
        // The host loads the song at once. The guest knows of it, but his game waits before it does the same.
        world.LoadingDelay = 4;
        world.StartSong();
        for (int frame = 0; frame < 100; frame++)
        {
            world.Step();
            foreach (ulong player in (ulong[])[1, 2]) Expect.Equal("a.notes mode=Easy speed=1", world[player].State);
        }
    }

    public static void WhoeverMissedAMomentIsNotLeftBehind()
    {
        foreach (ulong host in (ulong[])[2, 3])
        {
            var world = World();
            world.Texts.Strangers.Add((2, 3));
            world.ClockDifference = 1;
            world.Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0");
            // The third player's clock is behind, and the song starts before it reaches the moment.
            world.ClockDifference = 0;
            world.Seat(3, "a.notes@1.0.0").Run(Settled);
            world[1].Mods[0].Speed!.Value = 3;
            while (world[1].State != "a.notes mode=Easy speed=3" || world[2].State != world[1].State) world.Step();
            world.StartSong().Run(3);
            Expect.Equal("a.notes mode=Easy speed=1", world[3].State);
            world.Host = host;
            world.PartyChanged();
            world.EndSong().Run(Settled).StartSong().Run(2);
            // The second and the third cannot read each other, but both can read the first.
            foreach (ulong player in (ulong[])[2, 3]) Expect.Equal(world[1].State, world[player].State);
        }
    }

    public static void SomebodyComesWhileTheSongIsLoading()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        world.LoadingDelay = 4;
        // The host plays already, so the guest has to play with the same.
        world.StartSong().Step();
        world.Seat(3, "a.notes@1.0.0").Run(5);
        ExpectOn("a.notes", world, 1, 2);
        // After the song, all three have to agree.
        world.EndSong().Step();
        ExpectOn("", world, 1, 2, 3);
        world.Run(Settled);
        ExpectOn("a.notes", world, 1, 2, 3);
    }

    public static void SomebodyLeavesAndTheRestGoesOn()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Seat(3, "a.notes@1.0.0");
        world[1].Mods[0].Speed!.Value = 2;
        world.Run(Settled).Leave(3);
        for (int i = 0; i < 400; i++)
        {
            world.Step();
            ExpectOn("a.notes", world, 1, 2);
        }
        world.Seat(3, "a.notes@1.0.0").Run(Settled).Leave(1);
        // A new host has other settings, but until the others know them the old ones count.
        world.Run(1);
        Expect.Equal((2f, 2f), (world[2].Mods[0].Speed!.Value, world[3].Mods[0].Speed!.Value));
        world.Run(Settled);
        Expect.Equal((1f, 1f), (world[2].Mods[0].Speed!.Value, world[3].Mods[0].Speed!.Value));
    }

    public static void HostDecidesAndNobodyLosesSettings()
    {
        string file = Path.Combine(TestFiles.Run, "party", "guest", "settings.toml");
        var guest = new LobbyMod("a.notes@1.0.0", file);
        guest.Speed!.Value = 3;
        guest.Settings.Save();
        string before = File.ReadAllText(file);
        guest.Heard.Clear();

        var world = World().Seat(1, "a.notes@1.0.0");
        var host = world[1].Mods[0];
        (host.Speed!.Value, host.Mode!.Value) = (0.5f, Mode.Mad);
        world.Start(2, guest);
        world.Join(2).Run(1);
        Expect.True(guest.Log.IsSuspended && guest.Heard.Count == 0, "the mod rests and hears nothing");
        guest.Speed.Value = 2.5f;
        world.Run(Settled);
        Expect.Equal((0.5f, Mode.Mad), (guest.Speed.Value, guest.Mode!.Value));
        // Once, although there were two changes, and the implicit value is the same one.
        Expect.Sequence(["0.5", "Mad"], guest.Heard);
        Expect.Equal(0.5f, (float)guest.Speed);
        Expect.True(guest.Speed is { IsFromHost: true, IsWaiting: false, OwnValue: "2.5", Text: "2.5" }, "the menu can show both");
        Expect.True(!guest.Settings.All.Any(setting => setting.IsFromHost && setting.Key is "colour" or "folder" && setting.IsShared), "personal settings and texts stay");
        guest.Speed.Value = 1.5f;
        guest.Speed.Reset();
        guest.Settings.Save();
        Expect.Equal(before.Replace("speed = 3.0", "speed = 2.5"), File.ReadAllText(file));

        // The old values count until everybody knows the new ones, and nothing is switched off.
        host.Speed.Value = 3;
        Expect.True(host.Speed is { Value: 0.5f, IsWaiting: true, IsFromHost: false, OwnValue: "3" }, "the change waits");
        for (double at = 0; at < Settled; at += Frame)
        {
            world.Step();
            Expect.True(!guest.Log.IsSuspended && !host.Log.IsSuspended, "both stay on");
            Expect.Equal(host.Speed.Value, guest.Speed.Value);
        }
        Expect.Equal(3f, guest.Speed.Value);
        Expect.True(!host.Speed.IsWaiting, "it counts");

        // During a song nothing changes, whatever happens.
        world.StartSong();
        host.Speed.Value = 1;
        world.Run(3).Seat(3, null).Run(Settled);
        Expect.Equal((3f, 3f), (host.Speed.Value, guest.Speed.Value));
        guest.Heard.Clear();
        world.EndSong().Leave(3).Leave(2).Run(1);
        Expect.Equal((1f, 2.5f), (host.Speed.Value, guest.Speed.Value));
        Expect.True(guest.Speed is { IsFromHost: false, IsWaiting: false }, "the own value counts again");
        Expect.Sequence(["2.5", "Easy"], guest.Heard);
    }

    public static void WhatAModSetsItselfIsNotTheGuestsChoice()
    {
        static LobbyMod WithPresets(string? file = null)
        {
            var mod = new LobbyMod("a.notes@1.0.0", file);
            var colour = (Setting<int>)mod.Settings.All.Single(setting => setting.Key == "colour");
            mod.Mode!.Changed += mode => (mod.Speed!.Value, colour.Value) = mode == Mode.Mad ? (3, 3) : (1, 1);
            return mod;
        }
        string file = Path.Combine(TestFiles.Run, "party", "presets", "settings.toml");
        var (host, guest) = (WithPresets(), WithPresets(file));
        guest.Speed!.Value = 2.5f;
        guest.Settings.Save();
        string before = File.ReadAllText(file);

        var world = World();
        world.Start(1, host);
        world.Start(2, guest);
        world.Join(1).Join(2).Run(Settled);
        guest.Speed.Value += 0.25f;
        // The host chooses a preset. It counts, and then what it has set for him does.
        host.Mode!.Value = Mode.Mad;
        world.Run(Settled * 2);
        Expect.Equal((3f, Mode.Mad), (guest.Speed.Value, guest.Mode!.Value));
        // The guest's values count for both when he is the host, although they are not a preset.
        world.Host = 2;
        world.PartyChanged();
        world.Run(Settled * 2);
        Expect.Equal((2.5f, Mode.Easy), (host.Speed!.Value, host.Mode.Value));
        Expect.Equal((3f, Mode.Mad), (host.Speed.Own, host.Mode.Own));
        world.Host = 1;
        world.PartyChanged();
        world.Run(Settled).Leave(2).Run(1);
        guest.Settings.Save();
        Expect.Equal((2.5f, Mode.Easy), (guest.Speed.Value, guest.Mode.Value));
        Expect.Equal(before, File.ReadAllText(file));
        guest.Mode.Value = Mode.Mad;
        Expect.Equal(3f, guest.Speed.Value);
    }

    public static void EveryStepOfTheHostCounts()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        var speed = world[1].Mods[0].Speed!;
        for (int press = 0; press < 4; press++)
        {
            speed.Value = speed.Own + 0.25f;
            world.Run(0.5);
        }
        Expect.Equal((1f, 2f), (speed.Value, speed.Own));
        world.Run(Settled * 2);
        Expect.Equal(2f, world[2].Mods[0].Speed!.Value);
    }

    public static void ASettingThatChangesAllTheTimeBlocksNothing()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0");
        var counter = world[1].Mods[0].Settings.Bind("seconds_played", 0);
        world[2].Mods[0].Settings.Bind("seconds_played", 0);
        int on = 0;
        for (int second = 0; second < 300; second++)
        {
            counter.Value = second;
            world.Run(1);
            if (world[2].OnIds.Length > 0) on++;
            Expect.Equal(world[1].OnIds, world[2].OnIds);
        }
        Expect.True(on > 280, $"on for {on} of 300 seconds");
    }

    public static void SettingsBoundLaterFollowTheParty()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        var (host, guest) = (world[1].Mods[0].Settings, world[2].Mods[0].Settings);
        string text = world[1].Mods[0].Mod.Text;
        var onHost = host.Bind("late", 1, "", min: 0, max: 9);
        onHost.Value = 5;
        var onGuest = guest.Bind("late", 1, "", min: 0, max: 9);
        Expect.True(text != world[1].Mods[0].Mod.Text, "other settings, another build");
        for (double at = 0; at < Settled; at += Frame)
        {
            world.Step();
            Expect.Equal(onHost.Value, onGuest.Value);
        }
        Expect.Equal(5, onGuest.Value);
        // Only one of them has this one, so they do not have the same mod any more.
        host.Bind("later", true);
        world.Run(Settled);
        ExpectOn("", world, 1, 2);
        Expect.Equal("1.0.0", world[2].Check!.Differences.Single().Version);
    }

    public static void SongsStartWithWhatCounts()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(5).StartSong().Run(Settled);
        ExpectOn("", world, 1, 2);
        world.EndSong().Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
        world.StartSong();
        world[1].Mods[0].Speed!.Value = 2;
        string during = world.Texts.All(1)["patchbayn0"];
        // Somebody without Patchbay comes. A friend loses the connection and enters the song again.
        world.Seat(3, null).Run(1).Leave(2).Run(1);
        ExpectOn("a.notes", world, 1, 2);
        world.Join(2).Run(1);
        ExpectOn("", world, 2);
        world.Enter(world[2], late: true);
        ExpectOn("a.notes", world, 1, 2);
        Expect.Equal(1f, world[2].Mods[0].Speed!.Value);
        world.Run(Settled);
        Expect.Equal(during, world.Texts.All(1)["patchbayn0"]);
        world.EndSong().Step();
        ExpectOn("", world, 1, 2);
    }

    public static void EnteringASongWithoutItsModsIsExplained()
    {
        var world = World().Seat(1, "a.notes@1.0.0", "b.speed@1.0.0").Run(1).StartSong().Run(2).Seat(2, "a.notes@1.0.0").Run(1);
        world.Enter(world[2], late: true);
        ExpectOn("", world, 2);
        Expect.Sequence(["b.speed"], world[2].Check!.Missing);
        Expect.True(!world[2].Check!.IsSongUnknown, "it is known, but not possible");
        world.EndSong().Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
        Expect.Equal(0, world[2].Check!.Missing.Count);

        // The texts need longer than the player.
        world.Leave(2).Run(1).StartSong().Run(1);
        world.Seat(2, "a.notes@1.0.0").Texts.Strangers.Add((1, 2));
        world.Step();
        world.Enter(world[2], late: true);
        Expect.True(world[2].Check!.IsSongUnknown, "he is told");
        world.EndSong();
        Expect.True(!world[2].Check!.IsSongUnknown, "the next song is another one");
    }

    public static void EnteringAPartyChangesNothingUntilAllAreKnown()
    {
        var world = World();
        world.Start(1, new LobbyMod("a.notes@1.0.0"));
        world.Start(2, new LobbyMod("a.notes@1.0.0"));
        world.Join(2, isReady: false).Run(1);
        ExpectOn("a.notes", world, 2);
        world.Ready(2);
        world.Run(1).Join(1, isReady: false).Run(1);
        ExpectOn("a.notes", world, 1);
        ExpectOn("", world, 2);
        // Whoever cannot be compared yet plays without them.
        world.Enter(world[1], late: true);
        ExpectOn("", world, 1);
        world.SongEnds(world[1]);
        world.Ready(1);
        world.Run(Settled);
        ExpectOn("a.notes", world, 1, 2);
    }

    public static void EnteringAPartyCanFail()
    {
        var world = World();
        world.Start(1, new LobbyMod("a.notes@1.0.0"));
        world.Join(1, isReady: false).Run(1).Leave(1).Run(1);
        world.Enter(world[1], late: false);
        ExpectOn("a.notes", world, 1);
        Expect.True(!world[1].Check!.IsSongUnknown, "he plays alone");
    }

    public static void HostileTextsAreIgnored()
    {
        string me = Member(1).Tag, seat = PartyRecord.Seat(me, "00000001");
        var record = new PartyRecord(me, "00000001", false, "", ["a.b@1.0.0#00000001"], ["c.d@1.0.0-beta+7#00000002"], null,
            new Agreement("0000000a", 5, [seat], new Dictionary<string, string> { ["a.b"] = "speed=1.5,on=true", ["c.d"] = "" }));
        var texts = new Texts();

        PartyRecord? Read() => PartyRecord.Read(texts, 1, texts.Read(1, "patchbay"));
        // Puts a wrong text in place of a right one, with the right tag in the header.
        PartyRecord? Parse(string key, int tag, string text)
        {
            record.Write(texts);
            texts.Write(key, text);
            string[] header = texts.Read(1, "patchbay").Split(';');
            header[^tag] = PartyRecord.Tag(System.Text.Encoding.UTF8.GetBytes(text));
            texts.Write("patchbay", string.Join(';', header));
            return Read();
        }
        record.Write(texts);
        var read = Read()!;
        Expect.Sequence(record.Mods, read.Mods);
        Expect.Equal("0000000a.5 a.b=speed=1.5,on=true c.d=", $"{read.Next!.Key} {string.Join(' ', read.Next.Mods.Select(mod => $"{mod.Key}={mod.Value}"))}");

        string header = texts.Read(1, "patchbay");
        foreach (string bad in (string[])["", ";", "2", "1" + header[1..], header + ";", header.Replace(";m;", ";x;"), header.Replace(";m;", ";;"), header.Replace("00000001", "0000000G"), new string(';', 200)])
        {
            texts.Write("patchbay", bad);
            Expect.True(Read() is null, bad);
        }
        record = record with { Next = null };
        foreach (string bad in (string[])["a.b", "@1#00000001", "a@#00000001", "a@1", "a#00000001@1", "a@1#0000001", "a@1@2#00000001", "a@1#00000001,", "<b>@1#00000001", "a b@1#00000001", "a@1#00000001,a@2#00000001", "ä@1#00000001"])
            Expect.True(Parse("patchbay0", 3, bad) is null, bad);
        foreach (string bad in (string[])[";5;;", "0000000a;-1;S;", "0000000a;5;;", "0000000a;5;S", "0000000a;5;S;;", "0000000a;5;S;00", "0000000a;5;S;02:", "0000000a;5;S;00:/00:", "0000000a;5;S;0:",
            "0000000a;5;S;00:speed", "0000000a;5;S;00:speed=", "0000000a;5;S;00:speed=1=2", "0000000a;5;S;00:a b=1", "0000000a;5;S;00:x=<b>", "0000000a;5;S;00:x=1,x=2", "0000000a;5;S,S,S,S,S,S,S,S,S;", "0000000a;4294967296;S;"])
            Expect.True(Parse("patchbays0", 1, bad.Replace("S", seat)) is null, bad);
        Expect.Equal(0, Parse("patchbays0", 1, $"0000000a;5;{seat};")!.Next!.Mods.Count);
    }

    /// <summary>One friend whose texts arrive at once.</summary>
    sealed class Texts : IPresence
    {
        readonly Dictionary<string, string> texts = [];
        public int FriendCount => 1;
        public ulong Friend(int index) => 1;
        public string Read(ulong friend, string key) => texts.GetValueOrDefault(key, "");
        public void Write(string key, string value) => texts[key] = value;
        public uint Time => 1;
    }

    public static void ValuesOfOthersAreExactlyWhatIsAllowed()
    {
        using var capture = new LogCapture();
        var mod = new LobbyMod("a.notes@1.0.0");
        mod.Settings.Bind("free", 1.0);
        mod.Settings.Bind("least", 1f, "", min: 0f);
        mod.Settings.Bind("most", 1f, "", max: 9f);
        mod.Settings.Bind("byte", (byte)1);
        mod.Settings.Bind("flags", AttributeTargets.Class);
        foreach (string good in (string[])["", "speed=0.5", "speed=3.0,mode=1", "mode=7", "free=-1e+300", "byte=255", "flags=5"]) Expect.True(mod.Mod.Accepts(good), good);
        foreach (string bad in (string[])["speed=0.4", "speed=3.1", "speed=2", "speed=nan", "speed=inf", "speed=0x1", "free=nan", "free=inf", "free=-inf", "free=NaN", "least=inf", "most=nan", "most=-inf", "byte=256", "byte=-1",
            "mode=2", "mode=Hard", "mode=-1", "mode=01", "flags=1073741824", "unknown=1", "colour=2", "folder=x", "speed=1.5,mode=2"])
            Expect.True(!mod.Mod.Accepts(bad), bad);
    }

    public static void BadValuesAreNotConfirmed()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        world.Seat(3, "a.notes@1.0.0").Leave(1);
        Expect.True(world.Host is 2 or 3, "somebody else leads");
        var (host, guest) = (world[world.Host], world[5 - world.Host]);
        // The host pretends to have other limits than he has.
        var wrong = new LobbyMod("a.notes@1.0.0", withSettings: false);
        wrong.Settings.Bind("speed", 1f).Value = 99;
        world.Leave(host.Number);
        world.Host = host.Number;
        world.Players[host.Number] = new Player(host.Number, new PartyCheck(new Lying(world.Texts, host.Number), [new PartyMod("a.notes", "1.0.0", "", wrong.Settings)]), []);
        world.Join(host.Number).Run(Settled * 2);
        ExpectOn("", world, guest.Number);
        Expect.Equal((0, 0), (guest.Check!.Differences.Count, guest.Check.Silent.Count));
    }

    /// <summary>Somebody who says that he has the same build, but does not.</summary>
    sealed class Lying(Steam steam, ulong me) : IPresence
    {
        static readonly string Real = new LobbyMod("a.notes@1.0.0").Mod.Text;
        string list = "";
        public int FriendCount => 9;
        public ulong Friend(int index) => (ulong)index + 1;
        public string Read(ulong friend, string key) => friend == me ? "" : steam.Read(friend, me, key).Replace(Real, list);
        public uint Time => (uint)steam.Now;
        public void Write(string key, string value)
        {
            if (key == "patchbay0" && value.Length > 0) (list, value) = (value, Real);
            if (key == "patchbay" && value.Split(';') is [.., _, var now, var next] parts)
                value = string.Join(';', [.. parts[..^3], PartyRecord.Tag(System.Text.Encoding.UTF8.GetBytes(Real)), now, next]);
            steam.Write(me, key, value);
        }
    }

    public static void TwoPlayersCannotBeTheSame()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Run(Settled);
        foreach (var (key, text) in world.Texts.All(2)) world.Texts.Write(9, key, text);
        // Nothing new can be agreed on, but both go on with the same.
        world[1].Mods[0].Speed!.Value = 3;
        world.Run(Settled);
        foreach (ulong player in (ulong[])[1, 2]) Expect.Equal("a.notes mode=Easy speed=1", world[player].State);
        Expect.Equal(1, world[1].Check!.Silent.Count);
        world.Texts.Write(9, "patchbay", "");
        world.Run(Settled);
        foreach (ulong player in (ulong[])[1, 2]) Expect.Equal("a.notes mode=Easy speed=3", world[player].State);
    }

    public static void ALiarCannotSplitTheOthers()
    {
        var world = World().Seat(1, "a.notes@1.0.0").Seat(2, "a.notes@1.0.0").Seat(3, "a.notes@1.0.0").Run(Settled);
        // The third one says that he is the host. All members can read the tag he needs for it.
        world.Texts.Write(3, "patchbay", world.Texts.All(3)["patchbay"].Replace(Member(3).Tag, Member(1).Tag));
        world.Run(Settled);
        Expect.Equal((1, 2), (world[1].Check!.Silent.Count, world[2].Check!.Silent.Count));
        ExpectOn("a.notes", world, 1, 2);
    }

    public static void LongListsAreCutToWhatFits()
    {
        static string[] Fitting(IEnumerable<string> mods) => PartyRecord.Fitting(mods, mod => mod);
        string[] mods = [.. Enumerable.Range(0, 100).Select(i => $"somebody.mod{i:000}@1.0.0#00000000")];
        Expect.True(Fitting(mods).Length is > 25 and < 64, "as many as fit into the texts");
        Expect.Equal(64, Fitting(Enumerable.Range(0, 100).Select(i => $"a{i}@1")).Length);
        Expect.Equal(0, Fitting([new string('a', 2000)]).Length);
        // Exactly full, with the sign that the mod is leaving.
        Expect.Equal(1, Fitting([new string('a', 959)]).Length);
        Expect.Equal(0, Fitting([new string('a', 960)]).Length);
    }

    static LobbyMod Full(string name, int settings, bool isHost)
    {
        var mod = new LobbyMod(name);
        for (int i = 0; i < settings; i++)
        {
            var setting = mod.Settings.Bind($"a_long_name_for_a_setting_{i}", 0);
            if (isHost) setting.Value = 1_000_000 + i;
        }
        return mod;
    }

    public static void TooManySettingsKeepAModOff()
    {
        var world = World();
        foreach (ulong player in (ulong[])[1, 2])
        {
            world.Start(player, Full("a.notes@1.0.0", 2, player == 1), Full("b.full@1.0.0", 40, player == 1), Full("c.half@1.0.0", 12, player == 1));
            world.Join(player);
        }
        world.Run(Settled);
        ExpectOn("a.notes c.half", world, 1, 2);
        Expect.Sequence(["b.full"], world[1].Check!.Unsendable);
        Expect.Equal(world[1].State, world[2].State);
    }

    public static void AHostWithoutOthersDoesNotUseWhatHeCannotSend()
    {
        var world = World();
        world.Start(1, new LobbyMod("a.notes@1.0.0"), Full("b.full@1.0.0", 40, isHost: true));
        world.Run(1);
        ExpectOn("a.notes b.full", world, 1);
        world.Join(1).Run(1);
        ExpectOn("a.notes", world, 1);
        // Else he would play with more than a friend who comes into his song.
        world.StartSong().Run(2);
        world.Start(2, new LobbyMod("a.notes@1.0.0"), Full("b.full@1.0.0", 40, isHost: false));
        world.Join(2).Run(2);
        world.Enter(world[2], late: true);
        ExpectOn("a.notes", world, 1, 2);
        world.EndSong().Leave(2).Run(1);
        foreach (var setting in world[1].Mods[1].Settings.All) setting.Reset();
        world.Run(1);
        ExpectOn("a.notes b.full", world, 1);
    }

    public static void ManyFriendsAreSearchedInParts()
    {
        var many = new Many();
        var mod = new LobbyMod("a.notes@1.0.0");
        var check = new PartyCheck(many, [mod.Mod]);
        var alone = new Party(Member(1).Tag, Member(1).Tag, []);
        for (int i = 0; i < 100; i++) check.Tick(alone, 0.05f);
        Expect.Equal(0, many.Reads);
        var party = alone with { Others = [Member(2)] };
        int most = 0;
        for (int i = 0; i < 200; i++)
        {
            int before = many.Reads;
            check.Tick(party, 0.05f);
            most = Math.Max(most, many.Reads - before);
        }
        Expect.True(many.Reads >= 1000 && most < 50, $"{many.Reads} friends in parts of {most}");
        check.SongStarts(party);
        int atStart = many.Reads;
        for (int i = 0; i < 1000; i++) check.Tick(party, 0.05f);
        Expect.Equal(atStart, many.Reads);
    }

    sealed class Many : IPresence
    {
        public int Reads;
        public int FriendCount => 1000;
        public ulong Friend(int index) => (ulong)index;
        public string Read(ulong friend, string key)
        {
            Reads++;
            return "";
        }
        public void Write(string key, string value) { }
        public uint Time => 1;
    }
}
