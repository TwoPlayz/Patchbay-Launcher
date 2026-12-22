namespace Patchbay.Internal;

/// <summary>Everything that belongs to one mod while it runs.</summary>
internal sealed class ModHost
{
    /// <summary>The mod being created, for the constructor of <see cref="Mod"/>.</summary>
    [ThreadStatic] public static ModHost? Creating;

    public readonly ModInfo Info;
    public readonly string Folder, DataFolder;
    readonly string settingsFile;
    public readonly ModLog Log;
    public readonly ModSettings Settings;
    public readonly ModEvents Events;
    public readonly CoroutineScheduler Coroutines;
    public readonly ModInternet Internet;

    /// <param name="info">Who it is.</param>
    /// <param name="folder">With the files of its package.</param>
    /// <param name="dataFolder">For its own files.</param>
    /// <param name="hosts">What it may reach on the internet.</param>
    public ModHost(ModInfo info, string folder, string dataFolder, IReadOnlyList<string>? hosts = null)
    {
        Info = info;
        Folder = folder;
        DataFolder = dataFolder;
        Log = new ModLog(info.Id);
        settingsFile = Path.GetFullPath(Path.Combine(dataFolder, "settings.toml"));
        Settings = new ModSettings(settingsFile, $"{info.Name} {info.Version}", Log);
        Events = new ModEvents(Log);
        Coroutines = new CoroutineScheduler(Log);
        Internet = new ModInternet(hosts ?? [], Log);
    }

    /// <summary>
    /// Does something with a file for the mod. What Windows says about it names the whole path, which has
    /// the player's name in it, and that is nothing a mod has to know.
    /// </summary>
    public T Open<T>(string path, Func<T> work)
    {
        try
        {
            return work();
        }
        catch (UnauthorizedAccessException)
        {
            // Not an IOException in .NET, although it mostly means that somebody has the file open.
            throw new IOException($"Windows refused to open \"{path}\". It is open in another program, protected, or a folder.");
        }
        catch (IOException exception) when (exception.Message.Contains('\\'))
        {
            throw new IOException($"Windows refused to open \"{path}\". It is open in another program, or the disk has a problem (0x{exception.HResult:X8}).");
        }
    }

    /// <summary>A file the author has put into the folder <c>content</c>.</summary>
    public string ContentFile(string path)
    {
        string file = FolderPath.Find(Path.Combine(Folder, "content"), path);
        return File.Exists(file) ? file : throw new FileNotFoundException(
            $"There is no file \"content/{path}\" in {Info.Name} {Info.Version}. Everything in the folder content of a project is packed with the mod.");
    }

    /// <summary>A file of the mod in its data folder, or null if there is none yet.</summary>
    public string? DataFile(string path) => FolderPath.Find(DataFolder, path) is var file && File.Exists(file) ? file : null;

    /// <summary>Writes a file of the mod to its data folder.</summary>
    public void WriteData(string path, byte[] content) => Open(path, () =>
    {
        FolderPath.CheckWrite(DataFolder, path, content.Length);
        string file = FolderPath.Find(DataFolder, path);
        // Also not a folder of this name, because then the settings could not be saved.
        if ((file + '\\').StartsWith(settingsFile + '\\', StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException($"The path \"{path}\" cannot be used: Patchbay keeps the settings of the mod there. Change them with Settings.");
        AtomicFile.Write(file, content);
        return true;
    });

    public Mod Create(Type type)
    {
        Creating = this;
        try
        {
            return (Mod)Activator.CreateInstance(type)!;
        }
        finally
        {
            Creating = null;
        }
    }

    public void Tick(float seconds)
    {
        if (!Log.IsSuspended)
        {
            ModScope.Current = Log;
            Events.RaiseUpdate(seconds);
            Coroutines.Tick(seconds);
            ModScope.Current = null;
        }
        Settings.Save();
    }

    public void LateTick(float seconds)
    {
        if (Log.IsSuspended) return;
        ModScope.Current = Log;
        Events.RaiseLateUpdate(seconds);
        ModScope.Current = null;
    }

    /// <summary>Takes away everything the mod registered.</summary>
    public void Disable()
    {
        Events.Clear();
        SharedHandlers.Remove(Log);
        Log.IsGone = true;
        Internet.Close();
        Coroutines.StopAll();
        Settings.Save();
    }
}
