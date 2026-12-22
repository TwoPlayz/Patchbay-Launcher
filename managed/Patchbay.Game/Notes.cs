using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay;

/// <summary>What somebody plays.</summary>
public enum PlayerPart
{
    /// <summary>None of the parts below, for example because the game got a new one.</summary>
    Other,

    /// <summary>Guitar with five frets.</summary>
    Guitar,

    /// <summary>Rhythm guitar or bass with five frets.</summary>
    Rhythm,

    /// <summary>Drums with four lanes.</summary>
    Drums,

    /// <summary>Drums with cymbals.</summary>
    ProDrums,

    /// <summary>Controller with four lanes.</summary>
    Pad4,

    /// <summary>Controller with five lanes.</summary>
    Pad5,

    /// <summary>Vocals.</summary>
    Vocals,

    /// <summary>Vocals with harmonies.</summary>
    Harmony,
}

/// <summary>How hard a part is, from the easiest to the hardest.</summary>
public enum PartDifficulty
{
    /// <summary>Beginner.</summary>
    Beginner,

    /// <summary>Easy.</summary>
    Easy,

    /// <summary>Medium.</summary>
    Medium,

    /// <summary>Hard.</summary>
    Hard,

    /// <summary>Expert.</summary>
    Expert,

    /// <summary>Expert with a second bass drum pedal.</summary>
    ExpertPlus,
}

/// <summary>How exactly a note was hit, from the worst to the best.</summary>
public enum Judgement
{
    /// <summary>Not at all.</summary>
    Miss,

    /// <summary>Okay.</summary>
    Okay,

    /// <summary>Good.</summary>
    Good,

    /// <summary>Great.</summary>
    Great,

    /// <summary>Perfect.</summary>
    Perfect,

    /// <summary>As exact as it gets.</summary>
    Max,
}

/// <summary>Somebody who plays at this computer. There is one object per player and song.</summary>
/// <param name="Slot">Place of the player at the bottom of the screen, from 0.</param>
/// <param name="Part">What is played.</param>
/// <param name="Difficulty">How hard it is.</param>
/// <param name="Controller">
/// The game's own <c>PlayerController</c>, for everything that is not here:
/// <c>player.Controller.Cast&lt;PlayerController&gt;()</c>. It is gone after the song.
/// </param>
public sealed record NotePlayer(int Slot, PlayerPart Part, PartDifficulty Difficulty, Il2CppObject Controller);

/// <summary>A note was hit. For singers, a phrase counts as one note.</summary>
/// <param name="Player">Who hit it.</param>
/// <param name="Judgement">How exactly.</param>
/// <param name="Lanes">
/// Which lanes, one bit for each. Guitar: open 1, green 2, red 4, yellow 8, blue 16, orange 32.
/// Drums: kick 1, snare 2, yellow 4, blue 8, green 16, and the cymbals yellow 32, blue 64, green 128.
/// Controller: from left to right 1, 2, 4, 8, 16. Vocals: 0.
/// </param>
/// <param name="Index">Number of the note in this player's part, from 0, or -1 for vocals.</param>
public readonly record struct NoteHit(NotePlayer Player, Judgement Judgement, int Lanes, int Index);

/// <summary>A note went by without being hit. For singers, a phrase counts as one note.</summary>
/// <param name="Player">Who missed it.</param>
/// <param name="Index">Number of the note in this player's part, from 0, or -1 for vocals.</param>
public readonly record struct NoteMiss(NotePlayer Player, int Index);

/// <summary>A streak came to its end through a missed note or a wrong key.</summary>
/// <param name="Player">Whose streak.</param>
/// <param name="Length">How long it was.</param>
public readonly record struct StreakBreak(NotePlayer Player, int Length);

public static partial class Game
{
    /// <summary>
    /// The notes of the people who play at this computer. Bots, replays and players on other
    /// computers are left out. This happens many times per second, so do little here.
    /// </summary>
    public static class Notes
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => NoteWatch.Group.IsAvailable;

        /// <summary>A note was hit.</summary>
        public static event Action<NoteHit> Hit { add => NoteWatch.Group.Listen(NoteWatch.Hit, value); remove => NoteWatch.Hit.Remove(value); }

        /// <summary>A note was missed.</summary>
        public static event Action<NoteMiss> Missed { add => NoteWatch.Group.Listen(NoteWatch.Missed, value); remove => NoteWatch.Missed.Remove(value); }

        /// <summary>A player lost the streak. Not raised if there was none.</summary>
        public static event Action<StreakBreak> StreakBroken { add => NoteWatch.Group.Listen(NoteWatch.StreakBroken, value); remove => NoteWatch.StreakBroken.Remove(value); }
    }
}
