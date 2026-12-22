using System.Collections.Generic;
using Patchbay.Interop;
using RebirthClient.Menu;
using UnityEngine;

class Glow : MonoBehaviour //~ PB2012
{
    int frames;

    void Update() => frames++;
}

class BrightGlow : Glow { }

class FancyPage : Page //~ PB2012
{
    public int Entries() => 3;
}

enum Phase { Start, End }

class Entry { }

static class OwnTypes
{
    static void Fine(GameObject target, MenuManager menu)
    {
        target.AddComponent<MonoBehaviour>();
        menu.Map(3);
        menu.Map(menu);
        new Il2CppSystem.Collections.Generic.List_1<MenuManager>().Add(menu);
        new List<Entry>().Add(new());
        new Dictionary<Phase, FancyPage>().Clear();
        Own<Entry>(target);
        target.Is<MenuManager>();
        target.Cast<Il2CppArray<int>>();
        Il2CppObject.Box(3)!.Unbox<int>();
        // It is such an object already.
        Il2CppObject.Box(new FancyPage());
    }

    // Which types it gets is not looked up.
    static void Own<T>(GameObject target) => target.AddComponent<T>();

    static void Components(GameObject target)
    {
        target.AddComponent<Glow>(); //~ PB2011
        target.AddComponent<BrightGlow>(); //~ PB2011
        target.AddComponent<Glow>();
    }

    static void Values(MenuManager menu)
    {
        menu.Map(Phase.End); //~ PB2011
        menu.Map(new List<Entry>()); //~ PB2011
    }

    static void Lists()
    {
        var list = new Il2CppSystem.Collections.Generic.List_1<Entry>(); //~ PB2011
        list.Add(new Entry());
        new Il2CppArray<FancyPage>(3).ToArray(); //~ PB2011
    }

    static void Objects(Il2CppObject something)
    {
        something.Is<Glow>(); //~ PB2011
        something.As<Glow>(); //~ PB2011
        something.Cast<FancyPage>(); //~ PB2011
        something.Unbox<FancyPage>(); //~ PB2011
        something.Unbox<Phase>(); //~ PB2011
        something.As<Il2CppArray<FancyPage>>(); //~ PB2011
        Il2CppObject.Box(Phase.Start); //~ PB2011
        Il2CppObject.Box(new Entry()); //~ PB2011
    }
}
