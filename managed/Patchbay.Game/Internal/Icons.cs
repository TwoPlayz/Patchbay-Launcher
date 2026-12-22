using UnityEngine;
using UnityEngine.UI;

namespace Patchbay.Internal;

/// <summary>The pictures of the mods and of the entry "Mods". Each is read once, away from the main thread.</summary>
internal static class Icons
{
    const int Largest = 1024;

    static readonly Dictionary<string, Task<Sprite?>> Known = [];

    /// <summary>Shows the icon of a mod as soon as it is there. Without one that can be read, it is the box.</summary>
    public static async Task Show(Image image, string? path)
    {
        if (path is null || !await Show(image, path, () => File.ReadAllBytesAsync(path), Largest)) await ShowOwn(image, ModsMenu.Icon);
    }

    /// <summary>Shows a picture that is part of Patchbay.</summary>
    public static Task ShowOwn(Image image, string name) => Show(image, name, () => Task.FromResult(Own(name)), limit: 2048);

    /// <summary>The content of a file in the folder "Pictures" of this project.</summary>
    static byte[] Own(string name)
    {
        using var file = typeof(Icons).Assembly.GetManifestResourceStream(name) ?? throw new FileNotFoundException("Patchbay does not have it.");
        var content = new byte[file.Length];
        file.ReadExactly(content);
        return content;
    }

    /// <returns>Whether the picture could be read.</returns>
    static async Task<bool> Show(Image image, string name, Func<Task<byte[]>> open, int limit)
    {
        if (!Known.TryGetValue(name, out var picture)) Known.Add(name, picture = Read(name, open, limit));
        if (await picture is not { } sprite) return false;
        if (image != null) (image.sprite, image.color, image.preserveAspect) = (sprite, Color.white, true);
        return true;
    }

    static async Task<Sprite?> Read(string name, Func<Task<byte[]>> open, int limit)
    {
        try
        {
            return await Pictures.Read(await open(), limit);
        }
        catch (Exception exception)
        {
            GameGroup.Log.Warn($"The icon {name} cannot be shown: {exception.Message}");
            return null;
        }
    }
}
