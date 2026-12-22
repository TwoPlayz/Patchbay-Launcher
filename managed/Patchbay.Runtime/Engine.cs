using System.Diagnostics;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// The few parts of the game the runtime uses itself. They are found by name, because
/// <c>StageTour.dll</c> is not needed to start.
/// </summary>
internal static unsafe class Engine
{
    public const string Core = "UnityEngine.CoreModule.dll";

    static readonly Lazy<Dictionary<string, nint>> Images = new(() => Il2Cpp.Images().ToDictionary(image => Il2Cpp.Utf8(Il2Cpp.ImageGetName(image))));
    static readonly Lazy<GameMethod> SceneGetName = new(() => Method(Core, "UnityEngine.SceneManagement.Scene.get_name()"));
    static readonly Lazy<GameMethod> TimeGetDelta = new(() => Method(Core, "UnityEngine.Time.get_deltaTime()"));
    static long lastFrame = Stopwatch.GetTimestamp();

    /// <param name="image">File name of the assembly.</param>
    /// <param name="name">Namespace and name.</param>
    /// <exception cref="TypeLoadException">The game has no such class.</exception>
    public static GameClass Class(string image, string name)
    {
        int dot = name.LastIndexOf('.');
        return Images.Value.TryGetValue(image, out nint found) && Il2Cpp.FindClass(found, name[..dot], name[(dot + 1)..]) is var type and not 0
            ? new GameClass(type)
            : throw new TypeLoadException($"the game has no {name}");
    }

    /// <summary>Finds a method by its whole signature, so that a changed one is not mistaken for it.</summary>
    /// <param name="image">File name of the assembly.</param>
    /// <param name="signature">As <see cref="GameMethod.ToString"/> writes it.</param>
    /// <exception cref="TypeLoadException">The game has no such method.</exception>
    public static GameMethod Method(string image, string signature)
    {
        string method = signature[..signature.IndexOf('(')];
        int dot = method.LastIndexOf('.');
        return Array.Find(Class(image, method[..dot]).Methods, candidate => candidate.Name == method[(dot + 1)..] && candidate.ToString() == signature)
            ?? throw new TypeLoadException($"the game has no {signature}");
    }

    /// <summary><c>Time.deltaTime</c>, or the real time if the game cannot tell.</summary>
    public static float DeltaTime()
    {
        long now = Stopwatch.GetTimestamp();
        float seconds = (float)Stopwatch.GetElapsedTime(lastFrame, now).TotalSeconds;
        lastFrame = now;
        try
        {
            TimeGetDelta.Value.Invoke(0, null, &seconds);
        }
        catch (Exception exception) when (exception is TypeLoadException or MissingMethodException)
        {
            // Unity removed it from this build. The measured time is close enough.
        }
        return seconds;
    }

    /// <param name="scene">Address of a <c>Scene</c> struct.</param>
    public static string SceneName(void* scene)
    {
        nint text = 0;
        SceneGetName.Value.Invoke((nint)scene, null, &text);
        return text == 0 ? "" : Il2Cpp.ReadString(text);
    }
}
