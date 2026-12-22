// Checks patchbay-clr against the real .NET. Started by tests/dotnet.rs.
//
//   dump <list> <folder>   write what System.Reflection.Metadata sees in each listed DLL
//   load <dll>...          load emitted assemblies, look at every member, compile every method

if (args is ["dump", var list, var folder])
{
    foreach (var (path, index) in File.ReadLines(list).Select((path, index) => (path, index)))
    {
        string text;
        try
        {
            text = Dump.File(path);
        }
        catch (Exception error)
        {
            text = $"{path}: {error}";
        }
        File.WriteAllText(Path.Combine(folder, $"{index}.net.txt"), text);
    }
    return 0;
}
if (args is ["load", .. var files])
    return files.Select(Load.File).Aggregate(0, Math.Max);
Console.Error.WriteLine("unknown arguments");
return 2;
