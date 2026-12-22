using RebirthClient.Common.Menu.Pages;

namespace Patchbay.Internal;

/// <summary>Sees which page of the menu is open.</summary>
internal static class PageWatch
{
    public static readonly GameGroup Group = new("Game.Menu", static () => [typeof(PageWatch)], static () => Frame(), Menus.Group);
    public static readonly HandlerList<Action<MenuPage>> Changed = new("Game.Menu.PageChanged");

    static nint last;

    static PageConfig? Config => Menus.Current?.PageManager.CurrentPageConfig;

    public static MenuPage? Current => Config is { } config ? new MenuPage(config.name, config) : null;

    static void Frame()
    {
        if (!Changed.IsUsed || Config is not { } config || config.Pointer == last) return;
        last = config.Pointer;
        Changed.Raise(new MenuPage(config.name, config), static (handler, page) => handler(page));
    }
}
