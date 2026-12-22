using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>A mod as the players of a party compare it, with the settings they share.</summary>
/// <param name="id">The mod's id.</param>
/// <param name="version">The mod's version.</param>
/// <param name="files">See <see cref="ModEntry.Files"/>.</param>
/// <param name="settings">Its settings if it is a lobby mod itself, else null.</param>
internal sealed class PartyMod(string id, string version, string files, ModSettings? settings)
{
    string text = "";
    int settingsInText = -1;

    public string Id => id;

    public string Version => version;

    /// <summary>Whether the player has it on. If not, it only stays on until the party has agreed on something else.</summary>
    public bool IsWanted { get; set; } = true;

    public ModSettings? Settings => settings;

    /// <summary>What has to be the same for everybody, as <c>id@version#build</c>.</summary>
    public string Text
    {
        get
        {
            // A mod may declare settings at any time.
            int count = settings?.All.Count ?? 0;
            if (count != settingsInText)
                (text, settingsInText) = ($"{id}@{version}#{PartyRecord.Build(string.Join('\n', [files, .. settings?.Shared.Select(setting => setting.Shape) ?? []]))}", count);
            return text;
        }
    }

    /// <summary>The player's own values that differ from the default, or null if one of them cannot be sent.</summary>
    public string? Values
    {
        get
        {
            var changed = (settings?.Shared ?? []).Where(setting => setting.SharedText != setting.SharedDefault).ToList();
            return changed.All(setting => setting.Accepts(setting.SharedText)) ? string.Join(',', changed.Select(setting => $"{setting.Key}={setting.SharedText}")) : null;
        }
    }

    /// <summary>Whether all these values of another player can be used here.</summary>
    public bool Accepts(string values)
    {
        var shared = settings?.Shared.ToDictionary(setting => setting.Key) ?? [];
        return PartyRecord.Values(values)!.All(pair => shared.TryGetValue(pair.Key, out var setting) && setting.Accepts(pair.Value));
    }
}