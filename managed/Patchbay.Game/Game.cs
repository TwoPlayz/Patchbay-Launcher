using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// The game in a few friendly events and calls, so that a mod does not need to know how the game
/// works inside and survives most updates of the game.
/// </summary>
/// <remarks>
/// Everything here is used on the main thread. Handlers belong to the mod that added them: they are
/// removed when it is switched off, they rest while a lobby mod is off in the current party, and a
/// handler that keeps failing is removed. If an update of the game breaks one of the groups, only
/// that one stops working: its <c>IsAvailable</c> is false, its events are never raised and its
/// calls do nothing. Nothing here throws because of that.
/// </remarks>
/// <example>
/// <code>
/// protected override void OnLoad()
/// {
///     Game.Songs.Started += song => Log.Info($"{song.Artist} - {song.Title}");
///     Game.Songs.Finished += result =>
///     {
///         if (result.Completed) Game.UI.Toast("Well done", $"{result.Score.Points} points");
///     };
/// }
/// </code>
/// </example>
public static partial class Game
{
    /// <summary>
    /// Once per session, as soon as the player can use the menu: the game has loaded and
    /// "Press Any Button" is over. A handler that is added later is called in the next frame.
    /// </summary>
    public static event Action Ready { add => Menus.Group.Listen(Menus.Ready, value); remove => Menus.Ready.Remove(value); }
}
