namespace Patchbay.Internal;

/// <summary>
/// Finds the file a mod means in one of its folders. Names follow the rules for packages, as in
/// crates/core, because Windows has many ways to write a path that means something else.
/// </summary>
internal static class FolderPath
{
    /// <summary>What one mod may keep in its data folder. A mod must not be able to fill the disk.</summary>
    public const long MaxSize = 256L * 1024 * 1024;
    /// <summary>Files and folders.</summary>
    public const int MaxEntries = 10_000;

    /// <summary>What Windows runs when somebody opens it, or what leads to other files and computers when they only look at the folder.</summary>
    static readonly HashSet<string> Programs = new(StringComparer.OrdinalIgnoreCase)
    {
        "exe", "dll", "com", "bat", "cmd", "scr", "pif", "msi", "msp", "msc", "msix", "appx", "lnk", "url", "hta", "js", "jse", "vbs", "vbe",
        "ws", "wsf", "wsh", "ps1", "psm1", "psd1", "reg", "jar", "cpl", "inf", "chm", "scf", "library-ms", "search-ms", "settingcontent-ms",
        "appref-ms", "application", "gadget", "sys", "ocx", "diagcab",
    };

    static readonly EnumerationOptions Everything = new() { RecurseSubdirectories = true, AttributesToSkip = FileAttributes.ReparsePoint };

    /// <summary>
    /// Makes sure that a mod may write a file, which may replace another one: that it is no program, and
    /// that the data folder does not get too large.
    /// </summary>
    /// <exception cref="ArgumentException">It would be a program, or the path is not possible.</exception>
    /// <exception cref="IOException">There is no room for it.</exception>
    public static void CheckWrite(string folder, string path, long size)
    {
        string file = Find(folder, path);
        // The name on the disk counts, not a short one for it.
        if (Programs.Contains(Path.GetExtension(file).TrimStart('.')))
            throw new ArgumentException($"The path \"{path}\" cannot be used: mods cannot write files that Windows runs, such as \"{Path.GetExtension(file)}\" ones.");
        int entries = 0;
        bool isNew = true;
        var found = Directory.Exists(folder) ? new DirectoryInfo(folder).EnumerateFileSystemInfos("*", Everything) : [];
        foreach (var entry in found)
        {
            entries++;
            if (entry is not FileInfo other) continue;
            if (string.Equals(other.FullName, file, StringComparison.OrdinalIgnoreCase)) isNew = false;
            else size += other.Length;
        }
        if (size > MaxSize)
            throw new IOException($"\"{path}\" cannot be written: the data folder of a mod can have {MaxSize / 1024 / 1024} MB, and this would be {size / 1024 / 1024 + 1} MB.");
        if (isNew && entries >= MaxEntries)
            throw new IOException($"\"{path}\" cannot be written: the data folder of a mod can have {MaxEntries} files and folders, and there are {entries} already.");
    }

    /// <param name="folder">Where the path starts.</param>
    /// <param name="path">What the mod asks for, with <c>/</c> or <c>\</c>.</param>
    /// <exception cref="ArgumentException">The path is not one of a file in the folder.</exception>
    public static string Find(string folder, string path)
    {
        ArgumentException Refused(string reason) => new($"The path \"{path}\" cannot be used: {reason}");

        if (path.Length == 0) throw new ArgumentException("The path is empty. It has to name a file, such as \"notes.txt\".");
        if (path[0] is '/' or '\\' || path is [_, ':', ..])
            throw Refused("it has to start in the folder of the mod, such as \"songs/tips.txt\", without a drive or a slash in front.");
        string file = folder;
        foreach (string part in path.Split('/', '\\'))
        {
            if (Problem(part) is { } problem) throw Refused(problem);
            file = Path.Combine(file, part);
            if (new FileInfo(file).LinkTarget is not null)
                throw Refused($"\"{part}\" is a link, and links are not followed because they can lead out of the folder of the mod.");
        }
        // This also turns short names such as SETTIN~1.TOM into the real ones.
        return Path.GetFullPath(file);
    }

    static string? Problem(string part) => part switch
    {
        ".." => "\"..\" leads out of the folder of the mod.",
        "" or "." => "it has an empty part. It has to name a file, such as \"songs/tips.txt\".",
        _ when part.Contains(':') => $"\"{part}\" has a \":\", which would mean a hidden part of another file.",
        _ when part.AsSpan().ContainsAny(Path.GetInvalidFileNameChars()) => $"\"{part}\" has a character Windows does not allow in names.",
        // Windows leaves out what is at the end, so this would mean another file.
        _ when part[0] == ' ' || part[^1] is ' ' or '.' => $"\"{part}\" starts with a space, or ends with a space or a dot.",
        _ when IsDevice(part) => $"\"{part}\" is the name of a device in Windows. Use another name.",
        _ => null,
    };

    /// <summary><c>con</c>, <c>nul.txt</c>, <c>COM1</c> and so on are devices in every folder.</summary>
    static bool IsDevice(string name)
    {
        string stem = name.Split('.')[0].TrimEnd().ToUpperInvariant();
        return stem is "CON" or "PRN" or "AUX" or "NUL" or "CONIN$" or "CONOUT$" or "CLOCK$"
            // Windows also accepts the superscript digits.
            || stem is ['C', 'O', 'M', _] or ['L', 'P', 'T', _] && "0123456789¹²³".Contains(stem[3]);
    }
}
