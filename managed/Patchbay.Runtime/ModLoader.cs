using System.Reflection;
using System.Security.Cryptography;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// Loads the mods of the plan, runs them and takes them down again. Mods that come while the game
/// runs are loaded then. Those that go off only rest, because code cannot be taken out again.
/// </summary>
internal sealed class ModLoader(PlayMode plan, Session session)
{
    static readonly ModLog Log = new("runtime");

    sealed record RunningMod(ModHost Host, Mod Mod);

    /// <summary>A mod of this session with the version it was loaded in, or why it could not be loaded.</summary>
    sealed record KnownMod(ModEntry Entry, ModHost? Host, string? Problem);

    readonly HashSet<string> shared = [.. plan.Shared.Select(file => file.Name)];
    readonly Dictionary<string, ModContext> contexts = [];
    /// <summary>In load order.</summary>
    readonly List<KnownMod> known = [];
    readonly List<RunningMod> running = [];
    /// <summary>Mods that are on, but need another start of the game for it, and what that will do.</summary>
    readonly Dictionary<string, string> later = [];
    /// <summary>The ids of all mods the player has on, and of the loaded ones that are off because of the party.</summary>
    HashSet<string> on = [], resting = [];
    /// <summary>The players of the party still have these on together, even if this player has switched one off.</summary>
    HashSet<string> agreed = [];

    /// <summary>All that could be loaded, in load order, as they were loaded.</summary>
    public IEnumerable<ModEntry> Loaded => known.Where(static mod => mod.Problem is null).Select(static mod => mod.Entry);

    KnownMod? Known(string id) => known.Find(mod => mod.Entry.Id == id);

    public ModSettings? Settings(string id) => Known(id)?.Host?.Settings;

    /// <summary>Whether the player wants a mod to be on.</summary>
    public bool IsOn(string id) => on.Contains(id);

    public void LoadAll()
    {
        var start = new Now(plan.Framework, plan.Mods, plan.Off);
        // The loader has compared all files right before the start.
        Follow(start, areFilesChecked: true);
        ModCatalog.Set(Reports(start));
        Log.Info($"{Mods.Running.Count} of {plan.Mods.Length} mods loaded");
    }

    /// <summary>Loads what is new and lets rest what is off now. Not during a song. The party has to be asked about lobby mods right after this.</summary>
    public void Follow(Now now) => Follow(now, areFilesChecked: false);

    void Follow(Now now, bool areFilesChecked)
    {
        later.Clear();
        // The base library cannot get more files while it is in use.
        bool needsMoreFiles = now.Framework.Except(plan.Framework, StringComparer.OrdinalIgnoreCase).Any();
        foreach (var entry in now.Mods)
        {
            if (Known(entry.Id) is { Entry: var loaded })
            {
                if (loaded.Version != entry.Version) later.Add(entry.Id, $"{entry.Version} comes with the next start of the game.");
                else if (loaded.Files != entry.Files) later.Add(entry.Id, "The other build comes with the next start of the game.");
            }
            else if (needsMoreFiles || entry.Uses.Any(later.ContainsKey)) later.Add(entry.Id, "It comes with the next start of the game.");
            else if (entry.Uses.FirstOrDefault(id => Known(id) is { Problem: not null }) is { } broken)
                Fail(entry, [$"It needs {broken}, which could not be loaded."]);
            else if (!areFilesChecked && !IsUnchanged(entry)) Fail(entry, ["Its files have changed since it was installed."]);
            else if (entry.Code is not null) Load(entry);
            else Finish(entry, null);
        }
        on = [.. now.Mods.Select(entry => entry.Id)];
        Apply();
    }

    static bool IsUnchanged(ModEntry entry) => entry.Code is not { } code
        || code.Libraries.Append(code.Main).All(file => string.Equals(Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(file.Path))), file.Sha256, StringComparison.OrdinalIgnoreCase));

    /// <summary>For the player: what there is now, and how each of it does.</summary>
    public IReadOnlyList<ModReport> Reports(Now now) => [.. now.Mods.Select(Report), .. now.Off.Select(Report)];

    ModReport Report(ModEntry entry)
    {
        var mod = Known(entry.Id);
        var shown = mod?.Entry ?? entry;
        return new ModReport(Info(shown), IsLobby(shown), mod?.Host, mod?.Problem)
        {
            Icon = entry.Package.Icon, NeededBy = entry.NeededBy, IsLoaded = mod is not null, AfterRestart = later.GetValueOrDefault(entry.Id),
        };
    }

    ModReport Report(OffMod mod) => new(new ModInfo(mod.Id, mod.Name, mod.Version, mod.Package.Description), mod.IsLobby, null, null)
    {
        Icon = mod.Package.Icon, IsOff = true,
    };

    void Load(ModEntry entry)
    {
        var host = new ModHost(Info(entry), entry.Folder, Path.Combine(plan.Data, entry.Id), entry.Hosts);
        ModScope.Current = host.Log;
        try
        {
            var context = new ModContext(entry, shared, [.. entry.Uses.Where(contexts.ContainsKey).Select(id => contexts[id])]);
            contexts.Add(entry.Id, context);
            ModScope.Register(context, host.Log);
            var types = Types(context.LoadMain());
            var problems = new List<string>();
            var patches = PatchBinder.Bind(types, host.Log, problems);
            var main = MainType(types, entry, problems);
            if (problems.Count > 0)
            {
                Fail(entry, problems);
                return;
            }
            var mod = host.Create(main!);
            foreach (var (method, patch) in patches) PatchChain.Add(method, patch);
            mod.Load();
            running.Add(new RunningMod(host, mod));
            Finish(entry, host);
        }
        catch (Exception exception)
        {
            var reason = exception is TargetInvocationException { InnerException: { } inner } ? inner : exception;
            PatchChain.RemoveAll(host.Log);
            host.Disable();
            host.Log.Debug(reason.ToString());
            Fail(entry, [$"It could not be started. {reason.GetType().Name}: {reason.Message}"]);
        }
        finally
        {
            ModScope.Current = null;
        }
    }

    static Type[] Types(Assembly assembly)
    {
        try
        {
            return assembly.GetTypes();
        }
        catch (ReflectionTypeLoadException exception)
        {
            // Says which type or assembly is missing; the exception itself only says that some are.
            throw new TypeLoadException(string.Join(" ", exception.LoaderExceptions.Select(inner => inner!.Message).Distinct()), exception);
        }
    }

    static Type? MainType(Type[] types, ModEntry entry, List<string> problems)
    {
        var found = Array.FindAll(types, type => type.IsSubclassOf(typeof(Mod)) && !type.IsAbstract);
        string file = entry.Code!.Main.Name;
        if (found.Length != 1)
            problems.Add($"{file}.dll needs exactly one class derived from Mod, but has {(found.Length == 0 ? "none" : string.Join(", ", found.Select(type => type.Name)))}.");
        else if (!found[0].IsVisible || found[0].GetConstructor([]) is null)
            problems.Add($"{found[0].Name} has to be public and needs a public constructor without parameters.");
        else return found[0];
        return null;
    }

    void Finish(ModEntry entry, ModHost? host)
    {
        var info = host?.Info ?? Info(entry);
        Mods.Running.Add(info);
        known.Add(new KnownMod(entry, host, null));
        session.ModLoaded(entry);
        Log.Info($"{info.Name} {info.Version} loaded");
    }

    static ModInfo Info(ModEntry entry) => new(entry.Id, entry.Name, entry.Version, entry.Package.Description);

    /// <summary>A mod that only needs a lobby mod has that one in its list, but not itself.</summary>
    static bool IsLobby(ModEntry entry) => entry.Party.Contains(entry.Id);

    void Fail(ModEntry entry, IReadOnlyList<string> problems)
    {
        known.Add(new KnownMod(entry, null, string.Join("\n", problems)));
        session.ModFailed(entry, string.Join("\n", problems));
        new ModLog(entry.Id).Error($"{entry.Name} {entry.Version} was not loaded.\n{string.Join("\n", problems)}");
    }

    public void Tick(float seconds)
    {
        foreach (var mod in running) mod.Host.Tick(seconds);
    }

    public void LateTick(float seconds)
    {
        foreach (var mod in running) mod.Host.LateTick(seconds);
    }

    public void SceneLoaded(SceneInfo scene)
    {
        foreach (var mod in running)
        {
            if (mod.Host.Log.IsSuspended) continue;
            ModScope.Current = mod.Host.Log;
            mod.Host.Events.RaiseSceneLoaded(scene);
        }
        ModScope.Current = null;
    }

    /// <summary>Follows the party. Mods that need others go first and come back last.</summary>
    /// <param name="off">These rest, and no others because of the party.</param>
    /// <param name="shared">The players have agreed on these, so they are on for everybody or for nobody.</param>
    public void Suspend(HashSet<string> off, HashSet<string> shared)
    {
        (resting, agreed) = (off, shared);
        Apply();
    }

    void Apply()
    {
        HashSet<string> off = [.. resting, .. known.Select(static mod => mod.Entry.Id).Where(id => !on.Contains(id) && !agreed.Contains(id))];
        if (off.SetEquals(Mods.Suspended)) return;
        Mods.Suspended = off;
        // A task that ends on the main thread continues whoever awaits it right there, but only in the
        // same context. With a new one they all go through the queue, where mods that are off wait.
        SynchronizationContext.SetSynchronizationContext(new MainThreadContext());
        foreach (var (host, mod) in Enumerable.Reverse(running))
        {
            if (host.Log.IsSuspended || !off.Contains(host.Info.Id)) continue;
            host.Log.IsSuspended = true;
            host.Internet.Close();
            ModScope.Run(host.Log, "Switching off", mod.Deactivate);
        }
        foreach (var (host, mod) in running)
        {
            if (!host.Log.IsSuspended || off.Contains(host.Info.Id)) continue;
            host.Log.IsSuspended = false;
            host.Settings.Announce();
            ModScope.Run(host.Log, "Switching on", mod.Activate);
        }
    }

    /// <summary>The last mod goes first, so that every mod can still use what it depends on.</summary>
    public void UnloadAll()
    {
        foreach (var (host, mod) in Enumerable.Reverse(running))
        {
            ModScope.Run(host.Log, "Unloading", () =>
            {
                host.Events.RaiseQuit();
                mod.Unload();
            });
            PatchChain.RemoveAll(host.Log);
            host.Disable();
        }
        running.Clear();
        known.Clear();
        Mods.Running.Clear();
        Mods.Suspended = [];
        ModCatalog.Set([]);
    }
}
