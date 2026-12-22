using Cysharp.Threading.Tasks;

namespace Patchbay;

/// <summary>Makes the game's own tasks work with <c>await</c>.</summary>
/// <example><code>bool worked = await someObject.LoadSomething().AsTask();</code></example>
public static class GameTasks
{
    /// <summary>
    /// A task that ends in the first frame after the game's task has ended. Use it on the main thread
    /// and only once for each task, because the game uses them again.
    /// </summary>
    /// <param name="task">What a method of the game returned.</param>
    /// <returns>It fails with an <see cref="Interop.Il2CppException"/> if the game's task failed or was cancelled.</returns>
    public static async Task AsTask(this UniTask task)
    {
        var awaiter = task.GetAwaiter();
        while (!awaiter.IsCompleted) await MainThread.NextFrame();
        awaiter.GetResult();
    }

    /// <inheritdoc cref="AsTask(UniTask)"/>
    /// <typeparam name="T">What the game's task results in.</typeparam>
    public static async Task<T> AsTask<T>(this UniTask_1<T> task)
    {
        var awaiter = task.GetAwaiter();
        while (!awaiter.IsCompleted) await MainThread.NextFrame();
        return awaiter.GetResult();
    }
}
