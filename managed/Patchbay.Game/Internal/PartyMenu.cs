using Cysharp.Threading.Tasks;
using Patchbay.Interop;
using RebirthClient.Common;
using RebirthClient.Common.Integration.Multiplayer;
using RebirthClient.Common.Localization;
using RebirthClient.Common.Menu;
using RebirthClient.Common.Menu.Dialogs;
using RebirthClient.Common.Menu.Pages;
using RebirthClient.Common.Players.Network;
using RebirthClient.Menu.CreatePartyMenu;
using RebirthClient.Menu.FriendsMenu;
using RebirthClient.Menu.MainMenu;
using RebirthClient.Menu.SettingsMenu;
using UnityEngine;
using UnityEngine.Events;
using UnityEngine.UI;

namespace Patchbay.Internal;

/// <summary>
/// The party menu: "Create party" and "Join party", and a join code on the page of the party. The
/// parties themselves and the invitations of friends are those of the game.
/// </summary>
internal static class PartyMenu
{
    public static readonly GameGroup Group = new("The Party menu", static () => [typeof(PartyMenu)], static () => Frame(), Menus.Group);

    const string JoinTitle = "Join party", Joining = "Joining the party...", Hidden = "********";
    /// <summary>Seconds.</summary>
    const float Patience = 15, NoteTime = 2.5f, Pause = 0.5f, PageTime = 1.5f;

    static ButtonNavigatable? codeRow, showRow;
    /// <summary>What the player has given up, but the game may still be doing.</summary>
    static Task? leftover;
    /// <summary>Why the server said no. The game has a message for it, which has to wait for the page to close.</summary>
    static RebirthApiClient.Core.Result? refusal;
    static bool isWaiting;
    /// <summary>What the game needs to join the party. A secret, as is the code for it.</summary>
    static string? room;
    static string? code;
    static bool isShown, isBusy;
    static float noteLeft, sinceLook;

    static SocialManager Social => GlobalVariables.Social;

    /// <summary>The game has three buttons here, one of them for parties with strangers.</summary>
    [After(typeof(CreatePartyMenu), nameof(CreatePartyMenu.Awake))]
    static void Simplify(CreatePartyMenu self)
    {
        const float Apart = 65;
        var buttons = self._loggedInState.GetComponentsInChildren<AsyncButtonNavigatable>(true);
        AsyncButtonNavigatable? Find(string name) => buttons.FirstOrDefault(button => button.name == name);
        if (Find("CreateOpenParty") is not { } open || Find("CreatePrivateParty") is not { } create || Find("SearchOpenParty") is not { } join) return;
        open.gameObject.SetActive(false);
        Use(create, "Create party", Apart, static () => _ = Create());
        Use(join, JoinTitle, -Apart, AskForCode);
    }

    static void Use(AsyncButtonNavigatable button, string text, float height, Action press)
    {
        var place = button.GetComponent<RectTransform>();
        var size = place.rect.size;
        place.anchorMin = place.anchorMax = place.pivot = new Vector2(0.5f, 0.5f);
        (place.sizeDelta, place.anchoredPosition) = (size, new Vector2(0, height));
        button.GetComponentInChildren<LocalizeText>(true).SetTextDirectly(text);
        button._onSubmitAsync = new UnityEvent_1<AsyncButtonNavigatable.Context>();
        button.AddOnSubmitAsyncListener((Action<AsyncButtonNavigatable.Context>)(_ => press()));
    }

    /// <summary>Whoever is in a party already sees it at once.</summary>
    [Before(typeof(MainMenu), nameof(MainMenu.PushPartyMenu))]
    static Flow OpenParty() => Social.IsInRoom && CreatePartyMenu.IsInPrivateParty() && Open<CreatePrivateParty>() ? Flow.Skip : Flow.Continue;

    static bool Open<T>() where T : Component
    {
        if (Menus.Current?.PageManager is not { } pages || pages.GetComponentInChildren<T>(true) is not { } found || found == null) return false;
        pages.PushPage(found.GetComponent<Page>().PageConfig);
        return true;
    }

    static Task Create() => Work("Create party", "Creating the party...", async waiting =>
        Social.IsInRoom || await Finish(stop => Social.EnsureRoom(stop), waiting) ? null : "The game could not create a party. Check that you are online and signed in.");

    /// <summary>
    /// Shows that something is going on with a party until it is done, and its page then. The player can
    /// go back instead. Only one thing at a time.
    /// </summary>
    /// <param name="title">What the player wants.</param>
    /// <param name="text">What is done first.</param>
    /// <param name="work">Results in what went wrong, or null.</param>
    static async Task Work(string title, string text, Func<Waiting, Task<string?>> work)
    {
        if (isBusy) return;
        isBusy = true;
        try
        {
            string? problem = null;
            refusal = null;
            bool isDone = await WaitPage.Run(title, text, async waiting =>
            {
                if (leftover is not null) await leftover;
                if (!waiting.Token.IsCancellationRequested) problem = await work(waiting);
            });
            if (!isDone) return;
            for (float left = PageTime; left > 0 && Menus.Current is { PageManager.Transitioning: true }; left -= Time.unscaledDeltaTime) await MainThread.NextFrame();
            if (problem is not null)
            {
                if (refusal is not null) Social.ReportServerError(refusal);
                Tell(title, problem);
            }
            else if (Social.IsInRoom && Menus.Current?.PageManager.CurrentPage?.GetComponent<CreatePartyMenu>() is { } menu && menu != null) Open<CreatePrivateParty>();
        }
        catch (Il2CppException exception)
        {
            GameGroup.Log.Warn($"{title} failed: {exception.Message}");
            Tell(title, "The game could not do this. Try it again.");
        }
        finally
        {
            isBusy = false;
        }
    }

    /// <summary>Waits for something the game does with its server. If the player gives up or it takes too long, a party that still comes of it is left again.</summary>
    static async Task<bool> Finish(Func<Il2CppSystem.Threading.CancellationToken, UniTask_1<bool>> start, Waiting waiting)
    {
        if (waiting.Token.IsCancellationRequested) return false;
        var stop = new Il2CppSystem.Threading.CancellationTokenSource();
        isWaiting = true;
        try
        {
            var task = Result(() => start(stop.Token));
            for (float left = Patience; !task.IsCompleted; left -= Time.unscaledDeltaTime)
            {
                if (left <= 0 || waiting.Token.IsCancellationRequested)
                {
                    leftover = Leave(task);
                    stop.Cancel();
                    return false;
                }
                await MainThread.NextFrame();
            }
            return await task;
        }
        finally
        {
            isWaiting = false;
        }
    }

    static async Task<bool> Result(Func<UniTask_1<bool>> start)
    {
        try
        {
            return await start().AsTask();
        }
        catch (Il2CppException exception)
        {
            GameGroup.Log.Debug($"The game could not do it: {exception.Message}");
            return false;
        }
    }

    static async Task Leave(Task<bool> task)
    {
        try
        {
            if (await task && Social.IsInRoom) await Social.LeaveRoom().AsTask();
        }
        catch (Il2CppException exception)
        {
            GameGroup.Log.Warn($"The party could not be left: {exception.Message}");
        }
        finally
        {
            leftover = null;
        }
    }

    /// <summary>What the player has given up is no news, also if it fails now.</summary>
    [Before(typeof(SocialManager), nameof(SocialManager.ReportServerError))]
    static Flow Report(RebirthApiClient.Core.Result result)
    {
        if (isWaiting) refusal = result;
        return isWaiting || leftover is not null ? Flow.Skip : Flow.Continue;
    }

    /// <summary>The game says some things itself.</summary>
    static void Tell(string title, string text)
    {
        if (Menus.Current is not { DialogManager.IsDialogOpen: true }) _ = Game.UI.Message(title, text);
    }

    // The page of the party.

    /// <summary>The game has just filled its list of players again.</summary>
    [After(typeof(CreatePrivateParty), nameof(CreatePrivateParty.UpdatePartyType))]
    static void AddRows(CreatePrivateParty self)
    {
        foreach (var old in (ButtonNavigatable?[])[codeRow, showRow])
            if (old != null) UnityEngine.Object.DestroyImmediate(old.gameObject);
        (codeRow, showRow) = (null, null);
        var settings = self._currentPage.PageManager.GetComponentInChildren<SettingsMenu>(true);
        if (!Social.IsInRoom || settings == null) return;
        MakeRoom(self);
        // When the page opens, the game writes its tip without this method, so nothing was added to it.
        self.RefreshGameTip();
        var model = settings._generalSettingsTab.GetComponentInChildren<ButtonNavigatable>(true);
        codeRow = NewRow(model, self._partyListContainer, 0, static () => _ = Copy());
        showRow = NewRow(model, self._partyListContainer, 1, static () => _ = Show());
        self._partyListContainer.GetComponent<HierarchicalNavGroup>().SetHierarchyDirty();
        Refresh();
    }

    static ButtonNavigatable NewRow(ButtonNavigatable model, Transform list, int place, Action press)
    {
        var row = UnityEngine.Object.Instantiate(model, list);
        row.transform.SetSiblingIndex(place);
        (row._onSubmit, row._onSelected) = (new Button.ButtonClickedEvent(), new UnityEvent());
        row.AddOnSubmitListener(press);
        return row;
    }

    /// <summary>The list has to hold two more rows than four players.</summary>
    static void MakeRoom(CreatePrivateParty page)
    {
        const float Height = 636, ListHeight = 436, Middle = 8;
        if (page.transform.Find("SafeZone/Container/Party") is not { } party || party == null || party.Find("Container") is not { } list || list == null) return;
        var (panel, rows) = (party.GetComponent<RectTransform>(), list.GetComponent<RectTransform>());
        (panel.sizeDelta, panel.anchoredPosition) = (new Vector2(panel.sizeDelta.x, Height), new Vector2(panel.anchoredPosition.x, Middle));
        rows.sizeDelta = new Vector2(rows.sizeDelta.x, ListHeight);
    }

    static void Refresh()
    {
        if (codeRow == null || showRow == null) return;
        string text = noteLeft > 0 ? "Copied. Send it to your friends." : $"Join code: {(isShown ? code ?? "one moment..." : Hidden)}";
        codeRow.GetComponentInChildren<LocalizeText>(true).SetTextDirectly(text);
        showRow.GetComponentInChildren<LocalizeText>(true).SetTextDirectly(isShown ? "Hide code" : "Show code");
    }

    static async Task Show()
    {
        isShown = !isShown;
        Refresh();
        if (!isShown || await Code() is not null) return;
        isShown = false;
        Refresh();
    }

    static async Task Copy()
    {
        if (await Code() is not { } text) return;
        GUIUtility.systemCopyBuffer = text;
        noteLeft = NoteTime;
        Refresh();
    }

    /// <summary>A short code, or without Steam the long one of the game. Both are secrets and never written into a log.</summary>
    static async Task<string?> Code()
    {
        Look();
        if (room is not { } wanted)
        {
            Tell("Join code", "This party has no join code. Invite your friends from the list of friends.");
            return null;
        }
        string found = PartyCodes.Create is { } create && await create(wanted) is { } made ? made : wanted;
        // Meanwhile it may be another party.
        if (room != wanted) return null;
        code = found;
        Refresh();
        return found;
    }

    /// <summary>Nobody who only looks at the screen later should see the code.</summary>
    [After(typeof(CreatePrivateParty), nameof(CreatePrivateParty.OnDisable))]
    static void Hide() => isShown = false;

    [After(typeof(CreatePrivateParty), nameof(CreatePrivateParty.RefreshGameTip))]
    static void TellAboutCode(CreatePrivateParty self)
    {
        if (Social.IsInRoom && Social.RoomMemberCount < 2) self._gameTipText.text = "Friends join with the code or an invite. Going back alone closes the party.";
    }

    /// <summary>The game goes back to the list of friends, because its own way to a party leads through it.</summary>
    [Before(typeof(CreatePrivateParty), nameof(CreatePrivateParty.InviteMoreFriends))]
    static Flow Invite(CreatePrivateParty self)
    {
        if (!Open<FriendListMenu>()) return Flow.Continue;
        self._currentPage.PlaySubmitSound();
        return Flow.Skip;
    }

    /// <summary>Behind the list of friends is the party now, which stays.</summary>
    [Before(typeof(FriendListMenu), nameof(FriendListMenu.LeaveIfAlone))]
    static Flow StayInParty() => Flow.Skip;

    static void Frame()
    {
        if (noteLeft > 0 && (noteLeft -= Time.unscaledDeltaTime) <= 0) Refresh();
        if ((sinceLook += Time.unscaledDeltaTime) < Pause) return;
        sinceLook = 0;
        Look();
    }

    /// <summary>A code is only good for one party.</summary>
    static void Look()
    {
        string? now = Social is { IsInRoom: true } && PlatformRoomJoinUtils.TryGetAdvertisedPayload(out string found) ? found : null;
        if (now == room) return;
        if (room is not null) PartyCodes.Close?.Invoke();
        (room, code, isShown) = (now, null, false);
        Refresh();
    }

    // Joining.

    static void AskForCode()
    {
        if (Menus.Current is not { } menus || menus.DialogManager.IsDialogOpen) return;
        var dialog = menus.DialogManager.SpawnTextEntryDialog(JoinTitle, "Type or paste the join code of your friend's party.", "ABCD-EFGH", "Join", (Action<TextEntryDialog>)(entry =>
        {
            string text = entry.InputField.text;
            entry.Dismiss();
            _ = Join(text);
        }), "Cancel", (Action<TextEntryDialog>)(static entry => entry.Dismiss()));
        dialog.InputField.characterLimit = 0;
        if (GUIUtility.systemCopyBuffer is { } copied && (PartyCodes.Read(copied) ?? LongCode(copied)) is { } found) dialog.InputField.text = found;
    }

    /// <summary>What the game itself gives to Steam: a key, a colon and the number of the party.</summary>
    static string? LongCode(string text)
    {
        text = text.Trim();
        if (text.StartsWith("+joincode", StringComparison.OrdinalIgnoreCase)) text = text["+joincode".Length..].Trim();
        return text.Split(':') is [{ Length: > 0 }, var id] && System.Guid.TryParse(id, out _) ? text : null;
    }

    static Task Join(string text)
    {
        if (LongCode(text) is { } known) return Work(JoinTitle, Joining, waiting => Enter(known, waiting));
        if (PartyCodes.Read(text) is not { } typed)
        {
            Tell(JoinTitle, "This is not a join code. It has eight letters and digits, such as K7QP-M2XF.");
            return Task.CompletedTask;
        }
        return Work(JoinTitle, "Looking for the party...", async waiting =>
        {
            string? found;
            try
            {
                found = PartyCodes.Find is { } find ? await find(typed) : null;
            }
            catch (IOException exception)
            {
                return exception.Message;
            }
            if (found is null) return "No party has this code. Check it, and that your friend is still in the party.";
            if (waiting.Token.IsCancellationRequested) return null;
            waiting.Text = Joining;
            return await Enter(found, waiting);
        });
    }

    static Task<string?> Enter(string room, Waiting waiting)
    {
        int colon = room.IndexOf(':');
        return Enter(Il2CppSystem.Guid.Parse(room[(colon + 1)..]), room[..colon], waiting);
    }

    /// <summary>What the game does after an invitation, except that the player can give up. The game itself says why it fails, if it knows.</summary>
    static async Task<string?> Enter(Il2CppSystem.Guid party, string key, Waiting waiting)
    {
        if (Social.IsInRoom) await Social.LeaveRoom().AsTask();
        if (!await Finish(stop => Social.JoinRoomWithKey(party, key, false, stop, null!), waiting))
            return "The party could not be joined. It may be full or closed. Check that you are online. If you are not friends yet, add each other first.";
        Social.ApplyJoinedRoomState();
        Social.RequestPlatformEventTransition(PlatformEventTransition.ToPrivateParty);
        // Then the game shows the party, or where its host is, in the place of the page that waits.
        for (float left = PageTime; left > 0 && WaitPage.IsOpen; left -= Time.unscaledDeltaTime) await MainThread.NextFrame();
        return null;
    }

    /// <summary>
    /// Friends who come through Steam see the same page. While the game starts or a song runs, it does
    /// more than joining, so that stays its own.
    /// </summary>
    [Before(typeof(SocialManager), nameof(SocialManager.OnPlatformInviteAccepted))]
    static Flow Invited(SocialManager self, Il2CppSystem.Guid roomId, string joinKey)
    {
        if (self._deferPlatformInvites || !GlobalVariables.GameServer.IsLoggedIn || isBusy || !WaitPage.IsReady) return Flow.Continue;
        _ = Work(JoinTitle, Joining, waiting => Enter(roomId, joinKey, waiting));
        return Flow.Skip;
    }

    // The mods of the party.

    static PartyOffer? asked;

    /// <summary>The runtime has found out what the host has and this player does not.</summary>
    public static async void OfferChanged()
    {
        if (PartyOffers.Current is not { } offer || offer == asked) return;
        asked = offer;
        var (text, yes, no, canInstall) = PartyText.Ask(offer);
        while (await Messages.Ask("Mods of this party", text, yes, no) is { } answer)
        {
            if (!answer)
            {
                if (Social.IsInRoom) Social.LeaveRoom();
                return;
            }
            if (!canInstall || PartyOffers.Install is not { } install) return;
            var work = install();
            // Whoever goes back hears later how it went.
            await WaitPage.Run("Mods of this party", "Getting the mods...", _ => work);
            var change = await work;
            if (change.Problem is not { } problem)
            {
                if (change.Note.Length > 0) _ = Game.UI.Message("Mods", change.Note);
                else Game.UI.Toast("Mods", "Done. You have what the party needs.");
                return;
            }
            // Only as long as the offer is there it can be tried again.
            if (PartyOffers.Current != offer)
            {
                _ = Game.UI.Message("Mods", problem);
                return;
            }
            (text, yes) = (problem, "Try again");
        }
    }
}
