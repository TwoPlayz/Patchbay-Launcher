using System.Security.Cryptography;
using System.Text;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>What the join codes need of Steam. A call takes some time; its number is asked for again and again.</summary>
internal interface ILobbies
{
    ulong StartCreating();
    ulong StartSearch(string key, string value);
    /// <summary>Null while Steam is busy, or whether it worked.</summary>
    bool? IsDone(ulong call);
    /// <summary>The new lobby, or 0.</summary>
    ulong Created(ulong call);
    /// <summary>How many lobbies the search has found.</summary>
    int Found(ulong call);
    ulong Lobby(int index);
    string Read(ulong lobby, string key);
    bool Write(ulong lobby, string key, string value);
    void Leave(ulong lobby);
}

/// <summary>
/// Makes short codes for parties without a server of our own. What the game needs to join is a long
/// secret. It is kept in a lobby at Steam that no friend sees and nobody enters. It is encrypted, and
/// both the key and the name to search for are made from the code, so that others who find the lobby
/// learn nothing.
/// </summary>
internal sealed class JoinCodes(Func<ILobbies> steam)
{
    const string NameKey = "patchbay_code", RoomKey = "patchbay_room";
    const int Rounds = 100_000, NameSize = 16, KeySize = 32;
    const int Patience = 6000, SecondLook = 1000;

    static readonly ModLog Log = new("party");

    ILobbies? lobbies;
    (string Room, Task<string?> Code)? current;
    ulong open;

    public static void Start()
    {
        var codes = new JoinCodes(static () => new SteamLobbies());
        (PartyCodes.Create, PartyCodes.Find, PartyCodes.Close) = (codes.Create, codes.Find, codes.Close);
    }

    public Task<string?> Create(string room)
    {
        if (current is { } made && made.Room == room && made.Code is not { IsCompletedSuccessfully: true, Result: null }) return made.Code;
        Close();
        var code = new TaskCompletionSource<string?>();
        current = (room, code.Task);
        _ = Make(room, code);
        return code.Task;
    }

    async Task Make(string room, TaskCompletionSource<string?> result)
    {
        string? code = null;
        try
        {
            lobbies ??= steam();
            string wanted = PartyCodes.New();
            var (name, key) = await Task.Run(() => Secrets(wanted));
            ulong call = lobbies.StartCreating();
            ulong lobby = await Finish(lobbies, call) ? lobbies.Created(call) : 0;
            if (lobby != 0)
            {
                if (current?.Code != result.Task || !lobbies.Write(lobby, RoomKey, Encrypt(key, room)) || !lobbies.Write(lobby, NameKey, name)) lobbies.Leave(lobby);
                else (open, code) = (lobby, wanted);
            }
            if (code is null) Log.Warn("Steam did not make a join code");
        }
        catch (Exception exception)
        {
            Log.Warn($"There is no short join code: {exception.Message}");
        }
        result.SetResult(code);
    }

    public async Task<string?> Find(string code)
    {
        try
        {
            lobbies ??= steam();
            var (name, key) = await Task.Run(() => Secrets(code));
            if (await Search(lobbies, name, key) is { } room) return room;
            // A new lobby is not found everywhere at once.
            for (long until = Environment.TickCount64 + SecondLook; Environment.TickCount64 < until;) await MainThread.NextFrame();
            return await Search(lobbies, name, key);
        }
        catch (Exception exception)
        {
            Log.Warn($"The join code could not be looked up: {exception.Message}");
            throw new IOException("Steam does not answer. Check that it is online and try it again.", exception);
        }
    }

    static async Task<string?> Search(ILobbies lobbies, string name, byte[] key)
    {
        ulong call = lobbies.StartSearch(NameKey, name);
        if (!await Finish(lobbies, call)) throw new IOException("the search did not work");
        for (int i = 0, count = lobbies.Found(call); i < count; i++)
            if (Decrypt(key, lobbies.Read(lobbies.Lobby(i), RoomKey)) is { } room) return room;
        return null;
    }

    public void Close()
    {
        if (open != 0) lobbies!.Leave(open);
        (open, current) = (0, null);
    }

    static async Task<bool> Finish(ILobbies lobbies, ulong call)
    {
        for (long until = Environment.TickCount64 + Patience; call != 0 && Environment.TickCount64 < until; await MainThread.NextFrame())
            if (lobbies.IsDone(call) is { } worked) return worked;
        return false;
    }

    /// <summary>Slow on purpose, so that trying all codes takes too long.</summary>
    static (string Name, byte[] Key) Secrets(string code)
    {
        var secret = Rfc2898DeriveBytes.Pbkdf2(Encoding.UTF8.GetBytes(code), "Patchbay join code 1"u8.ToArray(), Rounds, HashAlgorithmName.SHA256, NameSize + KeySize);
        return (Convert.ToHexString(secret, 0, NameSize), secret[NameSize..]);
    }

    static string Encrypt(byte[] key, string room)
    {
        var text = Encoding.UTF8.GetBytes(room);
        int nonce = AesGcm.NonceByteSizes.MaxSize, tag = AesGcm.TagByteSizes.MaxSize;
        var result = new byte[nonce + tag + text.Length];
        RandomNumberGenerator.Fill(result.AsSpan(0, nonce));
        using var cipher = new AesGcm(key, tag);
        cipher.Encrypt(result.AsSpan(0, nonce), text, result.AsSpan(nonce + tag), result.AsSpan(nonce, tag));
        return Convert.ToBase64String(result);
    }

    static string? Decrypt(byte[] key, string value)
    {
        int nonce = AesGcm.NonceByteSizes.MaxSize, tag = AesGcm.TagByteSizes.MaxSize;
        var data = new byte[value.Length];
        // Anybody can write into a lobby of their own.
        if (!Convert.TryFromBase64String(value, data, out int length) || length <= nonce + tag) return null;
        var text = new byte[length - nonce - tag];
        try
        {
            using var cipher = new AesGcm(key, tag);
            cipher.Decrypt(data.AsSpan(0, nonce), data.AsSpan(nonce + tag, text.Length), data.AsSpan(nonce, tag), text);
        }
        catch (CryptographicException)
        {
            return null;
        }
        return Encoding.UTF8.GetString(text);
    }
}
