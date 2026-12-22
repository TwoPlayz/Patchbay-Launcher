using System.IO.Pipelines;
using System.Net;
using System.Net.Http;
using System.Net.WebSockets;
using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>The way of mods to the internet, without using it.</summary>
internal static class InternetTests
{
    /// <summary>Servers that only exist here.</summary>
    sealed class Servers(Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>> answer) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token) => answer(request, token);
    }

    static InternetGate Gate(ModLog log, Func<HttpRequestMessage, HttpResponseMessage> answer) =>
        new(["api.example.com", "files.example.com"], log, new HttpMessageInvoker(new Servers((request, _) => Task.FromResult(answer(request)))));

    static T Fails<T>(Func<Task> action, string part) where T : Exception => Expect.Throws<T>(() => action().GetAwaiter().GetResult(), part);

    static readonly Func<HttpRequestMessage, HttpResponseMessage> Nothing = static _ => throw new Exception("nobody may be asked");

    public static void OnlyListedHostsCanBeReached()
    {
        using var capture = new LogCapture();
        var gate = Gate(capture.Log, Nothing);
        Expect.Equal("api.example.com", gate.Check("https://API.example.com/a?b=c", "https").Host);
        foreach (var (address, reason) in ((string, string)[])
        [
            ("https://example.com/", "does not list"), ("https://api.example.com.evil.org/", "does not list"), ("https://evil.org/api.example.com", "does not list"),
            ("https://127.0.0.1/", "does not list"), ("https://[::1]/", "does not list"), ("https://api.example.com./", "does not list"),
            ("http://api.example.com/", "has to start with https"), ("file:///C:/Windows/win.ini", "has to start with https"), (@"\\server\share", "has to start with https"),
            ("https://api.example.com:8080/", "must not have a port"), ("https://api.example.com@evil.org/", "must not have a port"), ("api.example.com", "is no address"), ("", "is no address"),
        ])
        {
            Fails<InternetException>(() => gate.Send("GET", address, null, null, default), reason);
        }
        Fails<InternetException>(() => gate.Connect("ws://api.example.com/", default), "has to start with wss");
        Fails<InternetException>(() => gate.Connect("wss://evil.org/", default), "does not list");
        Fails<InternetException>(() => new ModInternet([], capture.Log).GetText("https://api.example.com/"), "[internet] hosts in patchbay.toml");
    }

    public static void ThePlayersOwnNetworkIsClosed()
    {
        foreach (string open in (string[])["1.1.1.1", "8.8.8.8", "100.63.0.1", "172.32.0.1", "192.167.1.1", "2606:4700::1111", "2a00:1450::1"])
            Expect.True(InternetGate.IsPublic(IPAddress.Parse(open)), open);
        foreach (string closed in (string[])
        [
            "127.0.0.1", "0.0.0.0", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "100.64.0.1", "224.0.0.1", "255.255.255.255", "198.18.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12::1", "ff02::1", "::ffff:192.168.1.1", "64:ff9b::c0a8:101", "2002:c0a8:101::", "2001::1", "2001:db8::1",
        ])
        {
            Expect.True(!InternetGate.IsPublic(IPAddress.Parse(closed)), closed);
        }
        // With the real client. The list of a package never has this name.
        using var capture = new LogCapture();
        Fails<InternetException>(() => new InternetGate(["localhost"], capture.Log).Send("GET", "https://localhost/", null, null, default), "your own network");
        Fails<InternetException>(() => new InternetGate(["localhost"], capture.Log).Connect("wss://localhost/", default), "localhost cannot be reached");
    }

    public static void AServerCannotLeadElsewhere()
    {
        using var capture = new LogCapture();
        var seen = new List<string>();
        static HttpResponseMessage To(string address, HttpStatusCode how = HttpStatusCode.Redirect) => new(how) { Headers = { Location = new Uri(address, UriKind.RelativeOrAbsolute) } };
        var gate = Gate(capture.Log, request =>
        {
            seen.Add($"{request.Method} {request.RequestUri} {request.Headers.Authorization}{(request.Content is null ? "" : "+")}");
            return request.RequestUri!.AbsolutePath switch
            {
                "/file" => To("https://files.example.com/there"),
                "/near" => To("/there", HttpStatusCode.TemporaryRedirect),
                "/away" => To("https://evil.org/"),
                "/plain" => To("http://api.example.com/there"),
                "/round" => To("/round"),
                _ => new HttpResponseMessage { Content = new StringContent("héllo") },
            };
        });
        var key = new Dictionary<string, string> { ["Authorization"] = "Bearer x" };
        Expect.Equal("héllo", gate.Send("POST", "https://api.example.com/file", "{}", key, default).Result.Text);
        Expect.Equal(200, gate.Send("POST", "https://api.example.com/near", "{}", key, default).Result.Status);
        Expect.Sequence(["POST https://api.example.com/file Bearer x+", "GET https://files.example.com/there ", "POST https://api.example.com/near Bearer x+", "POST https://api.example.com/there Bearer x+"], seen);
        Fails<InternetException>(() => gate.Send("GET", "https://api.example.com/away", null, null, default), "does not list \"evil.org\"");
        Fails<InternetException>(() => gate.Send("GET", "https://api.example.com/plain", null, null, default), "has to start with https");
        Fails<InternetException>(() => gate.Send("GET", "https://api.example.com/round", null, null, default), "without an end");
    }

    public static void RequestsAreWhatTheySeem()
    {
        using var capture = new LogCapture();
        HttpRequestMessage? last = null;
        var gate = Gate(capture.Log, request =>
        {
            last = request;
            string content = request.Content?.ReadAsStringAsync().Result ?? "";
            return new HttpResponseMessage(HttpStatusCode.NotFound) { Content = new StringContent($"{request.Content?.Headers.ContentType} {content}") };
        });
        Expect.Equal("application/json; charset=utf-8 {}", gate.Send("POST", "https://api.example.com/", "{}", null, default).Result.Text);
        Expect.Equal("Patchbay", last!.Headers.UserAgent.ToString());
        var form = new Dictionary<string, string> { ["content-type"] = "application/x-www-form-urlencoded", ["Client-Id"] = "abc" };
        Expect.Equal(new InternetAnswer(404, []) with { Bytes = null! }, gate.Send("POST", "https://api.example.com/", "a=b", form, default).Result with { Bytes = null! });
        Expect.Equal("abc", last.Headers.GetValues("Client-Id").Single());
        gate.Send("GET", "https://api.example.com/", null, new Dictionary<string, string> { ["user-agent"] = "Hits/1.0" }, default).Wait();
        Expect.Equal("Hits/1.0", last.Headers.UserAgent.ToString());
        Task With(string name, string value) => gate.Send("GET", "https://api.example.com/", null, new Dictionary<string, string> { [name] = value }, default);
        Fails<InternetException>(() => With("Host", "evil.org"), "sets the header Host itself");
        Fails<InternetException>(() => With("X-A", "a\r\nHost: evil.org"), "is not possible");
        Fails<InternetException>(() => With("X A", "a"), "is not possible");
        Fails<InternetException>(() => gate.Send("GET\r\nX", "https://api.example.com/", null, null, default), "no kind of request");
        Fails<InternetException>(() => gate.Send("CONNECT", "https://api.example.com/", null, null, default), "cannot use CONNECT");
        Fails<InternetException>(() => gate.Send("POST", "https://api.example.com/", new string('a', 5_000_000), null, default), "more than 4 MB");

        var large = Gate(capture.Log, static _ => new HttpResponseMessage { Content = new StreamContent(new Endless()) });
        Fails<InternetException>(() => large.Send("GET", "https://api.example.com/", null, null, default), "more than 32 MB");
        var many = Gate(capture.Log, static _ => new HttpResponseMessage());
        for (int i = 0; i < 300; i++) many.Send("GET", "https://api.example.com/", null, null, default).Wait();
        Fails<InternetException>(() => many.Send("GET", "https://api.example.com/", null, null, default), "per minute");
    }

    sealed class Endless : MemoryStream
    {
        public override int Read(byte[] buffer, int offset, int count) => count;
        public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token = default) => new(buffer.Length);
        public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken token) => Task.FromResult(count);
    }

    /// <summary>Patchbay has the files of .NET for the internet, but mods do not get at them.</summary>
    public static void ModsCannotLoadWhatPatchbayUses()
    {
        var entry = new ModEntry("a.b", "B", "1.0.0", TestFiles.Run, new ModCode(new CodeFile("Mod.dll", ""), []), [], [], [], [], []);
        var context = new ModContext(entry, new HashSet<string>(), []);
        foreach (string name in (string[])["System.Net.Http", "System.Net.Sockets", "system.net.http", "System.Net", "Microsoft.Win32.Registry"])
        {
            try
            {
                context.LoadFromAssemblyName(new System.Reflection.AssemblyName(name));
                throw new Exception($"{name} was loaded");
            }
            catch (FileLoadException exception)
            {
                Expect.Contains("closed to mods", (exception.InnerException ?? exception).Message);
            }
        }
        Expect.Equal("System.Linq", context.LoadFromAssemblyName(new System.Reflection.AssemblyName("System.Linq")).GetName().Name);
    }

    public static void AModThatIsOffHasNoInternet()
    {
        using var capture = new LogCapture();
        var gate = new InternetGate(["api.example.com"], capture.Log, new HttpMessageInvoker(new Servers(static async (_, token) =>
        {
            await Task.Delay(Timeout.Infinite, token);
            return new HttpResponseMessage();
        })));
        var waiting = gate.Send("GET", "https://api.example.com/", null, null, default);
        capture.Log.IsSuspended = true;
        gate.Close();
        Fails<InternetException>(() => waiting, "did not answer in time");
        Fails<InternetException>(() => gate.Send("GET", "https://api.example.com/", null, null, default), "switched off");
        capture.Log.IsSuspended = false;
        using var stop = new CancellationTokenSource(20);
        Fails<OperationCanceledException>(() => gate.Send("GET", "https://api.example.com/", null, null, stop.Token), "");
    }

    /// <summary>One end of a connection that stays in the memory.</summary>
    sealed class Wire(PipeReader from, PipeWriter to) : Stream
    {
        readonly Stream input = from.AsStream(), output = to.AsStream();
        public override bool CanRead => true;
        public override bool CanWrite => true;
        public override bool CanSeek => false;
        public override long Length => throw new NotSupportedException();
        public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
        public override void Flush() => output.Flush();
        public override Task FlushAsync(CancellationToken token) => output.FlushAsync(token);
        public override int Read(byte[] buffer, int offset, int count) => input.Read(buffer, offset, count);
        public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token = default) => input.ReadAsync(buffer, token);
        public override void Write(byte[] buffer, int offset, int count) => output.Write(buffer, offset, count);
        public override ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token = default) => output.WriteAsync(buffer, token);
        public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
        public override void SetLength(long value) => throw new NotSupportedException();

        protected override void Dispose(bool disposing)
        {
            input.Dispose();
            output.Dispose();
        }
    }

    static (InternetSocket Mine, WebSocket Server) Open(Action<SocketLine>? forget = null)
    {
        Pipe there = new(), back = new();
        var mine = WebSocket.CreateFromStream(new Wire(back.Reader, there.Writer), new WebSocketCreationOptions());
        var server = WebSocket.CreateFromStream(new Wire(there.Reader, back.Writer), new WebSocketCreationOptions { IsServer = true });
        return (new InternetSocket(new SocketLine(mine, forget ?? (static _ => { }))), server);
    }

    public static void ChatsStayOpen()
    {
        int gone = 0;
        var (mine, server) = Open(_ => gone++);
        mine.Send("NICK justinfan1").Wait();
        var buffer = new byte[100];
        Expect.Equal(15, server.ReceiveAsync(buffer, default).Result.Count);
        // A long text comes in parts.
        server.SendAsync("PRIV"u8.ToArray(), WebSocketMessageType.Text, false, default).Wait();
        server.SendAsync("MSG hé"u8.ToArray(), WebSocketMessageType.Text, true, default).Wait();
        Expect.Equal("PRIVMSG hé", mine.Receive().Result);
        Expect.True(mine.IsOpen && gone == 0, "it stays open");
        Fails<InternetException>(() => mine.Send(new string('a', 70_000)), "more than 64 KB");
        var next = mine.Receive();
        server.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, default).Wait();
        Expect.Equal(null, next.Result);
        Expect.True(!mine.IsOpen && gone == 1, "the other side has closed it");
        Expect.Equal(null, mine.Receive().Result);
        Fails<InternetException>(() => mine.Send("hello"), "is closed");

        (mine, _) = Open(_ => gone++);
        next = mine.Receive();
        mine.Dispose();
        mine.Dispose();
        Expect.Equal(null, next.Result);
        Expect.Equal(2, gone);
    }

    public static void OnlyPagesCanBeOpened()
    {
        Expect.Equal("https://obsproject.com/download?a=b", PageAddress.Check("https://OBSproject.com/download?a=b"));
        Expect.Equal("https://xn--pple-43d.com/", PageAddress.Check("https://\u0430pple.com"));
        foreach (string wrong in (string[])["http://a.com", "steam://run/1", "file:///C:/a.exe", @"C:\a.exe", "https://good.com@evil.org/", "https://1.2.3.4/", "https://a.com:99/", "javascript:alert(1)", $"https://a.com/{new string('a', 300)}"])
            Expect.Throws<ArgumentException>(() => PageAddress.Check(wrong));
    }
}
