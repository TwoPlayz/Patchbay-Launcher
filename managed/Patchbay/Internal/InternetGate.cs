using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Text;

namespace Patchbay.Internal;

/// <summary>
/// The only way of mods to the internet. It leads to the hosts a mod lists, encrypted, and never to a
/// computer in the player's own network.
/// </summary>
/// <param name="hosts">From <c>patchbay.toml</c>.</param>
/// <param name="log">Of the mod.</param>
/// <param name="client">Another one for tests.</param>
internal sealed class InternetGate(IReadOnlyList<string> hosts, ModLog log, HttpMessageInvoker? client = null)
{
    const int AnswerLimit = 32 * 1024 * 1024, ContentLimit = 4 * 1024 * 1024, AtOnce = 8, SocketLimit = 4, RedirectLimit = 5, PerMinute = 300;
    static readonly TimeSpan Patience = TimeSpan.FromSeconds(60), PatienceToConnect = TimeSpan.FromSeconds(15);

    /// <summary>What a mod must not decide: who is meant, and how the connection works.</summary>
    static readonly HashSet<string> Reserved = new(StringComparer.OrdinalIgnoreCase)
    {
        "Host", "Connection", "Content-Length", "Transfer-Encoding", "Upgrade", "Expect", "Proxy-Authorization", "Proxy-Connection", "TE", "Trailer", "Cookie",
    };

    static readonly Lazy<HttpMessageInvoker> Shared = new(static () => new HttpMessageInvoker(new SocketsHttpHandler
    {
        // Every step goes through the gate again.
        AllowAutoRedirect = false,
        UseCookies = false,
        // It would be a computer in the own network that decides where the connection leads.
        UseProxy = false,
        Credentials = null,
        AutomaticDecompression = DecompressionMethods.All,
        ConnectTimeout = PatienceToConnect,
        MaxConnectionsPerServer = AtOnce,
        PooledConnectionLifetime = TimeSpan.FromMinutes(5),
        MaxResponseHeadersLength = 64,
        ConnectCallback = Connect,
    }));

    readonly SemaphoreSlim places = new(AtOnce);
    readonly Lock guard = new();
    readonly List<SocketLine> lines = [];
    /// <summary>When the mod has asked for something in the last minute.</summary>
    readonly Queue<long> asked = [];
    /// <summary>Ends with everything the mod has open when it is switched off.</summary>
    CancellationTokenSource open = new();

    public IReadOnlyList<string> Hosts => hosts;

    HttpMessageInvoker Client => client ?? Shared.Value;

    /// <summary>Whether an address may be used.</summary>
    /// <exception cref="InternetException">It may not. The message says why.</exception>
    public Uri Check(string address, string scheme)
    {
        if (!Uri.TryCreate(address, UriKind.Absolute, out var uri)) throw new InternetException($"\"{Short(address)}\" is no address. It looks like {scheme}://example.com/page.");
        if (uri.Scheme != scheme) throw new InternetException($"\"{Short(address)}\" has to start with {scheme}://, because mods only use encrypted connections.");
        if (!uri.IsDefaultPort || uri.UserInfo.Length > 0) throw new InternetException($"\"{Short(address)}\" must not have a port, a name or a password in front of the path.");
        if (uri.HostNameType != UriHostNameType.Dns || !hosts.Contains(uri.IdnHost, StringComparer.OrdinalIgnoreCase))
            throw new InternetException($"This mod does not list \"{Short(uri.IdnHost)}\". Its author has to add it to [internet] hosts in patchbay.toml.");
        return uri;
    }

    static string Short(string text) => text.Length > 80 ? $"{text[..80]}..." : text;

    CancellationTokenSource Begin(CancellationToken token)
    {
        lock (guard)
        {
            if (log.IsSuspended || log.IsGone) throw new InternetException("The mod is switched off.");
            // Many players have the same mod. Together they must not be able to overrun a server.
            long now = Environment.TickCount64;
            while (asked.TryPeek(out long first) && now - first > 60_000) asked.Dequeue();
            if (asked.Count >= PerMinute) throw new InternetException($"The mod wants more than {PerMinute} answers per minute.");
            asked.Enqueue(now);
            return CancellationTokenSource.CreateLinkedTokenSource(open.Token, token);
        }
    }

    public async Task<InternetAnswer> Send(string method, string address, string? content, IReadOnlyDictionary<string, string>? headers, CancellationToken token)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(method);
        ArgumentNullException.ThrowIfNull(address);
        var uri = Check(address, "https");
        using var life = Begin(token);
        if (content is not null && Encoding.UTF8.GetByteCount(content) > ContentLimit) throw new InternetException("The mod wants to send more than 4 MB at once.");
        life.CancelAfter(Patience);
        try
        {
            await places.WaitAsync(life.Token).ConfigureAwait(false);
            try
            {
                return await Follow(method, uri, content, headers, life).ConfigureAwait(false);
            }
            finally
            {
                places.Release();
            }
        }
        catch (Exception exception) when (exception is HttpRequestException or IOException or OperationCanceledException or SocketException)
        {
            token.ThrowIfCancellationRequested();
            throw Failed(uri.IdnHost, exception);
        }
    }

    /// <summary>A server may lead to another page. That one has to be allowed as well.</summary>
    async Task<InternetAnswer> Follow(string method, Uri uri, string? content, IReadOnlyDictionary<string, string>? headers, CancellationTokenSource life)
    {
        for (int i = 0; ; i++)
        {
            using var request = Request(method, uri, content, headers);
            using var response = await Client.SendAsync(request, life.Token).ConfigureAwait(false);
            if ((int)response.StatusCode is not (301 or 302 or 303 or 307 or 308) || response.Headers.Location is not { } next)
                return new InternetAnswer((int)response.StatusCode, await Read(response.Content, life).ConfigureAwait(false));
            if (i == RedirectLimit) throw new InternetException($"{uri.IdnHost} leads from page to page without an end.");
            var to = Check(new Uri(uri, next).AbsoluteUri, "https");
            // As browsers do it.
            if ((int)response.StatusCode is 301 or 302 or 303 && method is not ("GET" or "HEAD")) (method, content) = ("GET", null);
            // What was meant for one host is not for another.
            if (!string.Equals(to.IdnHost, uri.IdnHost, StringComparison.OrdinalIgnoreCase))
                headers = headers?.Where(static header => !header.Key.Equals("Authorization", StringComparison.OrdinalIgnoreCase)).ToDictionary();
            uri = to;
        }
    }

    static HttpRequestMessage Request(string method, Uri uri, string? content, IReadOnlyDictionary<string, string>? headers)
    {
        HttpRequestMessage request;
        try
        {
            request = new HttpRequestMessage(new HttpMethod(method), uri) { Version = HttpVersion.Version20, VersionPolicy = HttpVersionPolicy.RequestVersionOrLower };
        }
        catch (FormatException exception)
        {
            throw new InternetException($"\"{Short(method)}\" is no kind of request.", exception);
        }
        if (method.Equals("CONNECT", StringComparison.OrdinalIgnoreCase)) throw new InternetException("Mods cannot use CONNECT.");
        if (content is not null)
        {
            request.Content = new ByteArrayContent(Encoding.UTF8.GetBytes(content));
            request.Content.Headers.ContentType = new MediaTypeHeaderValue("application/json", "utf-8");
        }
        request.Headers.UserAgent.ParseAdd("Patchbay");
        foreach (var (name, value) in headers ?? new Dictionary<string, string>())
        {
            if (Reserved.Contains(name)) throw new InternetException($"Patchbay sets the header {name} itself.");
            // The kind of the content belongs to it, everything else to the request.
            if (name.Equals("Content-Type", StringComparison.OrdinalIgnoreCase) && request.Content is { } sent)
            {
                if (!MediaTypeHeaderValue.TryParse(value, out var type)) throw new InternetException($"\"{Short(value)}\" is no Content-Type.");
                sent.Headers.ContentType = type;
                continue;
            }
            if (name.Equals("User-Agent", StringComparison.OrdinalIgnoreCase)) request.Headers.UserAgent.Clear();
            // This also refuses line breaks, with which a value could become another header.
            if (value.AsSpan().ContainsAny('\r', '\n') || !request.Headers.TryAddWithoutValidation(name, value)) throw new InternetException($"The header \"{Short(name)}\" is not possible.");
        }
        return request;
    }

    static async Task<byte[]> Read(HttpContent content, CancellationTokenSource life)
    {
        await using var stream = await content.ReadAsStreamAsync(life.Token).ConfigureAwait(false);
        using var all = new MemoryStream();
        var part = new byte[64 * 1024];
        // Counted here, because a small packed answer can become a very large one.
        for (int size; (size = await stream.ReadAsync(part, life.Token).ConfigureAwait(false)) > 0;)
        {
            if (all.Length + size > AnswerLimit) throw new InternetException("The answer has more than 32 MB.");
            all.Write(part, 0, size);
            // A large file may take long, as long as something comes.
            life.CancelAfter(Patience);
        }
        return all.ToArray();
    }

    public async Task<InternetSocket> Connect(string address, CancellationToken token)
    {
        ArgumentNullException.ThrowIfNull(address);
        var uri = Check(address, "wss");
        using var life = Begin(token);
        life.CancelAfter(Patience);
        var socket = new ClientWebSocket();
        // It is the same client as for everything else, so the same walls count.
        socket.Options.HttpVersion = HttpVersion.Version11;
        socket.Options.KeepAliveInterval = TimeSpan.FromSeconds(30);
        socket.Options.SetRequestHeader("User-Agent", "Patchbay");
        var line = new SocketLine(socket, Forget);
        try
        {
            lock (guard)
            {
                if (lines.Count >= SocketLimit) throw new InternetException($"The mod has {SocketLimit} connections open already. It has to close one first.");
                lines.Add(line);
            }
            await socket.ConnectAsync(uri, Client, life.Token).ConfigureAwait(false);
            // It may have been switched off right at the end.
            life.Token.ThrowIfCancellationRequested();
            return new InternetSocket(line);
        }
        catch (Exception exception)
        {
            line.Dispose();
            if (exception is not (WebSocketException or HttpRequestException or IOException or OperationCanceledException or SocketException)) throw;
            token.ThrowIfCancellationRequested();
            throw Failed(uri.IdnHost, exception);
        }
    }

    void Forget(SocketLine line)
    {
        lock (guard) lines.Remove(line);
    }

    /// <summary>Ends everything. The mod can start again when it is on again.</summary>
    public void Close()
    {
        CancellationTokenSource before;
        SocketLine[] all;
        lock (guard)
        {
            (before, open, all) = (open, new CancellationTokenSource(), [.. lines]);
        }
        // Not here: whoever waits for it would go on in the middle of what is happening now.
        _ = before.CancelAsync();
        foreach (var line in all) _ = Task.Run(line.Dispose);
    }

    static InternetException Failed(string host, Exception exception) => exception is OperationCanceledException
        ? new InternetException($"{host} did not answer in time.", exception)
        : new InternetException($"{host} cannot be reached. {Innermost(exception).Message}", exception);

    static Exception Innermost(Exception exception) => exception.InnerException is { } inner ? Innermost(inner) : exception;

    /// <summary>A name on the internet can lead to any number, also to that of the player's router.</summary>
    static async ValueTask<Stream> Connect(SocketsHttpConnectionContext context, CancellationToken token)
    {
        var found = await Dns.GetHostAddressesAsync(context.DnsEndPoint.Host, token).ConfigureAwait(false);
        var allowed = found.Where(IsPublic).ToArray();
        if (allowed.Length == 0) throw new HttpRequestException(found.Length == 0 ? "It has no address." : "It leads into your own network, which is closed to mods.");
        var socket = new Socket(SocketType.Stream, ProtocolType.Tcp) { NoDelay = true };
        try
        {
            await socket.ConnectAsync(allowed, context.DnsEndPoint.Port, token).ConfigureAwait(false);
            return new NetworkStream(socket, ownsSocket: true);
        }
        catch
        {
            socket.Dispose();
            throw;
        }
    }

    /// <summary>Whether a number belongs to the internet and not to this computer, its network or a special purpose.</summary>
    internal static bool IsPublic(IPAddress address)
    {
        if (address.IsIPv4MappedToIPv6) address = address.MapToIPv4();
        var part = address.GetAddressBytes();
        if (address.AddressFamily == AddressFamily.InterNetwork)
        {
            return part switch
            {
                [0 or 10 or 127, ..] or [>= 224, ..] => false,
                [100, >= 64 and < 128, ..] or [169, 254, ..] or [172, >= 16 and < 32, ..] or [192, 168, ..] => false,
                [192, 0, 0 or 2, _] or [192, 88, 99, _] or [198, 18 or 19, ..] or [198, 51, 100, _] or [203, 0, 113, _] => false,
                _ => true,
            };
        }
        if (address.AddressFamily != AddressFamily.InterNetworkV6) return false;
        // Only this block is given out. Two parts of it carry an IPv4 number inside, one is for examples.
        return part[0] is >= 0x20 and < 0x40 && part is not ([0x20, 0x02, ..] or [0x20, 0x01, 0, 0, ..] or [0x20, 0x01, 0x0d, 0xb8, ..]);
    }
}

/// <summary>A connection of a mod that stays open. Texts are taken from it one at a time.</summary>
internal sealed class SocketLine(WebSocket socket, Action<SocketLine> forget) : IDisposable
{
    const int SendLimit = 64 * 1024, ReceiveLimit = 1024 * 1024;

    readonly SemaphoreSlim sending = new(1), receiving = new(1);
    readonly CancellationTokenSource life = new();
    int isDisposed;

    public bool IsOpen => isDisposed == 0 && socket.State == WebSocketState.Open;

    public async Task Send(string text, CancellationToken token)
    {
        ArgumentNullException.ThrowIfNull(text);
        var bytes = Encoding.UTF8.GetBytes(text);
        if (bytes.Length > SendLimit) throw new InternetException("The mod wants to send more than 64 KB at once.");
        if (!IsOpen) throw new InternetException("The connection is closed.");
        using var both = CancellationTokenSource.CreateLinkedTokenSource(life.Token, token);
        try
        {
            await sending.WaitAsync(both.Token).ConfigureAwait(false);
            try
            {
                await socket.SendAsync(bytes, WebSocketMessageType.Text, true, both.Token).ConfigureAwait(false);
            }
            finally
            {
                sending.Release();
            }
        }
        catch (Exception exception) when (IsEnd(exception))
        {
            Dispose();
            token.ThrowIfCancellationRequested();
            throw new InternetException("The connection is closed.", exception);
        }
    }

    public async Task<string?> Receive(CancellationToken token)
    {
        if (!IsOpen) return null;
        using var both = CancellationTokenSource.CreateLinkedTokenSource(life.Token, token);
        try
        {
            await receiving.WaitAsync(both.Token).ConfigureAwait(false);
            try
            {
                using var all = new MemoryStream();
                var part = new byte[16 * 1024];
                while (true)
                {
                    var got = await socket.ReceiveAsync(part, both.Token).ConfigureAwait(false);
                    if (got.MessageType == WebSocketMessageType.Close) break;
                    if (all.Length + got.Count > ReceiveLimit) break;
                    all.Write(part, 0, got.Count);
                    if (got.EndOfMessage) return Encoding.UTF8.GetString(all.GetBuffer(), 0, (int)all.Length);
                }
            }
            finally
            {
                receiving.Release();
            }
        }
        catch (Exception exception) when (IsEnd(exception))
        {
            Dispose();
            token.ThrowIfCancellationRequested();
            return null;
        }
        Dispose();
        return null;
    }

    static bool IsEnd(Exception exception) => exception is WebSocketException or OperationCanceledException or ObjectDisposedException or IOException or InvalidOperationException;

    public void Dispose()
    {
        if (Interlocked.Exchange(ref isDisposed, 1) != 0) return;
        life.Cancel();
        socket.Dispose();
        forget(this);
    }
}
