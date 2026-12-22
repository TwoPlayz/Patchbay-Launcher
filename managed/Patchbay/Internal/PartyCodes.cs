using System.Security.Cryptography;

namespace Patchbay.Internal;

/// <summary>Short codes such as "K7QP-M2XF" for joining a party. The runtime needs Steam to make and to find them.</summary>
internal static class PartyCodes
{
    /// <summary>Without those that look like others.</summary>
    const string Letters = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    const int Length = 8;

    /// <summary>From what the game needs to join the party to a code for it. Null if there is none.</summary>
    public static Func<string, Task<string?>>? Create;

    /// <summary>The way back. Null if no party has this code. An <see cref="IOException"/> if Steam does not answer.</summary>
    public static Func<string, Task<string?>>? Find;

    /// <summary>From now on nobody finds the party.</summary>
    public static Action? Close;

    public static string New() => Read(RandomNumberGenerator.GetString(Letters, Length))!;

    /// <summary>A code as it was typed, or null if it cannot be one.</summary>
    public static string? Read(string text)
    {
        string letters = string.Concat(text.Where(static letter => letter != '-' && !char.IsWhiteSpace(letter))).ToUpperInvariant();
        return letters.Length == Length && letters.All(Letters.Contains) ? $"{letters[..(Length / 2)]}-{letters[(Length / 2)..]}" : null;
    }
}
