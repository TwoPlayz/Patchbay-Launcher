using System.Runtime.InteropServices;

namespace Patchbay.Runtime;

/// <summary>Finds functions in the <c>steam_api64.dll</c> the game has already started.</summary>
internal static partial class SteamLibrary
{
    const string Library = "steam_api64.dll";

    /// <exception cref="InvalidOperationException">The game runs without Steam, or with another version of it.</exception>
    public static nint Find(string name)
    {
        nint module = GetModuleHandleW(Library);
        if (module == 0) throw new InvalidOperationException("the game runs without Steam");
        return NativeLibrary.TryGetExport(module, name, out nint found) ? found : throw new InvalidOperationException($"{Library} has no {name}");
    }

    [LibraryImport("kernel32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint GetModuleHandleW(string name);
}

/// <summary>
/// Steam's lobbies. The game does not use them. The results are fetched here and not with callbacks,
/// which belong to the game.
/// </summary>
internal sealed unsafe class SteamLobbies : ILobbies
{
    const int Invisible = 3, Equal = 0, Worldwide = 3;
    /// <summary>The numbers of <c>LobbyCreated_t</c> and <c>LobbyMatchList_t</c>, and what "it worked" is.</summary>
    const int CreatedResult = 513, ListResult = 510, Worked = 1;

    readonly delegate* unmanaged[Cdecl]<nint> matchmaking = (delegate* unmanaged[Cdecl]<nint>)SteamLibrary.Find("SteamAPI_SteamMatchmaking_v009");
    readonly delegate* unmanaged[Cdecl]<nint> utils = (delegate* unmanaged[Cdecl]<nint>)SteamLibrary.Find("SteamAPI_SteamUtils_v010");
    readonly delegate* unmanaged[Cdecl]<nint, int, int, ulong> createLobby = (delegate* unmanaged[Cdecl]<nint, int, int, ulong>)Lobbies("CreateLobby");
    readonly delegate* unmanaged[Cdecl]<nint, ulong, void> leaveLobby = (delegate* unmanaged[Cdecl]<nint, ulong, void>)Lobbies("LeaveLobby");
    readonly delegate* unmanaged[Cdecl]<nint, byte*, byte*, int, void> addFilter = (delegate* unmanaged[Cdecl]<nint, byte*, byte*, int, void>)Lobbies("AddRequestLobbyListStringFilter");
    readonly delegate* unmanaged[Cdecl]<nint, int, void> setDistance = (delegate* unmanaged[Cdecl]<nint, int, void>)Lobbies("AddRequestLobbyListDistanceFilter");
    readonly delegate* unmanaged[Cdecl]<nint, ulong> requestList = (delegate* unmanaged[Cdecl]<nint, ulong>)Lobbies("RequestLobbyList");
    readonly delegate* unmanaged[Cdecl]<nint, int, ulong> lobbyByIndex = (delegate* unmanaged[Cdecl]<nint, int, ulong>)Lobbies("GetLobbyByIndex");
    readonly delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*> getData = (delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*>)Lobbies("GetLobbyData");
    readonly delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*, byte> setData = (delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*, byte>)Lobbies("SetLobbyData");
    readonly delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte> isCompleted =
        (delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte>)SteamLibrary.Find("SteamAPI_ISteamUtils_IsAPICallCompleted");
    readonly delegate* unmanaged[Cdecl]<nint, ulong, void*, int, int, byte*, byte> getResult =
        (delegate* unmanaged[Cdecl]<nint, ulong, void*, int, int, byte*, byte>)SteamLibrary.Find("SteamAPI_ISteamUtils_GetAPICallResult");

    static nint Lobbies(string name) => SteamLibrary.Find("SteamAPI_ISteamMatchmaking_" + name);

    // Both are zero until the game has logged in to Steam.
    nint Matchmaking => matchmaking() is var steam and not 0 ? steam : throw new InvalidOperationException("Steam is not ready");

    nint Utils => utils() is var steam and not 0 ? steam : throw new InvalidOperationException("Steam is not ready");

    public ulong StartCreating() => createLobby(Matchmaking, Invisible, 2);

    public ulong StartSearch(string key, string value)
    {
        nint steam = Matchmaking;
        using Text name = new(key), text = new(value);
        addFilter(steam, name.Pointer, text.Pointer, Equal);
        setDistance(steam, Worldwide);
        return requestList(steam);
    }

    public bool? IsDone(ulong call)
    {
        byte failed = 0;
        return isCompleted(Utils, call, &failed) == 0 ? null : failed == 0;
    }

    public ulong Created(ulong call)
    {
        // A result and the lobby, which starts at the next multiple of 8.
        var result = stackalloc ulong[2];
        return Result(call, result, 16, CreatedResult) && (int)result[0] == Worked ? result[1] : 0;
    }

    public int Found(ulong call)
    {
        int count = 0;
        return Result(call, &count, sizeof(int), ListResult) ? count : 0;
    }

    bool Result(ulong call, void* result, int size, int number)
    {
        byte failed = 0;
        return getResult(Utils, call, result, size, number, &failed) != 0 && failed == 0;
    }

    public ulong Lobby(int index) => lobbyByIndex(Matchmaking, index);

    public string Read(ulong lobby, string key)
    {
        using Text name = new(key);
        return Marshal.PtrToStringUTF8((nint)getData(Matchmaking, lobby, name.Pointer)) ?? "";
    }

    public bool Write(ulong lobby, string key, string value)
    {
        using Text name = new(key), text = new(value);
        return setData(Matchmaking, lobby, name.Pointer, text.Pointer) != 0;
    }

    public void Leave(ulong lobby) => leaveLobby(Matchmaking, lobby);

    readonly struct Text(string text) : IDisposable
    {
        readonly nint memory = Marshal.StringToCoTaskMemUTF8(text);

        public byte* Pointer => (byte*)memory;

        public void Dispose() => Marshal.FreeCoTaskMem(memory);
    }
}
