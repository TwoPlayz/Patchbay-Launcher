using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay;

/// <summary>A page of the game's menus.</summary>
/// <param name="Name">The game's name for it, such as <c>MainMenu</c> or <c>SettingsMenu</c>.</param>
/// <param name="Config">The game's own <c>PageConfig</c>: <c>page.Config.Cast&lt;PageConfig&gt;()</c>.</param>
public sealed record MenuPage(string Name, Il2CppObject Config);

public static partial class Game
{
    /// <summary>
    /// The game's menus. The game builds them again after every song, so never keep objects of the
    /// menu for longer.
    /// </summary>
    public static class Menu
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => PageWatch.Group.IsAvailable;

        /// <summary>
        /// Whether the player is in the main menu or a page behind it. False while loading, at "Press
        /// Any Button", in a song, at its results, and between the songs of a tour.
        /// </summary>
        public static bool IsOpen => IsAvailable && Menus.IsOpen;

        /// <summary>The page that is shown, also during a song, or null.</summary>
        public static MenuPage? Page => IsAvailable ? PageWatch.Current : null;

        /// <summary>
        /// The main menu was built and can be used: at the start, and whenever the player comes back
        /// from songs. This is the moment to add something to it. Between the songs of a tour the
        /// player stays outside of it.
        /// </summary>
        public static event Action Opened { add => PageWatch.Group.Listen(Menus.Opened, value); remove => Menus.Opened.Remove(value); }

        /// <summary>Another page is shown, in the menu or during a song.</summary>
        public static event Action<MenuPage> PageChanged { add => PageWatch.Group.Listen(PageWatch.Changed, value); remove => PageWatch.Changed.Remove(value); }
    }
}
