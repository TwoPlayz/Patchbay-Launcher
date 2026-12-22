namespace Patchbay.Internal;

/// <summary>
/// The game's own toasts. Every scene has another banner, but all of them share one list. The toast on
/// the screen stays the first of the list until it has left the screen.
/// </summary>
/// <typeparam name="T">A banner.</typeparam>
internal interface IBanners<T> where T : class
{
    /// <summary>Length of the list.</summary>
    int Count { get; }

    void RemoveFirst();

    /// <summary>Whether the banner is gone with its scene.</summary>
    bool IsGone(T banner);

    /// <summary>Whether the first toast has reached its place on the banner. Before that, which takes almost two seconds, nobody can read it.</summary>
    bool HasArrived(T banner);

    /// <summary>The banner of the open scene.</summary>
    T? Find();

    /// <summary>Shows the first toast of the list.</summary>
    void GoOn(T banner);

    void Show(T banner, string title, string text);
}

/// <summary>Shows every toast once, and only where it can be seen.</summary>
internal sealed class ToastQueue<T>(IBanners<T> game) where T : class
{
    readonly Queue<(string Title, string Text)> waiting = [];
    T? busy;
    bool isStuck;

    public void Add(string title, string text) => waiting.Enqueue((title, text));

    /// <summary>
    /// Has to be called whenever a banner looks for the first toast of the list. It does that again a
    /// moment after every toast, also if there is no other.
    /// </summary>
    public void Looked(T banner) => busy = game.Count > 0 ? banner : null;

    /// <param name="canBeSeen">Asked only if something waits.</param>
    public void Frame(Func<bool> canBeSeen)
    {
        if (busy is not null)
        {
            if (!game.IsGone(busy)) return;
            // If it stayed in the list, it would come again in the next scene. That is only right if nobody has seen it.
            bool wasSeen = game.HasArrived(busy);
            busy = null;
            if (wasSeen) game.RemoveFirst();
            // The game does not go on with the others by itself, and shows no later ones either.
            isStuck = game.Count > 0;
        }
        if (!isStuck && waiting.Count == 0 || !canBeSeen() || game.Find() is not { } banner) return;
        if (isStuck) game.GoOn(banner);
        else
        {
            var (title, text) = waiting.Dequeue();
            game.Show(banner, title, text);
        }
        isStuck = false;
    }
}
