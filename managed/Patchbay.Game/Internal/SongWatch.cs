using RebirthClient.Gameplay;
using RebirthCommon.Info;

namespace Patchbay.Internal;

/// <summary>Turns the states of a song into the events of <see cref="Game.Songs"/>.</summary>
internal static class SongWatch
{
    public static readonly GameGroup Group = new("Game.Songs", static () => [typeof(SongWatch)], static () => Frame(), Stage.Group,
        static () => [
            (GameplayType.Quickplay, nameof(GameplayType.Quickplay)), (GameplayType.Practice, nameof(GameplayType.Practice)),
            (GameplayType.Campaign, nameof(GameplayType.Campaign)), (GameplayType.Karaoke, nameof(GameplayType.Karaoke)),
            (GameplayMode.Judgements, nameof(GameplayMode.Judgements)),
        ]);
    public static readonly HandlerList<Action<Song>> Started = new("Game.Songs.Started"), Paused = new("Game.Songs.Paused"),
        Resumed = new("Game.Songs.Resumed"), Left = new("Game.Songs.Left");
    public static readonly HandlerList<Action<SongResult>> Finished = new("Game.Songs.Finished");

    static int round;
    static bool wasPaused;

    public static Song? Current { get; private set; }

    public static bool IsPaused => Stage.Playing is { Paused: true };

    public static TimeSpan Position => Stage.Playing is { } manager ? Time(manager.SongTime.Value) : default;

    public static float Speed => Stage.Playing is { } manager ? manager.SongSpeedPercentage / 100f : 1;

    static TimeSpan Time(long microseconds) => TimeSpan.FromTicks(microseconds * TimeSpan.TicksPerMicrosecond);

    static void Frame()
    {
        var manager = Stage.Playing;
        if (Current is { } song && (manager is null || round != Stage.Round))
        {
            Current = null;
            Left.Raise(song, static (handler, song) => handler(song));
        }
        if (manager is null) return;
        if (round != Stage.Round)
        {
            round = Stage.Round;
            wasPaused = false;
            Current = Read(manager);
            Started.Raise(Current, static (handler, song) => handler(song));
        }
        if (Current is null || manager.Paused == wasPaused) return;
        wasPaused = !wasPaused;
        (wasPaused ? Paused : Resumed).Raise(Current, static (handler, song) => handler(song));
    }

    /// <summary>The game calls this in every frame from the end on, so only the first one counts.</summary>
    [After(typeof(GameplayManager), nameof(GameplayManager.FinishSong))]
    static void AfterFinish(GameplayManager self)
    {
        if (Current is not { } song || !self._songEndHandled) return;
        // Whether the band failed does not matter: with "no fail" a party plays on to the end.
        bool completed = self.SongTime.Value >= self.EndTime.Value;
        var result = new SongResult(song, ScoreWatch.Group.IsAvailable ? ScoreWatch.Read(self) : default, completed);
        Current = null;
        Finished.Raise(result, static (handler, result) => handler(result));
    }

    static Song Read(GameplayManager manager)
    {
        var entry = manager.SongEntry;
        var info = entry.Song;
        return new Song(entry.Id, info.Name.Original, string.Join(", ", info.Artist?.Select(artist => artist.Original) ?? []), info.Album.Original ?? "",
            info.Year, info.Genre?.ToArray() ?? [], TimeSpan.FromMilliseconds(info.SongLength), Mode(manager), Speed, entry);
    }

    static SongMode Mode(GameplayManager manager) => (manager.GameplayType, manager.GameplayMode) switch
    {
        (GameplayType.Quickplay, GameplayMode.Judgements) => SongMode.Judgements,
        (GameplayType.Quickplay, _) => SongMode.Quickplay,
        (GameplayType.Practice, _) => SongMode.Practice,
        (GameplayType.Campaign, _) => SongMode.Tour,
        (GameplayType.Karaoke, _) => SongMode.Karaoke,
        _ => SongMode.Other,
    };
}
