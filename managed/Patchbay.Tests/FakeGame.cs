using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Game;

namespace Patchbay.Tests;

/// <summary>
/// The native side of the fake game: classes in the order <c>FakeGame/Bindings.cs</c> refers to,
/// and functions with the signatures IL2CPP would generate for their methods.
/// </summary>
internal static unsafe class FakeGame
{
    public static readonly FakeClass Object = new() { Space = "System", Name = "Object", TypeCode = Code.Object };
    public static readonly FakeClass String = Reference("System", "String", Code.String);
    public static readonly FakeClass Type = Reference("System", "Type");
    public static readonly FakeClass MethodInfo = Reference("System.Reflection", "MethodInfo");
    public static readonly FakeClass Exception = Reference("System", "Exception", size: 0x18);
    public static readonly FakeClass Boolean = Value("Boolean", 1, Code.Boolean);
    public static readonly FakeClass Int32 = Value("Int32", 4, Code.Int32);
    public static readonly FakeClass Single = Value("Single", 4, Code.Single);
    public static readonly FakeClass Double = Value("Double", 8, Code.Double);
    public static readonly FakeClass Int64 = Value("Int64", 8, Code.Int64);
    public static readonly FakeClass IntPtr = Value("IntPtr", 8, Code.IntPtr);
    public static readonly FakeClass Void = Value("Void", 1, Code.Void);
    static readonly FakeClass Nullable = new()
    {
        Space = "System", Name = "Nullable`1", IsValueType = true, TypeCode = Code.ValueType, Close = Once(CloseNullable),
    };
    static readonly FakeClass Action = new() { Space = "System", Name = "Action`1", Parent = Object, Close = Once(types => CloseDelegate(types, returns: false)) };
    static readonly FakeClass Func = new() { Space = "System", Name = "Func`2", Parent = Object, Close = Once(types => CloseDelegate(types, returns: true)) };

    static readonly FakeClass Vector3 = Value("Vector3", 12, Code.ValueType, "Game");
    static readonly FakeClass Mode = Value("Mode", 1, Code.ValueType, "Game");
    static readonly FakeClass HitInfo = Value("HitInfo", 24, Code.ValueType, "Game");
    static readonly FakeClass Big = Value("Big", 72, Code.ValueType, "Game");
    static readonly FakeClass Measure = Reference("Game", "IMeasure");
    public static readonly FakeClass Player = Reference("Game", "Player", size: 0x48);
    public static readonly FakeClass Boss = new() { Space = "Game", Name = "Boss", Parent = Player, Size = 0x48 };
    static readonly FakeClass Holder = new() { Space = "Game", Name = "Holder`1", Parent = Object, Close = Once(CloseHolder) };

    static readonly FakeClass SynchronizationContext = Reference("UnityEngine", "UnitySynchronizationContext");
    static readonly FakeClass Scene = Value("Scene", 4, Code.ValueType, "UnityEngine.SceneManagement");
    static readonly FakeClass SceneMode = Value("LoadSceneMode", 4, Code.ValueType, "UnityEngine.SceneManagement");
    static readonly FakeClass SceneManager = Reference("UnityEngine.SceneManagement", "SceneManager");
    static readonly FakeClass Application = Reference("UnityEngine", "Application");
    static readonly FakeClass Time = Reference("UnityEngine", "Time");
    static readonly FakeClass LoopRunner = Reference("Cysharp.Threading.Tasks.Internal", "PlayerLoopRunner", size: 0x18);

    static readonly FakeClass Manager = Reference("RebirthApiClient.Unity", "RebirthApiManager");
    static readonly FakeClass Gameplay = Reference("RebirthClient.Gameplay", "GameplayManager", size: 0x20);
    static readonly FakeClass Analytics = Reference("RebirthClient.Gameplay", "GameplayAnalyticsReporter");
    static readonly FakeClass Checkbox = Reference("RebirthClient.Common.Achievements", "CheckboxAchievement");
    static readonly FakeClass Counted = Reference("RebirthClient.Common.Achievements", "CountedAchievement");
    static readonly FakeClass SongTracking = Reference("RebirthClient.Common.Achievements", "SongTrackingAchievement");
    static readonly FakeClass CrashSetup = Reference("RebirthClient.Common.Integration", "SentryOptionConfiguration");
    static readonly FakeClass CrashOptions = Reference("Sentry.Unity", "SentryUnityOptions", size: 0x18);

    static readonly FakeClass Globals = Reference("RebirthClient.Common", "GlobalVariables");
    static readonly FakeClass Social = Reference("RebirthClient.Common.Players.Network", "SocialManager", size: 0x20);
    static readonly FakeClass User = Reference("RebirthClient.Common.Players.Network", "SocialUser", size: 0x28);
    static readonly FakeClass UserEntry = Value("Slot", 16, Code.ValueType);
    static readonly FakeClass UserSet = Reference("System.Collections.Generic", "HashSet`1", size: 0x20);
    static readonly FakeClass Routines = Reference("RebirthClient.Common.Loading", "LoadingRoutineHelpers");
    static readonly FakeClass SearchPage = Reference("RebirthClient", "SearchOpenPartyMenu");
    static nint social, party;

    /// <summary>How often the page said that no party was found.</summary>
    public static int SearchFailures;

    /// <summary>What other players would notice.</summary>
    public static int Uploads, AchievementSteps, Statistics;

    /// <summary>The loader refuses to hook the function at this address.</summary>
    public static nint Unhookable;
    public static int Frames, StaticConstructors;

    static FakeClass Reference(string space, string name, Code code = Code.Class, int size = 0x10) =>
        new() { Space = space, Name = name, TypeCode = code, Size = size, Parent = Object };

    static FakeClass Value(string name, int size, Code code, string space = "System") =>
        new() { Space = space, Name = name, TypeCode = code, Size = size, IsValueType = true, Parent = Object };

    /// <summary>The game has one class per combination of type arguments, however often one asks.</summary>
    static Func<FakeClass[], FakeClass> Once(Func<FakeClass[], FakeClass> close)
    {
        var known = new Dictionary<string, FakeClass>();
        return types =>
        {
            string key = string.Join(',', types.Select(type => type.Handle));
            return known.TryGetValue(key, out var found) ? found : known[key] = close(types);
        };
    }

    static FakeMethod Method(string name, FakeType result, FakeType[] parameters, void* function, uint flags = 0) =>
        new() { Name = name, Result = result, Parameters = parameters, Function = (nint)function, Flags = flags };

    /// <summary>Builds the game. Has to run before anything else.</summary>
    public static void Start()
    {
        Object.Add(
            Method(".ctor", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&Nothing),
            Method("ToString", String.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&ObjectToString, FakeMethod.Virtual));
        Type.Add(Method("MakeGenericType", Type.Type, [FakeIl2Cpp.ArrayOf(Type).Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&FakeIl2Cpp.MakeGenericType));
        MethodInfo.Add(Method("MakeGenericMethod", MethodInfo.Type, [FakeIl2Cpp.ArrayOf(Type).Type],
            (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&FakeIl2Cpp.MakeGenericMethod));
        var filler = Enumerable.Range(0, 7).Select(index => Reference("System", $"Unused{index}"));
        FakeIl2Cpp.AddImage("mscorlib.dll",
            [Object, String, Type, MethodInfo, Exception, Boolean, Int32, Single, Double, Int64, IntPtr, Void, Nullable, .. filler, Action, Func]);

        AddGame();
        AddUnity();
        AddOnlineParts();
    }

    static void AddGame()
    {
        Vector3.Interfaces.Add(Measure);
        Vector3.Add(
            Method("Scale", Void.Type, [Single.Type], (delegate* unmanaged[Cdecl]<Vector3*, float, nint, void>)&VectorScale),
            Method("Length", Single.Type, [], (delegate* unmanaged[Cdecl]<Vector3*, nint, float>)&VectorLength, FakeMethod.Virtual));
        Measure.Add(Method("Length", Single.Type, [], null, FakeMethod.Virtual));

        // Like the real game, offsets in structs count the object header.
        FakeIl2Cpp.AddField(HitInfo, "name", String.Type, 0x10);
        FakeIl2Cpp.AddField(HitInfo, "points", Int32.Type, 0x18);
        FakeIl2Cpp.AddField(HitInfo, "at", Vector3.Type, 0x1C);
        HitInfo.Add(Method("Double", Int32.Type, [], (delegate* unmanaged[Cdecl]<Hit*, nint, int>)&HitDouble));

        FakeIl2Cpp.AddField(Player, "score", Int32.Type, 0x10);
        FakeIl2Cpp.AddField(Player, "name", String.Type, 0x18);
        FakeIl2Cpp.AddField(Player, "friend", Player.Type, 0x20);
        FakeIl2Cpp.AddField(Player, "lastHit", HitInfo.Type, 0x28);
        FakeIl2Cpp.AddField(Player, "Count", Int32.Type, 0, isStatic: true);
        FakeIl2Cpp.AddField(Player, "Title", String.Type, 0, isStatic: true);
        FakeIl2Cpp.AddField(Player, "hits", FakeIl2Cpp.ArrayOf(Int32).Type, 0x40);
        Player.StaticConstructor = static () => StaticConstructors++;
        var characters = FakeIl2Cpp.Add(new FakeType(Int32, Code.Pointer));
        var bonus = Nullable.Close!([Int32]);
        var echo = Method("Echo", Object.Type, [Object.Type], null);
        echo.Close = CloseEcho;
        Player.Add(
            Method(".ctor", Void.Type, [String.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&PlayerNew),
            Method("Mix", Double.Type, [Int32.Type, Single.Type, Int64.Type, Double.Type, Int32.Type, Single.Type],
                (delegate* unmanaged[Cdecl]<nint, int, float, long, double, int, float, nint, double>)&PlayerMix),
            Method("Move", Vector3.Type, [Vector3.Type, Single.Type], (delegate* unmanaged[Cdecl]<Vector3*, nint, Vector3*, float, nint, Vector3*>)&PlayerMove),
            Method("Describe", String.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&PlayerDescribe, FakeMethod.Virtual),
            Method("Parse", Int32.Type, [String.Type], (delegate* unmanaged[Cdecl]<nint, nint, int>)&PlayerParse, FakeMethod.Static),
            Method("Swap", Void.Type, [Int32.Ref, String.Ref], (delegate* unmanaged[Cdecl]<nint, int*, nint*, nint, void>)&PlayerSwap),
            Method("TryHit", Boolean.Type, [HitInfo.Type, HitInfo.Ref], (delegate* unmanaged[Cdecl]<nint, Hit*, Hit*, nint, ulong>)&PlayerTryHit),
            echo,
            Method("Score", Int32.Type, [Int32.Type], (delegate* unmanaged[Cdecl]<nint, int, nint, int>)&PlayerScore),
            Method("Score", Int32.Type, [String.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, int>)&PlayerScoreText),
            Method("Finish", Void.Type, [Int32.Type], (delegate* unmanaged[Cdecl]<nint, int, nint, void>)&PlayerFinish),
            Method("Measure", Int32.Type, [characters], (delegate* unmanaged[Cdecl]<char*, nint, int>)&PlayerMeasure, FakeMethod.Static),
            Method("Bonus", bonus.Type, [bonus.Type], (delegate* unmanaged[Cdecl]<nint, ulong, nint, ulong>)&PlayerBonus),
            Method("Grow", Big.Type, [Big.Type], (delegate* unmanaged[Cdecl]<Big*, nint, Big*, nint, Big*>)&PlayerGrow),
            Method("Rename", String.Type, [String.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&PlayerRename),
            Method("Harder", Mode.Type, [Mode.Type], (delegate* unmanaged[Cdecl]<nint, ulong, nint, ulong>)&PlayerHarder),
            Method("Never", Int32.Type, [], null, FakeMethod.Static),
            Method("Tick", Int32.Type, [Int32.Type], (delegate* unmanaged[Cdecl]<int, nint, int>)&PlayerTick, FakeMethod.Static));
        Boss.Add(Method("Describe", String.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&BossDescribe, FakeMethod.Virtual));
        FakeIl2Cpp.AddImage("Assembly-CSharp.dll", Vector3, Mode, HitInfo, Big, Measure, Player, Boss, Holder);
    }

    static void AddUnity()
    {
        SynchronizationContext.Add(Method("ExecuteTasks", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, void>)&ExecuteTasks, FakeMethod.Static));
        Scene.Add(Method("get_name", String.Type, [], (delegate* unmanaged[Cdecl]<int*, nint, nint>)&SceneName));
        SceneManager.Add(Method("Internal_SceneLoaded", Void.Type, [Scene.Type, SceneMode.Type], (delegate* unmanaged[Cdecl]<int, int, nint, void>)&SceneLoaded, FakeMethod.Static));
        Application.Add(Method("Internal_ApplicationQuit", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, void>)&ExecuteTasks, FakeMethod.Static));
        Time.Add(Method("get_deltaTime", Single.Type, [], (delegate* unmanaged[Cdecl]<nint, float>)&DeltaTime, FakeMethod.Static));
        FakeIl2Cpp.AddImage("UnityEngine.CoreModule.dll", SynchronizationContext, Scene, SceneMode, SceneManager, Application, Time);
        FakeIl2Cpp.AddField(LoopRunner, "timing", Int32.Type, 0x10);
        LoopRunner.Add(Method("RunCore", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&Nothing));
        FakeIl2Cpp.AddImage("UniTask.dll", LoopRunner);
    }

    static void AddOnlineParts()
    {
        const string Api = "RebirthApiClient.Core.Track";
        var header = Reference(Api, "TrackingStreamHeader");
        var performance = Reference(Api, "PerformanceLog");
        var cancellation = Value("CancellationToken", 8, Code.ValueType, "System.Threading");
        var timeout = new FakeClass { Space = "System", Name = "Nullable`1", IsValueType = true, TypeCode = Code.ValueType, Size = 16, Parent = Object };
        var stream = Value("UniTask`1", 40, Code.ValueType, "Cysharp.Threading.Tasks");
        Manager.Add(
            Method("StartStream", stream.Type, [header.Type, performance.Type, cancellation.Type, timeout.Type],
                (delegate* unmanaged[Cdecl]<long*, nint, nint, nint, nint, nint, nint, long*>)&StartStream));
        Checkbox.Add(Method("MarkCompletion", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&Achieve));
        Counted.Add(Method("set_Progression", Void.Type, [Int32.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&AchieveMore));
        SongTracking.Add(Method("AddSong", Void.Type, [String.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&AchieveMore));
        FakeIl2Cpp.AddImage("RebirthClient.Common.dll", Manager, Checkbox, Counted, SongTracking, Globals, Social, User, Routines);
        AddParties(cancellation);

        FakeIl2Cpp.AddField(Gameplay, "_performanceServerJson", Object.Type, 0x10);
        FakeIl2Cpp.AddField(Gameplay, "_trackerInputs", Object.Type, 0x18);
        Gameplay.Add(Method("SpawnPlayers", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&SpawnPlayers));
        var players = Reference("System.Collections.Generic", "IReadOnlyList`1");
        var parameters = Value("GameplayParameters", 72, Code.ValueType, "RebirthClient.Common.Loading");
        var stats = Reference("RebirthCommon.Engine.Stats", "ResultStats");
        Analytics.Add(Method("TrySubmit", Void.Type, [players.Type, parameters.Type, stats.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, nint, nint, void>)&TrySubmit));
        FakeIl2Cpp.AddImage("RebirthClient.Scenes.dll", Gameplay, Analytics, SearchPage);

        CrashOptions.Add(Method("set_Enabled", Void.Type, [Boolean.Type], (delegate* unmanaged[Cdecl]<nint, byte, nint, void>)&SetEnabled));
        CrashSetup.Add(Method("Configure", Void.Type, [CrashOptions.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&Configure, FakeMethod.Virtual));
        FakeIl2Cpp.AddImage("Sentry.Unity.dll", CrashOptions);
        FakeIl2Cpp.AddImage("Common.Integration.Sentry.dll", CrashSetup);
    }

    static void AddParties(FakeClass cancellation)
    {
        FakeIl2Cpp.AddField(Social, "_usersInRoom", UserSet.Type, 0x10);
        FakeIl2Cpp.AddField(Social, "_currentRoomDefinition", Object.Type, 0x18);
        FakeIl2Cpp.AddField(Social, "<RoomState>k__BackingField", Int32.Type, 0x1C);
        FakeIl2Cpp.AddField(User, "<Id>k__BackingField", Object.Type, 0x10);
        FakeIl2Cpp.AddField(UserSet, "_slots", FakeIl2Cpp.ArrayOf(UserEntry).Type, 0x10);
        FakeIl2Cpp.AddField(UserSet, "_lastIndex", Int32.Type, 0x18);
        var room = new FakeClass { Space = "System", Name = "Nullable`1", IsValueType = true, TypeCode = Code.ValueType, Size = 20, Parent = Object };
        var task = Value("UniTask`1", 16, Code.ValueType, "Cysharp.Threading.Tasks");
        Globals.Add(Method("get_Social", Social.Type, [], (delegate* unmanaged[Cdecl]<nint, nint>)&GetSocial, FakeMethod.Static));
        Social.Add(
            Method("get_IsInRoom", Boolean.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, byte>)&GetIsInRoom),
            Method("get_RoomId", room.Type, [], (delegate* unmanaged[Cdecl]<byte*, nint, nint, byte*>)&GetRoomId),
            Method("get_RoomHost", User.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&GetRoomHost),
            Method("get_PlayerUser", User.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&GetFirstUser),
            Method("StartMatchmaking", task.Type, [cancellation.Type], (delegate* unmanaged[Cdecl]<int*, nint, nint, nint, int*>)&StartMatchmaking),
            Method("QuickJoinRoom", task.Type, [Boolean.Type, cancellation.Type], (delegate* unmanaged[Cdecl]<int*, nint, byte, nint, nint, int*>)&QuickJoinRoom));
        User.Add(Method("get_PublicName", String.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, nint>)&GetPublicName));
        var list = Reference("System.Collections.Generic", "List`1");
        var parameters = Value("GameplayParameters", 72, Code.ValueType, "RebirthClient.Common.Loading");
        Routines.Add(
            Method("EnqueueGameplayScene", Void.Type, [list.Type, parameters.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&AchieveNothing, FakeMethod.Static),
            Method("EnqueueMenuScene", Void.Type, [list.Type], (delegate* unmanaged[Cdecl]<nint, nint, void>)&Nothing, FakeMethod.Static));
        SearchPage.Add(
            Method("OnEnable", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&Nothing),
            Method("OpenSearchFailedDialogue", Void.Type, [], (delegate* unmanaged[Cdecl]<nint, nint, void>)&OpenSearchFailedDialogue));
        social = FakeIl2Cpp.NewObject(Social);
    }

    /// <summary>Which one of the party is the host.</summary>
    public static int Host;

    /// <summary>The first one is the player. Nobody means that the player leaves.</summary>
    public static void JoinParty(params string[] names)
    {
        // As in the real one, there is room for more, and an entry of somebody who left.
        nint entries = FakeIl2Cpp.NewObject(FakeIl2Cpp.ArrayOf(UserEntry), 0x10 + 8 * 16);
        *(long*)(entries + 0x18) = 8;
        *(int*)(entries + 0x20) = -1;
        *(nint*)(entries + 0x28) = 1;
        for (int i = 0; i < names.Length; i++)
        {
            nint user = FakeIl2Cpp.NewObject(User);
            *(int*)(user + 0x10) = i + 1;
            *(nint*)(user + 0x20) = FakeIl2Cpp.NewString(names[i]);
            *(nint*)(entries + 0x20 + (i + 1) * 16 + 8) = user;
        }
        party = FakeIl2Cpp.NewObject(UserSet);
        *(nint*)(party + 0x10) = entries;
        *(int*)(party + 0x18) = names.Length + 1;
        *(nint*)(social + 0x10) = names.Length == 0 ? 0 : party;
        *(byte*)(social + 0x18) = 1;
    }

    /// <summary>The game is in a party before it knows who else is there.</summary>
    public static void BeginToJoinParty(params string[] known)
    {
        JoinParty(known);
        *(byte*)(social + 0x18) = 0;
    }

    public static void StartSong()
    {
        *(int*)(social + 0x1C) = 3;
        byte* parameters = stackalloc byte[72];
        nint method = Routines.Methods[0].Handle;
        ((delegate* unmanaged[Cdecl]<nint, nint, nint, void>)*(nint*)method)(0, (nint)parameters, method);
    }

    public static void OpenMenu()
    {
        *(int*)(social + 0x1C) = 0;
        Call(Routines, "EnqueueMenuScene", 0);
    }

    /// <summary>Looks for strangers. Returns whether the game thinks that it worked.</summary>
    public static int Matchmake()
    {
        int* task = stackalloc int[4];
        nint method = Social.Methods.Single(method => method.Name == "StartMatchmaking").Handle;
        return ((delegate* unmanaged[Cdecl]<int*, nint, nint, nint, int*>)*(nint*)method)(task, social, 0, method)[2];
    }

    /// <summary>Joins strangers. Returns the status.</summary>
    public static int QuickJoin()
    {
        int* task = stackalloc int[4];
        nint method = Social.Methods.Single(method => method.Name == "QuickJoinRoom").Handle;
        return ((delegate* unmanaged[Cdecl]<int*, nint, byte, nint, nint, int*>)*(nint*)method)(task, social, 0, 0, method)[2];
    }

    public static void OpenSearchPage() => Call(SearchPage, "OnEnable", FakeIl2Cpp.NewObject(SearchPage));

    // What the engine does by itself.

    public static void RunFrame()
    {
        CallStatic(SynchronizationContext.Methods[0]);
        foreach (int phase in (ReadOnlySpan<int>)[10, 11, 12])
        {
            nint runner = FakeIl2Cpp.NewObject(LoopRunner);
            *(int*)(runner + 0x10) = phase;
            var method = LoopRunner.Methods[0];
            ((delegate* unmanaged[Cdecl]<nint, nint, void>)*(nint*)method.Handle)(runner, method.Handle);
        }
    }

    public static void LoadScene(int scene, int mode)
    {
        var method = SceneManager.Methods[0];
        ((delegate* unmanaged[Cdecl]<int, int, nint, void>)*(nint*)method.Handle)(scene, mode, method.Handle);
    }

    /// <summary>What happens before the first frame. Returns whether crash reports are on.</summary>
    public static bool Boot()
    {
        nint options = FakeIl2Cpp.NewObject(CrashOptions);
        Call(CrashSetup, "Configure", FakeIl2Cpp.NewObject(CrashSetup), options);
        return *(byte*)(options + 0x10) != 0;
    }

    /// <summary>A song that would be uploaded and earn something. Returns the bytes of the upload's result that are not zero.</summary>
    public static int PlaySong()
    {
        Call(Checkbox, "MarkCompletion", 0);
        Call(Counted, "set_Progression", 0, 3);
        Call(SongTracking, "AddSong", 0, FakeIl2Cpp.NewString("song"));
        nint submit = Analytics.Methods[0].Handle;
        byte* parameters = stackalloc byte[72];
        ((delegate* unmanaged[Cdecl]<nint, nint, nint, nint, nint, void>)*(nint*)submit)(FakeIl2Cpp.NewObject(Analytics), 0, (nint)parameters, 0, submit);
        byte* stream = stackalloc byte[40];
        new Span<byte>(stream, 40).Fill(0xEE);
        nint timeout = FakeIl2Cpp.NewHandle();
        nint method = StreamMethod.Handle;
        long* returned = ((delegate* unmanaged[Cdecl]<long*, nint, nint, nint, nint, nint, nint, long*>)*(nint*)method)((long*)stream, FakeIl2Cpp.NewObject(Manager), 0, 0, 0, timeout, method);
        Expect.True(returned == stream, "the function returns the address of its result");
        return 40 - new Span<byte>(stream, 40).Count((byte)0);
    }

    /// <summary>The start of a song. Returns whether the lists for the upload are still there.</summary>
    public static bool SpawnPlayers(bool uploads)
    {
        nint manager = FakeIl2Cpp.NewObject(Gameplay);
        *(nint*)(manager + 0x10) = uploads ? manager : 0;
        Call(Gameplay, "SpawnPlayers", manager);
        return *(nint*)(manager + 0x18) != 0;
    }

    public static FakeMethod StreamMethod => Manager.Methods[0];

    static void Call(FakeClass type, string name, nint self, nint argument = 0)
    {
        nint method = type.Methods.Single(method => method.Name == name).Handle;
        nint code = *(nint*)method;
        if (*(byte*)(method + 0x52) == 0) ((delegate* unmanaged[Cdecl]<nint, nint, void>)code)(self, method);
        else ((delegate* unmanaged[Cdecl]<nint, nint, nint, void>)code)(self, argument, method);
    }

    public static void Quit() => CallStatic(Application.Methods[0]);

    static void CallStatic(FakeMethod method) => ((delegate* unmanaged[Cdecl]<nint, void>)*(nint*)method.Handle)(method.Handle);

    // Generic classes. As in the real game, the native signature depends on the type argument.

    static FakeClass CloseNullable(FakeClass[] types) => new()
    {
        Space = "System", Name = $"Nullable`1<{types[0].Name}>", IsValueType = true, TypeCode = Code.ValueType, Size = types[0].Size * 2, Parent = Object,
    };

    static FakeClass CloseHolder(FakeClass[] types)
    {
        var type = types[0];
        return new FakeClass { Space = "Game", Name = $"Holder`1<{type.Name}>", Parent = Object, Size = 0x20 }.Add(Method("Exchange", type.Type, [type.Type],
            type == Int32 ? (delegate* unmanaged[Cdecl]<nint, int, nint, int>)&ExchangeInt
            : type == Vector3 ? (delegate* unmanaged[Cdecl]<Vector3*, nint, Vector3*, nint, Vector3*>)&ExchangeVector
            : (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&ExchangeReference));
    }

    static FakeMethod CloseEcho(FakeClass[] types)
    {
        var type = types[0];
        return Method("Echo", type.Type, [type.Type],
            type == Int32 ? (delegate* unmanaged[Cdecl]<nint, int, nint, int>)&EchoInt
            : type == Single ? (delegate* unmanaged[Cdecl]<nint, float, nint, float>)&EchoFloat
            : type == Vector3 ? (delegate* unmanaged[Cdecl]<Vector3*, nint, Vector3*, nint, Vector3*>)&EchoVector
            : (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&EchoReference);
    }

    static FakeClass CloseDelegate(FakeClass[] types, bool returns)
    {
        var argument = types[0];
        var result = returns ? types[1] : Void;
        void* invoke =
            argument == Int32 && !returns ? (delegate* unmanaged[Cdecl]<nint, int, nint, void>)&InvokeInt
            : argument == String && !returns ? (delegate* unmanaged[Cdecl]<nint, nint, nint, void>)&InvokeReference
            : argument == Vector3 && !returns ? (delegate* unmanaged[Cdecl]<nint, Vector3*, nint, void>)&InvokeShared
            : argument == Single && result == Double ? (delegate* unmanaged[Cdecl]<nint, float, nint, double>)&InvokeFloatToDouble
            : argument == Vector3 && result == Vector3 ? (delegate* unmanaged[Cdecl]<Vector3*, nint, Vector3*, nint, Vector3*>)&InvokeVectorToVector
            : argument == String && result == String ? (delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)&InvokeReferenceToReference
            : null;
        return new FakeClass { Space = "System", Name = $"{(returns ? "Func`2" : "Action`1")}<{string.Join(",", types.Select(type => type.Name))}>", Parent = Object, Size = 0x40 }.Add(
            Method(".ctor", Void.Type, [Object.Type, IntPtr.Type], (delegate* unmanaged[Cdecl]<nint, nint, nint, nint, void>)&DelegateNew),
            Method("Invoke", result.Type, [argument.Type], invoke, FakeMethod.Virtual));
    }

    static string? Text(nint text) => FakeIl2Cpp.ReadString(text);

    [StructLayout(LayoutKind.Sequential)]
    struct Hit
    {
        public nint Name;
        public int Points;
        public Vector3 At;
    }

    // Native functions.

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void Nothing(nint self, nint method) { }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint ObjectToString(nint self, nint method) => FakeIl2Cpp.NewString($"a {FakeIl2Cpp.Classes[*(nint*)self].Name}");

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void VectorScale(Vector3* self, float factor, nint method) => (self->x, self->y, self->z) = (self->x * factor, self->y * factor, self->z * factor);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static float VectorLength(Vector3* self, nint method) => MathF.Sqrt((self->x * self->x) + (self->y * self->y) + (self->z * self->z));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int HitDouble(Hit* self, nint method) => self->Points *= 2;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void PlayerNew(nint self, nint name, nint method) => *(nint*)(self + 0x18) = name;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static double PlayerMix(nint self, int a, float b, long c, double d, int e, float f, nint method) =>
        *(int*)(self + 0x10) + a + (b * 10.0) + (c * 100) + (d * 1000) + (e * 10000.0) + (f * 100000.0);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static Vector3* PlayerMove(Vector3* result, nint self, Vector3* by, float scale, nint method)
    {
        int score = *(int*)(self + 0x10);
        *result = new Vector3 { x = (by->x * scale) + score, y = (by->y * scale) + score, z = (by->z * scale) + score };
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint PlayerDescribe(nint self, nint method) => FakeIl2Cpp.NewString("player " + Text(*(nint*)(self + 0x18)));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint BossDescribe(nint self, nint method) => FakeIl2Cpp.NewString("boss " + Text(*(nint*)(self + 0x18)));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int PlayerParse(nint text, nint method)
    {
        if (int.TryParse(Text(text), out int value)) return value;
        FakeIl2Cpp.Throw($"\"{Text(text)}\" is no number");
        return 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void PlayerSwap(nint self, int* number, nint* text, nint method)
    {
        *number = -*number;
        *text = FakeIl2Cpp.NewString("was " + Text(*text));
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static ulong PlayerTryHit(nint self, Hit* previous, Hit* hit, nint method)
    {
        *hit = new Hit { Name = FakeIl2Cpp.NewString(Text(previous->Name) + "!"), Points = previous->Points + 1, At = previous->At };
        // Only the lowest byte of a bool counts.
        return 0xAAAA_AAAA_AAAA_AA00 | (previous->Points >= 0 ? 1UL : 0UL);
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int PlayerScore(nint self, int value, nint method) => *(int*)(self + 0x10) += value;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int PlayerScoreText(nint self, nint value, nint method) => *(int*)(self + 0x10) += Text(value)!.Length;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void PlayerFinish(nint self, int score, nint method) => *(int*)(self + 0x10) = score;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int PlayerMeasure(char* text, nint method) => new string(text).Length;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static ulong PlayerBonus(nint self, ulong value, nint method) => (byte)value == 0 ? 0 : ((value >> 32) + 1) << 32 | 1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static Big* PlayerGrow(Big* result, nint self, Big* value, nint method)
    {
        *result = new Big { first = value->first + 1, last = value->last + 2 };
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint PlayerRename(nint self, nint newName, nint method)
    {
        nint old = *(nint*)(self + 0x18);
        *(nint*)(self + 0x18) = newName;
        return old;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static ulong PlayerHarder(nint self, ulong mode, nint method) => 0xBBBB_BBBB_BBBB_BB00 | ((byte)mode == 0 ? 7UL : 9UL);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int PlayerTick(int value, nint method) => value + 1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int EchoInt(nint self, int value, nint method) => value;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static float EchoFloat(nint self, float value, nint method) => value;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint EchoReference(nint self, nint value, nint method) => value;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static Vector3* EchoVector(Vector3* result, nint self, Vector3* value, nint method)
    {
        *result = *value;
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int ExchangeInt(nint self, int value, nint method)
    {
        int old = *(int*)(self + 0x10);
        *(int*)(self + 0x10) = value;
        return old;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint ExchangeReference(nint self, nint value, nint method)
    {
        nint old = *(nint*)(self + 0x10);
        *(nint*)(self + 0x10) = value;
        return old;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static Vector3* ExchangeVector(Vector3* result, nint self, Vector3* value, nint method)
    {
        *result = *(Vector3*)(self + 0x10);
        *(Vector3*)(self + 0x10) = *value;
        return result;
    }

    // Delegates: target at 0x20, method at 0x28, as in the real game.

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void DelegateNew(nint self, nint target, nint method, nint info)
    {
        *(nint*)(self + 0x10) = *(nint*)(method + 8);
        *(nint*)(self + 0x20) = target;
        *(nint*)(self + 0x28) = method;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void InvokeInt(nint self, int value, nint info) =>
        ((delegate* unmanaged[Cdecl]<nint, int, nint, void>)*(nint*)(self + 0x10))(*(nint*)(self + 0x20), value, *(nint*)(self + 0x28));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void InvokeReference(nint self, nint value, nint info) =>
        ((delegate* unmanaged[Cdecl]<nint, nint, nint, void>)*(nint*)(self + 0x10))(*(nint*)(self + 0x20), value, *(nint*)(self + 0x28));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint InvokeReferenceToReference(nint self, nint value, nint info) =>
        ((delegate* unmanaged[Cdecl]<nint, nint, nint, nint>)*(nint*)(self + 0x10))(*(nint*)(self + 0x20), value, *(nint*)(self + 0x28));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static double InvokeFloatToDouble(nint self, float value, nint info) =>
        ((delegate* unmanaged[Cdecl]<nint, float, nint, double>)*(nint*)(self + 0x10))(*(nint*)(self + 0x20), value, *(nint*)(self + 0x28));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static Vector3* InvokeVectorToVector(Vector3* result, nint self, Vector3* value, nint info) =>
        ((delegate* unmanaged[Cdecl]<Vector3*, nint, Vector3*, nint, Vector3*>)*(nint*)(self + 0x10))(result, *(nint*)(self + 0x20), value, *(nint*)(self + 0x28));

    /// <summary>Code shared by all type arguments does not know the signature, so it uses the invoker.</summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void InvokeShared(nint self, Vector3* value, nint info)
    {
        nint method = *(nint*)(self + 0x28);
        nint argument = (nint)value;
        ((delegate* unmanaged[Cdecl]<nint, nint, nint, nint*, void*, void>)*(nint*)(method + 0x10))(*(nint*)(self + 0x10), method, *(nint*)(self + 0x20), &argument, null);
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void ExecuteTasks(nint method) => Frames++;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static long* StartStream(long* result, nint self, nint header, nint log, nint cancellation, nint timeout, nint method)
    {
        Uploads++;
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void SpawnPlayers(nint self, nint method) => *(nint*)(self + 0x18) = self;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void TrySubmit(nint self, nint controllers, nint parameters, nint stats, nint method) => Statistics++;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint GetSocial(nint method) => social;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte GetIsInRoom(nint self, nint method) => *(nint*)(self + 0x10) == 0 ? (byte)0 : (byte)1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte* GetRoomId(byte* result, nint self, nint method)
    {
        new Span<byte>(result, 20).Fill(7);
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint GetFirstUser(nint self, nint method) => *(nint*)(*(nint*)(party + 0x10) + 0x38);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint GetRoomHost(nint self, nint method) => *(nint*)(*(nint*)(party + 0x10) + 0x38 + Host * 16);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint GetPublicName(nint self, nint method) => *(nint*)(self + 0x20);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int* StartMatchmaking(int* result, nint self, nint cancellation, nint method)
    {
        result[2] = 1;
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int* QuickJoinRoom(int* result, nint self, byte viewer, nint cancellation, nint method)
    {
        result[2] = 200;
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void OpenSearchFailedDialogue(nint self, nint method) => SearchFailures++;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void AchieveNothing(nint routines, nint parameters, nint method) { }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void Achieve(nint self, nint method) => AchievementSteps++;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void AchieveMore(nint self, nint argument, nint method) => AchievementSteps++;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void Configure(nint self, nint options, nint method) => *(byte*)(options + 0x10) = 1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void SetEnabled(nint self, byte value, nint method) => *(byte*)(self + 0x10) = value;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint SceneName(int* self, nint method) => FakeIl2Cpp.NewString($"Scene {*self}");

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void SceneLoaded(int scene, int mode, nint method) { }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static float DeltaTime(nint method) => 0.25f;
}
