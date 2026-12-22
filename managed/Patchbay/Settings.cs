using System.Globalization;
using System.Runtime.CompilerServices;
using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// The settings of one mod. They are kept in <c>settings.toml</c> in the mod's data folder, where
/// players can change them while the game is closed.
/// </summary>
/// <remarks>
/// In a party the host's settings of a lobby mod count for everybody, except texts and settings that
/// are marked as personal. The player's own values stay in the file and count again after the party.
/// This only works if the mod has the same settings on every computer. So a lobby mod binds all of
/// them in <see cref="Mod.OnLoad"/>, always with the same names, defaults and limits. Else friends
/// seem to have another build of it, and it stays off.
/// </remarks>
public sealed class ModSettings
{
    readonly string path, title;
    readonly ModLog log;
    readonly Dictionary<string, Setting> bound = [];
    Dictionary<string, string>? stored;
    IReadOnlyDictionary<string, string>? agreed;
    bool changed, isFromHost;

    internal ModSettings(string path, string title, ModLog log)
    {
        this.path = path;
        this.title = title;
        this.log = log;
    }

    /// <summary>All settings bound so far, in that order.</summary>
    public IReadOnlyCollection<Setting> All => bound.Values;

    internal readonly List<(string Label, Action Press)> Buttons = [];

    /// <summary>
    /// Adds a button below the settings of the mod, on its page under "Mods" in the main menu. It cannot be
    /// pressed while the mod is off. Add all of them in <see cref="Mod.OnLoad"/>.
    /// </summary>
    /// <param name="label">What it does, in a few words.</param>
    /// <param name="press">Runs on the main thread when the player presses it.</param>
    public void AddButton(string label, Action press)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(press);
        Buttons.Add((label, press));
    }

    /// <summary>Declares a setting and reads its stored value. A lobby mod does this in <see cref="Mod.OnLoad"/>, and in the same way on every computer.</summary>
    /// <typeparam name="T"><c>bool</c>, a number, <c>string</c> or an enum.</typeparam>
    /// <param name="key">Name in the file: letters, digits, <c>_</c> and <c>-</c>, grouped with dots if you like.</param>
    /// <param name="defaultValue">Used until the player changes it.</param>
    /// <param name="description">One line for the player.</param>
    /// <param name="personal">True if it only matters to this player, such as a colour. In a party everybody keeps the own value then.</param>
    [OverloadResolutionPriority(1)] // Without limits both methods would fit a number equally well.
    public Setting<T> Bind<T>(string key, T defaultValue, string description = "", bool personal = false) where T : notnull =>
        Add(new Setting<T>(this, key, defaultValue, description, static value => value, "", personal));

    /// <summary>
    /// Declares a number that stays within limits, and reads its stored value. Numbers of a lobby mod
    /// should have limits, because in a party the value comes from another player. A lobby mod does
    /// this in <see cref="Mod.OnLoad"/>, and in the same way on every computer.
    /// </summary>
    /// <typeparam name="T">A number type.</typeparam>
    /// <param name="key">Name in the file: letters, digits, <c>_</c> and <c>-</c>, grouped with dots if you like.</param>
    /// <param name="defaultValue">Used until the player changes it.</param>
    /// <param name="description">One line for the player.</param>
    /// <param name="min">Smallest value, if there is a limit.</param>
    /// <param name="max">Largest value, if there is a limit.</param>
    /// <param name="personal">True if it only matters to this player, such as a colour. In a party everybody keeps the own value then.</param>
    public Setting<T> Bind<T>(string key, T defaultValue, string description = "", T? min = null, T? max = null, bool personal = false)
        where T : struct, IComparable<T>
    {
        if (min is { } low && max is { } high && low.CompareTo(high) > 0)
            throw new ArgumentException($"The smallest value of the setting \"{key}\" is larger than its largest value.");
        T Limit(T value) => min is { } least && value.CompareTo(least) < 0 ? least
            : max is { } most && value.CompareTo(most) > 0 ? most
            : value;
        string range = (min, max) switch
        {
            ({ } from, { } to) => $"{SettingText.Format(from)} to {SettingText.Format(to)}",
            ({ } from, null) => $"at least {SettingText.Format(from)}",
            (null, { } to) => $"at most {SettingText.Format(to)}",
            _ => "",
        };
        return Add(new Setting<T>(this, key, defaultValue, description, Limit, range, personal) { Min = min, Max = max });
    }

    Setting<T> Add<T>(Setting<T> setting) where T : notnull
    {
        if (!SettingText.Supports(typeof(T)))
            throw new NotSupportedException($"The setting \"{setting.Key}\" has the type {typeof(T)}. Use bool, a number, string or an enum.");
        if (!SettingsFile.IsKey(setting.Key))
            throw new ArgumentException($"\"{setting.Key}\" cannot be the name of a setting. Use letters, digits, '_' and '-', and dots for groups.");
        if (bound.ContainsKey(setting.Key))
            throw new ArgumentException($"The setting \"{setting.Key}\" is bound twice. Keep the object the first call returned.");
        stored ??= Read();
        bound.Add(setting.Key, setting);
        if (stored.TryGetValue(setting.Key, out string? text) && !setting.Load(text))
            log.Warn($"The setting {setting.Key} = {text} is not valid and was replaced by {setting.Text}.");
        // Written once even if nothing was changed, so that players find a complete file.
        changed |= text != setting.Text;
        Agree(setting);
        setting.StartAnnouncing();
        return setting;
    }

    internal void MarkChanged() => changed = true;

    /// <summary>
    /// The mod is told about values that only count because of a party. Whatever it sets then, such as
    /// all the settings of a preset, is not what this player has chosen, so his own values stay.
    /// </summary>
    internal bool IsFollowing;

    /// <summary>Whether the mod is switched off for now, so that nothing may call it.</summary>
    internal bool IsResting => log.IsSuspended;

    /// <summary>The settings that are the same for everybody in a party, in an order all computers agree on.</summary>
    internal IEnumerable<Setting> Shared => bound.Values.Where(static setting => setting.IsShared).OrderBy(static setting => setting.Key, StringComparer.Ordinal);

    /// <summary>
    /// Lets the values of a party count, or the player's own again. Tells nobody, because the mod may
    /// not be ready yet: <see cref="Announce"/> does that.
    /// </summary>
    /// <param name="values">Checked values that differ from the default, or null for the player's own.</param>
    /// <param name="fromHost">Whether somebody else is the host.</param>
    internal void Agree(IReadOnlyDictionary<string, string>? values, bool fromHost)
    {
        (agreed, isFromHost) = (values, fromHost);
        foreach (var setting in bound.Values) Agree(setting);
    }

    // What is not mentioned has its default value, also for the host: it may have been bound later.
    void Agree(Setting setting)
    {
        if (setting.IsShared) setting.Agree(agreed is null ? null : agreed.GetValueOrDefault(setting.Key, setting.SharedDefault), isFromHost);
    }

    /// <summary>Raises <see cref="Setting{T}.Changed"/> where another value counts than the mod knows.</summary>
    internal void Announce()
    {
        foreach (var setting in bound.Values.ToArray()) ModScope.Run(log, $"Changing the setting {setting.Key}", setting.Announce);
    }

    /// <summary>
    /// Writes the file if a value changed. Patchbay does this by itself, once per frame at most and
    /// when the game closes.
    /// </summary>
    public void Save()
    {
        if (!changed) return;
        changed = false;
        try
        {
            SettingsFile.Write(path, title, bound.Values, stored!.Where(pair => !bound.ContainsKey(pair.Key)));
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            log.Error($"The settings could not be saved to {path}", exception);
        }
    }

    Dictionary<string, string> Read()
    {
        try
        {
            return File.Exists(path) ? SettingsFile.Parse(File.ReadAllText(path)) : [];
        }
        catch (FormatException exception)
        {
            string copy = Path.ChangeExtension(path, ".broken.toml");
            File.Copy(path, copy, overwrite: true);
            log.Warn($"{path} is damaged: {exception.Message} The default settings are used; the old file was kept as {Path.GetFileName(copy)}.");
            return [];
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            log.Error($"The settings in {path} could not be read, so the default settings are used", exception);
            return [];
        }
    }
}

/// <summary>A setting without its type, for lists of all settings.</summary>
public abstract class Setting
{
    private protected Setting(string key, string description, string range, bool isPersonal)
    {
        Key = key;
        Description = description;
        Range = range;
        IsPersonal = isPersonal;
    }

    /// <summary>Name in the file.</summary>
    public string Key { get; }

    /// <summary>One line for the player.</summary>
    public string Description { get; }

    /// <summary>Whether everybody in a party keeps the own value, even if this is a setting of a lobby mod.</summary>
    public bool IsPersonal { get; }

    /// <summary>The player's own value as it is written in the file. In a party another one may count.</summary>
    public abstract string Text { get; }

    /// <summary>The default value as it would be written in the file.</summary>
    public abstract string DefaultText { get; }

    /// <summary>What is allowed, in words, or empty.</summary>
    internal string Range { get; }

    /// <summary>Sets the default value again.</summary>
    public abstract void Reset();

    /// <summary>How the Mods menu lets the player change it.</summary>
    internal abstract SettingKind Kind { get; }

    /// <summary>The value for the controls of a menu: 0 or 1, the place in <see cref="Choices"/>, or the number itself.</summary>
    /// <param name="isCounting">The one that counts, or else the player's own.</param>
    internal abstract double Get(bool isCounting);

    /// <summary>Sets the player's own value, as from <see cref="Get"/>.</summary>
    internal abstract void Set(double value);

    /// <summary>The names of all values of an enum.</summary>
    internal abstract IReadOnlyList<string> Choices { get; }

    /// <summary>For a <see cref="SettingKind.Range"/>: the limits, a round step between two values, and the digits it has behind the point.</summary>
    internal abstract (double Min, double Max, double Step, int Digits) Scale { get; }

    /// <summary>Takes over a value from the file. False if it is not exactly allowed.</summary>
    internal abstract bool Load(string text);

    /// <summary>Whether the host's value counts for everybody in a party. Texts never do: another player could send a path or an address.</summary>
    internal abstract bool IsShared { get; }

    /// <summary>Everything two computers must agree on before one can use the values of the other.</summary>
    internal abstract string Shape { get; }

    /// <summary>The player's own value as it is sent to the others: <c>true</c>, <c>false</c> or a number.</summary>
    internal abstract string SharedText { get; }

    internal abstract string SharedDefault { get; }

    /// <summary>Whether a value from another player is exactly one this setting could have here.</summary>
    internal abstract bool Accepts(string text);

    /// <summary>Lets a checked value of the party count, or the player's own if it is null.</summary>
    internal abstract void Agree(string? text, bool fromHost);

    /// <summary>What counts now is what the mod knows.</summary>
    internal abstract void StartAnnouncing();

    /// <summary>Tells the mod if another value counts now.</summary>
    internal abstract void Announce();

    /// <summary>Another player is the host and his value counts. The own one cannot be changed before the party is over.</summary>
    internal bool IsFromHost { get; private protected set; }

    /// <summary>The player is the host and has changed the value, but the others have not agreed yet.</summary>
    internal abstract bool IsWaiting { get; }

    /// <summary>The player's own value in words, while <see cref="object.ToString"/> gives the one that counts.</summary>
    internal abstract string OwnValue { get; }
}

/// <summary>What the values of a setting are like.</summary>
internal enum SettingKind
{
    /// <summary>Anything, so it is only changed in the file.</summary>
    Free,
    Switch,
    Choice,
    /// <summary>A number with a smallest and a largest value.</summary>
    Range,
}

/// <summary>A value the player can change.</summary>
/// <typeparam name="T">Type of the value.</typeparam>
public sealed class Setting<T> : Setting where T : notnull
{
    readonly ModSettings owner;
    readonly Func<T, T> limit;
    /// <summary>The player's own value, the one everybody in the party uses, and the one the mod was told last.</summary>
    T own, agreed, announced;
    /// <summary>The last of the player's own values that the mod knows of. If it is another one now, the player has changed it.</summary>
    T known;
    bool isAgreed;

    internal Setting(ModSettings owner, string key, T defaultValue, string description, Func<T, T> limit, string range, bool isPersonal)
        : base(key, description, range, isPersonal)
    {
        this.owner = owner;
        this.limit = limit;
        Default = own = agreed = announced = known = limit(defaultValue);
    }

    /// <summary>
    /// The value that counts. In a party this is the host's, for a setting of a lobby mod. Setting it
    /// changes the player's own value, which is the one that is saved. The host's counts as soon as the
    /// others know it, but not during a song. For a guest it does nothing: he keeps the value he had.
    /// A number outside of the limits is moved to the nearest limit.
    /// </summary>
    public T Value
    {
        get => isAgreed ? agreed : own;
        set
        {
            if (IsFromHost || owner.IsFollowing) return;
            var allowed = limit(value);
            if (EqualityComparer<T>.Default.Equals(allowed, own)) return;
            own = allowed;
            owner.MarkChanged();
            Announce();
        }
    }

    /// <summary>
    /// The player's own value, which is another one than <see cref="Value"/> only in a party. Keys that
    /// change a setting step by step start from here: <c>speed.Value = speed.Own + 0.25f</c>. Else two
    /// steps of the host are one until the others know the first.
    /// </summary>
    public T Own => own;

    /// <summary>The value until the player changes it.</summary>
    public T Default { get; }

    /// <summary>Smallest value: a <typeparamref name="T"/>, or null if there is no limit.</summary>
    public object? Min { get; internal init; }

    /// <summary>Largest value: a <typeparamref name="T"/>, or null if there is no limit.</summary>
    public object? Max { get; internal init; }

    /// <summary>
    /// Raised after the value that counts changed, with the new value. While a lobby mod is switched
    /// off it waits, and is raised once before <see cref="Mod.OnActivated"/> if the value is another one.
    /// If a party is the reason and not the player, settings the handler changes stay as they are.
    /// </summary>
    public event Action<T>? Changed;

    /// <inheritdoc/>
    public override string Text => SettingText.Format(own);

    /// <inheritdoc/>
    public override string DefaultText => SettingText.Format(Default);

    /// <inheritdoc/>
    public override void Reset() => Value = Default;

    /// <summary>The value that counts.</summary>
    /// <param name="setting">The setting.</param>
    public static implicit operator T(Setting<T> setting) => setting.Value;

    /// <inheritdoc/>
    public override string ToString() => Words(Value);

    static string Words(T value) => Convert.ToString(value, CultureInfo.InvariantCulture) ?? "";

    internal override SettingKind Kind =>
        typeof(T) == typeof(bool) ? SettingKind.Switch
        : typeof(T).IsEnum ? SettingKind.Choice
        : Min is not null && Max is not null ? SettingKind.Range
        : SettingKind.Free;

    static readonly T[] AllChoices = typeof(T).IsEnum
        ? [.. Enum.GetValuesAsUnderlyingType(typeof(T)).Cast<object>().Select(static choice => (T)Enum.ToObject(typeof(T), choice)).Distinct()] : [];

    internal override IReadOnlyList<string> Choices => [.. AllChoices.Select(Words)];

    internal override (double Min, double Max, double Step, int Digits) Scale => NumberSteps.Scale(Min!, Max!);

    internal override double Get(bool isCounting)
    {
        var value = isCounting ? Value : own;
        return Kind switch
        {
            SettingKind.Switch => (bool)(object)value ? 1 : 0,
            SettingKind.Choice => Array.IndexOf(AllChoices, value),
            SettingKind.Range => Convert.ToDouble(value, CultureInfo.InvariantCulture),
            _ => 0,
        };
    }

    internal override void Set(double value) => Value = Kind switch
    {
        SettingKind.Switch => (T)(object)(value != 0),
        SettingKind.Choice => AllChoices[(int)value],
        SettingKind.Range => (T)NumberSteps.Round(value, Min!, Max!),
        _ => own,
    };

    internal override bool Load(string text)
    {
        if (!SettingText.TryParse(text, typeof(T), out object? parsed)) return false;
        own = limit((T)parsed);
        return EqualityComparer<T>.Default.Equals(own, (T)parsed);
    }

    internal override bool IsShared => !IsPersonal && typeof(T) != typeof(string);

    internal override string Shape =>
        $"{Key} {typeof(T)} {SharedDefault} {Range} {(typeof(T).IsEnum ? string.Join(' ', Enum.GetNames(typeof(T)).Select(static name => $"{name}={Shared((T)Enum.Parse(typeof(T), name))}")) : "")}";

    internal override string SharedText => Shared(own);

    internal override string SharedDefault => Shared(Default);

    /// <summary>As in the file, but the number of an enum value, because names can have letters Steam does not take.</summary>
    static string Shared(T value) => value is Enum choice ? choice.ToString("D") : SettingText.Format(value);

    internal override bool Accepts(string text) =>
        SettingText.TryParse(text, typeof(T), out object? parsed) && (T)parsed is var value
        && EqualityComparer<T>.Default.Equals(limit(value), value)
        && Shared(value) == text
        && value switch
        {
            float number => float.IsFinite(number),
            double number => double.IsFinite(number),
            // .NET writes a number if there is no name for all of the value.
            Enum choice => !(choice.ToString() is ['-' or (>= '0' and <= '9'), ..]),
            _ => true,
        };

    internal override void Agree(string? text, bool fromHost)
    {
        isAgreed = text is not null;
        IsFromHost = isAgreed && fromHost;
        if (isAgreed) agreed = SettingText.TryParse(text!, typeof(T), out object? parsed) ? limit((T)parsed) : Default;
    }

    internal override bool IsWaiting => isAgreed && !IsFromHost && !EqualityComparer<T>.Default.Equals(own, agreed);

    internal override string OwnValue => Words(own);

    internal override void StartAnnouncing() => (announced, known) = (Value, own);

    internal override void Announce()
    {
        if (owner.IsResting) return;
        var value = Value;
        bool isOwn = EqualityComparer<T>.Default.Equals(value, own), isChosen = isOwn && !EqualityComparer<T>.Default.Equals(own, known);
        if (isOwn) known = own;
        if (EqualityComparer<T>.Default.Equals(value, announced)) return;
        announced = value;
        owner.IsFollowing = !isChosen;
        try
        {
            Changed?.Invoke(value);
        }
        finally
        {
            owner.IsFollowing = false;
        }
    }
}
