using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>Join codes with a Steam that only exists here, and the question about the mods of a party.</summary>
internal static class JoinCodeTests
{
    const string Room = "secret-key:0f8fad5b-d9cb-469f-a165-70867728950e";

    /// <summary>All players see the same lobbies. Every call needs two looks.</summary>
    sealed class Steam : ILobbies
    {
        public readonly Dictionary<ulong, Dictionary<string, string>> Open = [];
        readonly Dictionary<ulong, int> looks = [];
        readonly Dictionary<ulong, (string Key, string Value)> searches = [];
        ulong last = 100;
        List<ulong> found = [];
        public bool Fails;

        public ulong StartCreating() => ++last;

        public ulong StartSearch(string key, string value)
        {
            searches[++last] = (key, value);
            return last;
        }

        public bool? IsDone(ulong call)
        {
            looks[call] = looks.GetValueOrDefault(call) + 1;
            return looks[call] < 2 ? null : !Fails;
        }

        public ulong Created(ulong call)
        {
            Open[call] = [];
            return call;
        }

        public int Found(ulong call)
        {
            var (key, value) = searches[call];
            found = [.. Open.Where(lobby => lobby.Value.GetValueOrDefault(key) == value).Select(lobby => lobby.Key)];
            return found.Count;
        }

        public ulong Lobby(int index) => found[index];
        public string Read(ulong lobby, string key) => Open[lobby].GetValueOrDefault(key, "");
        public bool Write(ulong lobby, string key, string value) => (Open[lobby][key] = value) is not null;
        public void Leave(ulong lobby) => Open.Remove(lobby);
    }

    /// <summary>Plays the frames of the game until the task is over.</summary>
    static T Wait<T>(Task<T> task)
    {
        for (long until = Environment.TickCount64 + 20_000; !task.IsCompleted && Environment.TickCount64 < until; Thread.Sleep(1)) MainThread.RunWaiting();
        Expect.True(task.IsCompleted, "it takes too long");
        return task.Result;
    }

    public static void CodesAreReadAsPeopleTypeThem()
    {
        Expect.Equal("K7QP-M2XF", PartyCodes.Read(" k7qp m2xf\n"));
        Expect.Equal("K7QP-M2XF", PartyCodes.Read("K7QPM2XF"));
        foreach (string wrong in (string[])["", "K7QP-M2X", "K7QP-M2XFA", "K7QP-M2X0", "K7QP-M2XI", Room]) Expect.Equal(null, PartyCodes.Read(wrong));
        string code = PartyCodes.New();
        Expect.Equal(code, PartyCodes.Read(code));
        Expect.True(code != PartyCodes.New(), "every code is another one");
    }

    public static void AFriendFindsTheParty()
    {
        var steam = new Steam();
        JoinCodes host = new(() => steam), friend = new(() => steam);
        string code = Wait(host.Create(Room))!;
        Expect.Equal(code, PartyCodes.Read(code));
        Expect.Equal(code, Wait(host.Create(Room)));
        Expect.Equal(1, steam.Open.Count);
        Expect.True(!steam.Open.Single().Value.Values.Any(value => value.Contains("secret") || value.Contains(code)), "Steam and others only see what they cannot read");
        Expect.Equal(Room, Wait(friend.Find(code)));
        Expect.Equal(null, Wait(friend.Find(PartyCodes.New())));

        // Another party has another code, and the old one is over.
        string next = Wait(host.Create("other:party"))!;
        Expect.Equal(1, steam.Open.Count);
        Expect.Equal("other:party", Wait(friend.Find(next)));
        Expect.Equal(null, Wait(friend.Find(code)));
        host.Close();
        Expect.Equal(0, steam.Open.Count);
    }

    public static void APartyCanEndTooEarly()
    {
        var steam = new Steam();
        var host = new JoinCodes(() => steam);
        var code = host.Create(Room);
        host.Close();
        Expect.Equal(null, Wait(code));
        Expect.Equal(0, steam.Open.Count);
    }

    public static void ItWorksWithoutSteam()
    {
        using var capture = new LogCapture();
        var codes = new JoinCodes(static () => throw new InvalidOperationException("the game runs without Steam"));
        Expect.Equal(null, Wait(codes.Create(Room)));
        ExpectNoAnswer(codes);
        var steam = new Steam { Fails = true };
        codes = new JoinCodes(() => steam);
        Expect.Equal(null, Wait(codes.Create(Room)));
        // The player should not look for a mistake in the code then.
        ExpectNoAnswer(codes);
        steam.Fails = false;
        Expect.True(Wait(codes.Create(Room)) is not null, "it is tried again");
    }

    static void ExpectNoAnswer(JoinCodes codes)
    {
        try
        {
            Wait(codes.Find(PartyCodes.New()));
        }
        catch (AggregateException exception) when (exception.InnerException is IOException problem)
        {
            Expect.Contains("Steam does not answer", problem.Message);
            return;
        }
        Expect.True(false, "nobody hears that Steam does not answer");
    }

    public static void OthersCannotSendNonsense()
    {
        var steam = new Steam();
        JoinCodes host = new(() => steam), friend = new(() => steam);
        string code = Wait(host.Create(Room))!;
        var real = steam.Open.Single().Value;
        // Somebody copies the name of the lobby, but does not know the code.
        steam.Open[1] = new(real) { ["patchbay_room"] = Convert.ToBase64String(new byte[80]) };
        steam.Open[2] = new(real) { ["patchbay_room"] = "no base64!" };
        steam.Open[3] = new(real) { ["patchbay_room"] = "" };
        Expect.Equal(Room, Wait(friend.Find(code)));
    }

    static OfferedMod Mod(string name, OfferState state, string reason = "", params string[] warnings) => new(name.ToLowerInvariant(), name, "1.0.0", state, reason, warnings);

    static PartyOffer Offer(params OfferedMod[] mods) => new("Kim", mods, [], 0, null);

    public static void PlayersAreAskedAboutTheModsOfAParty()
    {
        var (text, yes, no, canInstall) = PartyText.Ask(Offer(Mod("Skins", OfferState.Store)) with { DownloadSize = 3_140_000 });
        Expect.Equal("Kim plays with Skins. Install it to play together (3.1 MB).", text);
        Expect.Equal(("Install", "Leave party", true), (yes, no, canInstall));

        text = PartyText.Ask(Offer(Mod("A", OfferState.Off), Mod("B", OfferState.Off), Mod("C", OfferState.Local))).Text;
        Expect.Equal("Kim plays with A and B. Install them to play together.\nKim has a local mod that the store does not have: C. Ask them for it to play with it.", text);

        (text, yes, _, canInstall) = PartyText.Ask(Offer(Mod("C", OfferState.Local), Mod("D", OfferState.Refused, "It needs a newer Patchbay.")));
        Expect.Equal("Kim has a local mod that the store does not have: C. Ask them for it to play with it.\nD cannot be used here. It needs a newer Patchbay.", text);
        Expect.Equal(("Stay", false), (yes, canInstall));

        text = PartyText.Ask(Offer([.. "ABCDEF".Select(name => Mod(name.ToString(), OfferState.Local))]) with { Host = "", Problem = "The store cannot be reached." }).Text;
        Expect.Equal("The host plays with A, B, C, D and 2 more. The store cannot be reached.", text);
        Expect.Contains("Skins: it reads files", PartyText.Ask(Offer(Mod("Skins", OfferState.Store, "", "it reads files"))).Text);
    }
}
