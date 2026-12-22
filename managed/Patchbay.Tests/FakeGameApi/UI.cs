using Patchbay.Internal;

namespace Patchbay;

public static class Game
{
    public static class UI
    {
        /// <summary>Like the real one, it can only show something if it may patch the game and gets a frame.</summary>
        public static Task Message(string title, string text)
        {
            var log = new ModLog("menu");
            var problems = new List<string>();
            GameLink.Bind([], log, problems)();
            if (problems.Count == 0) GameLink.Frame += Show;
            return Task.CompletedTask;

            void Show()
            {
                GameLink.Frame -= Show;
                log.Info($"{title}: {text}");
            }
        }
    }
}
