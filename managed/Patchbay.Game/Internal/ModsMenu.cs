using Gilzoide.FlexUi;
using Gilzoide.FlexUi.Yoga;
using RebirthClient.Common.Localization;
using RebirthClient.Common.Menu;
using RebirthClient.Menu.MainMenu;
using UnityEngine;
using UnityEngine.Events;
using UnityEngine.UI;

namespace Patchbay.Internal;

/// <summary>The entry "Mods" in the main menu, and toasts about mods.</summary>
internal static class ModsMenu
{
    static readonly GameGroup Group = new("The Mods page", static () => [typeof(ModsMenu), typeof(ModsPage), typeof(PageSection), typeof(PageRows), typeof(Icons), typeof(Pictures)], static () => ModsPage.Frame(), Menus.Group);

    /// <summary>Files in the folder "Pictures": a box, and a case with "MODS" on it.</summary>
    public const string Icon = "mods-icon.png", Picture = "mods-picture.png";

    /// <summary>Mods the player was told about because they are off.</summary>
    static readonly HashSet<string> Off = [];

    /// <summary>Called by the runtime when all mods are loaded.</summary>
    public static void Start()
    {
        // Now and not when a mod asks for the first time: that may be in the middle of a song, whose start would be missed, or of a toast.
        foreach (var group in (GameGroup[])[Group, PageWatch.Group, SongWatch.Group, ScoreWatch.Group, NoteWatch.Group, HighwayPaint.Group, Messages.Group, WaitPage.Group, Suggestions.Group, PartyMenu.Group]) _ = group.IsAvailable;
        if (ModsText.Failures(ModCatalog.All) is { } failures) Game.UI.Toast(failures.Title, failures.Text);
        PartyStatus.Changed += PartyChanged;
        PartyOffers.Changed += static () =>
        {
            if (PartyMenu.Group.IsAvailable) PartyMenu.OfferChanged();
        };
        ModCatalog.Changed += static () =>
        {
            if (Group.IsAvailable) ModsPage.ModsChanged();
        };
    }

    static void PartyChanged()
    {
        foreach (var problem in PartyStatus.Problems)
            if (Off.Add(problem.Mod)) Game.UI.Toast("Mods", problem.Text);
        foreach (var mod in ModCatalog.All)
            if (mod.State == ModState.Running && Off.Remove(mod.Info.Id)) Game.UI.Toast("Mods", $"{mod.Info.Name} is on again");
    }

    [After(typeof(MainMenu), nameof(MainMenu.Awake))]
    static void AddEntry(MainMenu self)
    {
        var list = self._mainSubMenu.transform;
        var entries = new List<AsyncButtonNavigatable>();
        for (int i = 0; i < list.childCount; i++)
            // The button for parties is of another kind, because it asks for more than a press.
            if (list.GetChild(i).GetComponent<AsyncButtonNavigatable>() is { } found && !found.Is<PremiumButtonNavigatable>()) entries.Add(found);
        if (entries is not [.., var model, var last]) return;

        var entry = UnityEngine.Object.Instantiate(model, list);
        entry.name = "Mods";
        entry.transform.SetSiblingIndex(last.transform.GetSiblingIndex());
        entry.SetLocked(false);
        entry.GetComponentInChildren<LocalizeText>(true).SetTextDirectly("Mods");
        entry._onSubmitAsync = new UnityEvent_1<AsyncButtonNavigatable.Context>();
        entry.AddOnSubmitAsyncListener((Action<AsyncButtonNavigatable.Context>)(_ => ModsPage.Open()));
        entry._onSelected = new UnityEvent();
        if (Preview(self, model) is { } preview) entry.AddOnSelectedListener((Action)(() => self.ShowPreview(preview)));
        MakeRoom(list);
    }

    /// <summary>What is beside the list is a copy too, with other words and pictures.</summary>
    static CanvasGroup? Preview(MainMenu menu, AsyncButtonNavigatable model)
    {
        var shown = model._onSelected.m_PersistentCalls.m_Calls;
        if (shown.Count == 0 || shown[0].arguments.unityObjectArgument?.As<CanvasGroup>() is not { } original) return null;
        var preview = UnityEngine.Object.Instantiate(original, original.transform.parent);
        preview.name = "Mods Preview";
        preview.gameObject.SetActive(false);
        var texts = preview.GetComponentsInChildren<LocalizeText>(true);
        if (texts.Length != 2) return null;
        texts[0].SetTextDirectly("Mods");
        texts[1].SetTextDirectly("See your mods and change their settings.");
        foreach (var (place, picture) in ((string, string)[])[("Image", Picture), ("Text BG/Top Title/Icon", Icon)])
            if (preview.transform.Find(place) is { } found && found != null && found.GetComponent<Image>() is { } image && image != null) _ = Icons.ShowOwn(image, picture);
        menu._allPreviews = menu._allPreviews.Append(preview).ToArray();
        return preview;
    }

    /// <summary>All entries together take as much room as there was without the new one.</summary>
    static void MakeRoom(Transform list)
    {
        const float Gap = 12;
        int count = list.childCount;
        var column = list.GetComponent<FlexLayout>();
        if (column == null || list.GetChild(0).GetComponent<FlexLayout>()?.Height is not { Unit: Unit.Point, Value: var height }) return;
        float room = (count - 1) * (height + column.GapRow) - column.GapRow;
        column.GapRow = Gap;
        for (int i = 0; i < count; i++)
            if (list.GetChild(i).GetComponent<FlexLayout>() is { } row) row.Height = (room - (count - 1) * Gap) / count;
    }
}
