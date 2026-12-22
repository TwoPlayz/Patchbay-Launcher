using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// Who is in the party, read from the game's <c>SocialManager</c> without changing anything.
/// Account and room numbers never leave this class; everybody else gets tags made from them.
/// </summary>
internal sealed unsafe class GameRoom
{
    const string Image = "RebirthClient.Common.dll";
    const string Network = "RebirthClient.Common.Players.Network";
    const string Social = $"{Network}.SocialManager";
    /// <summary>A <c>Nullable&lt;Guid&gt;</c>: one byte that says whether there is one, then the number.</summary>
    const int OptionalGuidSize = 20, OptionalGuidValue = 4;
    /// <summary>One entry of a <c>HashSet</c>: hash code (negative if unused), next entry, value.</summary>
    const int EntrySize = 16, EntryValue = 8;
    /// <summary>The game's <c>EGameRoomState.Gameplay</c>.</summary>
    const int InSong = 3;
    const int NameLimit = 32;

    /// <summary>What is read every frame to notice changes, next to the members.</summary>
    readonly record struct Glance(Guid Room, Guid Player, Guid Host, bool IsComplete, bool IsPlaying);

    readonly GameMethod getSocial = Engine.Method(Image, "RebirthClient.Common.GlobalVariables.get_Social()");
    readonly GameMethod isInRoom = Engine.Method(Image, $"{Social}.get_IsInRoom()");
    readonly GameMethod getRoomId = Engine.Method(Image, $"{Social}.get_RoomId()");
    readonly GameMethod getHost = Engine.Method(Image, $"{Social}.get_RoomHost()");
    readonly GameMethod getPlayer = Engine.Method(Image, $"{Social}.get_PlayerUser()");
    readonly GameMethod getName = Engine.Method(Image, $"{Network}.SocialUser.get_PublicName()");
    readonly int users = Engine.Class(Image, Social).FieldOffset("_usersInRoom");
    /// <summary>A <c>Nullable</c> the game fills when it knows all members, and empties when the player leaves.</summary>
    readonly int definition = Engine.Class(Image, Social).FieldOffset("_currentRoomDefinition");
    readonly int state = Engine.Class(Image, Social).FieldOffset("<RoomState>k__BackingField");
    readonly int userId = Engine.Class(Image, $"{Network}.SocialUser").FieldOffset("<Id>k__BackingField");
    int slots, lastIndex;

    readonly List<(Guid Id, nint User)> members = [], membersBefore = [];
    Glance before;
    Party? party;

    /// <exception cref="TypeLoadException">The game has changed, so its parties cannot be read.</exception>
    public GameRoom()
    {
        if (getRoomId.Signature.Result.Size != OptionalGuidSize) throw new TypeLoadException("the number of a party looks different");
    }

    /// <summary>The party this player is in, or null. Cheap enough for every frame, and the same object as long as nothing changes.</summary>
    /// <param name="withNames">Also looks for new names, which may arrive after their players.</param>
    public Party? Read(bool withNames)
    {
        getSocial.Class.EnsureInitialized();
        nint social = Object(getSocial, 0);
        byte inRoom = 0;
        if (social != 0) isInRoom.Invoke(social, null, &inRoom);
        if (inRoom == 0) return party = null;

        byte* room = stackalloc byte[OptionalGuidSize];
        getRoomId.Invoke(social, null, room);
        FindMembers(*(nint*)(social + users));
        var player = Id(Object(getPlayer, social));
        bool isMember = false;
        foreach (var (id, _) in members) isMember |= id == player;
        var now = new Glance(*room == 0 ? default : *(Guid*)(room + OptionalGuidValue), player, Id(Object(getHost, social)),
            isMember && *room != 0 && *(byte*)(social + definition) != 0, *(int*)(social + state) == InSong);
        bool isSame = now == before && CollectionsMarshal.AsSpan(members).SequenceEqual(CollectionsMarshal.AsSpan(membersBefore));
        return party is not null && isSame && !withNames ? party : Describe(now);
    }

    Party Describe(Glance now)
    {
        var read = new Party(Tag(now.Room, now.Player), now.Host == default ? "" : Tag(now.Room, now.Host),
            [.. members.Where(member => member.Id != now.Player).Select(member => new PartyMember(Tag(now.Room, member.Id), Name(member.User)))], now.IsComplete, now.IsPlaying)
        {
            MyName = members.Where(member => member.Id == now.Player).Select(member => Name(member.User)).FirstOrDefault(""),
        };
        if (party is null || now != before || read.MyName != party.MyName || !read.Others.SequenceEqual(party.Others)) party = read;
        before = now;
        membersBefore.Clear();
        membersBefore.AddRange(members);
        return party;
    }

    static nint Object(GameMethod getter, nint self)
    {
        nint result = 0;
        getter.Invoke(self, null, &result);
        return result;
    }

    Guid Id(nint user) => user == 0 ? default : *(Guid*)(user + userId);

    /// <summary>Takes the members out of a <c>HashSet</c>.</summary>
    void FindMembers(nint set)
    {
        members.Clear();
        if (set == 0) return;
        if (slots == 0)
        {
            var type = new GameClass(Il2Cpp.ClassOfObject(set));
            (slots, lastIndex) = (type.FieldOffset("_slots"), type.FieldOffset("_lastIndex"));
        }
        nint entries = *(nint*)(set + slots);
        if (entries == 0) return;
        int count = Math.Min(*(int*)(set + lastIndex), *(int*)(entries + Il2Cpp.Layout.ArrayLength));
        for (int i = 0; i < count; i++)
        {
            nint entry = entries + Il2Cpp.Layout.ArrayData + i * EntrySize;
            if (*(int*)entry >= 0 && *(nint*)(entry + EntryValue) is var user and not 0) members.Add((Id(user), user));
        }
    }

    static string Tag(Guid room, Guid user) => PartyRecord.Tag(MemoryMarshal.AsBytes<Guid>([room, user]));

    /// <summary>Other players choose their names, so nothing in them may format a text, break a line or change what other letters look like.</summary>
    string Name(nint user)
    {
        nint text = Object(getName, user);
        string name = text == 0 ? "" : string.Concat(Il2Cpp.ReadString(text).EnumerateRunes().Where(static letter => letter.Value is not ('<' or '>' or '\\') && Rune.GetUnicodeCategory(letter)
            is not (UnicodeCategory.Control or UnicodeCategory.Format or UnicodeCategory.LineSeparator or UnicodeCategory.ParagraphSeparator)).Take(NameLimit));
        return string.IsNullOrWhiteSpace(name) ? "another player" : name;
    }
}