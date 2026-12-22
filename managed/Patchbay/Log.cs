using System.Reflection;
using System.Runtime.CompilerServices;
using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// Writes to the session log from anywhere, such as a patch method. The mod is recognised by the
/// assembly that calls. Inside a <see cref="Mod"/> class use its own <see cref="Mod.Log"/>.
/// </summary>
public static class Log
{
    /// <summary>Details that only help while developing a mod.</summary>
    /// <param name="message">The text.</param>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public static void Debug(string message) => Caller(Assembly.GetCallingAssembly()).Debug(message);

    /// <summary>Something worth knowing.</summary>
    /// <param name="message">The text.</param>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public static void Info(string message) => Caller(Assembly.GetCallingAssembly()).Info(message);

    /// <summary>Something is wrong, but the mod can go on.</summary>
    /// <param name="message">The text.</param>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public static void Warn(string message) => Caller(Assembly.GetCallingAssembly()).Warn(message);

    /// <summary>Something failed. The launcher shows errors to the player.</summary>
    /// <param name="message">What failed.</param>
    /// <param name="exception">The reason, if there is an exception.</param>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public static void Error(string message, Exception? exception = null) =>
        Caller(Assembly.GetCallingAssembly()).Error(message, exception);

    // The JIT may turn a call at the end of a method into a jump, and then the calling assembly is
    // the runtime's. In that case the mod that runs right now is the right answer.
    static ModLog Caller(Assembly assembly) => ModScope.Log(ModScope.Of(assembly) ?? ModScope.Current);
}

/// <summary>Writes to the session log in the name of one mod.</summary>
public sealed class ModLog
{
    internal enum Level : uint
    {
        Debug,
        Info,
        Warn,
        Error,
    }

    /// <summary>Set by the runtime. Without a game, messages go to the console.</summary>
    internal static Action<Level, string, string> Write = static (level, source, text) => Console.WriteLine($"{level} [{source}] {text}");

    /// <summary>Letters that a mod can write until the game ends. Nothing else limits the log, and it is on the player's disk.</summary>
    const int Limit = 8 * 1024 * 1024;

    readonly string source;
    readonly Lock guard = new();
    long written;

    /// <summary>
    /// Whether the mod is switched off for now. It is kept here because this object stands for the
    /// mod in everything the mod has registered.
    /// </summary>
    internal volatile bool IsSuspended;

    /// <summary>Whether the mod was taken down, or never finished loading. What it still waits for is dropped.</summary>
    internal volatile bool IsGone;

    internal ModLog(string source) => this.source = source;

    /// <summary>Details that only help while developing a mod.</summary>
    /// <param name="message">The text.</param>
    public void Debug(string message) => Add(Level.Debug, message);

    /// <summary>Something worth knowing.</summary>
    /// <param name="message">The text.</param>
    public void Info(string message) => Add(Level.Info, message);

    /// <summary>Something is wrong, but the mod can go on.</summary>
    /// <param name="message">The text.</param>
    public void Warn(string message) => Add(Level.Warn, message);

    /// <summary>Something failed. The launcher shows errors to the player.</summary>
    /// <param name="message">What failed.</param>
    /// <param name="exception">The reason, if there is an exception.</param>
    public void Error(string message, Exception? exception = null) =>
        Add(Level.Error, exception is null ? message : $"{message}: {exception}");

    void Add(Level level, string? text)
    {
        text ??= "";
        bool isTooMuch;
        lock (guard)
        {
            if (written > Limit) return;
            written += text.Length + 64L;
            isTooMuch = written > Limit;
        }
        if (isTooMuch) (level, text) = (Level.Warn, "This mod has written so much that the rest is left out.");
        Write(level, source, text);
    }
}
