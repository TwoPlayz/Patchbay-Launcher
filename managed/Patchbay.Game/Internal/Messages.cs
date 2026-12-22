using Patchbay.Interop;
using RebirthClient.Common.Menu;
using RebirthClient.Common.Menu.Dialogs;
using TMPro;
using UnityEngine;
using UnityEngine.UI;

namespace Patchbay.Internal;

/// <summary>A dialog that waits for its turn.</summary>
/// <param name="Title">Header.</param>
/// <param name="Text">What it says.</param>
/// <param name="Yes">Text of the first button, or null if there is nothing to decide.</param>
/// <param name="No">Text of the second button.</param>
/// <param name="Answer">Gets the answer, or null if the dialog went away without one.</param>
/// <param name="Limit">Letters of the text.</param>
internal sealed record Question(string Title, string Text, string? Yes, string? No, TaskCompletionSource<bool?> Answer, int Limit = 240);

/// <summary>Shows the messages of mods one after the other, when the game is ready for them.</summary>
internal static class Messages
{
    public static readonly GameGroup Group = new("Game.UI", static () => [typeof(Messages)], static () => Frame(), Menus.Group);

    static readonly ToastQueue<NotificationManager> Toasts = new(new Banners());
    // A toast covers the middle of the top, where somebody who plays has to look.
    static readonly Func<bool> CanBeSeen = static () => Menus.Current is not null && !Menus.IsInSong;
    static readonly Queue<Question> Questions = [];
    static Question? asked;
    static Dialog? dialog;

    public static void Add(string title, string text) => Toasts.Add(title, text);

    public static void Add(Question question) => Questions.Enqueue(question);

    /// <summary>For Patchbay's own questions, which may be longer.</summary>
    public static Task<bool?> Ask(string title, string text, string yes, string no)
    {
        if (!Group.IsAvailable) return Task.FromResult<bool?>(null);
        var answer = new TaskCompletionSource<bool?>(TaskCreationOptions.RunContinuationsAsynchronously);
        Add(new Question(title, text, yes, no, answer, 600));
        return answer.Task;
    }

    static void Frame()
    {
        // A dialog can also disappear with its scene.
        if (asked is not null && dialog == null) Answer(null);
        Toasts.Frame(CanBeSeen);
        if (Questions.Count > 0 && asked is null && !Menus.IsInSong && Menus.Current is { } menus && !menus.DialogManager.IsDialogOpen)
            Ask(menus.DialogManager, Questions.Dequeue());
    }

    sealed class Banners : IBanners<NotificationManager>
    {
        public int Count => NotificationManager._notificationsQueue.Count;

        public void RemoveFirst() => NotificationManager._notificationsQueue.Dequeue();

        public bool IsGone(NotificationManager banner) => banner == null;

        // The fields stay as they were when Unity destroyed it. A toast comes down (-1), waits and goes up again (1).
        public bool HasArrived(NotificationManager banner) => banner._isWaitingToGoOffScreen || banner._direction > 0;

        public NotificationManager? Find() => UnityEngine.Object.FindFirstObjectByType<NotificationManager>() is var banner && banner != null ? banner : null;

        public void GoOn(NotificationManager banner) => banner.ProcessNextQueuedNotification();

        public void Show(NotificationManager banner, string title, string text)
        {
            var toast = new NotificationData(GameObjects.New<NotificationData>())
            {
                LocalizedHeader = PlainText.Line(title, 60),
                LocalizedDescription = PlainText.Block(text, 160),
            };
            banner.QueueNotification(in toast);
        }
    }

    [After(typeof(NotificationManager), nameof(NotificationManager.ProcessNextQueuedNotification))]
    static void BannerLooked(NotificationManager self) => Toasts.Looked(self);

    static void Ask(DialogManager manager, Question question)
    {
        asked = question;
        string title = PlainText.Line(question.Title, 40), text = PlainText.Block(question.Text, question.Limit);
        dialog = question.Yes is null
            ? manager.SpawnSimpleDialog(title, text)
            : manager.SpawnTwoButtonDialog(title, text, PlainText.Line(question.Yes, 40), Button(true), PlainText.Line(question.No!, 40), Button(false));
        Fit(dialog._headerText);
        Fit(dialog._descriptionText);
        Darken(dialog);
    }

    /// <summary>The game dims the page behind a dialog so little that its texts can be read between those of the dialog.</summary>
    static void Darken(Dialog dialog)
    {
        // As a part of the dialog it goes away with it.
        var shade = new GameObject("Shade");
        var place = shade.AddComponent<RectTransform>();
        place.SetParent(dialog.transform, false);
        place.SetAsFirstSibling();
        shade.AddComponent<LayoutElement>().ignoreLayout = true;
        // Larger than every screen, because a dialog may be smaller than its screen.
        place.sizeDelta = new Vector2(8000, 8000);
        var picture = shade.AddComponent<Image>();
        (picture.color, picture.raycastTarget) = (new Color(0, 0, 0, 0.85f), false);
    }

    /// <summary>Makes the letters of a long text smaller, because it would run over what is around it.</summary>
    static void Fit(TMP_Text text)
    {
        const float SmallestLetters = 11;
        if (!text.enableAutoSizing) text.fontSizeMax = text.fontSize;
        (text.fontSizeMin, text.enableAutoSizing) = (SmallestLetters, true);
        text.overflowMode = TextOverflowModes.Ellipsis;
    }

    static Action<Dialog> Button(bool answer) => pressed =>
    {
        Answer(answer);
        pressed.Dismiss();
    };

    static void Answer(bool? answer)
    {
        asked?.Answer.TrySetResult(answer);
        (asked, dialog) = (null, null);
    }
}
