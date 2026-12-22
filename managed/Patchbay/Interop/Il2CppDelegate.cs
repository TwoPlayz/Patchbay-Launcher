using System.Diagnostics.CodeAnalysis;
using Patchbay.Internal;

namespace Patchbay.Interop;

/// <summary>A delegate of the game. C# lambdas and methods convert to it without a cast.</summary>
/// <param name="pointer">The delegate, not null.</param>
public class Il2CppDelegate(ObjectPointer pointer) : Il2CppObject(pointer)
{
    /// <summary>
    /// Makes a C# method callable for the game. It lives as long as the game holds on to it. The
    /// same C# method gives the same game delegate, so <c>+=</c> and <c>-=</c> work as usual.
    /// </summary>
    /// <typeparam name="T">The game's delegate type.</typeparam>
    /// <param name="handler">The C# method, or null.</param>
    /// <exception cref="ArgumentException">The parameters or the result do not fit the game's type.</exception>
    [return: NotNullIfNotNull(nameof(handler))]
    public static T? Create<T>(Delegate? handler) where T : Il2CppDelegate
    {
        GameThread.Check();
        return handler is null ? null : Proxy<T>.Of(DelegateBridge.Create(GameClass<T>.Info, handler));
    }
}
