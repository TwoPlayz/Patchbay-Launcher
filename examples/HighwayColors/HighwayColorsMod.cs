using UnityEngine;

namespace HighwayColors;

public enum Palette { Original, ColorBlind, Pastel }

/// <summary>
/// Gives notes and buttons other colours. Timing and score stay the same, which is why it is a mod with
/// <c>side = "client"</c>.
/// </summary>
public sealed class HighwayColorsMod : Mod
{
    // Calculated so that with every kind of colour blindness each two of them look different, mostly
    // because one is brighter. The names stay: green is still the one that looks greenish.
    static readonly Dictionary<NoteColor, Color> ColorBlind = new()
    {
        [NoteColor.Green] = new Color(0.70f, 1.00f, 0.95f),
        [NoteColor.Red] = new Color(0.80f, 0.20f, 0.10f),
        [NoteColor.Yellow] = new Color(1.00f, 1.00f, 0.00f),
        [NoteColor.Blue] = new Color(0.20f, 0.45f, 0.80f),
        [NoteColor.Orange] = new Color(0.85f, 0.65f, 0.45f),
    };

    protected override void OnLoad()
    {
        var palette = Settings.Bind("palette", Palette.ColorBlind, "Colours of notes and buttons");

        // This happens at the beginning of every song, so a new choice counts from the next one on.
        Game.Highway.Coloring += colors =>
        {
            foreach (var (name, color) in ColorBlind)
            {
                if (palette.Value == Palette.ColorBlind) colors[name] = color;
                if (palette.Value == Palette.Pastel) colors[name] = Color.Lerp(colors.Original(name), Color.white, 0.45f);
            }
        };
    }
}
