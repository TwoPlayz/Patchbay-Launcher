using System.Text;
using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// The internet for a mod: only the hosts it lists in <c>patchbay.toml</c>, which players see before
/// they install it, and only encrypted. It can be used from every thread.
/// <code>
/// [internet]
/// hosts = ["api.twitch.tv", "irc-ws.chat.twitch.tv"]
/// </code>
/// </summary>
/// <remarks>
/// While the mod is switched off, nothing new can be started and its connections are closed. What comes
/// from the internet is text from strangers: never trust it to be what you expect.
/// </remarks>
public sealed class ModInternet
{
    readonly InternetGate gate;

    internal ModInternet(IReadOnlyList<string> hosts, ModLog log) => gate = new InternetGate(hosts, log);

    /// <summary>What the mod lists in <c>patchbay.toml</c>.</summary>
    public IReadOnlyList<string> Hosts => gate.Hosts;

    /// <summary>Loads a text, such as JSON.</summary>
    /// <param name="address">With <c>https://</c> in front and one of the <see cref="Hosts"/>.</param>
    /// <param name="headers">Sent along, such as <c>Authorization</c>.</param>
    /// <param name="token">To give up.</param>
    /// <exception cref="InternetException">It did not work, or the server answered with an error.</exception>
    public async Task<string> GetText(string address, IReadOnlyDictionary<string, string>? headers = null, CancellationToken token = default) =>
        (await Send("GET", address, null, headers, token)).Checked().Text;

    /// <summary>Loads a file, such as a picture. It may have 32 MB.</summary>
    /// <inheritdoc cref="GetText"/>
    public async Task<byte[]> GetBytes(string address, IReadOnlyDictionary<string, string>? headers = null, CancellationToken token = default) =>
        (await Send("GET", address, null, headers, token)).Checked().Bytes;

    /// <summary>Sends any request.</summary>
    /// <param name="method">Such as <c>POST</c>.</param>
    /// <param name="address">With <c>https://</c> in front and one of the <see cref="Hosts"/>.</param>
    /// <param name="content">What is sent, or null. It counts as JSON unless <paramref name="headers"/> has a <c>Content-Type</c>.</param>
    /// <param name="headers">Sent along, such as <c>Authorization</c>.</param>
    /// <param name="token">To give up.</param>
    /// <returns>The answer, also if it is an error of the server.</returns>
    /// <exception cref="InternetException">There was no answer.</exception>
    public Task<InternetAnswer> Send(string method, string address, string? content = null, IReadOnlyDictionary<string, string>? headers = null, CancellationToken token = default) =>
        gate.Send(method, address, content, headers, token);

    /// <summary>Opens a connection for messages in both directions, such as a chat.</summary>
    /// <param name="address">With <c>wss://</c> in front and one of the <see cref="Hosts"/>.</param>
    /// <param name="token">To give up.</param>
    /// <exception cref="InternetException">It did not work.</exception>
    public Task<InternetSocket> Connect(string address, CancellationToken token = default) => gate.Connect(address, token);

    internal void Close() => gate.Close();
}

/// <summary>What a server answered.</summary>
/// <param name="Status">200 to 299 means that it worked.</param>
/// <param name="Bytes">The content.</param>
public sealed record InternetAnswer(int Status, byte[] Bytes)
{
    /// <summary>The content as text in UTF-8.</summary>
    public string Text => Encoding.UTF8.GetString(Bytes);

    /// <summary>Whether it worked.</summary>
    public bool IsSuccess => Status is >= 200 and < 300;

    internal InternetAnswer Checked() => IsSuccess ? this : throw new InternetException($"The server answered with the error {Status}.") { Status = Status };
}

/// <summary>A connection that stays open. Made by <see cref="ModInternet.Connect"/>.</summary>
public sealed class InternetSocket : IDisposable
{
    readonly SocketLine line;

    internal InternetSocket(SocketLine line) => this.line = line;

    /// <summary>False when the other side has closed it, when it broke, and after <see cref="Dispose"/>.</summary>
    public bool IsOpen => line.IsOpen;

    /// <summary>Sends a text.</summary>
    /// <param name="text">At most 64 KB.</param>
    /// <param name="token">To give up. This closes the connection.</param>
    /// <exception cref="InternetException">The connection is closed.</exception>
    public Task Send(string text, CancellationToken token = default) => line.Send(text, token);

    /// <summary>Waits for the next text.</summary>
    /// <param name="token">To give up. This closes the connection.</param>
    /// <returns>The text, or null when the connection is closed.</returns>
    public Task<string?> Receive(CancellationToken token = default) => line.Receive(token);

    /// <summary>Closes it.</summary>
    public void Dispose() => line.Dispose();
}

/// <summary>Something with the internet did not work. The message is for players.</summary>
public sealed class InternetException : Exception
{
    internal InternetException(string message, Exception? inner = null) : base(message, inner) { }

    /// <summary>What the server answered, such as 404, or 0 if it did not answer.</summary>
    public int Status { get; internal init; }
}
