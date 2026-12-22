// The functions of the mod class reach only the mod's own folders, so they are always there.
// own entry
using Patchbay;

public sealed class OwnFiles : Mod
{
    protected override void OnLoad()
    {
        string words = ReadContentText("words.txt");
        byte[] picture = ReadContentBytes("art/glow.png");
        string diary = ReadDataText("diary.txt") ?? "";
        byte[]? last = ReadDataBytes("last.bin");
        WriteDataText("diary.txt", diary + words);
        WriteDataBytes("last.bin", last ?? picture);
    }
}
