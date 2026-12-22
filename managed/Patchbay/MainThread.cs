using System.Collections.Concurrent;
using System.Runtime.CompilerServices;
using Patchbay.Internal;

namespace Patchbay;

/// <summary>
/// Gets code back to Unity's main thread, the only one that may use the game. After an
/// <c>await</c> that started on the main thread you are there again without doing anything.
/// </summary>
public static class MainThread
{
    static readonly ConcurrentQueue<(ModLog? Owner, Action Action)> Waiting = new();
    /// <summary>What was to run while its mod was switched off. Only used on the main thread.</summary>
    static readonly List<(ModLog? Owner, Action Action)> Resting = [];

    /// <summary>Whether this code runs on the main thread.</summary>
    public static bool IsCurrent => GameThread.IsMain;

    /// <summary>
    /// Runs code on the main thread: right away if this is the main thread, else at the start of
    /// the next frame. Exceptions are written to the log. While a mod is switched off, what
    /// comes from another thread waits until the mod is on again.
    /// </summary>
    /// <param name="action">The code to run.</param>
    public static void Run(Action action)
    {
        ArgumentNullException.ThrowIfNull(action);
        if (IsCurrent) ModScope.Run(Owner(action), "Code for the main thread", action);
        else Enqueue(action);
    }

    /// <summary>
    /// Runs code on the main thread and gives back its result: right away if this is the main
    /// thread, else at the start of the next frame.
    /// </summary>
    /// <typeparam name="T">What the code returns.</typeparam>
    /// <param name="function">The code to run.</param>
    /// <returns>A task with the result, or with the exception the code threw.</returns>
    public static Task<T> Run<T>(Func<T> function)
    {
        ArgumentNullException.ThrowIfNull(function);
        // Else a mod that waits for the result would go on in here, even if it is switched off.
        var completion = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
        void Complete()
        {
            try
            {
                completion.SetResult(function());
            }
            catch (Exception exception)
            {
                completion.SetException(exception);
            }
        }
        if (IsCurrent) Complete();
        else Waiting.Enqueue((Owner(function), Complete));
        return completion.Task;
    }

    /// <summary>
    /// <c>await MainThread.NextFrame()</c> continues on the main thread at the start of the next
    /// frame, from whatever thread it is called. While a lobby mod is switched off, this and every
    /// other <c>await</c> that ends on the main thread waits until the mod is on again.
    /// </summary>
    public static NextFrameAwaitable NextFrame() => default;

    internal static void Enqueue(Action action) => Waiting.Enqueue((Owner(action), action));

    /// <summary>What follows an <c>await</c>, see <see cref="MainThreadContext"/>.</summary>
    internal static void Enqueue(SendOrPostCallback callback, object? state) =>
        Waiting.Enqueue((state is Action action ? Owner(action) : OwnerOf(state) ?? Owner(callback), () => callback(state)));

    /// <summary>Runs what is waiting now, except for mods that are switched off. What is added meanwhile has to wait for the next frame.</summary>
    internal static void RunWaiting()
    {
        int left = Waiting.Count;
        // The oldest first, so that a mod that is on again finds everything in its order.
        var ready = Resting.FindAll(static item => !Rests(item));
        Resting.RemoveAll(static item => !Rests(item));
        foreach (var item in ready) Run(item);
        for (; left > 0 && Waiting.TryDequeue(out var item); left--)
        {
            if (Rests(item)) Resting.Add(item);
            else Run(item);
        }
    }

    static bool Rests((ModLog? Owner, Action Action) item) => item.Owner is { IsSuspended: true, IsGone: false };

    static void Run((ModLog? Owner, Action Action) item)
    {
        if (item.Owner is not { IsGone: true }) ModScope.Run(item.Owner, "Code for the main thread", item.Action);
    }

    static ModLog? Owner(Delegate code) => ModScope.Of(code.Method.Module.Assembly) ?? OwnerOf(code.Target) ?? ModScope.Current;

    /// <summary>
    /// What follows an <c>await</c> is a generic object of .NET around the class the compiler made of
    /// the method. That class is the only trace of the mod when the task ended on another thread.
    /// </summary>
    static ModLog? OwnerOf(object? rest) =>
        rest?.GetType().GetGenericArguments().Select(static type => ModScope.Of(type.Assembly)).LastOrDefault(static owner => owner is not null);

    /// <summary>Returned by <see cref="NextFrame"/>.</summary>
    public readonly struct NextFrameAwaitable : INotifyCompletion
    {
        /// <summary>Used by <c>await</c>.</summary>
        public NextFrameAwaitable GetAwaiter() => this;

        /// <summary>Always false: the next frame has not come yet.</summary>
        public bool IsCompleted => false;

        /// <summary>Used by <c>await</c>.</summary>
        /// <param name="continuation">What follows the <c>await</c>.</param>
        public void OnCompleted(Action continuation) => Enqueue(continuation);

        /// <summary>Used by <c>await</c>.</summary>
        public void GetResult() { }
    }
}

/// <summary>Brings <c>await</c> back to the main thread.</summary>
internal sealed class MainThreadContext : SynchronizationContext
{
    public override void Post(SendOrPostCallback callback, object? state) => MainThread.Enqueue(callback, state);

    public override void Send(SendOrPostCallback callback, object? state)
    {
        if (MainThread.IsCurrent) callback(state);
        else MainThread.Run(() => { callback(state); return true; }).GetAwaiter().GetResult();
    }

    public override SynchronizationContext CreateCopy() => this;
}
