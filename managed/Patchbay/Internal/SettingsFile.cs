using System.Diagnostics.CodeAnalysis;
using System.Globalization;
using System.Text;

namespace Patchbay.Internal;

/// <summary>
/// Reads and writes the part of TOML that settings need: one value per line, comments, dotted
/// keys and tables. Values stay text here, because only the mod knows their types.
/// </summary>
internal static class SettingsFile
{
    const int Limit = 1024 * 1024;

    public static bool IsKey(string key) => key.Split('.').All(static part =>
        part.Length > 0 && part.All(static letter => char.IsAsciiLetterOrDigit(letter) || letter is '_' or '-'));

    /// <exception cref="FormatException">A line is not a setting. The message names the line.</exception>
    public static Dictionary<string, string> Parse(string text)
    {
        var values = new Dictionary<string, string>();
        string table = "";
        int number = 0;
        foreach (var raw in text.AsSpan().EnumerateLines())
        {
            number++;
            var line = WithoutComment(raw).Trim();
            if (line.IsEmpty) continue;
            if (line[0] == '[')
            {
                string name = line.TrimStart('[').TrimEnd(']').Trim().ToString();
                if (line[^1] != ']' || !IsKey(name)) throw new FormatException($"Line {number} is not a valid table header.");
                table = name + ".";
                continue;
            }
            int equals = line.IndexOf('=');
            string key = equals < 0 ? "" : line[..equals].Trim().ToString().Replace("\"", "");
            if (!IsKey(key)) throw new FormatException($"Line {number} is not a setting in the form name = value.");
            var value = line[(equals + 1)..].Trim();
            if (value.IsEmpty) throw new FormatException($"Line {number} has no value.");
            if (!values.TryAdd(table + key, value.ToString())) throw new FormatException($"Line {number} sets {table + key} a second time.");
        }
        return values;
    }

    /// <summary>Cuts a comment off, but not a <c>#</c> inside of a text.</summary>
    static ReadOnlySpan<char> WithoutComment(ReadOnlySpan<char> line)
    {
        char quote = '\0';
        for (int i = 0; i < line.Length; i++)
        {
            char letter = line[i];
            if (quote == '\0' && letter == '#') return line[..i];
            if (quote == '"' && letter == '\\') i++;
            else if (letter == quote) quote = '\0';
            else if (quote == '\0' && letter is '"' or '\'') quote = letter;
        }
        return line;
    }

    /// <param name="path">The file to replace.</param>
    /// <param name="title">Whose settings these are.</param>
    /// <param name="settings">Settings with description and limits.</param>
    /// <param name="others">Values this version of the mod does not use. They are kept for another one.</param>
    public static void Write(string path, string title, IEnumerable<Setting> settings, IEnumerable<KeyValuePair<string, string>> others)
    {
        var text = new StringBuilder().Append(CultureInfo.InvariantCulture, $"# Settings of {OneLine(title)}. Change them while the game is closed.\n");
        foreach (var setting in settings)
        {
            text.Append('\n');
            if (setting.Description.Length > 0) text.Append("# ").Append(OneLine(setting.Description)).Append('\n');
            string range = setting.Range.Length > 0 ? $"{setting.Range}; " : "";
            text.Append(CultureInfo.InvariantCulture, $"# {range}default: {setting.DefaultText}\n{setting.Key} = {setting.Text}\n");
        }
        foreach (var (key, value) in others.Select(static (pair, index) => (index == 0 ? $"\n# Not used by this version.\n{pair.Key}" : pair.Key, pair.Value)))
            text.Append(CultureInfo.InvariantCulture, $"{key} = {value}\n");
        if (text.Length > Limit) throw new IOException($"The settings have more than {Limit} letters.");
        AtomicFile.Write(path, text.ToString());
    }

    static string OneLine(string text) => text.ReplaceLineEndings(" ");
}

/// <summary>Single values as TOML writes them.</summary>
internal static class SettingText
{
    public static bool Supports(Type type) => type.IsEnum || type == typeof(string)
        || Type.GetTypeCode(type) is >= System.TypeCode.Boolean and <= System.TypeCode.Double and not System.TypeCode.Char;

    public static string Format(object value) => value switch
    {
        string text => Quote(text),
        Enum choice => Quote(choice.ToString()),
        bool flag => flag ? "true" : "false",
        // TOML tells 1 and 1.0 apart, and calls the special values by other names than .NET.
        float or double => ((IFormattable)value).ToString("R", CultureInfo.InvariantCulture) switch
        {
            "Infinity" => "inf",
            "-Infinity" => "-inf",
            "NaN" => "nan",
            var number => number.AsSpan().ContainsAny('.', 'E') ? number.Replace("E", "e") : number + ".0",
        },
        IFormattable number => number.ToString(null, CultureInfo.InvariantCulture),
        _ => throw new NotSupportedException($"{value.GetType()} cannot be a setting."),
    };

    public static bool TryParse(string text, Type type, [NotNullWhen(true)] out object? value)
    {
        value = null;
        if (type == typeof(string)) value = Unquote(text);
        else if (type == typeof(bool)) value = text switch { "true" => true, "false" => false, _ => null };
        else if (type.IsEnum)
        {
            if (Enum.TryParse(type, Unquote(text) ?? text, ignoreCase: true, out object? choice)) value = choice;
        }
        else
        {
            string number = text.Replace("_", "") switch { "inf" or "+inf" => "Infinity", "-inf" => "-Infinity", "nan" => "NaN", var plain => plain };
            try
            {
                value = Convert.ChangeType(number, type, CultureInfo.InvariantCulture);
            }
            catch (Exception exception) when (exception is FormatException or OverflowException)
            {
                return false;
            }
        }
        return value is not null;
    }

    static string Quote(string text)
    {
        var quoted = new StringBuilder("\"");
        foreach (char letter in text)
        {
            quoted.Append(letter switch
            {
                '"' => "\\\"",
                '\\' => @"\\",
                '\n' => "\\n",
                '\r' => "\\r",
                '\t' => "\\t",
                < ' ' or '\x7f' => $"\\u{(int)letter:X4}",
                _ => letter.ToString(),
            });
        }
        return quoted.Append('"').ToString();
    }

    /// <summary>The text inside quotes, or null if it is not a valid TOML string.</summary>
    static string? Unquote(string text)
    {
        if (text.Length < 2 || text[0] != text[^1] || text[0] is not ('"' or '\'')) return null;
        if (text[0] == '\'') return text[1..^1];
        var plain = new StringBuilder();
        for (int i = 1; i < text.Length - 1; i++)
        {
            if (text[i] != '\\')
            {
                plain.Append(text[i]);
                continue;
            }
            char escape = text[++i];
            if (escape is 'u' or 'U')
            {
                int digits = escape == 'u' ? 4 : 8;
                if (i + digits >= text.Length - 1
                    || !uint.TryParse(text.AsSpan(i + 1, digits), NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out uint code)
                    || !Rune.TryCreate(code, out var rune)) return null;
                plain.Append(rune.ToString());
                i += digits;
                continue;
            }
            char? letter = escape switch { '"' => '"', '\\' => '\\', 'n' => '\n', 'r' => '\r', 't' => '\t', 'b' => '\b', 'f' => '\f', _ => null };
            if (letter is null) return null;
            plain.Append(letter);
        }
        return plain.ToString();
    }
}

/// <summary>Round numbers between two limits, for the sliders of a menu.</summary>
internal static class NumberSteps
{
    /// <summary>About so many steps lead from one limit to the other.</summary>
    const int Count = 20;

    /// <summary>Both limits have the type of the setting.</summary>
    public static (double Min, double Max, double Step, int Digits) Scale(object min, object max)
    {
        double least = ToDouble(min), most = ToDouble(max);
        double step = Size(most - least, isWhole: min is not (float or double));
        return (least, most, step, step == 0 ? 0 : Math.Clamp(-(int)Math.Floor(Math.Log10(step) + 1e-9), 0, 15));
    }

    /// <summary>What the player means with a place on the slider, such as 0.3 and not 0.30000000000000004.</summary>
    /// <returns>A number of the type of the limits.</returns>
    public static object Round(double value, object min, object max)
    {
        var (least, most, _, digits) = Scale(min, max);
        double number = Math.Round(value, digits);
        // A limit may have more digits, and the largest whole numbers are not exact as a double.
        return number <= least ? min : number >= most ? max : Convert.ChangeType(number, min.GetType(), CultureInfo.InvariantCulture);
    }

    /// <summary>1, 2 or 5 with some zeros.</summary>
    static double Size(double range, bool isWhole)
    {
        double exact = range / Count;
        if (!(exact > 0) || !double.IsFinite(exact)) return 0;
        double power = Math.Pow(10, Math.Floor(Math.Log10(exact)));
        double size = (exact / power) switch { < 1.5 => 1, < 3.5 => 2, < 7.5 => 5, _ => 10 } * power;
        return isWhole ? Math.Max(1, Math.Round(size)) : size;
    }

    static double ToDouble(object number) => Convert.ToDouble(number, CultureInfo.InvariantCulture);
}

/// <summary>Replaces files as a whole, so that a crash never leaves half of one behind.</summary>
internal static class AtomicFile
{
    public static void Write(string path, string text) => Write(path, Encoding.UTF8.GetBytes(text));

    public static void Write(string path, byte[] content)
    {
        string folder = Directory.CreateDirectory(Path.GetDirectoryName(path)!).FullName;
        // A random name, because every other one may be a file of the mod.
        string temporary = Path.Combine(folder, Path.GetRandomFileName() + ".new");
        try
        {
            File.WriteAllBytes(temporary, content);
            File.Move(temporary, path, overwrite: true);
        }
        finally
        {
            File.Delete(temporary);
        }
    }
}
