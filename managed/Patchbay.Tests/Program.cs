using System.Reflection;
using System.Runtime.Loader;

namespace Patchbay.Tests;

/// <summary>Runs every public method of the test classes. An exception is a failure.</summary>
internal static class Program
{
    // In this order: the last one starts the whole runtime, which can only be done once.
    static readonly Type[] Classes =
        [typeof(SettingsTests), typeof(ModFilesTests), typeof(DataRoomTests), typeof(CoroutineTests), typeof(PlanTests), typeof(PackageTests), typeof(PartyTests), typeof(PartySimulation), typeof(InteropTests), typeof(DelegateTests), typeof(PatchTests),
        typeof(SharedEventTests), typeof(GameGroupTests), typeof(ToastTests), typeof(ModsMenuTests), typeof(PngTests), typeof(JoinCodeTests), typeof(InternetTests), typeof(SessionTests), typeof(RuntimeTests)];

    static int Main(string[] arguments)
    {
        if (arguments is ["--from-game", var home, var instance]) return PlayLauncher(home, instance);
        // Every program finds the shared files where its loader says. Here the bindings are a copy made for this run.
        AssemblyLoadContext.Default.Resolving += static (context, name) => name.Name switch
        {
            "StageTour" => context.LoadFromAssemblyPath(TestFiles.Bindings),
            "Patchbay.Game" => context.LoadFromAssemblyPath(TestFiles.GameApi),
            _ => null,
        };

        int passed = 0, failed = 0;
        foreach (var test in Classes.SelectMany(type => type.GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.DeclaredOnly)))
        {
            string name = $"{test.DeclaringType!.Name}.{test.Name}";
            if (arguments.Length > 0 && !arguments.Any(name.Contains)) continue;
            try
            {
                test.Invoke(null, BindingFlags.DoNotWrapExceptions, null, null, null);
                passed++;
                Console.WriteLine($"ok      {name}");
            }
            catch (Exception exception)
            {
                failed++;
                Console.WriteLine($"FAILED  {name}\n{exception}\n");
            }
        }
        Console.WriteLine($"{passed} passed, {failed} failed");
        return failed == 0 ? 0 : 1;
    }

    /// <summary>The runtime starts this program as if it were the launcher. It answers what the test has prepared.</summary>
    static int PlayLauncher(string home, string instance)
    {
        string folder = Path.Combine(home, "launch");
        using var request = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Path.Combine(folder, $"{instance}.request.json")));
        string prepared = Path.Combine(folder, "prepared.json");
        if (!File.Exists(prepared)) return 1;
        string answer = File.ReadAllText(prepared).Replace("the id", request.RootElement.GetProperty("id").GetString());
        File.WriteAllText(Path.Combine(folder, $"{instance}.answer.json"), answer);
        return 0;
    }
}

internal static class Expect
{
    public static void Equal<T>(T expected, T actual)
    {
        if (!EqualityComparer<T>.Default.Equals(expected, actual)) throw new Exception($"expected {Show(expected)}, got {Show(actual)}");
    }

    public static void Sequence<T>(IEnumerable<T> expected, IEnumerable<T> actual) =>
        Equal(string.Join(" | ", expected), string.Join(" | ", actual));

    public static void True(bool condition, string what)
    {
        if (!condition) throw new Exception($"not true: {what}");
    }

    public static void Contains(string part, string text)
    {
        if (!text.Contains(part)) throw new Exception($"\"{part}\" is not in: {text}");
    }

    public static T Throws<T>(Action action, string part = "") where T : Exception
    {
        try
        {
            action();
        }
        catch (T exception)
        {
            Contains(part, exception.Message);
            return exception;
        }
        throw new Exception($"no {typeof(T).Name} was thrown");
    }

    static string Show(object? value) => value is null ? "null" : $"<{value}>";
}

/// <summary>Finds what the build made and gives every run a fresh folder.</summary>
internal static class TestFiles
{
    static readonly string Output = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);
    /// <summary>Such as <c>Release/net10.0</c>.</summary>
    static readonly string Variant = Path.GetRelativePath(Path.Combine(Output, "..", ".."), Output);
    static readonly string Project = Path.GetFullPath(Path.Combine(Output, "..", "..", ".."));

    /// <summary>What the runtime takes for the game's metadata, next to this program.</summary>
    public static readonly string Metadata =
        Path.Combine(Output, Path.GetFileNameWithoutExtension(Environment.ProcessPath!) + "_Data", "il2cpp_data", "Metadata", "global-metadata.dat");

    public static readonly string Run = Fresh();
    public static readonly string Bindings = Path.Combine(Run, "StageTour.dll");

    public static readonly string GameApi = Built("FakeGameApi", "Patchbay.Game");

    public static string Built(string folder, string name) => Path.Combine(Project, folder, "bin", Variant, name + ".dll");

    static string Fresh()
    {
        string folder = Path.Combine(Output, "run");
        if (Directory.Exists(folder)) Directory.Delete(folder, recursive: true);
        Directory.CreateDirectory(folder);
        Directory.CreateDirectory(Path.GetDirectoryName(Metadata)!);
        File.WriteAllText(Metadata, "not really metadata");

        // This program plays the game, so the bindings have to name its hashes. They are written
        // over the placeholders in the attribute.
        byte[] bindings = File.ReadAllBytes(Built("FakeGame", "StageTour"));
        Replace(bindings, '0', Runtime.BuildCheck.HashGame(Environment.ProcessPath!, Metadata).Result.GameAssembly);
        Replace(bindings, '1', Runtime.BuildCheck.HashGame(Environment.ProcessPath!, Metadata).Result.Metadata);
        File.WriteAllBytes(Path.Combine(folder, "StageTour.dll"), bindings);
        return folder;
    }

    static void Replace(Span<byte> file, char placeholder, string hash) =>
        System.Text.Encoding.ASCII.GetBytes(hash, file[file.IndexOf(System.Text.Encoding.ASCII.GetBytes(new string(placeholder, 64)))..]);
}
