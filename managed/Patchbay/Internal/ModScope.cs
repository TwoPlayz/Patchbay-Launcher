using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;

namespace Patchbay.Internal;

/// <summary>Finds out which mod some code belongs to, so that messages carry the right name.</summary>
internal static class ModScope
{
    static readonly ConditionalWeakTable<AssemblyLoadContext, ModLog> Contexts = [];
    static readonly ModLog Unknown = new("mods");

    /// <summary>The mod whose code this thread runs, as far as the runtime started it.</summary>
    [ThreadStatic] public static ModLog? Current;

    public static void Register(AssemblyLoadContext context, ModLog log) => Contexts.Add(context, log);

    public static ModLog? Of(Assembly assembly) =>
        AssemblyLoadContext.GetLoadContext(assembly) is { } context && Contexts.TryGetValue(context, out var log) ? log : null;

    public static ModLog Log(ModLog? log) => log ?? Unknown;

    /// <summary>Runs code of a mod and reports what it throws. Returns false if it threw.</summary>
    public static bool Run(ModLog? log, string what, Action action)
    {
        var outer = Current;
        Current = log;
        try
        {
            action();
            return true;
        }
        catch (Exception exception)
        {
            Log(log).Error($"{what} failed", exception);
            return false;
        }
        finally
        {
            Current = outer;
        }
    }
}
