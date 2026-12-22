using RebirthClient.Gameplay;

namespace Patchbay.Internal;

/// <summary>Compares the band's score from frame to frame while somebody wants to know.</summary>
/// <remarks>Comes after <see cref="SongWatch"/>, so that a song has started before its score changes.</remarks>
internal static class ScoreWatch
{
    public static readonly GameGroup Group = new("Game.Score", static () => [typeof(ScoreWatch)], static () => Frame(), SongWatch.Group);
    public static readonly HandlerList<Action<BandScore>> Changed = new("Game.Score.Changed");

    static int round;
    static BandScore last;

    public static BandScore? Current => Stage.Playing is { } manager ? Read(manager) : null;

    static void Frame()
    {
        if (!Changed.IsUsed || Stage.Playing is not { } manager) return;
        var now = Read(manager);
        if (round == Stage.Round && now == last) return;
        (round, last) = (Stage.Round, now);
        Changed.Raise(now, static (handler, score) => handler(score));
    }

    public static BandScore Read(GameplayManager manager) => new(
        manager.BandScore, manager.BandStreak, manager.BandHealth, manager.BandStars, manager.BandAccuracy, manager.BandNotesHit, manager.BandTotalNotes);
}
