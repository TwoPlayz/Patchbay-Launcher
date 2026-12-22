using RebirthClient.Common.Visuals.Highway;
using UnityEngine;

namespace Patchbay.Internal;

/// <summary>
/// Gives the notes other colours. The game has them in two places: in a list, for the tails of long
/// notes and the effects of a hit, and in pictures, see <see cref="NotePictures"/>.
/// </summary>
internal static class HighwayPaint
{
    public static readonly GameGroup Group = new("Game.Highway", static () => [typeof(HighwayPaint), typeof(NotePictures)]);
    public static readonly HandlerList<Action<NoteColors>> Coloring = new("Game.Highway.Coloring");

    /// <summary>In the order of <see cref="NoteColor"/>.</summary>
    static readonly (Func<HighwayColorConfig, Color> Get, Action<HighwayColorConfig, Color> Set)[] Places =
    [
        (static list => list.Green, static (list, color) => list.Green = color),
        (static list => list.Red, static (list, color) => list.Red = color),
        (static list => list.Yellow, static (list, color) => list.Yellow = color),
        (static list => list.Blue, static (list, color) => list.Blue = color),
        (static list => list.Orange, static (list, color) => list.Orange = color),
    ];

    /// <summary>All highways share one list, and it stays in memory between songs.</summary>
    static readonly Dictionary<HighwayColorConfig, Color[]> Originals = [];

    /// <summary>Before, because the highway copies the colours while it is built.</summary>
    [Before(typeof(HighwayExtensions), nameof(HighwayExtensions.InstantiateHighway), typeof(HighwayConfigSource), typeof(Transform))]
    static void Build(HighwayConfigSource source)
    {
        if (!Coloring.IsUsed && Originals.Count == 0 || source._colors is not { } list || list == null) return;
        if (!Originals.TryGetValue(list, out var originals)) Originals.Add(list, originals = [.. Places.Select(place => place.Get(list))]);
        var colors = new NoteColors(originals);
        Coloring.Raise(colors, static (handler, colors) => handler(colors));
        foreach (var (place, color) in Places.Zip(colors.Changed ?? originals)) place.Set(list, color);
        NotePictures.Show(colors.Changed);
    }
}
