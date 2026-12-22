using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>Several players with their own Patchbay, a game that tells all of them who is there, and a Steam that needs time.</summary>
internal sealed class PartyWorld(Random random)
{
    public const double Frame = 0.05;

    /// <summary>What Steam friends can read of each other. Every text takes its own time to each of them.</summary>
    public sealed class Steam(Random random)
    {
        readonly Dictionary<(ulong From, ulong To, string Key), List<(double At, string Text)>> texts = [];
        public readonly HashSet<(ulong, ulong)> Strangers = [];
        /// <summary>Who does not get what somebody writes from now on.</summary>
        public readonly HashSet<(ulong From, ulong To)> Lost = [];
        public double Now = 1_000_000, LeastDelay, MostDelay;
        public const ulong Players = 9;

        public void Write(ulong from, string key, string text)
        {
            for (ulong to = 1; to <= Players; to++)
            {
                if (Lost.Contains((from, to))) continue;
                if (!texts.TryGetValue((from, to, key), out var sent)) texts[(from, to, key)] = sent = [];
                double at = Now + LeastDelay + random.NextDouble() * (MostDelay - LeastDelay);
                if (sent.Count > 0) at = Math.Max(at, sent[^1].At);
                // What arrived last is still there until the next one does.
                int arrived = sent.FindLastIndex(text => text.At <= Now);
                if (arrived > 0) sent.RemoveRange(0, arrived);
                sent.Add((at, text));
            }
        }

        public string Read(ulong from, ulong to, string key) =>
            AreStrangers(from, to) || !texts.TryGetValue((from, to, key), out var sent) ? "" : sent.LastOrDefault(text => text.At <= Now).Text ?? "";

        /// <summary>Everything somebody has written, whether it arrived or not.</summary>
        public Dictionary<string, string> All(ulong from) => texts.Where(text => text.Key.From == from).GroupBy(text => text.Key.Key).ToDictionary(text => text.Key, text => text.First().Value[^1].Text);

        public bool IsUnderway(ulong from, ulong to) => texts.Any(text => text.Key.From == from && text.Key.To == to && text.Value[^1].At > Now);

        bool AreStrangers(ulong one, ulong other) => Strangers.Contains((one, other)) || Strangers.Contains((other, one));
    }

    sealed class Presence(Steam steam, ulong me, double clock) : IPresence
    {
        readonly Dictionary<string, string> written = [];

        public int FriendCount => (int)Steam.Players - 1;

        public ulong Friend(int index) => (ulong)index + 1 is var friend && friend >= me ? friend + 1 : friend;

        public string Read(ulong friend, string key) => steam.Read(friend, me, key);

        public void Write(string key, string value)
        {
            Expect.True(key.Length + value.Length < 255 && value.All(char.IsAscii), "Steam would refuse it");
            if (written.GetValueOrDefault(key, "") == value) return;
            written[key] = value;
            Expect.True(written.Count <= 20 - 6, "Steam allows 20 texts, and the game uses 6");
            steam.Write(me, key, value);
        }

        public uint Time => (uint)(steam.Now + clock);
    }

    public enum Mode { Easy, Hard, Mad = 7 }

    /// <summary>A lobby mod with its real settings, switched like <c>PartyMods</c> does it.</summary>
    public sealed class LobbyMod
    {
        public readonly ModLog Log = new("lobby");
        public readonly ModSettings Settings;
        public readonly PartyMod Mod;
        public readonly Setting<float>? Speed;
        public readonly Setting<Mode>? Mode;
        public readonly List<string> Heard = [];
        /// <summary>The speed the mod was told last.</summary>
        public float Known = 1;

        /// <param name="name">As <c>id@version</c>, and <c>#</c> with something else for another build.</param>
        public LobbyMod(string name, string? file = null, bool withSettings = true)
        {
            string[] parts = name.Split('@', '#');
            Settings = new ModSettings(file ?? Path.Combine(TestFiles.Run, "party", Path.GetRandomFileName()), name, Log);
            Mod = new PartyMod(parts[0], parts[1], parts.ElementAtOrDefault(2) ?? "", Settings);
            if (!withSettings) return;
            Speed = Settings.Bind("speed", 1f, "", min: 0.5f, max: 3f);
            Mode = Settings.Bind("mode", PartyWorld.Mode.Easy);
            Settings.Bind("colour", 1, personal: true);
            Settings.Bind("folder", "x");
            Speed.Changed += value =>
            {
                Expect.Equal(value, Speed.Value);
                Expect.True(!Log.IsSuspended, "a resting mod is not called");
                Heard.Add($"{value}");
                Known = value;
            };
            Mode.Changed += value => Heard.Add($"{value}");
        }

        public string Values => string.Join(' ', Settings.Shared.Select(setting => $"{setting.Key}={setting}"));
    }

    public sealed class Player(ulong number, PartyCheck? check, LobbyMod[] mods)
    {
        public readonly ulong Number = number;
        /// <summary>Null for somebody without Patchbay.</summary>
        public readonly PartyCheck? Check = check;
        public readonly LobbyMod[] Mods = mods;
        public readonly Queue<(double At, Action Action)> Inbox = [];
        /// <summary>The party now, and in the last frame.</summary>
        public Party? Party, LastParty;
        public bool InSong, EnteredLate;
        /// <summary>When his game knew the party, it was playing already.</summary>
        public bool CameWithSong;
        /// <summary>When the player entered the song, when he heard that it starts, and the last frame before that.</summary>
        public double Entered, HeardOfSong, LastBeforeSong;
        /// <summary>Until then the game stands still. What arrives meanwhile is handled in the first frame after it.</summary>
        public double StandsStillUntil;
        /// <summary>When the game stops waiting and loads the song.</summary>
        public double? Loads;
        public double LastFrame;
        (bool, Agreement?, bool, IReadOnlyCollection<string>)? applied;

        /// <summary>The mods that are on, with all values that count.</summary>
        public string State { get; private set; } = "";

        public void Apply()
        {
            if (Check is null || applied == Check.Counting) return;
            applied = Check.Counting;
            var on = Mods.Where(mod => Check.MayUse(mod.Mod.Id)).ToList();
            foreach (var mod in on) mod.Settings.Agree(Check.Agreed?.Mods.GetValueOrDefault(mod.Mod.Id) is { } values ? PartyRecord.Values(values) : null, !Check.IsHost);
            foreach (var mod in Mods) mod.Log.IsSuspended = !on.Contains(mod);
            foreach (var mod in Mods.Except(on)) mod.Settings.Agree(null, false);
            foreach (var mod in on) mod.Settings.Announce();
            Describe();
        }

        /// <summary>A mod goes on or off while the game runs, which is not possible during a song.</summary>
        public void Toggle(LobbyMod mod)
        {
            mod.Mod.IsWanted = !mod.Mod.IsWanted;
            Check!.Use([.. Mods.Select(mod => mod.Mod)]);
            applied = null;
            Apply();
        }

        public void Describe() => State = string.Join(", ", Mods.Where(mod => !mod.Log.IsSuspended).Select(mod => $"{mod.Mod.Id} {mod.Values}"));

        public string OnIds => string.Join(' ', Mods.Where(mod => !mod.Log.IsSuspended).Select(mod => mod.Mod.Id));
    }

    public readonly Steam Texts = new(random);
    /// <summary>Everybody whose game runs, and those of them who are in the party, in the order they came.</summary>
    public readonly SortedDictionary<ulong, Player> Players = [];
    public readonly List<ulong> Members = [];
    public ulong Host = 1;
    public bool IsPlaying;
    /// <summary>When somebody came last.</summary>
    public double LastJoin;
    /// <summary>The longest time the game needs to tell somebody what happened, and how long it may wait before it loads a song.</summary>
    public double GameDelay, LoadingDelay;
    public double ClockDifference;
    /// <summary>Players the game is still preparing the party for.</summary>
    readonly HashSet<ulong> entering = [];
    public bool IsAnybodyEntering => entering.Count > 0;

    public static PartyMember Member(ulong player) => new(PartyRecord.Tag([(byte)player]), $"P{player}");

    public Player this[ulong player] => Players[player];

    /// <summary>Starts a game.</summary>
    /// <param name="player">1 to 9.</param>
    /// <param name="mods">Null for somebody without Patchbay.</param>
    public Player Start(ulong player, params LobbyMod[]? mods)
    {
        var check = mods is null ? null : new PartyCheck(new Presence(Texts, player, random.NextDouble() * ClockDifference), [.. mods.Select(mod => mod.Mod)]);
        return Players[player] = new Player(player, check, mods ?? []);
    }

    /// <summary>The game tells everybody in the same order, but not at the same time. The one who did it knows at once.</summary>
    public void Tell(Action<Player> what, ulong first = 0)
    {
        foreach (var player in Players.Values)
        {
            double at = Texts.Now + (player.Number == first ? 0 : random.NextDouble() * GameDelay);
            if (player.Inbox.Count > 0) at = Math.Max(at, player.Inbox.Last().At);
            if (at <= Texts.Now && player.StandsStillUntil <= Texts.Now) what(player);
            else player.Inbox.Enqueue((at, () => what(player)));
        }
    }

    public void PartyChanged(ulong first = 0)
    {
        ulong[] members = [.. Members];
        ulong[] unready = [.. entering];
        var (host, playing) = (Host, IsPlaying);
        Tell(player =>
        {
            if (playing && player.Party is not { IsPlaying: true }) (player.HeardOfSong, player.LastBeforeSong) = (Texts.Now, player.LastFrame == 0 ? Texts.Now : player.LastFrame);
            player.Party = !members.Contains(player.Number) ? null
                : new Party(Member(player.Number).Tag, Member(host).Tag, [.. members.Where(other => other != player.Number).Select(Member)], !unready.Contains(player.Number), playing);
        }, first);
    }

    /// <summary>Comes into the party. The own game does not know everybody at once.</summary>
    public PartyWorld Join(ulong player, bool isReady = true)
    {
        Members.Add(player);
        LastJoin = Texts.Now;
        if (!isReady) entering.Add(player);
        PartyChanged(player);
        return this;
    }

    public void Ready(ulong player)
    {
        if (entering.Remove(player)) PartyChanged(player);
    }

    public PartyWorld Leave(ulong player)
    {
        Members.Remove(player);
        entering.Remove(player);
        if (Host == player && Members.Count > 0) Host = Members[random.Next(Members.Count)];
        if (Players.TryGetValue(player, out var leaving)) SongEnds(leaving);
        PartyChanged(player);
        return this;
    }

    /// <summary>The game ends without a word. Steam takes the texts away.</summary>
    public void Crash(ulong player)
    {
        Players.Remove(player);
        foreach (string key in Texts.All(player).Keys) Texts.Write(player, key, "");
    }

    /// <summary>Everybody who is ready goes into a song.</summary>
    public PartyWorld StartSong()
    {
        IsPlaying = true;
        PartyChanged(Host);
        ulong host = Host;
        ulong[] ready = [.. Members.Except(entering)];
        Tell(player =>
        {
            if (!ready.Contains(player.Number) || player.Party is not { IsPlaying: true }) return;
            if (player.Number == host || LoadingDelay == 0) Enter(player, late: false);
            else player.Loads = Texts.Now + random.NextDouble() * LoadingDelay;
        }, host);
        return this;
    }

    /// <summary>A song starts loading for one player.</summary>
    public void Enter(Player player, bool late)
    {
        (player.InSong, player.EnteredLate, player.Entered) = (true, late, Texts.Now);
        player.Check?.SongStarts(player.Party);
        player.Apply();
    }

    public PartyWorld EndSong()
    {
        IsPlaying = false;
        PartyChanged(Host);
        foreach (var player in Players.Values) SongEnds(player);
        return this;
    }

    public void SongEnds(Player player)
    {
        (player.InSong, player.Loads) = (false, null);
        player.Check?.SongEnds();
    }

    /// <summary>One frame of all games.</summary>
    public void Step()
    {
        Texts.Now += Frame;
        foreach (var player in Players.Values)
        {
            if (player.StandsStillUntil > Texts.Now) continue;
            // The game does its own work first.
            while (player.Inbox.TryPeek(out var news) && news.At <= Texts.Now) player.Inbox.Dequeue().Action();
            if (player.Loads <= Texts.Now)
            {
                player.Loads = null;
                // He may have left meanwhile, or the song is over.
                if (player.Party is { IsPlaying: true }) Enter(player, late: false);
            }
            player.Check?.Tick(player.Party, player.LastFrame == 0 ? (float)Frame : (float)(Texts.Now - player.LastFrame));
            player.LastFrame = Texts.Now;
            player.CameWithSong = player.Party is { IsPlaying: true } && (player.CameWithSong || player.LastParty is null or { IsComplete: false });
            player.LastParty = player.Party;
            player.Apply();
        }
    }

    public PartyWorld Run(double seconds)
    {
        for (double left = seconds; left > 0; left -= Frame) Step();
        return this;
    }
}
