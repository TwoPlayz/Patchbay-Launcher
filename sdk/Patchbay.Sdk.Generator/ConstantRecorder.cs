using System.Collections.Immutable;
using System.Globalization;
using System.Text;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.CSharp.Syntax;

namespace Patchbay.Sdk;

/// <summary>
/// Writes down which build of the game a mod is compiled against and which of the game's constants
/// it uses. The compiler copies constants and enum values into the mod and forgets where they came
/// from, so without this record nobody could tell that one of them has another value after an
/// update. The checker reads the record; its format is described in <c>crates/check/src/record.rs</c>.
/// </summary>
[Generator(LanguageNames.CSharp)]
public sealed class ConstantRecorder : IIncrementalGenerator
{
    const string Bindings = "StageTour";
    const string BuildAttribute = "Patchbay.Interop.GameBuildAttribute";

    /// <summary>One place where the source names a constant.</summary>
    readonly record struct Use(string Type, string Member, string? Value, string File, LinePosition Start, LinePosition End);

    readonly record struct LinePosition(int Line, int Column);

    public void Initialize(IncrementalGeneratorInitializationContext context)
    {
        var build = context.CompilationProvider.Select(static (compilation, _) => FindBuild(compilation));
        var uses = context.SyntaxProvider
            .CreateSyntaxProvider(static (node, _) => node is IdentifierNameSyntax, static (context, cancel) => FindUse(context, cancel))
            .Where(static use => use is not null)
            .Select(static (use, _) => use!.Value)
            .Collect();
        var folder = context.AnalyzerConfigOptionsProvider.Select(static (options, _) =>
            options.GlobalOptions.TryGetValue("build_property.ProjectDir", out string? folder) ? folder : "");
        // Editors skip this kind of output while somebody types.
        context.RegisterImplementationSourceOutput(build.Combine(uses).Combine(folder), static (output, input) =>
        {
            var ((build, uses), folder) = input;
            if (build is not null) output.AddSource("Patchbay.Record.g.cs", Write(build, uses, folder));
        });
    }

    /// <summary>The id of the build, made from both hashes in the bindings, or null without bindings.</summary>
    static string? FindBuild(Compilation compilation)
    {
        var bindings = compilation.SourceModule.ReferencedAssemblySymbols.FirstOrDefault(assembly => assembly.Name == Bindings);
        var attribute = bindings?.GetAttributes().FirstOrDefault(attribute => attribute.AttributeClass?.ToDisplayString() == BuildAttribute);
        return attribute?.ConstructorArguments is [{ Value: string { Length: 64 } code }, { Value: string { Length: 64 } metadata }]
            ? $"{code[..12]}-{metadata[..12]}"
            : null;
    }

    static Use? FindUse(GeneratorSyntaxContext context, CancellationToken cancel)
    {
        if (context.SemanticModel.GetSymbolInfo(context.Node, cancel).Symbol is not IFieldSymbol { HasConstantValue: true } field
            || field.ContainingAssembly?.Name != Bindings)
            return null;
        // `Difficulty.Expert` rather than only `Expert`.
        var shown = context.Node.Parent is MemberAccessExpressionSyntax access && access.Name == context.Node ? access : context.Node;
        var place = shown.GetLocation().GetLineSpan();
        return new Use(
            MetadataName(field.ContainingType), field.Name, Text(field.ConstantValue), place.Path,
            new(place.StartLinePosition.Line + 1, place.StartLinePosition.Character + 1),
            new(place.EndLinePosition.Line + 1, place.EndLinePosition.Character + 1));
    }

    /// <summary><c>Ns.Outer+Inner</c></summary>
    static string MetadataName(INamedTypeSymbol type) =>
        type.ContainingType is { } outer ? $"{MetadataName(outer)}+{type.MetadataName}"
        : type.ContainingNamespace.IsGlobalNamespace ? type.MetadataName
        : $"{type.ContainingNamespace.ToDisplayString(MetadataNamespace)}.{type.MetadataName}";

    /// <summary>Without the <c>@</c> in front of names that are C# keywords.</summary>
    static readonly SymbolDisplayFormat MetadataNamespace =
        new(typeQualificationStyle: SymbolDisplayTypeQualificationStyle.NameAndContainingTypesAndNamespaces);

    /// <summary>Fractions are written as their bits, because languages print them differently.</summary>
    static string? Text(object? value) => value switch
    {
        null => null,
        bool flag => flag ? "true" : "false",
        char letter => ((int)letter).ToString(CultureInfo.InvariantCulture),
        float number => $"0x{BitConverter.SingleToUInt32Bits(number):x8}",
        double number => $"0x{BitConverter.DoubleToUInt64Bits(number):x16}",
        _ => Convert.ToString(value, CultureInfo.InvariantCulture),
    };

    static string Write(string build, ImmutableArray<Use> uses, string folder)
    {
        var text = new StringBuilder("// Written by the Patchbay SDK for `patchbay check`.\n");
        void Add(string key, string value) => text
            .Append("[assembly: global::System.Reflection.AssemblyMetadata(")
            .Append(SymbolDisplay.FormatLiteral(key, quote: true)).Append(", ")
            .Append(SymbolDisplay.FormatLiteral(value, quote: true)).Append(")]\n");
        Add("Patchbay.Build", build);
        // The first use of each, in an order that does not depend on how the compiler worked.
        var first = uses
            .Select(use => use with { File = Relative(folder, use.File) })
            .OrderBy(use => use.File, StringComparer.Ordinal).ThenBy(use => use.Start.Line).ThenBy(use => use.Start.Column)
            .DistinctBy(use => (use.Type, use.Member));
        foreach (var use in first) Add("Patchbay.Constant", ToJson(use));
        return text.ToString();
    }

    /// <summary>Files outside the project keep only their name: a path would tell who built the mod.</summary>
    static string Relative(string folder, string file)
    {
        string path = folder.Length == 0 ? file : Path.GetRelativePath(folder, file);
        bool outside = Path.IsPathRooted(path) || path.StartsWith("..", StringComparison.Ordinal);
        return outside ? Path.GetFileName(path) : path.Replace('\\', '/');
    }

    static string ToJson(Use use)
    {
        string value = use.Value is null ? "null" : Quote(use.Value);
        return $"{{\"type\":{Quote(use.Type)},\"member\":{Quote(use.Member)},\"value\":{value},"
            + $"\"at\":[{Quote(use.File)},{use.Start.Line},{use.Start.Column},{use.End.Line},{use.End.Column}]}}";
    }

    static string Quote(string text)
    {
        var quoted = new StringBuilder("\"");
        foreach (char letter in text)
        {
            if (letter is '"' or '\\') quoted.Append('\\').Append(letter);
            else if (letter is < ' ' or > '~') quoted.Append($"\\u{(int)letter:x4}");
            else quoted.Append(letter);
        }
        return quoted.Append('"').ToString();
    }
}
