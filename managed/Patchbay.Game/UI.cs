using System.Reflection;
using System.Runtime.CompilerServices;
using Patchbay.Internal;
using UnityEngine;

namespace Patchbay;

public static partial class Game
{
    /// <summary>
    /// Messages in the look of the game. They can be used at any time and from any thread: what
    /// cannot be shown yet waits. Texts are shown as they are; tags such as <c>&lt;b&gt;</c> have no effect.
    /// </summary>
    public static class UI
    {
        /// <summary>False if this group does not fit the installed version of the game.</summary>
        public static bool IsAvailable => Messages.Group.IsAvailable;

        /// <summary>Shows a short note at the top of the screen, which goes away by itself. During a song it waits until the song is over, because it would cover what the player looks at.</summary>
        /// <param name="title">A few words.</param>
        /// <param name="text">One or two lines.</param>
        public static void Toast(string title, string text = "")
        {
            ArgumentNullException.ThrowIfNull(title);
            ArgumentNullException.ThrowIfNull(text);
            if (IsAvailable) MainThread.Run(() => Messages.Add(title, text));
        }

        /// <summary>Shows a message the player has to close. During a song it waits until the song is over.</summary>
        /// <param name="title">A few words.</param>
        /// <param name="text">Up to four lines.</param>
        /// <returns>A task that ends when the message is gone. It is fine to ignore it.</returns>
        public static Task Message(string title, string text)
        {
            ArgumentNullException.ThrowIfNull(title);
            ArgumentNullException.ThrowIfNull(text);
            return Show(title, text, null, null);
        }

        /// <summary>
        /// Asks the player. During a song the question waits until the song is over.
        /// <code>if (await Game.UI.Ask("Reset", "Forget all high scores?")) Reset();</code>
        /// </summary>
        /// <param name="title">A few words.</param>
        /// <param name="text">The question, up to four lines.</param>
        /// <param name="yes">Text of the first button.</param>
        /// <param name="no">Text of the second button.</param>
        /// <returns>True for the first button. False for the second, and if the question could not be shown or went away.</returns>
        public static Task<bool> Ask(string title, string text, string yes = "Yes", string no = "No")
        {
            ArgumentNullException.ThrowIfNull(title);
            ArgumentNullException.ThrowIfNull(text);
            ArgumentNullException.ThrowIfNull(yes);
            ArgumentNullException.ThrowIfNull(no);
            return Show(title, text, yes, no);
        }

        /// <summary>
        /// Shows a page with a spinner until some work is done. The player cannot do anything else
        /// meanwhile, except go back, which cancels it. Outside of the main menu the work is done
        /// without the page. Call it on the main thread.
        /// <code>
        /// bool isDone = await Game.UI.Wait("Song list", "Counting notes...", async waiting =>
        /// {
        ///     foreach (var song in songs)
        ///     {
        ///         waiting.Text = song.Title;
        ///         await Task.Run(() => Count(song), waiting.Token);
        ///     }
        /// });
        /// </code>
        /// </summary>
        /// <param name="title">A few words.</param>
        /// <param name="text">What is being done, in one line. The work can change it.</param>
        /// <param name="work">The work. It starts right away on the main thread.</param>
        /// <returns>True when the work is done, false as soon as the player goes back. It fails if the work fails.</returns>
        public static Task<bool> Wait(string title, string text, Func<Waiting, Task> work)
        {
            ArgumentNullException.ThrowIfNull(title);
            ArgumentNullException.ThrowIfNull(text);
            ArgumentNullException.ThrowIfNull(work);
            if (!MainThread.IsCurrent) throw new InvalidOperationException("Game.UI.Wait has to be called on the main thread.");
            return WaitPage.Run(title, text, work);
        }

        /// <summary>
        /// Makes a picture the game can show. It stays in memory until the game closes, so load it once.
        /// <code>
        /// Sprite cover = await Game.UI.LoadPicture(ReadContentBytes("cover.png"));
        /// </code>
        /// </summary>
        /// <param name="png">The content of a PNG file, at most 4096 pixels wide and high.</param>
        /// <returns>The picture. Its <c>texture</c> is for materials.</returns>
        /// <exception cref="InvalidDataException">It is not a valid PNG file, or too large.</exception>
        public static Task<Sprite> LoadPicture(byte[] png)
        {
            ArgumentNullException.ThrowIfNull(png);
            return Pictures.Read(png, limit: 4096);
        }

        /// <summary>
        /// Asks the player whether to install another mod from the store, or to switch it on. The question comes
        /// in a window of Patchbay outside of the game, so that no mod can answer it. Patchbay installs the mod
        /// with everything it needs, checks it as always, and it runs right away. Whoever says no three times is
        /// not asked again by this mod until the next start of the game.
        /// <code>
        /// if (await Game.UI.AskToInstall("zoe.better_drums", "I can show your drum hits with it")) UseIt();
        /// </code>
        /// </summary>
        /// <param name="id">The id of the mod in the store.</param>
        /// <param name="reason">What it is good for, in one sentence.</param>
        /// <returns>Whether that mod runs now.</returns>
        [MethodImpl(MethodImplOptions.NoInlining)]
        public static Task<bool> AskToInstall(string id, string reason)
        {
            ArgumentNullException.ThrowIfNull(id);
            ArgumentNullException.ThrowIfNull(reason);
            var mod = ModScope.Of(Assembly.GetCallingAssembly()) ?? ModScope.Current;
            return OnMain(() => Suggestions.Install(mod, id, reason));
        }

        /// <summary>
        /// Asks the player whether to open a page in the browser, such as one with a program that your mod works
        /// together with. The question comes in a window of Patchbay and shows the whole address. A mod cannot
        /// download or start a program itself.
        /// </summary>
        /// <param name="address">With <c>https://</c> in front, at most 300 letters.</param>
        /// <param name="reason">What it is good for, in one sentence.</param>
        /// <returns>Whether it was opened.</returns>
        /// <exception cref="ArgumentException">It is no such address.</exception>
        [MethodImpl(MethodImplOptions.NoInlining)]
        public static Task<bool> AskToOpen(string address, string reason)
        {
            ArgumentNullException.ThrowIfNull(address);
            ArgumentNullException.ThrowIfNull(reason);
            var mod = ModScope.Of(Assembly.GetCallingAssembly()) ?? ModScope.Current;
            return OnMain(() => Suggestions.Open(mod, address, reason));
        }

        static async Task<bool> OnMain(Func<Task<bool>> ask) => await await MainThread.Run(ask);

        static async Task<bool> Show(string title, string text, string? yes, string? no)
        {
            if (!IsAvailable) return false;
            // The answer comes in the middle of the game's own work, which is no place for code of a mod.
            var answer = new TaskCompletionSource<bool?>(TaskCreationOptions.RunContinuationsAsynchronously);
            MainThread.Run(() => Messages.Add(new Question(title, text, yes, no, answer)));
            return await answer.Task ?? false;
        }
    }
}
