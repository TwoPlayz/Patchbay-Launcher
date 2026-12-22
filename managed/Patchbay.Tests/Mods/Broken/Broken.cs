using Game;
using Patchbay;

namespace Broken;

/// <summary>A mod with two mistakes in its patches. Its third patch must not take effect.</summary>
public sealed class BrokenMod : Mod;

static class Patches
{
    [After(typeof(Player), "Finnish")]
    static void Typo() { }

    [After(typeof(Player), "Finish")]
    static void Wrong(string score) => Log.Info(score);

    [Before(typeof(Player), "Finish")]
    static void Fine(ref int score) => score = -1;
}
