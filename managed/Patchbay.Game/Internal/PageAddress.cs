namespace Patchbay.Internal;

/// <summary>Addresses that a mod may ask to open. It does not touch the game, so that it can be tested without it.</summary>
internal static class PageAddress
{
    const int Limit = 300;

    /// <summary>The address as it will be opened. Letters that look like others are written out, so that the player sees where it leads.</summary>
    /// <exception cref="ArgumentException">It is no page on the internet.</exception>
    public static string Check(string address)
    {
        if (!Uri.TryCreate(address, UriKind.Absolute, out var uri) || uri.Scheme != "https" || uri.HostNameType != UriHostNameType.Dns || !uri.IsDefaultPort || uri.UserInfo.Length > 0)
            throw new ArgumentException($"\"{address}\" cannot be opened. A page starts with https:// and the name of a site.");
        string text = new UriBuilder(uri) { Host = uri.IdnHost, Port = -1 }.Uri.AbsoluteUri;
        return text.Length <= Limit ? text : throw new ArgumentException($"The address has more than {Limit} letters, so nobody could see where it leads.");
    }
}
