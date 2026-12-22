using System.Globalization;
using System.Text;

namespace Patchbay.Internal;

/// <summary>
/// Text of mods and players for the game's labels. Those obey tags such as <c>&lt;size=900&gt;</c>
/// and turn <c>\u003C</c> into a letter first, so both are broken up with an invisible letter.
/// </summary>
internal static class PlainText
{
    const char Invisible = '\u2060';

    /// <summary>Text in one line that is not longer than the limit.</summary>
    public static string Line(string text, int limit) => Defused(string.Join(' ', Cleaned(text).Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries)), limit);

    /// <summary>Text that keeps its line breaks.</summary>
    public static string Block(string text, int limit) => Defused(Cleaned(text).Trim(), limit);

    /// <summary>Without letters that cannot be seen but change what others look like, such as those that turn the direction of writing.</summary>
    static string Cleaned(string text) =>
        string.Concat(text.ReplaceLineEndings("\n").EnumerateRunes().Where(static letter =>
            letter.Value is '\n' or '\t' || Rune.GetUnicodeCategory(letter) is not (UnicodeCategory.Control or UnicodeCategory.Format)));

    static string Defused(string text, int limit)
    {
        var letters = new StringInfo(text);
        if (letters.LengthInTextElements > limit) text = letters.SubstringByTextElements(0, limit - 1).TrimEnd() + "...";
        return text.Replace("<", $"<{Invisible}").Replace("\\", $"\\{Invisible}");
    }
}
