using RebirthClient;
using RebirthClient.Common.Localization;
using RebirthClient.Common.Menu.Pages;
using TMPro;
using UnityEngine;
using UnityEngine.Events;

namespace Patchbay.Internal;

/// <summary>
/// A page with a spinner for something that takes a moment. It is a copy of the one the game shows
/// while the host of a party is not ready. The player cannot do anything else meanwhile, except go
/// back, which gives up.
/// </summary>
internal sealed class WaitPage
{
    public static readonly GameGroup Group = new("Game.UI.Wait", static () => [typeof(WaitPage)], static () => Frame(), Menus.Group);

    const string Hint = "Go back to cancel.";
    const float TitleWidth = 1600;

    /// <summary>The one of this scene.</summary>
    static WaitPage? current;
    static Waiting? waiting;

    readonly PageManager pages;
    readonly Page page;
    readonly LocalizeText title, text;
    string? shownText;

    [Before(typeof(PageManager), nameof(PageManager.Awake))]
    static void Build(PageManager self)
    {
        if (self.GetComponentInChildren<WaitingForHostUnreadyScreen>(true) is not { } model || model == null) return;
        current = null;
        current = new WaitPage(self, model.gameObject);
    }

    WaitPage(PageManager pages, GameObject model)
    {
        this.pages = pages;
        // It is not active, so nothing in the copy starts before the page is opened.
        var copy = UnityEngine.Object.Instantiate(model, model.transform.parent);
        copy.name = "Please wait";
        // Among the pages, because messages and the bar at the bottom come after them.
        copy.transform.SetSiblingIndex(model.transform.GetSiblingIndex() + 1);
        UnityEngine.Object.DestroyImmediate(copy.GetComponent<WaitingForHostUnreadyScreen>());

        page = copy.GetComponent<Page>();
        page.PageConfig = UnityEngine.Object.Instantiate(page.PageConfig);
        page.PageConfig.name = "PleaseWait";
        (page.PageConfig.IgnoreWhenSaving, page.PageConfig.PreventPlayerMenuOpening) = (true, true);
        page._onRed = new UnityEvent();
        page._onRed.AddListener((Action)Back);

        LocalizeText Label(string name) => copy.transform.Find($"Screen/{name}").GetComponent<LocalizeText>();
        (title, text) = (Label("TitleText"), Label("NotReadyText"));
        var place = title.GetComponent<RectTransform>();
        place.sizeDelta = new Vector2(TitleWidth, place.sizeDelta.y);
        var letters = text.GetComponent<TMP_Text>();
        (letters.fontSizeMax, letters.fontSizeMin, letters.enableAutoSizing) = (letters.fontSize, letters.fontSize / 2, true);
        Label("HostDecisionText").SetTextDirectly(Hint);
    }

    bool IsShown => page != null && page.IsCurrentPage;

    /// <summary>Whether the page can be opened now.</summary>
    public static bool IsReady => Group.IsAvailable && waiting is null && Menus.IsOpen && current is { } mine && mine.page != null && mine.pages == Menus.Current!.PageManager;

    /// <summary>Whether the player sees the page. The game may put its own in the place of it.</summary>
    public static bool IsOpen => current is { IsShown: true };

    /// <summary>
    /// Shows the page until the work is done. Outside of the main menu, and while the page is in use
    /// already, the work is done without it. Used on the main thread.
    /// </summary>
    /// <returns>False as soon as the player goes back. The work may need a moment longer to end.</returns>
    public static async Task<bool> Run(string title, string text, Func<Waiting, Task> work)
    {
        var mine = new Waiting(title, text);
        if (IsReady) current!.Open(mine);
        var task = Start(work, mine);
        try
        {
            await Task.WhenAny(task, mine.Cancelled);
            if (mine.Cancelled.IsCompleted) return false;
            await task;
            return true;
        }
        finally
        {
            Close(mine);
        }
    }

    /// <summary>So that work that fails before its first <c>await</c> closes the page as well.</summary>
    static async Task Start(Func<Waiting, Task> work, Waiting mine) => await work(mine);

    void Open(Waiting now)
    {
        waiting = now;
        title.SetTextDirectly(PlainText.Line(now.Title, 40));
        shownText = null;
        ShowText(now);
        pages.PushPage(page.PageConfig);
    }

    void ShowText(Waiting now)
    {
        if (now.Text is var words && words != shownText) text.SetTextDirectly(PlainText.Line(shownText = words, 100));
    }

    static void Close(Waiting done)
    {
        if (waiting != done) return;
        waiting = null;
        if (current is { IsShown: true } mine) mine.pages.PopPage();
    }

    static void Back()
    {
        if (waiting is not { } now) return;
        current!.page.PlayBackSound();
        Close(now);
        now.Cancel();
    }

    static void Frame()
    {
        if (current is not { } mine || mine.page == null) return;
        if (waiting is { } now) mine.ShowText(now);
        // The game may have put a page on top of this one, and the player has come back from there.
        else if (mine.IsShown && !mine.pages.Transitioning && mine.pages.PageDepth > 1) mine.pages.PopPage();
    }
}
