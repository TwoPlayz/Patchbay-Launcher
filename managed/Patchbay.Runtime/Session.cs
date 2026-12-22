using System.Text.Encodings.Web;
using System.Text.Json;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// The status file the launcher watches. It is replaced as a whole, so a reader never sees half
/// of it. A process that is gone while the state is not <c>closed</c> has crashed.
/// </summary>
/// <remarks>
/// <code>
/// { "format": 1, "instance": "...", "process": 1234, "state": "starting|running|failed|closed",
///   "updated": "2026-01-31T12:00:00Z",
///   "mods": [ { "id": "a.b", "name": "...", "version": "1.0.0", "state": "waiting|loaded|failed", "problem": null } ],
///   "errors": [ { "source": "a.b", "text": "...", "time": "..." } ] }
/// </code>
/// </remarks>
internal sealed class Session(string path, string instance, IEnumerable<ModEntry> mods, TimeProvider clock)
{
    /// <summary>The first errors usually explain the later ones. All of them are in the log.</summary>
    const int ErrorLimit = 50;
    static readonly TimeSpan Pause = TimeSpan.FromSeconds(1);
    static readonly JsonSerializerOptions Options = new()
    {
        WriteIndented = true,
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    sealed class ModStatus(ModEntry entry)
    {
        public string Id => entry.Id;
        public string Name => entry.Name;
        public string Version => entry.Version;
        public string State { get; set; } = "waiting";
        public string? Problem { get; set; }
    }

    sealed record Error(string Source, string Text, DateTime Time);

    readonly Lock gate = new();
    readonly List<ModStatus> status = [.. mods.Select(entry => new ModStatus(entry))];
    readonly List<Error> errors = [];
    string state = "starting";
    bool changed;
    long lastWrite;

    DateTime Now => clock.GetUtcNow().UtcDateTime;

    public void SetState(string value)
    {
        lock (gate) state = value;
        Write();
    }

    public void ModLoaded(ModEntry entry) => SetMod(entry, "loaded", null);

    public void ModFailed(ModEntry entry, string problem) => SetMod(entry, "failed", problem);

    void SetMod(ModEntry entry, string value, string? problem)
    {
        lock (gate)
        {
            var mod = status.Find(mod => mod.Id == entry.Id);
            // It came while the game was running.
            if (mod is null) status.Add(mod = new ModStatus(entry));
            (mod.State, mod.Problem, changed) = (value, problem, true);
        }
    }

    /// <summary>May be called from any thread. The next <see cref="Flush"/> writes it.</summary>
    public void AddError(string source, string text)
    {
        lock (gate)
        {
            if (errors.Count == ErrorLimit) return;
            errors.Add(new Error(source, text, Now));
            changed = true;
        }
    }

    /// <summary>Called every frame. Writes at most once per second, so that a mod full of errors does not slow the game down as well.</summary>
    public void Flush()
    {
        if (changed && clock.GetElapsedTime(lastWrite) >= Pause) Write();
    }

    void Write()
    {
        string text;
        lock (gate)
        {
            changed = false;
            lastWrite = clock.GetTimestamp();
            text = JsonSerializer.Serialize(
                new { Format = 1, Instance = instance, Process = Environment.ProcessId, State = state, Updated = Now, Mods = status, Errors = errors }, Options);
        }
        try
        {
            AtomicFile.Write(path, text);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The launcher may be reading the file right now. Its status is a little old then, which
            // is no reason to bother the player.
            changed = true;
        }
    }
}
