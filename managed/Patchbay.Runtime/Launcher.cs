using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>What the runtime asks the launcher for. Mirrors crates/plan/src/request.rs.</summary>
/// <param name="Kind"><c>look</c>, <c>get</c>, <c>suggest</c> or <c>open</c>.</param>
internal sealed record Ask(string Kind)
{
    public string? Mod { get; init; }

    /// <summary>Of a page.</summary>
    public string? Address { get; init; }

    /// <summary>Name of the mod that asks.</summary>
    public string? By { get; init; }

    public string? Reason { get; init; }

    /// <summary>Versions by id.</summary>
    public Dictionary<string, string>? Mods { get; init; }
}

internal sealed record Request(uint Format, string Id, Ask Ask);

internal sealed record Answer(uint Format, string Id, string? Problem, Offer[] Offers, string[] Also, long DownloadSize, bool Agreed, Now? Now);

/// <param name="State"><c>here</c>, <c>off</c>, <c>store</c>, <c>unknown</c> or <c>refused</c>.</param>
internal sealed record Offer(string Id, string Version, string Name, string State, string? Reason, string[] Warnings);

/// <summary>What a plan would say now.</summary>
internal sealed record Now(string[] Framework, ModEntry[] Mods, OffMod[] Off);

internal interface ILauncher
{
    Task<Answer> Ask(Ask ask);
}

/// <summary>
/// Starts the launcher without a window for one question at a time. It installs mods with all its
/// checks, so that the game never has to.
/// </summary>
internal sealed partial class Launcher(Helper helper, string instance) : ILauncher
{
    const uint Format = 1;
    const uint NoWindow = 0x0800_0000, TimeIsOver = 258;
    /// <summary>In milliseconds. Large mods and slow connections need time.</summary>
    const uint Patience = 15 * 60 * 1000;

    readonly SemaphoreSlim gate = new(1);

    string PathOf(string what) => Path.Combine(helper.Home, "launch", $"{instance}.{what}.json");

    public async Task<Answer> Ask(Ask ask)
    {
        await gate.WaitAsync();
        try
        {
            return await Task.Run(() => Answer(ask));
        }
        finally
        {
            gate.Release();
        }
    }

    Answer Answer(Ask ask)
    {
        string id = Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(8));
        File.Delete(PathOf("answer"));
        AtomicFile.Write(PathOf("request"), JsonSerializer.Serialize(new Request(Format, id, ask), Plan.Json));
        Run();
        try
        {
            var answer = JsonSerializer.Deserialize<Answer>(File.ReadAllText(PathOf("answer")), Plan.Json)!;
            return answer.Format == Format && answer.Id == id ? answer : throw new IOException("The launcher answered something else.");
        }
        catch (Exception exception) when (exception is JsonException or FileNotFoundException)
        {
            throw new IOException($"The launcher gave no answer. {exception.Message}", exception);
        }
    }

    unsafe void Run()
    {
        string line = $"{Quoted(helper.Program)} --from-game {Quoted(helper.Home)} {Quoted(instance)}\0";
        var start = new StartupInfo { Size = (uint)sizeof(StartupInfo) };
        ProcessInfo process;
        // Not in the game's folder, where Windows would find our version.dll. The command line has to
        // be an array, because Windows writes into it.
        fixed (char* program = helper.Program, command = line.ToCharArray(), folder = Path.GetDirectoryName(helper.Program))
            if (CreateProcessW(program, command, 0, 0, 0, NoWindow, 0, folder, &start, &process) == 0)
                throw new IOException($"{helper.Program} cannot be started: {Marshal.GetPInvokeErrorMessage(Marshal.GetLastPInvokeError())}");
        uint result = WaitForSingleObject(process.Process, Patience);
        CloseHandle(process.Thread);
        CloseHandle(process.Process);
        if (result == TimeIsOver) throw new IOException("The launcher took too long.");
    }

    /// <summary>As Windows programs take their command line apart: a backslash right before the last quotation mark counts double.</summary>
    static string Quoted(string text) => $"\"{text}{new string('\\', text.Length - text.TrimEnd('\\').Length)}\"";

    [StructLayout(LayoutKind.Sequential)]
    unsafe struct StartupInfo
    {
        public uint Size;
        public nint Reserved, Desktop, Title;
        public fixed uint Window[7];
        public uint Flags;
        public ushort Show, ReservedSize;
        public nint ReservedData, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo
    {
        public nint Process, Thread;
        public uint ProcessId, ThreadId;
    }

    [LibraryImport("kernel32.dll", SetLastError = true)]
    private static unsafe partial int CreateProcessW(char* program, char* command, nint process, nint thread, int inherit, uint flags, nint environment, char* folder, StartupInfo* start, ProcessInfo* result);

    [LibraryImport("kernel32.dll")]
    private static partial uint WaitForSingleObject(nint handle, uint milliseconds);

    [LibraryImport("kernel32.dll")]
    private static partial int CloseHandle(nint handle);
}
