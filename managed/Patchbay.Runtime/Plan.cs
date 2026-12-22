using System.Text.Json;
using System.Text.Json.Serialization;

namespace Patchbay.Runtime;

/// <summary>The launch plan, written by the launcher. Mirrors crates/plan.</summary>
internal sealed record Plan(uint Format, string Instance, PlayMode Mode, string Log)
{
    const uint SupportedFormat = 2;

    /// <summary>For everything the launcher and the runtime tell each other.</summary>
    public static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        RespectNullableAnnotations = true,
        RespectRequiredConstructorParameters = true,
    };

    /// <exception cref="FormatException">It is not a plan this runtime understands.</exception>
    public static Plan Parse(string json)
    {
        try
        {
            using var document = JsonDocument.Parse(json);
            // The version first: a newer plan should not end in a message about an unknown field.
            uint format = document.RootElement.GetProperty("format").GetUInt32();
            if (format != SupportedFormat)
                throw new FormatException($"The plan has format {format}, but this runtime understands format {SupportedFormat}.");
            var plan = document.Deserialize<Plan>(Json)!;
            return plan.Mode.Kind == "play" ? plan : throw new FormatException($"The plan asks for \"{plan.Mode.Kind}\", which is not the runtime's work.");
        }
        catch (Exception exception) when (exception is JsonException or KeyNotFoundException or InvalidOperationException)
        {
            throw new FormatException($"The plan is not valid: {exception.Message}", exception);
        }
    }
}

/// <param name="Kind">Always <c>play</c> here.</param>
/// <param name="Dotnet">Folder of the .NET runtime.</param>
/// <param name="Framework">Base library files that code may use.</param>
/// <param name="Runtime">This assembly.</param>
/// <param name="Shared">Assemblies every mod can use.</param>
/// <param name="Session">Status file the launcher watches.</param>
/// <param name="Data">Folder with one data folder per mod.</param>
/// <param name="Mods">In load order.</param>
/// <param name="Off">Installed, but switched off.</param>
/// <param name="Helper">Who changes mods while the game runs, or null.</param>
internal sealed record PlayMode(
    string Kind, string Dotnet, string[] Framework, CodeFile Runtime, CodeFile[] Shared, string Session, string Data, ModEntry[] Mods, OffMod[] Off, Helper? Helper);

internal sealed record CodeFile(string Path, string Sha256)
{
    /// <summary>The assembly name, which by convention is the file name.</summary>
    [JsonIgnore]
    public string Name => System.IO.Path.GetFileNameWithoutExtension(Path);
}

/// <param name="Party">Ids of the mods everybody in a party must have in the same version for this one to be active.</param>
/// <param name="NeededBy">Names of the mods it is only here for.</param>
/// <param name="Hosts">What it may reach on the internet.</param>
internal sealed record ModEntry(
    string Id, string Name, string Version, string Folder, ModCode? Code, string[] Uses, string[] Capabilities, string[] Party, string[] NeededBy, string[] Hosts)
{
    /// <summary>Read when it is needed for the first time.</summary>
    [JsonIgnore]
    public Package Package => field ??= Package.Read(Folder, Name);

    /// <summary>Hashes of its DLLs and its content, which tell apart builds with the same version.</summary>
    [JsonIgnore]
    public string Files => string.Join('\n', [.. Code?.Libraries.Prepend(Code.Main).Select(file => file.Sha256) ?? [], Package.Content]);
}

internal sealed record ModCode(CodeFile Main, CodeFile[] Libraries);

internal sealed record OffMod(string Id, string Name, string Version, string Folder, bool IsLobby)
{
    [JsonIgnore]
    public Package Package => field ??= Package.Read(Folder, Name);
}

/// <param name="Program">The launcher.</param>
/// <param name="Home">The folder with everything of Patchbay.</param>
internal sealed record Helper(string Program, string Home);
