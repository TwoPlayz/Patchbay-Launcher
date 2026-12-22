namespace Patchbay.Internal;

internal static class ModsMenu
{
    public static void Start()
    {
        new ModLog("menu").Info($"{ModCatalog.All.Count} mods");
        throw new InvalidOperationException("The menu does not fit.");
    }
}
