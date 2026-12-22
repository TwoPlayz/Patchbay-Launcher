namespace Patchbay;

/// <summary>What the player waits for, see <see cref="Game.UI.Wait"/>.</summary>
public sealed class Waiting
{
    readonly CancellationTokenSource source = new();
    readonly TaskCompletionSource end = new(TaskCreationOptions.RunContinuationsAsynchronously);
    volatile string text;

    internal Waiting(string title, string text) => (Title, this.text) = (title, text);

    internal string Title { get; }

    internal Task Cancelled => end.Task;

    /// <summary>What is being done at the moment. It can be changed from any thread.</summary>
    public string Text
    {
        get => text;
        set => text = value ?? throw new ArgumentNullException(nameof(value));
    }

    /// <summary>Tells the work that the player has gone back, so that it can stop.</summary>
    public CancellationToken Token => source.Token;

    internal void Cancel()
    {
        // Whoever listens does so on another thread, not in the middle of the game's work.
        _ = source.CancelAsync();
        end.TrySetResult();
    }
}
