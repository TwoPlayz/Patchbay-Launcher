using System.Runtime.CompilerServices;

namespace Patchbay.Internal;

/// <summary>
/// Knows whether the current thread may use the game: Unity's main thread always, any other
/// thread only while the game itself is calling a patch or callback on it.
/// </summary>
internal static class GameThread
{
    [ThreadStatic] static int access;
    static int main;

    public static bool IsMain => Environment.CurrentManagedThreadId == main;

    public static bool MayUseGame => access != 0;

    /// <summary>Called once, on Unity's main thread.</summary>
    public static void ClaimMain()
    {
        main = Environment.CurrentManagedThreadId;
        access++;
    }

    public static void Enter() => access++;

    public static void Leave() => access--;

    [MethodImpl(MethodImplOptions.AggressiveInlining)]
    public static void Check()
    {
        if (access == 0) Refuse();
    }

    static void Refuse() => throw new InvalidOperationException(Il2Cpp.Ready
        ? "The game can only be used on its main thread, and this code runs on another one. Wrap it in MainThread.Run(...) or put 'await MainThread.NextFrame();' before it."
        : "The game is not running, so its types cannot be used.");
}
