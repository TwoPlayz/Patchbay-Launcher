// What an update of the game breaks. `//~` marks the line a problem is expected at.
// side: lobby
using RebirthClient.Menu;
using RebirthCommon.Engine;

static class References
{
    static void Same(MenuManager menu)
    {
        menu.Title = menu.Title + menu.Open("songs");
        menu.depth = MenuManager.Count();
        menu.Select(3);
        menu.Select("three");
        menu.Current(new(default));
        new Band().AddScore(3, true);
    }

    static object Moved() => typeof(StarCounter); //~ PB2001

    static void Changed(Band band)
    {
        band.IsPerfect(); //~ PB2002
        band.Find(3); //~ PB2003
        band.combo = 3; //~ PB2006
        band.Average(); //~ PB2008
        var place = band.Where(); //~ PB2007 PB2007
        Point point = default;
        point.x = 4; //~ PB2006
        point.y = 4;
    }

    // Nothing calls it, but it is in the DLL.
    static bool Unused(Band band) => band.IsPerfect();
}
