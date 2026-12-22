using System.Reflection;
using System.Runtime.InteropServices;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// Follows the game from the first frame to the last. The engine does not exist yet when this is
/// created, so only hooks are installed; mods are loaded when Unity calls the first of them.
/// </summary>
internal sealed unsafe partial class Runner(PlayMode plan, string instance, Session session)
{
    const string Bindings = "StageTour", GameApi = "Patchbay.Game";
    const string LoopRunner = "Cysharp.Threading.Tasks.Internal.PlayerLoopRunner";
    /// <summary>UniTask's name for the moment after all <c>LateUpdate</c> methods.</summary>
    const int LastPreLateUpdate = 11;
    const int AdditiveScene = 1;

    static readonly ModLog Log = new("runtime");

    readonly ModLoader mods = new(plan, session);
    FairPlay? fairPlay;
    PartyMods? party;
    LiveMods? live;
    Task<(string, string)>? gameHashes;
    bool started, active;
    float seconds;

    public void Start()
    {
        if (plan.Shared.Any(file => file.Name == Bindings))
        {
            var (code, metadata) = GameFiles();
            gameHashes = Task.Run(() => BuildCheck.HashGame(code, metadata));
        }
        fairPlay = new FairPlay();
        Hook(Engine.Core, "UnityEngine.UnitySynchronizationContext.ExecuteTasks()", PatchKind.After, Frame);
    }

    static (string Code, string Metadata) GameFiles()
    {
        const uint Limit = 32768;
        var buffer = new char[Limit];
        uint length;
        fixed (char* path = buffer) length = GetModuleFileNameW(Host.GameAssembly, path, Limit);
        string code = new(buffer, 0, (int)length);
        string game = Path.GetFileNameWithoutExtension(Environment.ProcessPath!);
        return (code, Path.Combine(Path.GetDirectoryName(code)!, game + "_Data", "il2cpp_data", "Metadata", "global-metadata.dat"));
    }

    [LibraryImport("kernel32.dll")]
    private static partial uint GetModuleFileNameW(nint module, char* path, uint size);

    static void Hook(string image, string method, PatchKind kind, PatchBody body) =>
        PatchChain.Add(Engine.Method(image, method), new Patch(kind, method, Log, Priority.First, body, isEssential: true));

    Flow Frame(ref CallState state, int next)
    {
        if (!started)
        {
            started = true;
            FirstFrame();
        }
        if (!active) return Flow.Continue;
        DeadHandles.Free();
        seconds = Engine.DeltaTime();
        MainThread.RunWaiting();
        party?.Tick(seconds);
        live?.Tick(seconds);
        GameLink.RaiseFrame();
        mods.Tick(seconds);
        session.Flush();
        return Flow.Continue;
    }

    void FirstFrame()
    {
        try
        {
            if ((fairPlay!.Problem ?? BuildProblem()) is { } problem)
            {
                Log.Error($"No mod was loaded. {problem}");
                session.SetState("failed");
                // With bindings of another build, a call could end up anywhere in the game.
                if (BuildProblem() is null) TellPlayer();
                return;
            }
            TryHook("SceneLoaded", () => Hook(Engine.Core,
                "UnityEngine.SceneManagement.SceneManager.Internal_SceneLoaded(UnityEngine.SceneManagement.Scene, UnityEngine.SceneManagement.LoadSceneMode)",
                PatchKind.After, SceneLoaded));
            TryHook("LateUpdate", () => Hook("UniTask.dll", $"{LoopRunner}.RunCore()", PatchKind.After, LateFrame()));
            TryHook("Quit", () => Hook(Engine.Core, "UnityEngine.Application.Internal_ApplicationQuit()", PatchKind.Before, Quit));
            UseGameApi();
            party = new PartyMods(mods);
            JoinCodes.Start();
            mods.LoadAll();
            party.Update();
            live = new LiveMods(plan.Helper is { } helper ? new Launcher(helper, instance) : null, mods, party);
            StartModsMenu();
            session.SetState("running");
        }
        catch (Exception exception)
        {
            Log.Error("The mods could not be loaded", exception);
            session.SetState("failed");
        }
    }

    /// <summary>From now on Patchbay.Game can patch the game and gets its frames.</summary>
    void UseGameApi()
    {
        active = true;
        GameLink.Bind = PatchBinder.Prepare;
    }

    void StartModsMenu() => Show("The Mods menu", "Patchbay.Internal.ModsMenu", "Start", static start => start.CreateDelegate<Action>()());

    /// <summary>A message only needs the game's menus. No mod runs, and nothing of a song is touched.</summary>
    void TellPlayer()
    {
        UseGameApi();
        Show("A message about it", "Patchbay.Game+UI", "Message", static message => message.CreateDelegate<Func<string, string, Task>>()("Your mods are off",
            $"{FairPlay.Reason}, so it has loaded no mods. Look for a newer Patchbay. For rankings and achievements, start the game without mods."));
    }

    /// <summary>Everything else works without Patchbay.Game, whatever is wrong with it.</summary>
    void Show(string what, string type, string method, Action<MethodInfo> call)
    {
        if (!plan.Shared.Any(file => file.Name == GameApi)) return;
        try
        {
            call(Assembly.Load(new AssemblyName(GameApi)).GetType(type, throwOnError: true)!.GetMethod(method)!);
        }
        catch (Exception exception)
        {
            Log.Error($"{what} cannot be shown", exception);
        }
    }

    string? BuildProblem() =>
        gameHashes is null ? null : BuildCheck.Problem(Assembly.Load(new AssemblyName(Bindings)), gameHashes.GetAwaiter().GetResult());

    static void TryHook(string name, Action hook)
    {
        try
        {
            hook();
        }
        catch (Exception exception) when (exception is TypeLoadException or InvalidOperationException)
        {
            Log.Warn($"The event {name} does not work in this version of the game: {exception.Message}");
        }
    }

    Flow SceneLoaded(ref CallState state, int next)
    {
        // A Scene is a small struct that only holds the handle, so it is in the slot itself.
        if (active) mods.SceneLoaded(new SceneInfo(Engine.SceneName(state.Slots), (int)state.Slots[0], (int)state.Slots[1] == AdditiveScene));
        return Flow.Continue;
    }

    /// <summary>UniTask runs one object per phase of a frame, all through the same method.</summary>
    PatchBody LateFrame()
    {
        int timing = Engine.Class("UniTask.dll", LoopRunner).FieldOffset("timing");
        return (ref CallState state, int next) =>
        {
            if (active && *(int*)(state.Slots[0] + (ulong)timing) == LastPreLateUpdate) mods.LateTick(seconds);
            return Flow.Continue;
        };
    }

    Flow Quit(ref CallState state, int next)
    {
        if (!active) return Flow.Continue;
        active = false;
        mods.UnloadAll();
        Log.Info("the game closes");
        session.SetState("closed");
        return Flow.Continue;
    }
}
