using System;
using Patchbay;
using Patchbay.Interop;
using RebirthClient.Menu;

static class Good
{
    [Before(typeof(MenuManager), nameof(MenuManager.Update))]
    static void Watch(MenuManager self) => self.Select(1);

    [Before(typeof(MenuManager), nameof(MenuManager.Open))]
    static Flow Skip(ref string page, ref bool result) => page.Length == 0 ? Flow.Skip : Flow.Continue;

    [Before(typeof(MenuManager), "Select", typeof(int))]
    static void Number(int index) => Console.WriteLine(index);

    [Before(typeof(MenuManager), "Select", typeof(string))]
    static Flow Name(ref string name) => Flow.Continue;

    [After(typeof(MenuManager), "Layout")]
    static void Layout(float width, ref int rows) => rows++;

    [After(typeof(MenuManager), "Current")]
    static void Current(Page fallback, Page result, Il2CppObject self) => result.Show();

    [After(typeof(MenuManager), "get_Title")]
    [After(typeof(MenuManager), ".ctor")]
    static void Two() => Console.WriteLine();

    [Replace(typeof(MenuManager), "Open")]
    static bool Open(MenuManager self, string page, Original<bool> original) => original.Invoke();

    [Replace(typeof(MenuManager), "Update")]
    static void Update(Original original) => original.Invoke();

    [Before(typeof(MenuManager), "Open")]
    static void Trimmed(string page)
    {
        var trimmed = page;
        trimmed += "!";
        Console.WriteLine(trimmed);
    }

    [Before(typeof(MenuManager), "Update")]
    static void Self(MenuManager self)
    {
        self = new();
        self.Update();
    }

    // Nobody else uses the values of a method that never runs.
    [Replace(typeof(MenuManager), "Select", typeof(int))]
    static void Select(MenuManager self, int index)
    {
        index = Math.Max(index, 0);
        self.depth = index;
    }

    [After(typeof(MenuManager), "Layout")]
    static void NarrowRows(int rows, ref float width) => width = rows;

    [Before(typeof(MenuManager), "Restore")]
    static void Changed(ref PageState state)
    {
        state.entries += 1;
        state.title = "mine";
    }

    [After(typeof(MenuManager), "Remember")]
    static void OnlyRead(MenuManager self, PageState result)
    {
        self.depth = result.entries;
        self.Title = result.title;
        new PageState().entries = result.entries;
    }
}

static class Copies
{
    [Before(typeof(MenuManager), "Open")]
    static void Text(string page)
    {
        page = page.Trim(); //~ PB3018
        Console.WriteLine(page);
    }

    [Before(typeof(MenuManager), "Select", typeof(int))]
    static void Twice(MenuManager self, int index)
    {
        index++; //~ PB3018
        if (index > 9) index = 0;
        Console.WriteLine(index);
    }

    [After(typeof(MenuManager), "Open")]
    static void Result(bool result)
    {
        result = true; //~ PB3018
        Console.WriteLine(result);
    }

    [After(typeof(MenuManager), "Layout")]
    static void Late(float width, int rows)
    {
        width *= 2; //~ PB3018
        rows = int.Parse("3"); //~ PB3018
        Console.WriteLine(width + rows);
    }

    [Before(typeof(MenuManager), "Resize")]
    static void Methods(Size to, Size from)
    {
        to.Longest = 4; //~ PB3018
        from = new(3, 4); //~ PB3018
        Console.WriteLine(to.width + from.height);
    }

    [Before(typeof(MenuManager), "Resize")]
    static void Fields(Size to, Size from)
    {
        to.width = 4; //~ PB3018
        from = default; //~ PB3018
        Console.WriteLine(to.width + from.height);
    }

    // Such a struct is a class in C#, but a copy all the same.
    [Before(typeof(MenuManager), "Restore")]
    static void State(PageState state)
    {
        state.entries += 1; //~ PB3018
        if (state.entries > 9) state.title = null;
        Console.WriteLine(state.title);
    }

    [After(typeof(MenuManager), "Remember")]
    static void StateAsResult(PageState result) => result.entries *= 2; //~ PB3018

    [Replace(typeof(MenuManager), "Open")]
    static bool WithOriginal(string page, Original<bool> original)
    {
        page = "songs"; //~ PB3018
        return original.Invoke() && page.Length > 0;
    }
}

static class Bad
{
    [Before(typeof(MenuManager), "Updat")] //~ PB3001
    static void Typo() => Console.WriteLine();

    [Before(typeof(MenuManager), "Title")] //~ PB3001
    static void Property() => Console.WriteLine();

    [Before(typeof(SpecialPage), "Show")] //~ PB3001
    static void Inherited() => Console.WriteLine();

    [Before(typeof(MenuManager), "Update", typeof(int))] //~ PB3001
    static void Overload() => Console.WriteLine();

    [Before(typeof(MenuManager), "get_depth")] //~ PB3001
    [Before(typeof(MenuManager), "depth")] //~ PB3001
    [Before(typeof(Size), "width")] //~ PB3001
    static void Field() => Console.WriteLine();

    [Before(typeof(MenuManager), "Select")] //~ PB3002
    static void Ambiguous() => Console.WriteLine();

    [Before(typeof(MenuManager), "IsOpen")] //~ PB3003
    static void Shared() => Console.WriteLine();

    [Before(typeof(MenuManager), "Stripped")] //~ PB3004
    static void Stripped() => Console.WriteLine();

    [Before(typeof(Page), "Draw")] //~ PB3004
    static void Abstract() => Console.WriteLine();

    [Before(typeof(IInput), "Poll")] //~ PB3004
    static void Interface() => Console.WriteLine();

    [Before(typeof(MenuManager), "Map")] //~ PB3005
    static void GenericTarget() => Console.WriteLine();

    [Before(typeof(Holder_1<>), "Put")] //~ PB3005
    static void GenericType() => Console.WriteLine();

    [Before(typeof(MenuManager), "Open")]
    static void Unknown(
        MenuManager self,
        string pag) //~ PB3006
        => Console.WriteLine();

    [Before(typeof(MenuManager), "Layout")]
    static void WrongType(int width) => Console.WriteLine(); //~ PB3007

    [Before(typeof(MenuManager), "Current")]
    static void RefToBase(ref Page fallback) => Console.WriteLine(); //~ PB3007

    [Before(typeof(MenuManager), "Open")] //~ PB3008
    static Flow NoResult() => Flow.Skip;

    [Before(typeof(MenuManager), "Open")] //~ PB3008
    static Flow ReadOnlyResult(in bool result) => Flow.Skip;

    [Before(typeof(MenuManager), "Update")] //~ PB3011
    static int BeforeReturns() => 3;

    [After(typeof(MenuManager), "Update")] //~ PB3011
    static Flow AfterReturns() => Flow.Skip;

    [Replace(typeof(MenuManager), "Open")] //~ PB3011
    static int ReplaceReturns() => 3;

    [After(typeof(MenuManager), "Update")]
    static void ResultOfNothing(int result) => Console.WriteLine(); //~ PB3012

    [After(typeof(MenuManager), "Open")]
    static void ResultType(int result) => Console.WriteLine(); //~ PB3012

    [Replace(typeof(MenuManager), "Open")]
    static bool ReplaceResult(bool result) => true; //~ PB3012

    [Before(typeof(MenuManager), "Open")]
    static void BeforeOriginal(Original<bool> original) => Console.WriteLine(); //~ PB3013

    [Replace(typeof(MenuManager), "Open")]
    static bool WrongOriginal(Original original) => true; //~ PB3013

    [Before(typeof(MenuManager), "Count")]
    static void StaticSelf(MenuManager self) => Console.WriteLine(); //~ PB3014

    [Before(typeof(MenuManager), "Update")]
    static void WrongSelf(Page self) => Console.WriteLine(); //~ PB3014

    [Before(typeof(MenuManager), "Update")]
    static void RefSelf(ref MenuManager self) => Console.WriteLine(); //~ PB3014

    [Before(typeof(string), "Trim")] //~ PB3015
    static void Dotnet() => Console.WriteLine();

    [Before(typeof(Bad), "Dotnet")] //~ PB3015
    static void Own() => Console.WriteLine();

    [Before(typeof(MenuManager), "Update")] //~ PB3016
    static void Generic<T>() => Console.WriteLine();

    [Before(null!, "Update")] //~ PB3017
    static void NoType() => Console.WriteLine();
}

class Instance
{
    [Before(typeof(MenuManager), "Update")] //~ PB3010
    void NotStatic() => Console.WriteLine();
}
