namespace Patchbay.Interop;

/// <summary>
/// Says which game type a generated class stands for. Positions belong to the exact build named by
/// <see cref="GameBuildAttribute"/>; mods never contain any.
/// </summary>
/// <param name="assembly">Position of the assembly in the game index.</param>
/// <param name="index">Position of the type in its assembly.</param>
[AttributeUsage(AttributeTargets.Class | AttributeTargets.Struct | AttributeTargets.Enum | AttributeTargets.Interface | AttributeTargets.Delegate, Inherited = false)]
public sealed class GameTypeAttribute(int assembly, int index) : Attribute
{
    /// <summary>Position of the assembly in the game index.</summary>
    public int Assembly { get; } = assembly;

    /// <summary>Position of the type in its assembly.</summary>
    public int Index { get; } = index;
}

/// <summary>The name in the game, where C# could not use it as it is.</summary>
/// <param name="name">The name in the game's metadata.</param>
[AttributeUsage(AttributeTargets.All, Inherited = false)]
public sealed class OriginalNameAttribute(string name) : Attribute
{
    /// <summary>The name in the game's metadata.</summary>
    public string Name { get; } = name;
}

/// <summary>The build of the game an assembly was generated from. No other build may use it.</summary>
/// <param name="gameAssembly">Lower-case SHA-256 of <c>GameAssembly.dll</c>.</param>
/// <param name="metadata">Lower-case SHA-256 of <c>global-metadata.dat</c>.</param>
[AttributeUsage(AttributeTargets.Assembly)]
public sealed class GameBuildAttribute(string gameAssembly, string metadata) : Attribute
{
    /// <summary>Lower-case SHA-256 of <c>GameAssembly.dll</c>.</summary>
    public string GameAssembly { get; } = gameAssembly;

    /// <summary>Lower-case SHA-256 of <c>global-metadata.dat</c>.</summary>
    public string Metadata { get; } = metadata;
}
