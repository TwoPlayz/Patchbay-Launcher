using System.Runtime.InteropServices;

namespace Patchbay.Runtime;

/// <summary>
/// Steam's "rich presence", through the <c>steam_api64.dll</c> the game has already started. Steam
/// friends who play the game receive these texts; games that do not ask for them never notice.
/// </summary>
/// <remarks>
/// Only keys of our own are touched. The game keeps the "Join" button and its status there, so
/// <c>ClearRichPresence</c> is never called, and the game's <c>connect</c> text, which contains the
/// key of the party, is never read. Callbacks belong to the game: nothing here needs them.
/// </remarks>
internal sealed unsafe class SteamPresence : IPresence
{
    const int RegularFriends = 4;

    readonly delegate* unmanaged[Cdecl]<nint> steamFriends, steamUtils;
    readonly delegate* unmanaged[Cdecl]<nint, uint> getServerRealTime;
    readonly delegate* unmanaged[Cdecl]<nint, int, int> getFriendCount;
    readonly delegate* unmanaged[Cdecl]<nint, int, int, ulong> getFriendByIndex;
    readonly delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*> getFriendRichPresence;
    readonly delegate* unmanaged[Cdecl]<nint, byte*, byte*, byte> setRichPresence;
    readonly Dictionary<string, string> written = [];

    /// <exception cref="InvalidOperationException">The game runs without Steam, or with another version of it.</exception>
    public SteamPresence()
    {
        steamFriends = (delegate* unmanaged[Cdecl]<nint>)Find("SteamAPI_SteamFriends_v017");
        getFriendCount = (delegate* unmanaged[Cdecl]<nint, int, int>)Find("SteamAPI_ISteamFriends_GetFriendCount");
        getFriendByIndex = (delegate* unmanaged[Cdecl]<nint, int, int, ulong>)Find("SteamAPI_ISteamFriends_GetFriendByIndex");
        getFriendRichPresence = (delegate* unmanaged[Cdecl]<nint, ulong, byte*, byte*>)Find("SteamAPI_ISteamFriends_GetFriendRichPresence");
        setRichPresence = (delegate* unmanaged[Cdecl]<nint, byte*, byte*, byte>)Find("SteamAPI_ISteamFriends_SetRichPresence");
        steamUtils = (delegate* unmanaged[Cdecl]<nint>)Find("SteamAPI_SteamUtils_v010");
        getServerRealTime = (delegate* unmanaged[Cdecl]<nint, uint>)Find("SteamAPI_ISteamUtils_GetServerRealTime");
    }

    static nint Find(string name) => SteamLibrary.Find(name);

    // The interfaces are zero until the game has logged in to Steam.
    public int FriendCount => steamFriends() is var steam and not 0 ? getFriendCount(steam, RegularFriends) : 0;

    public ulong Friend(int index) => steamFriends() is var steam and not 0 ? getFriendByIndex(steam, index, RegularFriends) : 0;

    public uint Time => steamUtils() is var steam and not 0 ? getServerRealTime(steam) : 0;

    public string Read(ulong friend, string key)
    {
        nint steam = steamFriends();
        if (steam == 0) return "";
        nint text = Marshal.StringToCoTaskMemUTF8(key);
        try
        {
            // Steam owns the text and limits it to 255 bytes.
            return Marshal.PtrToStringUTF8((nint)getFriendRichPresence(steam, friend, (byte*)text)) ?? "";
        }
        finally
        {
            Marshal.FreeCoTaskMem(text);
        }
    }

    public void Write(string key, string value)
    {
        if (written.GetValueOrDefault(key, "") == value) return;
        nint steam = steamFriends();
        if (steam == 0) return;
        nint name = Marshal.StringToCoTaskMemUTF8(key), text = Marshal.StringToCoTaskMemUTF8(value);
        try
        {
            if (setRichPresence(steam, (byte*)name, (byte*)text) != 0) written[key] = value;
        }
        finally
        {
            Marshal.FreeCoTaskMem(name);
            Marshal.FreeCoTaskMem(text);
        }
    }
}

/// <summary>Without Steam nobody can be asked, so nobody is known to have the same mods.</summary>
internal sealed class NoPresence : IPresence
{
    public int FriendCount => 0;

    public ulong Friend(int index) => 0;

    public uint Time => 0;

    public string Read(ulong friend, string key) => "";

    public void Write(string key, string value) { }
}
