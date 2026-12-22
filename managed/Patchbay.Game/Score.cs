using Patchbay.Internal;

namespace Patchbay;

/// <summary>What the whole band has reached.</summary>
/// <param name="Points">Points of all players together.</param>
/// <param name="Streak">The streaks of all players together. For one player's mistakes use <see cref="Game.Notes.StreakBroken"/>.</param>
/// <param name="Health">Mood of the crowd, from 0 (the band fails) to 1. Always 0 where nobody can fail, such as in practice.</param>
/// <param name="Stars">Stars, with the way to the next one behind the point.</param>
/// <param name="Accuracy">Part of all notes of the song that were hit, from 0 to 1. So it is small at the beginning.</param>
/// <param name="NotesHit">Notes that were hit.</param>
/// <param name="NotesTotal">Notes in the whole song.</param>
public readonly record struct BandScore(int Points, int Streak, float Health, float Stars, float Accuracy, int NotesHit, int NotesTotal);

public static partial class Game
{
    /// <summary>The band's score while a song is played.</summary>
    public static class Score
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => ScoreWatch.Group.IsAvailable;

        /// <summary>The score right now, or null between songs.</summary>
        public static BandScore? Current => IsAvailable ? ScoreWatch.Current : null;

        /// <summary>Any part of the score changed. Raised once per frame at most.</summary>
        public static event Action<BandScore> Changed { add => ScoreWatch.Group.Listen(ScoreWatch.Changed, value); remove => ScoreWatch.Changed.Remove(value); }
    }
}
