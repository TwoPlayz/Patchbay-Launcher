using System.Collections;
using System.Text;
using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// The heart of a mod. Every mod with code has exactly one public class derived from this, with a
/// constructor without parameters.
/// </summary>
/// <example>
/// <code>
/// public sealed class FancyHighway : Mod
/// {
///     protected override void OnLoad()
///     {
///         var speed = Settings.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f);
///         Events.Update += seconds => { /* every frame */ };
///         Log.Info($"ready, speed {speed.Value}");
///     }
/// }
/// </code>
/// </example>
public abstract class Mod
{
    readonly ModHost host;

    /// <summary>Called by Patchbay when it loads the mod.</summary>
    protected Mod() => host = ModHost.Creating
        ?? throw new InvalidOperationException($"{GetType()} was created by hand. Patchbay creates the only object of this class when it loads the mod.");

    /// <summary>Name, version, id and description, as in <c>patchbay.toml</c>.</summary>
    public ModInfo Info => host.Info;

    /// <summary>Writes to the session log in the name of this mod.</summary>
    public ModLog Log => host.Log;

    /// <summary>Values the player can change.</summary>
    public ModSettings Settings => host.Settings;

    /// <summary>The hosts on the internet that the mod lists in <c>patchbay.toml</c>.</summary>
    public ModInternet Internet => host.Internet;

    /// <summary>Frames, scenes and the end of the game.</summary>
    public ModEvents Events => host.Events;

    /// <summary>Reads a text the author has put into the folder <c>content</c> of the mod, in UTF-8.</summary>
    /// <param name="path">Where it is in <c>content</c>, such as <c>"words.txt"</c> or <c>"songs/tips.txt"</c>.</param>
    /// <exception cref="ArgumentException">The path leads out of the folder or is not possible in Windows.</exception>
    /// <exception cref="FileNotFoundException">The mod has no such file.</exception>
    public string ReadContentText(string path) => host.Open(path, () => File.ReadAllText(host.ContentFile(path)));

    /// <summary>Reads any file from the folder <c>content</c> of the mod.</summary>
    /// <inheritdoc cref="ReadContentText"/>
    public byte[] ReadContentBytes(string path) => host.Open(path, () => File.ReadAllBytes(host.ContentFile(path)));

    /// <summary>Reads a text from the data folder of the mod, in UTF-8.</summary>
    /// <param name="path">Where it is in the data folder, such as <c>"diary.txt"</c>.</param>
    /// <returns>The text, or null if there is no such file yet.</returns>
    /// <exception cref="ArgumentException">The path leads out of the folder or is not possible in Windows.</exception>
    public string? ReadDataText(string path) => host.Open(path, () => host.DataFile(path) is { } file ? File.ReadAllText(file) : null);

    /// <summary>Reads any file from the data folder of the mod.</summary>
    /// <returns>The content, or null if there is no such file yet.</returns>
    /// <inheritdoc cref="ReadDataText"/>
    public byte[]? ReadDataBytes(string path) => host.Open(path, () => host.DataFile(path) is { } file ? File.ReadAllBytes(file) : null);

    /// <summary>
    /// Writes a text to the data folder of the mod, in UTF-8. A file that is there already is replaced as a
    /// whole, so if the game crashes, the old one is still complete. Do not read and write the same file on
    /// two threads at once: Windows may refuse one of them. A mod can keep 256 MB and 10000 files, and none
    /// that Windows runs, such as <c>.exe</c> or <c>.bat</c>.
    /// </summary>
    /// <param name="path">Where it is in the data folder, such as <c>"diary.txt"</c>. Folders are created. <c>settings.toml</c> is not possible: use <see cref="Settings"/>.</param>
    /// <param name="content">Everything the file will contain.</param>
    /// <exception cref="ArgumentException">The path leads out of the folder or is not possible in Windows.</exception>
    /// <exception cref="IOException">Windows could not write it, for example because the disk is full, the file is protected or another program uses it. Or the data folder would become too large.</exception>
    public void WriteDataText(string path, string content) => WriteDataBytes(path, Encoding.UTF8.GetBytes(content));

    /// <summary>
    /// Writes any file to the data folder of the mod. A file that is there already is replaced as a whole,
    /// so if the game crashes, the old one is still complete. Do not read and write the same file on two
    /// threads at once: Windows may refuse one of them. A mod can keep 256 MB and 10000 files, and none that
    /// Windows runs, such as <c>.exe</c> or <c>.bat</c>.
    /// </summary>
    /// <inheritdoc cref="WriteDataText"/>
    public void WriteDataBytes(string path, byte[] content)
    {
        // One after the other, because two threads could each find enough room.
        lock (host) host.WriteData(path, content);
    }

    /// <summary>
    /// Called on the first frame, after all mods this one depends on. The game can be used and the
    /// patches of this mod are active. If it throws an exception, the mod is switched off.
    /// </summary>
    protected virtual void OnLoad() { }

    /// <summary>
    /// False while the mod is off, for example because it is a lobby mod and somebody in the party does not
    /// have it. Its patches and
    /// events rest then, and so do its coroutines and its code after an <c>await</c>. Check this in
    /// code the game calls directly, such as a callback of a button, on threads of your own, and in code
    /// that .NET calls for you, such as the handler of a <see cref="Progress{T}"/>.
    /// </summary>
    public bool IsActive => !host.Log.IsSuspended;

    /// <summary>Called when a mod may be used again, never during a song and not after <see cref="OnLoad"/>.</summary>
    protected virtual void OnActivated() { }

    /// <summary>
    /// Called when a mod is switched off, mostly because of the party. Undo here what the mod has
    /// changed in the game. Its patches are already resting. Never called during a song, but maybe right
    /// before one, so undo everything at once: what comes after an <c>await</c> or in a coroutine waits
    /// until the mod is on again, and then runs after <see cref="OnActivated"/>.
    /// </summary>
    protected virtual void OnDeactivated() { }

    /// <summary>Called when the game closes, in the opposite order.</summary>
    protected virtual void OnUnload() { }

    /// <summary>
    /// Starts code that spreads over several frames. While the mod is off it rests, and it is
    /// stopped when the game closes.
    /// </summary>
    /// <param name="routine">A method with <c>yield return</c>. See <see cref="Wait"/> for what it can return.</param>
    public Coroutine StartCoroutine(IEnumerator routine) => host.Coroutines.Start(routine);

    internal void Load() => OnLoad();

    internal void Unload() => OnUnload();

    internal void Activate() => OnActivated();

    internal void Deactivate() => OnDeactivated();
}

/// <summary>Who a mod is.</summary>
/// <param name="Id"><c>author.name</c>, the same for all versions.</param>
/// <param name="Name">The name players see.</param>
/// <param name="Version">SemVer, such as <c>1.2.0</c>.</param>
/// <param name="Description">What it does, in one sentence for players. Empty if that could not be read.</param>
public sealed record ModInfo(string Id, string Name, string Version, string Description = "");

/// <summary>The mods of this session.</summary>
public static class Mods
{
    internal static readonly List<ModInfo> Running = [];
    /// <summary>Mods that were loaded and are off now, such as lobby mods in a party that does not have them.</summary>
    internal static HashSet<string> Suspended = [];

    /// <summary>All mods that were loaded, in load order.</summary>
    public static IReadOnlyList<ModInfo> Loaded => Running;

    /// <summary>Whether a mod was loaded. Useful for mods listed under <c>[optional]</c>.</summary>
    /// <param name="id">The mod's id.</param>
    public static bool IsLoaded(string id) => Running.Exists(mod => mod.Id == id);

    /// <summary>Whether a mod was loaded and is not off, for example in the current party.</summary>
    /// <param name="id">The mod's id.</param>
    public static bool IsActive(string id) => IsLoaded(id) && !Suspended.Contains(id);
}
