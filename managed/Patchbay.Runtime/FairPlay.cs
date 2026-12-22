using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// Lets modded players keep playing online with their friends and see their own scores, without
/// competing on the official leaderboards or earning achievements. This is a promise, not a security
/// boundary: mods run with all rights of the game and could undo it.
/// </summary>
internal sealed unsafe class FairPlay
{
    const string Client = "RebirthClient.Common.dll";
    const string Scenes = "RebirthClient.Scenes.dll";
    const string Achievements = "RebirthClient.Common.Achievements";
    const string Gameplay = "RebirthClient.Gameplay.GameplayManager";
    const string Social = "RebirthClient.Common.Players.Network.SocialManager";
    const string SearchPage = "RebirthClient.SearchOpenPartyMenu";
    const string CrashReports = "Common.Integration.Sentry.dll";

    /// <summary>A status after which the game gives up. After most others it tries again.</summary>
    const int Forbidden = 403;

    public const string Reason = "Patchbay cannot keep modded scores off the leaderboards in this version of the game";

    static readonly ModLog Log = new("fair play");

    /// <summary>Why no mod may run, or null while everything is as it should be.</summary>
    public string? Problem { get; private set; }

    /// <summary>Installs the gates. Has to happen before the game's first scene.</summary>
    public FairPlay()
    {
        // The only upload of scores and replays. The empty result means "connection failed" to the
        // game, which then saves the score on this computer as always.
        Require(Client, "RebirthApiClient.Unity.RebirthApiManager.StartStream(RebirthApiClient.Core.Track.TrackingStreamHeader, RebirthApiClient.Core.Track.PerformanceLog, System.Threading.CancellationToken, System.Nullable`1)",
            PatchKind.Before, Skip, resultSize: 40);
        // Not the Steam calls: the game would remember these as sent and never send them again.
        Require(Client, $"{Achievements}.CheckboxAchievement.MarkCompletion()", PatchKind.Before, Skip);
        Require(Client, $"{Achievements}.CountedAchievement.set_Progression(System.Int32)", PatchKind.Before, Skip);
        Require(Client, $"{Achievements}.SongTrackingAchievement.AddSong(System.String)", PatchKind.Before, Skip);

        Try("A friend who loses the connection during a song may stay invisible until the next one", () =>
            Gate(Scenes, $"{Gameplay}.SpawnPlayers()", PatchKind.After, ForgetUploadLists()));
        // Friends, invitations and rejoining go other ways and stay as they are.
        Try("Searching for a party with strangers stays possible", () =>
        {
            var showFailure = Engine.Method(Scenes, $"{SearchPage}.OpenSearchFailedDialogue()");
            long refused = 0;
            Gate(Client, $"{Social}.StartMatchmaking(System.Threading.CancellationToken)", PatchKind.Before, Skip, resultSize: 16);
            Gate(Client, $"{Social}.QuickJoinRoom(System.Boolean, System.Threading.CancellationToken)", PatchKind.Before, (ref CallState state, int next) =>
            {
                refused = Environment.TickCount64;
                ((int*)state.Result)[2] = Forbidden;
                return Flow.Skip;
            }, resultSize: 16);
            // The search starts before its page is there to hear that it failed. It would wait for minutes.
            Gate(Scenes, $"{SearchPage}.OnEnable()", PatchKind.After, (ref CallState state, int next) =>
            {
                if (refused != 0 && Environment.TickCount64 - refused < 1000) showFailure.Invoke((nint)state.Slots[0], null, null);
                refused = 0;
                return Flow.Continue;
            });
        });
        Try("Modded songs may count in the usage statistics of the game", () =>
            Gate(Scenes, "RebirthClient.Gameplay.GameplayAnalyticsReporter.TrySubmit(System.Collections.Generic.IReadOnlyList`1, RebirthClient.Common.Loading.GameplayParameters, RebirthCommon.Engine.Stats.ResultStats)", PatchKind.Before, Skip));
        Try("Crashes caused by mods may be reported to the makers of the game", () =>
            Gate(CrashReports, "RebirthClient.Common.Integration.SentryOptionConfiguration.Configure(Sentry.Unity.SentryUnityOptions)", PatchKind.After, NoCrashReports));
    }

    void Require(string image, string method, PatchKind kind, PatchBody body, int resultSize = 0)
    {
        try
        {
            Gate(image, method, kind, body, resultSize);
        }
        catch (Exception exception) when (exception is TypeLoadException or InvalidOperationException)
        {
            Problem ??= $"{Reason}, so it does not run mods: {exception.Message}.";
        }
    }

    static void Try(string consequence, Action install)
    {
        try
        {
            install();
        }
        catch (Exception exception) when (exception is TypeLoadException or InvalidOperationException)
        {
            Log.Warn($"{consequence}: {exception.Message}");
        }
    }

    static void Gate(string image, string method, PatchKind kind, PatchBody body, int resultSize = 0)
    {
        var target = Engine.Method(image, method);
        // Skipping hands out an empty result, so its size has to be the one that was checked.
        int size = target.Signature.Result.Size;
        if (size != resultSize) throw new InvalidOperationException($"{method} returns {size} bytes instead of {resultSize}");
        PatchChain.Add(target, new Patch(kind, method, Log, Priority.First, body, isEssential: true));
    }

    static Flow Skip(ref CallState state, int next) => Flow.Skip;

    /// <summary>
    /// The game keeps a list of inputs per uploading player. When a friend's connection comes back it
    /// looks the friend up there without asking whether anything is uploaded, fails, and never shows
    /// the friend again. Without any list it does not look.
    /// </summary>
    static PatchBody ForgetUploadLists()
    {
        var type = Engine.Class(Scenes, Gameplay);
        int upload = type.FieldOffset("_performanceServerJson"), lists = type.FieldOffset("_trackerInputs");
        return (ref CallState state, int next) =>
        {
            nint manager = (nint)state.Slots[0];
            // Clearing a reference needs no word to the garbage collector.
            if (*(nint*)(manager + upload) == 0) *(nint*)(manager + lists) = 0;
            return Flow.Continue;
        };
    }

    static Flow NoCrashReports(ref CallState state, int next)
    {
        byte enabled = 0;
        nint argument = (nint)(&enabled);
        Engine.Method("Sentry.Unity.dll", "Sentry.Unity.SentryUnityOptions.set_Enabled(System.Boolean)").Invoke((nint)state.Slots[1], &argument, null);
        return Flow.Continue;
    }
}
