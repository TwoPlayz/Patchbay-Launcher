using Gilzoide.FlexUi;
using RebirthClient.Common.Menu;
using RebirthClient.Common.Menu.Pages;
using RebirthClient.Menu.MainMenu;
using RebirthClient.Menu.SettingsMenu;
using UnityEngine;

namespace Patchbay.Internal;

/// <summary>
/// The page behind the entry "Mods": a copy of the game's settings page, with all mods on the left
/// and the chosen one on the right. It works with everything the game's own pages work with.
/// </summary>
internal sealed class ModsPage
{
    /// <summary>Seconds between two looks for what has changed.</summary>
    const float Pause = 0.25f;
    const float ListWidth = 435, ListPadding = 10, IconSize = 46;

    /// <summary>The one of this scene. The game builds all pages again when it changes the scene.</summary>
    static ModsPage? current;
    static float sinceLook;

    readonly PageManager pages;
    readonly Page page;
    readonly PageRows rows;
    readonly PageSection list;
    readonly Dictionary<string, PageSection> details = [];
    string[] listed = [];
    string? shown;

    [Before(typeof(PageManager), nameof(PageManager.Awake))]
    static void Build(PageManager self)
    {
        // Other scenes have pages as well, but not these.
        if (self.GetComponentInChildren<MainMenu>(true) == null || self.GetComponentInChildren<SettingsMenu>(true) is not { } settings || settings == null) return;
        current = null;
        current = new ModsPage(self, settings);
    }

    ModsPage(PageManager pages, SettingsMenu settings)
    {
        this.pages = pages;
        // It is not active, so nothing in the copy starts before the page is opened for the first time.
        var copy = UnityEngine.Object.Instantiate(settings.gameObject, settings.transform.parent);
        copy.name = "Mods";
        // Among the pages. At the end it would cover the messages, which come after them.
        copy.transform.SetSiblingIndex(settings.transform.GetSiblingIndex() + 1);
        var menu = copy.GetComponent<SettingsMenu>();
        var general = menu._generalSettingsTab;
        foreach (var other in (GameObject[])[menu._audioSettingsTab, menu._graphicsSettingsTab, menu._accountSettingsTab, menu._creditsTab])
            if (other != null) UnityEngine.Object.DestroyImmediate(other);
        var sidebar = copy.transform.Find("SafeZone/Sidebar");
        var entries = sidebar.GetComponent<NavGroup>();
        UnityEngine.Object.DestroyImmediate(menu);

        page = copy.GetComponent<Page>();
        page.PageConfig = UnityEngine.Object.Instantiate(page.PageConfig);
        page.PageConfig.name = "Mods";
        // Else the game would look for this page after a song and fail, because it is not there yet.
        page.PageConfig.IgnoreWhenSaving = true;

        rows = new PageRows(copy.transform, sidebar.GetChild(0).gameObject, general);
        list = rows.NewSection(sidebar.parent, "Mods");
        var place = list.Object.GetComponent<RectTransform>();
        (place.anchorMin, place.anchorMax) = (Vector2.zero, new Vector2(0, 1));
        (place.offsetMin, place.offsetMax) = (Vector2.zero, new Vector2(ListWidth, 0));
        (list.Layout.PaddingLeft, list.Layout.PaddingRight) = (ListPadding, ListPadding);
        list.Group.SelectOnStart = true;
        (list.Group._onRed, list.Group._onRedKey) = (entries._onRed, entries._onRedKey);
        (list.Group.HideStandardNavbarEntries, list.Group.NavbarGreenKey) = (entries.HideStandardNavbarEntries, entries.NavbarGreenKey);
        list.SetTitle("Mods");
        _ = Icons.ShowOwn(list.Icon, ModsMenu.Icon);
        list.Follow(() => list.SetSubtitle(ModsText.Summary(ModCatalog.All)));
        UnityEngine.Object.DestroyImmediate(sidebar.gameObject);
    }

    /// <summary>Called by the entry in the main menu.</summary>
    public static void Open()
    {
        if (Menus.Current is not { } menus || menus.DialogManager.IsDialogOpen || menus.PageManager.Transitioning) return;
        if (current is not { } mods || mods.pages != menus.PageManager)
        {
            Game.UI.Message("Mods", "This page cannot be shown in this version of the game. Change your mods in Patchbay.");
            return;
        }
        mods.Refresh();
        mods.pages.PushPage(mods.page.PageConfig);
    }

    /// <summary>Called every frame.</summary>
    public static void Frame()
    {
        sinceLook += Time.unscaledDeltaTime;
        if (sinceLook < Pause || current is not { } mods || mods.page == null || !mods.page.isActiveAndEnabled) return;
        sinceLook = 0;
        mods.Refresh();
    }

    /// <summary>A party or another mod brought new ones.</summary>
    public static void ModsChanged()
    {
        if (current is not { } mods || mods.page == null) return;
        foreach (var (id, section) in mods.details.ToArray())
        {
            if (id == mods.shown && Find(id) is { } mod)
            {
                mods.Fill(section, mod);
                continue;
            }
            mods.details.Remove(id);
            UnityEngine.Object.DestroyImmediate(section.Object);
        }
        mods.Refresh();
    }

    static ModReport? Find(string id) => ModCatalog.All.FirstOrDefault(mod => mod.Info.Id == id);

    void Refresh()
    {
        // By name, so that a mod stays where it is when others come.
        var mods = ModCatalog.All.OrderBy(static mod => mod.Info.Name, StringComparer.OrdinalIgnoreCase).ThenBy(static mod => mod.Info.Id, StringComparer.Ordinal).ToList();
        if (!mods.Select(static mod => mod.Info.Id).SequenceEqual(listed)) FillList(mods);
        list.Refresh();
        if (shown is not null && details.TryGetValue(shown, out var section)) section.Refresh();
    }

    void FillList(List<ModReport> mods)
    {
        listed = [.. mods.Select(static mod => mod.Info.Id)];
        list.Clear();
        list.Follow(() => list.SetSubtitle(ModsText.Summary(ModCatalog.All)));
        foreach (string id in listed)
        {
            var entry = rows.AddEntry(list, () => Find(id) is { } mod ? ModsText.Entry(mod) : "", () => Enter(id), () => Show(id));
            _ = Icons.Show(rows.AddIcon(entry, IconSize), Find(id)!.Icon);
        }
        rows.AddText(list, static () => "<size=75%><alpha=#A0>Scores with mods are saved here, but not uploaded.");
        list.Rebuilt();
        if (shown is null || !listed.Contains(shown)) Show(listed.FirstOrDefault());
    }

    /// <summary>On the right, while the list still has the focus.</summary>
    void Show(string? id)
    {
        if (id == shown && id is not null) return;
        if (shown is not null && details.TryGetValue(shown, out var before)) before.Object.SetActive(false);
        shown = id;
        if (id is null || Find(id) is not { } mod) return;
        if (!details.TryGetValue(id, out var section))
        {
            details.Add(id, section = rows.NewSection(rows.Panel, mod.Info.Name));
            // What the mod does is above the first row that can be chosen, and has to be in view again when that one is.
            if (section.Object.GetComponentInChildren<NavScroller>(true) is { } scroller && scroller != null) scroller._scrollToSelectionCenter = true;
            section.OnBack(() =>
            {
                list.Group.Focus();
                page.PlayBackSound();
            });
            Fill(section, mod);
        }
        section.Object.SetActive(true);
        section.Refresh();
    }

    void Enter(string id)
    {
        Show(id);
        if (details.TryGetValue(id, out var section) && !section.Group.IsEmpty) section.Group.Focus();
    }

    void Fill(PageSection section, ModReport mod)
    {
        string id = mod.Info.Id;
        bool hadFocus = section.Group.Focused;
        section.Clear();
        section.SetTitle(ModsText.Name(mod));
        section.Follow(() => section.SetSubtitle(Find(id) is { } mod ? ModsText.Subtitle(mod) : ""));
        _ = Icons.Show(section.Icon, mod.Icon);

        // Mods are switched on and off in the launcher only.
        if (mod.Info.Description.Length > 0) rows.AddText(section, () => ModsText.Description(mod));
        rows.AddText(section, () => ModsText.Details(mod));
        if (mod.Host is not { } host) { Done(canFocus: false); return; }
        if (host.Settings.All is { Count: > 0 } settings)
        {
            rows.AddHeader(section, "Settings");
            foreach (var setting in settings) AddSetting(section, host, setting);
            rows.AddButton(section, static () => "Default settings", () =>
            {
                foreach (var setting in settings) Change(host, setting, static setting => setting.Reset());
            });
        }
        foreach (var (label, press) in host.Settings.Buttons)
            rows.AddButton(section, () => PlainText.Line(label, 60), () => ModScope.Run(host.Log, $"The button \"{label}\"", press), () => host.Log.IsSuspended);
        Done(canFocus: host.Settings.All.Count + host.Settings.Buttons.Count > 0);

        void Done(bool canFocus)
        {
            section.Rebuilt();
            if (hadFocus) (canFocus ? section.Group : list.Group).Focus();
        }
    }

    void AddSetting(PageSection section, ModHost host, Setting setting)
    {
        string Label() => ModsText.Label(setting);
        bool IsFixed() => setting.IsFromHost;
        double Value() => setting.Get(isCounting: setting.IsFromHost);
        void Set(double value) => Change(host, setting, setting => setting.Set(value));

        switch (setting.Kind)
        {
            case SettingKind.Switch:
                rows.AddToggle(section, Label, () => Value() != 0, IsFixed, on => Set(on ? 1 : 0));
                break;
            case SettingKind.Choice when setting.Choices.Count > 0:
                rows.AddCarousel(section, Label, [.. setting.Choices.Select(ModsText.Choice)], () => (int)Value(), IsFixed, index => Set(index));
                break;
            case SettingKind.Range when setting.Scale.Step > 0:
                rows.AddSlider(section, Label, setting.Scale, Value, IsFixed, Set);
                break;
            default:
                rows.AddText(section, () => ModsText.Free(setting));
                break;
        }
    }

    /// <summary>The mod hears about the change, and what it does then may fail. What the host decides stays as it is.</summary>
    static void Change(ModHost host, Setting setting, Action<Setting> change)
    {
        if (!setting.IsFromHost) ModScope.Run(host.Log, "Changing a setting", () => change(setting));
    }
}
