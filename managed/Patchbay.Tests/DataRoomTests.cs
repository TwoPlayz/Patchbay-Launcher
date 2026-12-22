using Patchbay.Internal;

namespace Patchbay.Tests;

/// <summary>How much a mod can write.</summary>
internal static class DataRoomTests
{
    sealed class WritingMod : Mod;

    static (Mod Mod, string Data) NewMod()
    {
        string folder = Path.Combine(TestFiles.Run, "room", Path.GetRandomFileName()), data = Path.Combine(folder, "data");
        return (new ModHost(new ModInfo("test.mod", "Test", "1.0.0"), folder, data).Create(typeof(WritingMod)), data);
    }

    /// <summary>A file that only says that it is large.</summary>
    static void Fill(string file, long size)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(file)!);
        using var stream = File.Create(file);
        stream.SetLength(size);
    }

    public static void ADataFolderHasALimit()
    {
        var (mod, data) = NewMod();
        Fill(Path.Combine(data, "songs", "large.bin"), FolderPath.MaxSize - 10);
        mod.WriteDataText("a.txt", "1234567890");
        Expect.Throws<IOException>(() => mod.WriteDataText("b.txt", "x"), "\"b.txt\" cannot be written: the data folder of a mod can have 256 MB, and this would be 257 MB.");
        Expect.Throws<IOException>(() => mod.WriteDataBytes("a.txt", new byte[11]), "256 MB");
        Expect.Equal(null, mod.ReadDataText("b.txt"));
        Expect.Equal("1234567890", mod.ReadDataText("a.txt"));
        // What is replaced does not count, however its name is written.
        mod.WriteDataText("A.TXT", "0987654321");
        mod.WriteDataText("songs/LARGE.bin", "small");
        mod.WriteDataText("b.txt", "x");
    }

    public static void NothingThatWindowsRunsCanBeWritten()
    {
        var (mod, data) = NewMod();
        foreach (string name in new[] { "a.exe", "b.DLL", "songs/c.Bat", "d.txt.lnk", ".ps1", "e.library-ms", "f.url" })
        {
            Expect.Throws<ArgumentException>(() => mod.WriteDataText(name, "x"), "mods cannot write files that Windows runs");
            Expect.Throws<ArgumentException>(() => mod.WriteDataBytes(name, [1]), "mods cannot write files that Windows runs");
        }
        // Windows would leave out what is at the end.
        Expect.Throws<ArgumentException>(() => mod.WriteDataText("a.exe.", "x"), "ends with a space or a dot");
        Expect.Throws<ArgumentException>(() => mod.WriteDataText("a.exe ", "x"), "ends with a space or a dot");
        Expect.Throws<ArgumentException>(() => mod.WriteDataText("a.exe:b.txt", "x"), "hidden part");
        Expect.Equal(false, Directory.Exists(data) && Directory.EnumerateFileSystemEntries(data).Any());
        foreach (string name in new[] { "exe", "a.exe.txt", "a.json", "a.png", "my.dll/a.txt" }) mod.WriteDataText(name, "x");
    }

    public static void AMillionSmallFilesAreRefusedToo()
    {
        var (mod, data) = NewMod();
        for (int i = 0; i < FolderPath.MaxEntries - 2; i++) Fill(Path.Combine(data, "many", $"{i}"), 0);
        mod.WriteDataText("last", "x");
        Expect.Throws<IOException>(() => mod.WriteDataText("one more", ""), "10000 files and folders");
        mod.WriteDataText("last", "y");
        Expect.Equal("y", mod.ReadDataText("last"));
        Expect.Throws<ArgumentException>(() => mod.WriteDataText("../out", "x"), "leads out");
    }
}
