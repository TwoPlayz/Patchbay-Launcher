using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>
/// Long evenings with everything that can happen in a party, at random. In every frame of every
/// song all players with Patchbay have to use the same mods with the same values.
/// </summary>
internal static class PartySimulation
{
    /// <summary>The game counts down before a song.</summary>
    const double CountdownAfterSong = 5;

    sealed class Result
    {
        public int Songs, LateEntries, SongsWithMods;
        /// <summary>Why the players of a song did not agree, and how often.</summary>
        public readonly SortedDictionary<string, int> Violations = [];
    }

    /// <param name="Name">For the report.</param>
    /// <param name="GameDelay">Seconds the game itself may need to tell somebody what happened.</param>
    /// <param name="LoadingDelay">Seconds the game of a guest may wait before it loads a song.</param>
    /// <param name="StandsStill">Seconds a game may stand still now and then.</param>
    /// <param name="IsLossy">Whether some texts never arrive.</param>
    sealed record Conditions(string Name, double GameDelay = 0, double LoadingDelay = 0, double StandsStill = 0, bool IsLossy = false);

    /// <param name="seed">Everything follows from it.</param>
    /// <param name="minutes">Length.</param>
    /// <param name="conditions">What goes wrong.</param>
    /// <param name="result">Is added to.</param>
    static void Evening(int seed, double minutes, Conditions conditions, Result result)
    {
        var random = new Random(seed);
        var world = new PartyWorld(random) { GameDelay = conditions.GameDelay, LoadingDelay = conditions.LoadingDelay, ClockDifference = 1 };
        (world.Texts.LeastDelay, world.Texts.MostDelay) = (0.2, 3);
        // Not all guests are friends with each other.
        if (random.Next(3) == 0)
            for (int pair = 0; pair < 2; pair++) world.Texts.Strangers.Add(((ulong)random.Next(1, 4), (ulong)random.Next(4, 7)));
        if (random.Next(3) == 0) world.Texts.Strangers.Add((2, 3));
        // Hectic and calm evenings: an agreement needs a quarter of a minute without anybody coming.
        int longestQuiet = random.Next(2) == 0 ? 30 : 300;
        var moments = new HashSet<uint>();
        var hosts = new List<(double At, ulong Host)>();
        // Players who are out of the party, and when they come back.
        var away = new List<(ulong Player, double At, bool Crashed)>();
        var later = new List<(double At, Action Action)>();
        double songEnds = 0, started = 0, nextSong = world.Texts.Now + 5, nextEvent = world.Texts.Now;
        string? violation = null;
        bool hasMods = false;
        var stateInSong = new Dictionary<ulong, string>();

        PartyWorld.LobbyMod[]? Mods() => random.Next(8) == 0 ? null
            : [.. new[] { "a.notes@1.0.0", random.Next(6) == 0 ? "b.speed@2.0.0" : "b.speed@1.0.0", "c.extra@1.0.0" }.Where((_, i) => i == 0 || random.Next(4) > 0).Select(name =>
            {
                var mod = new PartyWorld.LobbyMod(name);
                Change(mod);
                return mod;
            })];
        void Change(PartyWorld.LobbyMod mod)
        {
            if (random.Next(2) == 0) mod.Speed!.Value = random.Next(1, 7) / 2f;
            else mod.Mode!.Value = random.Next(2) == 0 ? PartyWorld.Mode.Hard : PartyWorld.Mode.Mad;
        }
        void Arrive(ulong player)
        {
            if (world.Members.Contains(player)) return;
            if (world.Members.Count == 0) world.Host = player;
            world.Join(player, isReady: false);
            later.Add((world.Texts.Now + random.NextDouble(), () =>
            {
                world.Ready(player);
                // Whoever was in this song before is asked whether he wants to go on.
                if (world.IsPlaying) later.Add((world.Texts.Now + 0.2 + conditions.GameDelay + random.NextDouble() * 2, () =>
                {
                    if (!world.IsPlaying || world.Texts.Now > songEnds - 1 || !world.Members.Contains(player) || world.Players.GetValueOrDefault(player) is not { InSong: false, Party.IsComplete: true } late) return;
                    result.LateEntries++;
                    world.Enter(late, late: true);
                }));
            }));
        }

        for (ulong player = 1; player <= 2 + (ulong)random.Next(3); player++)
        {
            world.Start(player, Mods());
            Arrive(player);
        }
        if (conditions.IsLossy) world.Texts.Lost.Add(((ulong)random.Next(1, 4), (ulong)random.Next(1, 4)));

        double end = world.Texts.Now + minutes * 60;
        while (world.Texts.Now < end)
        {
            double now = world.Texts.Now;
            // Nobody can be ready who is still entering, and the host's game does not start a song while it stands still.
            if (!world.IsPlaying && now >= nextSong && world.Members.Count > 0 && !world.IsAnybodyEntering && !(world.Players.GetValueOrDefault(world.Host)?.StandsStillUntil > now))
            {
                started = now;
                songEnds = now + 10 + random.NextDouble() * 40;
                world.StartSong();
                result.Songs++;
                (violation, hasMods) = (null, false);
                stateInSong.Clear();
            }
            foreach (var due in later.Where(item => item.At <= now).ToArray())
            {
                later.Remove(due);
                due.Action();
            }
            foreach (var back in away.Where(player => player.At <= now).ToArray())
            {
                away.Remove(back);
                if (back.Crashed && !world.Players.ContainsKey(back.Player)) world.Start(back.Player, random.Next(4) == 0 ? null : Mods());
                Arrive(back.Player);
            }
            if (world.IsPlaying && (now >= songEnds || now > started + 1 && !world.Players.Values.Any(player => player.InSong)))
            {
                world.IsPlaying = false;
                world.PartyChanged(world.Host);
                foreach (var player in world.Players.Values.Where(player => player.InSong))
                {
                    player.InSong = false;
                    later.Add((now + random.NextDouble() * 2, () => player.Check?.SongEnds()));
                }
                nextSong = now + 2 + CountdownAfterSong + random.NextDouble() * random.Next(5, 60);
            }
            if (now >= nextEvent)
            {
                nextEvent = now + random.NextDouble() * random.Next(2, longestQuiet);
                Something();
            }
            if (conditions.StandsStill > 0)
                foreach (var player in world.Players.Values)
                    if (player.StandsStillUntil < now && random.NextDouble() < PartyWorld.Frame / 10) player.StandsStillUntil = now + random.NextDouble() * conditions.StandsStill;
            world.Step();
            if (hosts.Count == 0 || hosts[^1].Host != world.Host) hosts.Add((now, world.Host));
            foreach (var player in world.Players.Values)
                if (player.Check?.Agreed is { Start: > 0 } agreement) moments.Add(agreement.Start);
            if (world.IsPlaying) Compare();
        }

        void Something()
        {
            var members = world.Members.Where(world.Players.ContainsKey).ToList();
            if (members.Count == 0) return;
            ulong one = members[random.Next(members.Count)];
            switch (random.Next(10))
            {
                case 0 or 1:
                    ulong guest = (ulong)random.Next(1, 7);
                    if (world.Members.Count >= 4 || world.Members.Contains(guest) || away.Any(player => player.Player == guest)) break;
                    world.Start(guest, Mods());
                    Arrive(guest);
                    break;
                case 2:
                    world.Leave(one);
                    break;
                case 3 or 4:
                    world.Leave(one);
                    away.Add((one, now() + 0.1 + random.NextDouble() * 10, false));
                    break;
                case 5:
                    // The server notices after a while, long before the game is running again.
                    world.Crash(one);
                    later.Add((now() + random.NextDouble() * 8, () => world.Leave(one)));
                    away.Add((one, now() + 15 + random.NextDouble() * 20, true));
                    break;
                case 6:
                    if (world.Members.Contains(one)) world.Host = one;
                    world.PartyChanged(one);
                    break;
                case 7:
                    if (world[one] is { InSong: false, Mods.Length: > 0 } player) player.Toggle(player.Mods[random.Next(player.Mods.Length)]);
                    break;
                default:
                    var changing = random.Next(3) == 0 || !members.Contains(world.Host) ? world[one] : world[world.Host];
                    if (changing.Mods.Length == 0) break;
                    Change(changing.Mods[random.Next(changing.Mods.Length)]);
                    changing.Describe();
                    break;
            }
            double now() => world.Texts.Now;
        }

        void Compare()
        {
            var players = world.Players.Values.Where(player => player is { InSong: true, Check: not null } && world.Members.Contains(player.Number)).ToList();
            foreach (var player in players)
            {
                foreach (var mod in player.Mods.Where(mod => !mod.Log.IsSuspended)) Expect.Equal(mod.Speed!.Value, mod.Known);
                if (!player.Check!.IsAlone && stateInSong.TryGetValue(player.Number, out string? before) && before != player.State && player.Entered < world.Texts.Now - PartyWorld.Frame * 2)
                    throw new Exception($"Seed {seed}: \"{before}\" became \"{player.State}\" during a song");
                stateInSong[player.Number] = player.State;
            }
            if (players.Count < 2) return;
            if (!hasMods && players.All(player => player.State.Length > 0 && player.Check!.Agreed is not null)) (hasMods, _) = (true, result.SongsWithMods++);
            if (violation is not null) return;
            foreach (var one in players)
                foreach (var other in players.Where(other => other.Number > one.Number && other.State != one.State))
                {
                    violation ??= Reason(one, other);
                    result.Violations[violation] = result.Violations.GetValueOrDefault(violation) + 1;
                    return;
                }
        }

        string Reason(PartyWorld.Player one, PartyWorld.Player other)
        {
            PartyWorld.Player[] both = [one, other];
            if (both.Any(player => player.Check!.Missing.Count > 0)) return "allowed: somebody enters the song without having its mods, and is told";
            if (both.Any(player => player.Check!.IsSongUnknown)) return "allowed: somebody enters the song and cannot read what it is played with, and is told";
            if (conditions.IsLossy && both.Any(player => world.Texts.Lost.Any(pair => pair.From == player.Number || pair.To == player.Number))) return "allowed: somebody whose texts never arrive";
            // The clocks differ by up to a second. A game that stands still learns later what happened, and not in which order.
            const double Tolerance = PartyWorld.Frame * 2;
            double first = both.Min(player => player.EnteredLate ? player.Entered : player.LastBeforeSong), last = both.Max(player => player.EnteredLate ? player.Entered : player.HeardOfSong);
            if (moments.Any(moment => moment >= first - Tolerance && moment - 1 <= last + Tolerance))
                return last - first <= Tolerance ? "allowed: the song starts while the clocks reach the moment" : "the clocks reach the moment while one of them has not heard yet that the song starts";
            if (both.Any(player => !player.EnteredLate && player.HeardOfSong - player.LastBeforeSong > Tolerance && world.LastJoin >= player.LastBeforeSong && world.LastJoin <= player.HeardOfSong)) return "a game stands still while somebody comes and the song starts";
            if (moments.Any(moment => hosts.Any(change => Math.Abs(change.At - moment) <= 1.5 && Math.Abs(started - change.At) < 5))) return "the host changes while the clocks reach the moment, and the song starts right after";
            if (!world.Players.ContainsKey(world.Host)) return "the host crashes before all know the moment, and the song starts before the game notices";
            foreach (var late in both)
                if ((late.EnteredLate || late.CameWithSong) && world.Players.Keys.Any(from => world.Texts.IsUnderway(from, late.Number))) return "somebody enters a running song before the texts about it arrive";
            return $"other: seed {seed} at {world.Texts.Now - 1_000_000:0.0}: P{one.Number} \"{one.State}\", P{other.Number} \"{other.State}\", host P{world.Host}";
        }
    }

    public static void PlayersInASongAgree()
    {
        // More evenings: PATCHBAY_EVENINGS=2000.
        int evenings = int.TryParse(Environment.GetEnvironmentVariable("PATCHBAY_EVENINGS"), out int wanted) ? wanted : 200;
        foreach (var conditions in (Conditions[])[new("only the texts are slow"), new("the game is slow too", GameDelay: 0.3, LoadingDelay: 1), new("and stands still", GameDelay: 0.3, LoadingDelay: 1, StandsStill: 1.5)])
        {
            var result = Evenings(evenings, conditions);
            Expect.Equal(0, result.Violations.Where(violation => violation.Key.StartsWith("other", StringComparison.Ordinal)).Sum(violation => violation.Value));
            Expect.True(result.SongsWithMods > result.Songs / 7, "the mods are used at all");
        }
        Evenings(evenings, new("some texts never arrive", IsLossy: true));
    }

    static Result Evenings(int count, Conditions conditions)
    {
        var result = new Result();
        Parallel.For(0, count, () => new Result(), (seed, _, own) =>
        {
            Evening(seed, minutes: 10, conditions, own);
            return own;
        }, own =>
        {
            lock (result)
            {
                result.Songs += own.Songs;
                result.LateEntries += own.LateEntries;
                result.SongsWithMods += own.SongsWithMods;
                foreach (var (reason, times) in own.Violations) result.Violations[reason] = result.Violations.GetValueOrDefault(reason) + times;
            }
        });
        Console.WriteLine($"        {result.Songs} songs, {result.LateEntries} late entries, {result.SongsWithMods} songs of several players with mods: {conditions.Name}");
        foreach (var (reason, times) in result.Violations) Console.WriteLine($"        {100.0 * times / result.Songs:0.00}% {times} x {reason}");
        return result;
    }
}
