using System.Buffers.Binary;
using System.IO.Compression;
using Patchbay.Internal;

namespace Patchbay.Tests;

/// <summary>Icons of mods, which any program may have written.</summary>
internal static class PngTests
{
    static byte[] Part(string name, ReadOnlySpan<byte> content)
    {
        var part = new byte[content.Length + 12];
        BinaryPrimitives.WriteInt32BigEndian(part, content.Length);
        System.Text.Encoding.ASCII.GetBytes(name).CopyTo(part, 4);
        content.CopyTo(part.AsSpan(8));
        return part;
    }

    /// <param name="width">In pixels.</param>
    /// <param name="height">In pixels.</param>
    /// <param name="bits">Of every number.</param>
    /// <param name="kind">What the numbers are.</param>
    /// <param name="lines">Every line starts with the number of its filter.</param>
    /// <param name="isInterlaced">In seven passes.</param>
    /// <param name="others">Parts between the header and the picture.</param>
    static byte[] File(int width, int height, byte bits, byte kind, byte[] lines, bool isInterlaced = false, params byte[][] others)
    {
        var header = new byte[13];
        BinaryPrimitives.WriteInt32BigEndian(header, width);
        BinaryPrimitives.WriteInt32BigEndian(header.AsSpan(4), height);
        (header[8], header[9], header[12]) = (bits, kind, isInterlaced ? (byte)1 : (byte)0);
        using var packed = new MemoryStream();
        using (var stream = new ZLibStream(packed, CompressionMode.Compress, leaveOpen: true)) stream.Write(lines);
        var data = packed.ToArray();
        // In two parts, as most programs do it for larger pictures.
        return [0x89, (byte)'P', (byte)'N', (byte)'G', 13, 10, 26, 10, .. Part("IHDR", header), .. others.SelectMany(static part => part),
            .. Part("IDAT", data.AsSpan(0, 5)), .. Part("IDAT", data.AsSpan(5)), .. Part("IEND", [])];
    }

    static void Shows(byte[] expected, byte[] file) => Expect.Sequence(expected, Png.Read(file).Pixels);

    public static void AllKindsOfColoursAreRead()
    {
        Shows([10, 20, 30, 40, 50, 60, 70, 80], File(2, 1, 8, 6, [0, 10, 20, 30, 40, 50, 60, 70, 80]));
        Shows([10, 20, 30, 255], File(1, 1, 8, 2, [0, 10, 20, 30]));
        Shows([128, 128, 128, 7], File(1, 1, 8, 4, [0, 128, 7]));
        Shows([18, 18, 18, 255], File(1, 1, 16, 0, [0, 0x12, 0x34]));
        // Three pixels in one byte, and the second colour of the palette is half visible.
        byte[] palette = Part("PLTE", [1, 2, 3, 4, 5, 6, 7, 8, 9]), opacity = Part("tRNS", [255, 128]);
        Shows([1, 2, 3, 255, 4, 5, 6, 128, 7, 8, 9, 255], File(3, 1, 2, 3, [0, 0b00_01_10_00], false, palette, opacity));
        Shows([0, 0, 0, 255, 255, 255, 255, 255], File(2, 1, 1, 0, [0, 0b01_000000]));
        // One colour that cannot be seen.
        Shows([10, 20, 30, 0], File(1, 1, 8, 2, [0, 10, 20, 30], false, Part("tRNS", [0, 10, 0, 20, 0, 30])));
    }

    public static void FiltersAreUndone()
    {
        Expect.Sequence([10, 15, 12, 18, 17, 21, 20, 22, 21, 24], Grey(File(2, 5, 8, 0, [0, 10, 15, 2, 2, 3, 1, 17, 4, 3, 12, 2, 4, 1, 2])));

        static IEnumerable<int> Grey(byte[] file) => Png.Read(file).Pixels.Chunk(4).Select(static pixel => (int)pixel[0]);
    }

    public static void InterlacedPicturesAreRead()
    {
        // 3x3: the passes have the pixels (0,0) - none - none - (2,0) - (0,2) (2,2) - (1,0) (1,2) - the line in the middle.
        var picture = Png.Read(File(3, 3, 8, 0, [0, 1, 0, 3, 0, 7, 9, 0, 2, 0, 8, 0, 4, 5, 6], isInterlaced: true));
        Expect.Sequence([1, 2, 3, 4, 5, 6, 7, 8, 9], picture.Pixels.Chunk(4).Select(static pixel => (int)pixel[0]));
    }

    /// <summary>In the menu, a picture that cannot be read would only be missing.</summary>
    public static void ThePicturesOfPatchbayAreRead()
    {
        foreach (var (name, width, height) in ((string, int, int)[])[("mods-icon.png", 128, 128), ("mods-picture.png", 1210, 491)])
        {
            using var file = typeof(PngTests).Assembly.GetManifestResourceStream(name)!;
            var content = new byte[file.Length];
            file.ReadExactly(content);
            var picture = Png.Read(content, limit: 2048);
            Expect.Equal((width, height), (picture.Width, picture.Height));
            Expect.Equal(true, picture.Pixels.Any(static value => value > 200));
        }
    }

    public static void BadFilesAreRefused()
    {
        var good = File(1, 1, 8, 6, [0, 1, 2, 3, 4]);
        foreach (var bad in (byte[][])[[], good[..20], good[..45], [.. good.Skip(1)], File(1, 1, 8, 5, [0, 1]), File(1, 2, 8, 6, [0, 1, 2, 3, 4]),
            File(100_000, 100_000, 8, 6, [0]), File(1, 1, 8, 3, [0, 7], false, Part("PLTE", [1, 2, 3])), File(1, 1, 8, 6, [9, 1, 2, 3, 4])])
        {
            try
            {
                Png.Read(bad);
            }
            catch (Exception exception) when (exception is IOException or InvalidDataException)
            {
                continue;
            }
            throw new InvalidOperationException($"A damaged file with {bad.Length} bytes was read.");
        }
    }
}
