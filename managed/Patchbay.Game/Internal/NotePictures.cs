using UnityEngine;

namespace Patchbay.Internal;

/// <summary>
/// The heads of the notes and the five buttons. Their colours are painted into three pictures of the
/// game. This makes copies of them in memory, in which the notes have other colours.
/// </summary>
internal static class NotePictures
{
    /// <summary>The colours of the copies. Painting takes a moment, so it is only done when they change.</summary>
    static Color[]? painted;
    static readonly Dictionary<Texture2D, Texture2D> Copies = [];
    /// <summary>From a copy back to the picture of the game.</summary>
    static readonly Dictionary<Texture2D, Texture2D> Originals = [];

    /// <param name="colors">In the order of <see cref="NoteColor"/>, or null for the game's own.</param>
    public static void Show(Color[]? colors)
    {
        if (colors is null && Originals.Count == 0) return;
        List<Texture2D> old = [];
        if (colors is not null && (painted is null || !colors.SequenceEqual(painted)))
        {
            old.AddRange(Copies.Values);
            Copies.Clear();
            painted = colors;
        }

        // The notes of all instruments share one material. Every button makes its own copy of the
        // other one, but only after the highway was built.
        foreach (var material in Resources.FindObjectsOfTypeAll<Material>())
        {
            switch (material.name)
            {
                case "NotesMaterial":
                    Exchange(material, "_MainTex", InNotes, colors);
                    break;
                case "Fret":
                    Exchange(material, "_MainTex", InButtons, colors);
                    Exchange(material, "_PressedTex", InButtons, colors);
                    break;
            }
        }

        foreach (var copy in old)
        {
            Originals.Remove(copy);
            // The game throws it away with the next scene. A highway that is on its way out may still show it.
            copy.hideFlags = HideFlags.None;
        }
    }

    static void Exchange(Material material, string slot, Func<float, float, int> colorAt, Color[]? colors)
    {
        if (material.GetTexture(slot)?.As<Texture2D>() is not { } shown) return;
        var original = Originals.GetValueOrDefault(shown, shown);
        material.SetTexture(slot, colors is null ? original : Copy(original, colorAt, colors));
    }

    static Texture2D Copy(Texture2D original, Func<float, float, int> colorAt, Color[] colors)
    {
        if (Copies.TryGetValue(original, out var copy)) return copy;
        copy = Repaint(original, colorAt, colors);
        // The game throws away what no material uses, and only one of the two is in use.
        original.hideFlags = copy.hideFlags = HideFlags.DontUnloadUnusedAsset;
        Originals[copy] = original;
        return Copies[original] = copy;
    }

    // Where the colours are in the two kinds of pictures. x and y go from 0 to 1, from the lower left
    // corner. -1 means that this place has none of them.

    static int InNotes(float x, float y)
    {
        int column = (int)(x * 5);
        // The top of the last column is a note of star power.
        return y > 0.089f && y < (column == 4 ? 0.489f : 0.689f) ? column : -1;
    }

    static int InButtons(float x, float y)
    {
        // The rings at the top, with a grey one first. Below are two rows with the middle of the buttons.
        int column = (int)(x * 6);
        if (y > 0.551f) return column - 1;
        if (y > 0.369f && column < 3) return column;
        if (y > 0.188f && column < 2) return column + 3;
        return -1;
    }

    static Texture2D Repaint(Texture2D original, Func<float, float, int> colorAt, Color[] colors)
    {
        var (width, height) = (original.width, original.height);
        var copy = new Texture2D(width, height);

        // The picture is only in the memory of the graphics card. So the card draws it once for us.
        var before = RenderTexture.active;
        var canvas = RenderTexture.GetTemporary(width, height, 0, RenderTextureFormat.ARGB32, RenderTextureReadWrite.sRGB);
        Graphics.Blit(original, canvas);
        RenderTexture.active = canvas;
        copy.ReadPixels(new Rect(0, 0, width, height), 0, 0);
        RenderTexture.active = before;
        RenderTexture.ReleaseTemporary(canvas);

        var array = copy.GetPixels32();
        var pixels = array.AsSpan();
        for (int i = 0; i < pixels.Length; i++)
        {
            int color = colorAt((i % width + 0.5f) / width, (i / width + 0.5f) / height);
            if (color >= 0) pixels[i] = Repaint(pixels[i], colors[color]);
        }
        copy.SetPixels32(array);
        copy.Apply(true, true);
        return copy;
    }

    /// <summary>What is grey or white stays. The rest gets the new colour, and dark places stay dark.</summary>
    static Color32 Repaint(Color32 pixel, Color color)
    {
        int grey = Math.Min(pixel.r, Math.Min(pixel.g, pixel.b));
        int paint = Math.Max(pixel.r, Math.Max(pixel.g, pixel.b)) - grey;
        byte Mixed(float part) => (byte)Math.Clamp(grey + paint * part, 0, 255);
        (pixel.r, pixel.g, pixel.b) = (Mixed(color.r), Mixed(color.g), Mixed(color.b));
        return pixel;
    }
}
