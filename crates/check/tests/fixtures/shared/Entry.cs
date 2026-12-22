using System.Reflection;
using Patchbay;

// The old build in tests/support/game.rs.
[assembly: AssemblyMetadata("Patchbay.Build", "aaaaaaaaaaaa-111111111111")]

namespace Shared;

public sealed class Entry : Mod
{
    protected override void OnLoad() => Log.Info("loaded");
}
