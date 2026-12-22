using Patchbay.Internal;
using UnityEngine;

namespace Patchbay;

/// <summary>What the game calls the colours of notes. The names stay the same if a mod changes how they look.</summary>
public enum NoteColor
{
    /// <summary>First lane of a guitar.</summary>
    Green,

    /// <summary>Second lane of a guitar.</summary>
    Red,

    /// <summary>Third lane of a guitar.</summary>
    Yellow,

    /// <summary>Fourth lane of a guitar.</summary>
    Blue,

    /// <summary>Fifth lane of a guitar.</summary>
    Orange,
}

/// <summary>The colours a highway will have. It starts with those of the game.</summary>
public sealed class NoteColors
{
    readonly Color[] original, now;

    internal NoteColors(Color[] original) => (this.original, now) = (original, [.. original]);

    /// <summary>How a colour looks. Several mods change the same object one after the other.</summary>
    /// <param name="color">Which one.</param>
    public Color this[NoteColor color]
    {
        get => now[(int)color];
        set => now[(int)color] = value;
    }

    /// <summary>How the game shows it without mods.</summary>
    /// <param name="color">Which one.</param>
    public Color Original(NoteColor color) => original[(int)color];

    /// <summary>What is not the game's, or null.</summary>
    internal Color[]? Changed => now.SequenceEqual(original) ? null : now;
}

public static partial class Game
{
    /// <summary>The road the notes come on.</summary>
    public static class Highway
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => HighwayPaint.Group.IsAvailable;

        /// <summary>
        /// A highway is about to be built, at the beginning of a song: the moment to choose the colours of
        /// notes, their tails and the buttons. The next highway has the game's own again, so there is nothing
        /// to undo. All players at this computer share one set.
        /// <code>
        /// Game.Highway.Coloring += colors => colors[NoteColor.Green] = new Color(0.7f, 1, 0.95f);
        /// </code>
        /// </summary>
        public static event Action<NoteColors> Coloring { add => HighwayPaint.Group.Listen(HighwayPaint.Coloring, value); remove => HighwayPaint.Coloring.Remove(value); }
    }
}
