using System.Reflection;
using System.Security.Cryptography;
using Patchbay.Interop;

namespace Patchbay.Runtime;

/// <summary>
/// Refuses bindings made for another build of the game. Their positions would lead to other
/// methods and fields, which ends in crashes nobody could explain.
/// </summary>
internal static class BuildCheck
{
    /// <summary>Hashes the game's code and metadata. Takes a moment, so it runs beside the start of the game.</summary>
    public static async Task<(string GameAssembly, string Metadata)> HashGame(string gameAssembly, string metadata) =>
        (await Hash(gameAssembly), await Hash(metadata));

    static async Task<string> Hash(string path)
    {
        await using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete, 1 << 20, useAsync: true);
        return Convert.ToHexStringLower(await SHA256.HashDataAsync(file));
    }

    /// <summary>Says what is wrong with the bindings, or returns null.</summary>
    public static string? Problem(Assembly bindings, (string GameAssembly, string Metadata) game)
    {
        if (bindings.GetCustomAttribute<GameBuildAttribute>() is not { } build)
            return $"{bindings.GetName().Name}.dll does not say which version of the game it belongs to.";
        return build.GameAssembly == game.GameAssembly && build.Metadata == game.Metadata
            ? null
            : $"{bindings.GetName().Name}.dll was made for another version of the game. Start the game through the launcher, which makes a new one.";
    }
}
