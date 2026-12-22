using System.Buffers.Binary;
using System.IO.Compression;

namespace Patchbay.Internal;

/// <summary>
/// A picture from a PNG file. The game was built without Unity's part for that. Checksums are not
/// compared, because the launcher has compared the whole file.
/// </summary>
/// <param name="Width">In pixels.</param>
/// <param name="Height">In pixels.</param>
/// <param name="Pixels">Red, green, blue and opacity of every pixel, from the top left.</param>
internal sealed record Png(int Width, int Height, byte[] Pixels)
{
    static ReadOnlySpan<byte> Signature => [0x89, (byte)'P', (byte)'N', (byte)'G', 13, 10, 26, 10];

    /// <summary>Where the pixels of the seven passes of an interlaced picture start, and how far they are apart.</summary>
    static readonly (int X, int Y, int StepX, int StepY)[] Passes = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

    /// <param name="file">Its content.</param>
    /// <param name="limit">Largest width and height.</param>
    /// <exception cref="InvalidDataException">It is not a valid PNG file, or a larger one.</exception>
    public static Png Read(ReadOnlySpan<byte> file, int limit = 1024)
    {
        if (!file.StartsWith(Signature)) throw new InvalidDataException("This is not a PNG file.");
        ReadOnlySpan<byte> header = [], palette = [], transparent = [];
        using var packed = new MemoryStream();
        for (var rest = file[Signature.Length..]; rest.Length >= 12;)
        {
            int length = BinaryPrimitives.ReadInt32BigEndian(rest);
            if (length < 0 || length > rest.Length - 12) throw new InvalidDataException("The PNG file is cut off.");
            var name = rest.Slice(4, 4);
            var content = rest.Slice(8, length);
            if (name.SequenceEqual("IHDR"u8)) header = content;
            else if (name.SequenceEqual("PLTE"u8)) palette = content;
            else if (name.SequenceEqual("tRNS"u8)) transparent = content;
            else if (name.SequenceEqual("IDAT"u8)) packed.Write(content);
            rest = rest[(length + 12)..];
        }
        if (header.Length != 13) throw new InvalidDataException("The PNG file has no header.");
        int width = BinaryPrimitives.ReadInt32BigEndian(header), height = BinaryPrimitives.ReadInt32BigEndian(header[4..]);
        int bits = header[8], kind = header[9];
        // Grey, colour, a place in the palette, grey with opacity, colour with opacity.
        int channels = kind switch { 0 or 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => 0 };
        if (width < 1 || width > limit || height < 1 || height > limit || channels == 0 || bits is not (1 or 2 or 4 or 8 or 16) || bits < 8 && channels > 1)
            throw new InvalidDataException("The PNG file has a size or colours that cannot be used.");

        packed.Position = 0;
        using var data = new ZLibStream(packed, CompressionMode.Decompress);
        var pixels = new byte[width * height * 4];
        foreach (var (x, y, stepX, stepY) in header[12] == 0 ? [(0, 0, 1, 1)] : Passes)
        {
            int columns = (width - x + stepX - 1) / stepX, rows = (height - y + stepY - 1) / stepY;
            if (columns <= 0 || rows <= 0) continue;
            var line = new byte[(columns * channels * bits + 7) / 8];
            var above = new byte[line.Length];
            for (int row = 0; row < rows; row++)
            {
                int filter = data.ReadByte();
                data.ReadExactly(line);
                Unfilter(filter, line, above, Math.Max(1, channels * bits / 8));
                for (int column = 0; column < columns; column++)
                    Unpack(line, column, bits, channels, kind == 3 ? palette : [], transparent, pixels.AsSpan(((y + row * stepY) * width + x + column * stepX) * 4, 4));
                (line, above) = (above, line);
            }
        }
        return new Png(width, height, pixels);
    }

    /// <param name="line">One line of the picture.</param>
    /// <param name="column">Which pixel of it.</param>
    /// <param name="bits">Of every number.</param>
    /// <param name="channels">Numbers for every pixel.</param>
    /// <param name="palette">Three bytes for every colour, or empty.</param>
    /// <param name="transparent">The opacity of the colours in the palette, or else the one colour that cannot be seen.</param>
    /// <param name="pixel">Four bytes.</param>
    static void Unpack(ReadOnlySpan<byte> line, int column, int bits, int channels, ReadOnlySpan<byte> palette, ReadOnlySpan<byte> transparent, Span<byte> pixel)
    {
        Span<int> numbers = stackalloc int[channels];
        for (int i = 0; i < channels; i++)
        {
            int place = column * channels + i;
            numbers[i] = bits switch
            {
                16 => line[place * 2] << 8 | line[place * 2 + 1],
                8 => line[place],
                _ => line[place * bits / 8] >> 8 - bits - place * bits % 8 & (1 << bits) - 1,
            };
        }
        if (palette.Length > 0)
        {
            int color = numbers[0];
            if (color * 3 + 3 > palette.Length) throw new InvalidDataException("The PNG file has a colour that is not in its palette.");
            palette.Slice(color * 3, 3).CopyTo(pixel);
            pixel[3] = color < transparent.Length ? transparent[color] : (byte)255;
            return;
        }
        int colors = channels < 3 ? 1 : 3;
        bool isHidden = channels == colors && transparent.Length == colors * 2;
        for (int i = 0; i < colors && isHidden; i++) isHidden = numbers[i] == BinaryPrimitives.ReadUInt16BigEndian(transparent[(i * 2)..]);
        byte Byte(int number) => (byte)(number * 255 / ((1 << bits) - 1));
        for (int i = 0; i < 3; i++) pixel[i] = Byte(numbers[colors == 1 ? 0 : i]);
        pixel[3] = isHidden ? (byte)0 : channels > colors ? Byte(numbers[^1]) : (byte)255;
    }

    /// <summary>Every byte was stored as the difference to its neighbours.</summary>
    static void Unfilter(int filter, Span<byte> line, ReadOnlySpan<byte> above, int size)
    {
        for (int i = 0; i < line.Length; i++)
        {
            int left = i >= size ? line[i - size] : 0, up = above[i], corner = i >= size ? above[i - size] : 0;
            line[i] += (byte)(filter switch
            {
                0 => 0,
                1 => left,
                2 => up,
                3 => (left + up) / 2,
                4 => Nearest(left, up, corner),
                _ => throw new InvalidDataException("The PNG file is damaged."),
            });
        }
    }

    static int Nearest(int left, int up, int corner)
    {
        int toLeft = Math.Abs(up - corner), toUp = Math.Abs(left - corner), toCorner = Math.Abs(left + up - 2 * corner);
        return toLeft <= toUp && toLeft <= toCorner ? left : toUp <= toCorner ? up : corner;
    }
}
