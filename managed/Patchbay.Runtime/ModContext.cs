using System.Reflection;
using System.Runtime.Loader;

namespace Patchbay.Runtime;

/// <summary>
/// The assemblies of one mod. Two mods can bring different versions of the same library without
/// getting in each other's way. <c>Patchbay.dll</c>, <c>StageTour.dll</c> and the mods this one
/// depends on are shared, because their types have to be the same everywhere.
/// </summary>
internal sealed class ModContext(ModEntry entry, IReadOnlySet<string> shared, IReadOnlyList<ModContext> dependencies)
    : AssemblyLoadContext(entry.Id)
{
    readonly Dictionary<string, string> files = entry.Code!.Libraries.Prepend(entry.Code.Main).ToDictionary(file => file.Name, file => file.Path);

    public Assembly LoadMain() => LoadFromAssemblyPath(entry.Code!.Main.Path);

    /// <summary>
    /// Patchbay itself needs these for <see cref="ModInternet"/>. The check of a package refuses mods that
    /// mention them, and this is for what it might overlook.
    /// </summary>
    static bool IsClosed(string name) => $"{name}.".StartsWith("System.Net.", StringComparison.OrdinalIgnoreCase) || name.Equals("Microsoft.Win32.Registry", StringComparison.OrdinalIgnoreCase);

    protected override Assembly? Load(AssemblyName name)
    {
        // Null means: ask the runtime's own context, which knows exactly the files in the plan.
        if (name.Name is not { } wanted || shared.Contains(wanted)) return null;
        if (IsClosed(wanted)) throw new FileLoadException($"{wanted} is closed to mods. For the internet there is Mod.Internet.");
        if (files.TryGetValue(wanted, out string? path)) return LoadFromAssemblyPath(path);
        foreach (var dependency in dependencies)
            if (dependency.files.ContainsKey(wanted)) return dependency.LoadFromAssemblyName(name);
        return null;
    }
}
