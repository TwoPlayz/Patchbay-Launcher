using UnityEngine;

namespace Patchbay.Internal;

/// <summary>Makes pictures for the game out of PNG files. The game was built without Unity's part for that.</summary>
internal static class Pictures
{
    /// <summary>Reads away from the main thread, and ends on it.</summary>
    /// <param name="file">The content of the PNG file.</param>
    /// <param name="limit">Largest width and height in pixels.</param>
    /// <exception cref="InvalidDataException">It is not a valid PNG file, or too large.</exception>
    public static async Task<Sprite> Read(byte[] file, int limit)
    {
        var (width, height, pixels) = await Task.Run(() =>
        {
            var picture = Png.Read(file, limit);
            var pixels = new Color32[picture.Width * picture.Height];
            for (int i = 0; i < pixels.Length; i++)
            {
                // Unity starts at the bottom.
                var pixel = picture.Pixels.AsSpan(((picture.Height - 1 - i / picture.Width) * picture.Width + i % picture.Width) * 4, 4);
                pixels[i] = new Color32 { r = pixel[0], g = pixel[1], b = pixel[2], a = pixel[3] };
            }
            return (picture.Width, picture.Height, pixels);
        });
        if (!MainThread.IsCurrent) await MainThread.NextFrame();
        // With smaller copies of itself, because it is mostly shown small.
        var texture = new Texture2D(width, height, TextureFormat.RGBA32, true) { filterMode = FilterMode.Trilinear, wrapMode = TextureWrapMode.Clamp };
        texture.SetPixels32(pixels);
        texture.Apply(true);
        var sprite = Sprite.Create(texture, new Rect(0, 0, width, height), new Vector2(0.5f, 0.5f));
        // The game throws away what no object uses when it changes the scene.
        texture.hideFlags = sprite.hideFlags = HideFlags.DontUnloadUnusedAsset;
        return sprite;
    }
}
