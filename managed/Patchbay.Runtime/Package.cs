using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>What <c>manifest.json</c> says about the package of a mod.</summary>
/// <param name="Description">What the mod does, for players. Empty if it is not known.</param>
/// <param name="Content">Tells apart packages with other files in <c>content</c>. Empty if there are none.</param>
/// <param name="Icon">Path of its picture, or null if there is none.</param>
internal sealed record Package(string Description, string Content, string? Icon = null)
{
    static readonly ModLog Log = new("runtime");

    /// <summary>
    /// The launcher has compared every file of the mod with this list right before the start, and refuses
    /// links and files it cannot read. So no file is opened here, and it does not matter how large they are.
    /// </summary>
    public static Package Read(string folder, string name)
    {
        try
        {
            using var document = JsonDocument.Parse(File.ReadAllText(Path.Combine(folder, "manifest.json")));
            var files = document.RootElement.GetProperty("files").EnumerateObject().Select(file => (Path: Folded(file.Name), Hash: file.Value.GetString()));
            var content = files.Where(file => file.Path.StartsWith("content/", StringComparison.Ordinal)).Select(file => $"{file.Path} {file.Hash}").Order(StringComparer.Ordinal).ToList();
            var manifest = document.RootElement.GetProperty("manifest");
            return new Package(
                manifest.GetProperty("description").GetString()!,
                content.Count == 0 ? "" : Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(string.Join('\n', content)))),
                // The launcher has checked this path as well.
                manifest.TryGetProperty("icon", out var icon) && icon.GetString() is { } path ? FolderPath.Find(folder, path) : null);
        }
        catch (Exception exception)
        {
            // Whatever is wrong with the list, the mod works without it. Only friends see another build of it then.
            Log.Warn($"The list of files of {name} cannot be read: {exception.Message}");
            return new Package("", "unknown");
        }
    }

    /// <summary>Windows does not tell apart upper and lower case. Only for these letters every computer has the same rule.</summary>
    static string Folded(string path) => string.Concat(path.Select(static letter => char.IsAsciiLetterUpper(letter) ? char.ToLowerInvariant(letter) : letter));
}
