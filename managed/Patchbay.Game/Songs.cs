using Patchbay.Internal;
using Patchbay.Interop;
using RebirthClient.Gameplay;

namespace Patchbay;

/// <summary>How a song is played.</summary>
public enum SongMode
{
    /// <summary>None of the modes below, for example because the game got a new one.</summary>
    Other,

    /// <summary>Quickplay, also in a party.</summary>
    Quickplay,

    /// <summary>Quickplay in which only the judgements of the notes count.</summary>
    Judgements,

    /// <summary>Practice. A part of the song may be played again and again.</summary>
    Practice,

    /// <summary>Tour.</summary>
    Tour,

    /// <summary>Karaoke.</summary>
    Karaoke,
}

/// <summary>A song and how it is played.</summary>
/// <param name="Id">The game's name for the song. It stays the same.</param>
/// <param name="Title">Title.</param>
/// <param name="Artist">Artist, or several with commas between them.</param>
/// <param name="Album">Album, or empty.</param>
/// <param name="Year">Year of release, or 0.</param>
/// <param name="Genres">Genres, possibly none.</param>
/// <param name="Length">How long the song is at normal speed.</param>
/// <param name="Mode">How it is played.</param>
/// <param name="Speed">Speed at the start: 1 is normal, 0.5 is half as fast. In practice it can change, see <see cref="Game.Songs.Speed"/>.</param>
/// <param name="Entry">
/// The game's own <c>SongEntry</c>, for everything that is not here:
/// <c>song.Entry.Cast&lt;SongEntry&gt;()</c>. It lives until the game closes.
/// </param>
public sealed record Song(
    string Id, string Title, string Artist, string Album, int Year, IReadOnlyList<string> Genres, TimeSpan Length,
    SongMode Mode, float Speed, Il2CppObject Entry);

/// <summary>How a song ended.</summary>
/// <param name="Song">The song.</param>
/// <param name="Score">The band's result. All zero if <see cref="Game.Score"/> is not available.</param>
/// <param name="Completed">True if the band came to the end of the song, false if it ended early because the band failed.</param>
public sealed record SongResult(Song Song, BandScore Score, bool Completed);

public static partial class Game
{
    /// <summary>The song that is played.</summary>
    /// <remarks>
    /// Every song goes from <see cref="Started"/> to either <see cref="Finished"/> or
    /// <see cref="Left"/>. A restart is <see cref="Left"/> followed by <see cref="Started"/>.
    /// </remarks>
    public static class Songs
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => SongWatch.Group.IsAvailable;

        /// <summary>The song that is played, or null between songs.</summary>
        public static Song? Current => IsAvailable ? SongWatch.Current : null;

        /// <summary>Whether a song is played and paused.</summary>
        public static bool IsPaused => Current is not null && SongWatch.IsPaused;

        /// <summary>
        /// How far the current song is. It can be below zero in the moments before the music begins,
        /// and it is zero between songs.
        /// </summary>
        public static TimeSpan Position => Current is null ? default : SongWatch.Position;

        /// <summary>How fast the current song is right now: 1 is normal, 0.5 is half as fast. It is 1 between songs.</summary>
        public static float Speed => Current is null ? 1 : SongWatch.Speed;

        /// <summary>A song begins. All players and their highways exist.</summary>
        public static event Action<Song> Started { add => SongWatch.Group.Listen(SongWatch.Started, value); remove => SongWatch.Started.Remove(value); }

        /// <summary>The song was paused.</summary>
        public static event Action<Song> Paused { add => SongWatch.Group.Listen(SongWatch.Paused, value); remove => SongWatch.Paused.Remove(value); }

        /// <summary>The song goes on after a pause.</summary>
        public static event Action<Song> Resumed { add => SongWatch.Group.Listen(SongWatch.Resumed, value); remove => SongWatch.Resumed.Remove(value); }

        /// <summary>The song came to its end, or the band failed and the results are shown. The highways are still there.</summary>
        /// <remarks>
        /// In quickplay a band that fails is asked first what to do. That is <see cref="Paused"/>, and
        /// then <see cref="Resumed"/> to play on, <see cref="Left"/> for a restart, or this event with
        /// <see cref="SongResult.Completed"/> = false if the player quits.
        /// </remarks>
        public static event Action<SongResult> Finished { add => SongWatch.Group.Listen(SongWatch.Finished, value); remove => SongWatch.Finished.Remove(value); }

        /// <summary>The song was restarted, or quit from the pause menu.</summary>
        public static event Action<Song> Left { add => SongWatch.Group.Listen(SongWatch.Left, value); remove => SongWatch.Left.Remove(value); }
    }
}
