using Patchbay.Internal;

namespace Patchbay.Interop;

/// <summary>An exception thrown by the game's own code.</summary>
public sealed unsafe class Il2CppException : Exception
{
    const int MessageLimit = 2048, StackLimit = 8192;

    internal Il2CppException(nint exception) : base(Format(exception, MessageLimit, Il2Cpp.FormatException))
    {
        GameException = new Il2CppObject(new ObjectPointer(exception));
        GameStackTrace = Format(exception, StackLimit, Il2Cpp.FormatStackTrace);
    }

    /// <summary>The exception object in the game.</summary>
    public Il2CppObject GameException { get; }

    /// <summary>Full name of the exception's class in the game, such as <c>System.NullReferenceException</c>.</summary>
    public string TypeName => GameException.TypeName;

    /// <summary>Where in the game it was thrown. Often short, because release builds keep few details.</summary>
    public string GameStackTrace { get; }

    /// <summary>The message, the game's stack trace and then the mod's.</summary>
    public override string ToString() => GameStackTrace.Length == 0
        ? base.ToString()
        : $"{base.ToString()}{Environment.NewLine}   --- in the game ---{Environment.NewLine}{GameStackTrace.TrimEnd()}";

    static string Format(nint exception, int limit, delegate* unmanaged[Cdecl]<nint, byte*, int, void> format)
    {
        byte* text = stackalloc byte[limit];
        text[0] = text[limit - 1] = 0;
        format(exception, text, limit - 1);
        return Il2Cpp.Utf8(text);
    }
}
