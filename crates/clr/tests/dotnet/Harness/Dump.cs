using System.Collections.Immutable;
using System.Reflection;
using System.Reflection.Emit;
using System.Reflection.Metadata;
using System.Reflection.Metadata.Ecma335;
using System.Reflection.PortableExecutable;
using System.Text;

/// Writes the same text as tests/support/dump.rs.
sealed class Dump : ISignatureTypeProvider<string, object?>, ICustomAttributeTypeProvider<string>
{
    readonly MetadataReader reader;
    readonly PEReader pe;
    readonly MetadataReader? pdb;
    readonly StringBuilder text = new();
    readonly string self;
    readonly Dictionary<string, TypeDefinitionHandle> types = [];

    // Table numbers and the names used on the other side.
    static readonly (int, string)[] Tables =
    [
        (0x00, "Module"), (0x01, "TypeRef"), (0x02, "TypeDef"), (0x04, "Field"), (0x06, "MethodDef"),
        (0x08, "Param"), (0x09, "InterfaceImpl"), (0x0a, "MemberRef"), (0x0b, "Constant"),
        (0x0c, "CustomAttribute"), (0x0d, "FieldMarshal"), (0x0e, "DeclSecurity"), (0x0f, "ClassLayout"),
        (0x10, "FieldLayout"), (0x11, "StandAloneSig"), (0x12, "EventMap"), (0x14, "Event"),
        (0x15, "PropertyMap"), (0x17, "Property"), (0x18, "MethodSemantics"), (0x19, "MethodImpl"),
        (0x1a, "ModuleRef"), (0x1b, "TypeSpec"), (0x1c, "ImplMap"), (0x1d, "FieldRva"), (0x20, "Assembly"),
        (0x21, "AssemblyProcessor"), (0x22, "AssemblyOs"), (0x23, "AssemblyRef"),
        (0x24, "AssemblyRefProcessor"), (0x25, "AssemblyRefOs"), (0x26, "File"), (0x27, "ExportedType"),
        (0x28, "ManifestResource"), (0x29, "NestedClass"), (0x2a, "GenericParam"), (0x2b, "MethodSpec"),
        (0x2c, "GenericParamConstraint"),
    ];

    static readonly HashSet<string> Primitives =
        ["Bool", "Char", "I8", "U8", "I16", "U16", "I32", "U32", "I64", "U64", "F32", "F64"];

    static readonly Dictionary<ushort, OpCode> OpCodes = typeof(OpCodes)
        .GetFields(BindingFlags.Public | BindingFlags.Static)
        .Select(field => (OpCode)field.GetValue(null)!)
        .Where(code => code.OpCodeType != OpCodeType.Nternal)
        .ToDictionary(code => (ushort)code.Value);

    Dump(PEReader pe, MetadataReader reader, MetadataReader? pdb)
    {
        (this.pe, this.reader, this.pdb) = (pe, reader, pdb);
        self = reader.GetString(reader.GetAssemblyDefinition().Name);
        foreach (var handle in reader.TypeDefinitions)
            types[TypeName(handle)] = handle;
    }

    /// Empty if the file is no .NET assembly.
    public static string File(string path)
    {
        using var pe = new PEReader(new MemoryStream(System.IO.File.ReadAllBytes(path)));
        if (!pe.HasMetadata)
            return "";
        MetadataReaderProvider? provider = null;
        foreach (var entry in pe.ReadDebugDirectory())
            if (entry.Type == DebugDirectoryEntryType.EmbeddedPortablePdb)
                provider = pe.ReadEmbeddedPortablePdbDebugDirectoryData(entry);
        var separate = Path.ChangeExtension(path, ".pdb");
        if (provider == null && System.IO.File.Exists(separate))
            provider = MetadataReaderProvider.FromPortablePdbStream(new MemoryStream(System.IO.File.ReadAllBytes(separate)));
        var dump = new Dump(pe, pe.GetMetadataReader(), provider?.GetMetadataReader());
        dump.All();
        provider?.Dispose();
        return dump.text.ToString();
    }

    void Line(string line) => text.Append(line).Append('\n');
    string S(StringHandle handle) => reader.GetString(handle);
    static string Hex(byte[] bytes) => Convert.ToHexString(bytes).ToLowerInvariant();

    static string Hash(byte[] bytes)
    {
        var hash = 0xcbf29ce484222325;
        foreach (var value in bytes)
            hash = (hash ^ value) * 0x100000001b3;
        return $"{bytes.Length}:{hash:x}";
    }

    static string List<T>(IEnumerable<T> items) => string.Join(", ", items);
    static string Array<T>(IEnumerable<T> items) => $"[{List(items)}]";
    static string V(Version version) => Array(new[] { version.Major, version.Minor, version.Build, version.Revision });
    static string Bool(bool value) => value ? "true" : "false";

    void All()
    {
        foreach (var (number, name) in Tables)
            Line($"rows {name} {reader.GetTableRowCount((TableIndex)number)}");
        var assembly = reader.GetAssemblyDefinition();
        Line($"assembly {self} {V(assembly.Version)} '{S(assembly.Culture)}' {Hex(reader.GetBlobBytes(assembly.PublicKey))}");
        Line($"mvid {Hex(reader.GetGuid(reader.GetModuleDefinition().Mvid).ToByteArray())}");
        foreach (var handle in reader.AssemblyReferences)
        {
            var entry = reader.GetAssemblyReference(handle);
            Line($"ref {S(entry.Name)} {V(entry.Version)} '{S(entry.Culture)}' {Hex(reader.GetBlobBytes(entry.PublicKeyOrToken))}");
        }
        for (var row = 1; row <= reader.GetTableRowCount(TableIndex.ModuleRef); row++)
            Line($"library {S(reader.GetModuleReference(MetadataTokens.ModuleReferenceHandle(row)).Name)}");
        foreach (var handle in reader.ManifestResources)
        {
            var resource = reader.GetManifestResource(handle);
            Line($"resource {S(resource.Name)} {(resource.Implementation.IsNil ? Resource(resource) : "elsewhere")}");
        }
        Attributes(EntityHandle.AssemblyDefinition);
        Attributes(EntityHandle.ModuleDefinition);
        foreach (var handle in reader.TypeDefinitions)
            Type(handle);
        foreach (var handle in reader.TypeReferences)
            Line($"TypeRef#{MetadataTokens.GetRowNumber(handle)} {TypeText(handle)}");
        for (var row = 1; row <= reader.GetTableRowCount(TableIndex.TypeSpec); row++)
            Line($"TypeSpec#{row} {TypeText(MetadataTokens.TypeSpecificationHandle(row))}");
        foreach (var handle in reader.MemberReferences)
            Line($"MemberRef#{MetadataTokens.GetRowNumber(handle)} {Member(handle)}");
        for (var row = 1; row <= reader.GetTableRowCount(TableIndex.MethodSpec); row++)
            Line($"MethodSpec#{row} {Member(MetadataTokens.MethodSpecificationHandle(row))}");
    }

    string Resource(ManifestResource resource)
    {
        var data = pe.GetSectionData(pe.PEHeaders.CorHeader!.ResourcesDirectory.RelativeVirtualAddress).GetReader();
        data.Offset = (int)resource.Offset;
        return Hash(data.ReadBytes(data.ReadInt32()));
    }

    void Type(TypeDefinitionHandle handle)
    {
        var type = reader.GetTypeDefinition(handle);
        var parent = type.BaseType.IsNil ? "none" : TypeText(type.BaseType);
        Line($"type {TypeName(handle)} {(int)type.Attributes:x} : {parent} {Layout(type)}");
        Attributes(handle);
        Generics(type.GetGenericParameters());
        foreach (var entry in type.GetInterfaceImplementations())
            Line($" implements {TypeText(reader.GetInterfaceImplementation(entry).Interface)}");
        foreach (var entry in type.GetMethodImplementations())
        {
            var implementation = reader.GetMethodImplementation(entry);
            Line($" override {Member(implementation.MethodBody)} {Member(implementation.MethodDeclaration)}");
        }
        foreach (var entry in type.GetFields())
        {
            var field = reader.GetFieldDefinition(entry);
            var signature = field.DecodeSignature(this, null);
            Line($" field {S(field.Name)} {(int)field.Attributes:x} {signature} @{field.GetOffset()} = {Constant(field.GetDefaultValue())}");
            Attributes(entry);
        }
        foreach (var entry in type.GetMethods())
            Method(entry);
        foreach (var entry in type.GetProperties())
        {
            var property = reader.GetPropertyDefinition(entry);
            var signature = property.DecodeSignature(this, null);
            var accessors = property.GetAccessors();
            Line($" property {S(property.Name)} {(int)property.Attributes:x} {Bool(signature.Header.IsInstance)} "
                + $"{signature.ReturnType} ({List(signature.ParameterTypes)}) get {Name(accessors.Getter)} set {Name(accessors.Setter)}");
            Attributes(entry);
        }
        foreach (var entry in type.GetEvents())
        {
            var definition = reader.GetEventDefinition(entry);
            var accessors = definition.GetAccessors();
            Line($" event {S(definition.Name)} {TypeText(definition.Type)} add {Name(accessors.Adder)} remove {Name(accessors.Remover)}");
            Attributes(entry);
        }
    }

    /// Some obfuscated assemblies contain sizes above two gigabytes, which reflection refuses.
    static string Layout(TypeDefinition type)
    {
        try
        {
            return $"({type.GetLayout().PackingSize}, {type.GetLayout().Size})";
        }
        catch (BadImageFormatException)
        {
            return "too large";
        }
    }

    string Name(MethodDefinitionHandle handle) => handle.IsNil ? "none" : S(reader.GetMethodDefinition(handle).Name);

    void Method(MethodDefinitionHandle handle)
    {
        var method = reader.GetMethodDefinition(handle);
        Line($" method {S(method.Name)} {(int)method.Attributes:x} {(int)method.ImplAttributes:x} {Signature(method.DecodeSignature(this, null))}");
        Attributes(handle);
        Generics(method.GetGenericParameters());
        foreach (var entry in method.GetParameters())
        {
            var param = reader.GetParameter(entry);
            Line($"  param {param.SequenceNumber} {S(param.Name)} {(int)param.Attributes:x} = {Constant(param.GetDefaultValue())}");
            Attributes(entry);
        }
        var import = method.GetImport();
        if (!import.Module.IsNil)
            Line($"  pinvoke {S(reader.GetModuleReference(import.Module).Name)} {S(import.Name)} {(int)import.Attributes:x}");
        if (method.RelativeVirtualAddress != 0 && ((int)method.ImplAttributes & 7) == 0)
            Body(pe.GetMethodBody(method.RelativeVirtualAddress));
        if (pdb == null)
            return;
        foreach (var point in pdb.GetMethodDebugInformation(handle).GetSequencePoints())
        {
            var span = point.IsHidden ? "hidden" : $"{point.StartLine}:{point.StartColumn}-{point.EndLine}:{point.EndColumn}";
            Line($"  line {point.Offset} {pdb.GetString(pdb.GetDocument(point.Document).Name)} {span}");
        }
    }

    void Body(MethodBodyBlock body)
    {
        var locals = body.LocalSignature.IsNil
            ? []
            : reader.GetStandaloneSignature(body.LocalSignature).DecodeLocalSignature(this, null);
        var code = new StringBuilder();
        var count = Instructions(body.GetILReader(), code);
        Line($"  body {body.MaxStack} {Bool(body.LocalVariablesInitialized)} ({List(locals)}) {count} instructions {Hash(Encoding.UTF8.GetBytes(code.ToString()))}");
        foreach (var region in body.ExceptionRegions)
        {
            var kind = region.Kind switch
            {
                ExceptionRegionKind.Catch => $"catch {MetadataTokens.GetToken(region.CatchType):x}",
                ExceptionRegionKind.Filter => $"filter {region.FilterOffset}",
                _ => region.Kind.ToString().ToLowerInvariant(),
            };
            Line($"  try {region.TryOffset}-{region.TryOffset + region.TryLength} "
                + $"{region.HandlerOffset}-{region.HandlerOffset + region.HandlerLength} {kind}");
        }
    }

    int Instructions(BlobReader il, StringBuilder code)
    {
        var count = 0;
        for (; il.RemainingBytes > 0; count++)
        {
            var offset = il.Offset;
            ushort number = il.ReadByte();
            if (number == 0xfe)
                number = (ushort)(0xfe00 | il.ReadByte());
            // The two instructions reflection does not know.
            var name = number == 0xfe19 ? "no." : OpCodes[number].Name!;
            var kind = number == 0xfe19 ? OperandType.ShortInlineVar : OpCodes[number].OperandType;
            string operand;
            switch (kind)
            {
                case OperandType.InlineNone: operand = ""; break;
                case OperandType.ShortInlineI when number == 0x1f: operand = il.ReadSByte().ToString(); break;
                case OperandType.ShortInlineI:
                case OperandType.ShortInlineVar: operand = il.ReadByte().ToString(); break;
                case OperandType.InlineVar: operand = il.ReadUInt16().ToString(); break;
                case OperandType.InlineI: operand = il.ReadInt32().ToString(); break;
                case OperandType.InlineI8: operand = il.ReadInt64().ToString(); break;
                case OperandType.ShortInlineR: operand = il.ReadUInt32().ToString("x"); break;
                case OperandType.InlineR: operand = il.ReadUInt64().ToString("x"); break;
                case OperandType.ShortInlineBrTarget: { var by = il.ReadSByte(); operand = (il.Offset + by).ToString(); break; }
                case OperandType.InlineBrTarget: { var by = il.ReadInt32(); operand = (il.Offset + by).ToString(); break; }
                case OperandType.InlineSwitch:
                    var distances = new int[il.ReadInt32()];
                    for (var i = 0; i < distances.Length; i++)
                        distances[i] = il.ReadInt32();
                    operand = Array(distances.Select(by => il.Offset + by));
                    break;
                case OperandType.InlineString:
                    var text = reader.GetUserString((UserStringHandle)MetadataTokens.Handle(il.ReadInt32()));
                    operand = Hash(Encoding.UTF8.GetBytes(text));
                    break;
                default: operand = il.ReadInt32().ToString("x"); break;
            }
            code.Append(offset).Append(' ').Append(name).Append(' ').Append(operand).Append('\n');
        }
        return count;
    }

    void Generics(GenericParameterHandleCollection handles)
    {
        foreach (var handle in handles)
        {
            var param = reader.GetGenericParameter(handle);
            var constraints = param.GetConstraints().Select(entry => TypeText(reader.GetGenericParameterConstraint(entry).Type));
            Line($"  generic {param.Index} {S(param.Name)} {(int)param.Attributes:x} ({List(constraints)})");
        }
    }

    void Attributes(EntityHandle target)
    {
        foreach (var handle in reader.GetCustomAttributes(target))
        {
            var attribute = reader.GetCustomAttribute(handle);
            var constructor = attribute.Constructor;
            var type = constructor.Kind == HandleKind.MethodDefinition
                ? reader.GetMethodDefinition((MethodDefinitionHandle)constructor).GetDeclaringType()
                : reader.GetMemberReference((MemberReferenceHandle)constructor).Parent;
            var name = TypeText(type);
            // Without the assembly, and for generic attributes only the definition.
            name = name[(name.IndexOf(']') + 1)..];
            if (type.Kind == HandleKind.TypeSpecification)
                name = name.Split('<')[0];
            string values;
            try
            {
                var decoded = attribute.DecodeValue(this);
                values = List(decoded.FixedArguments.Select(argument => Value(argument.Type, argument.Value))
                    .Concat(decoded.NamedArguments.Select(argument =>
                        $"{argument.Kind.ToString().ToLowerInvariant()} {argument.Name}={Value(argument.Type, argument.Value)}")));
            }
            catch (Exception error) when (error is BadImageFormatException or UnknownEnum)
            {
                values = "error";
            }
            Line($"  [{name}({values})]");
        }
    }

    string Value(string type, object? value)
    {
        // Enums and types carry their name; everything else is a plain value.
        if (value is ImmutableArray<CustomAttributeTypedArgument<string>> elements)
            return elements.IsDefault ? "null" : Array(elements.Select(element => Value(element.Type, element.Value)));
        if (value is string text && IsSystemType(type))
            return $"typeof {text}";
        if (value is not (null or string) && !Primitives.Contains(type))
            return $"enum {Primitive(value)}";
        return Primitive(value);
    }

    static string Primitive(object? value) => value switch
    {
        null => "null",
        bool flag => Bool(flag),
        char unit => $"char {(int)unit}",
        float number => $"f32 {BitConverter.SingleToUInt32Bits(number):x}",
        double number => $"f64 {BitConverter.DoubleToUInt64Bits(number):x}",
        string text => $"text {Hash(Encoding.UTF8.GetBytes(text))}",
        _ => value.ToString()!,
    };

    string Constant(ConstantHandle handle)
    {
        if (handle.IsNil)
            return "none";
        var constant = reader.GetConstant(handle);
        return Primitive(reader.GetBlobReader(constant.Value).ReadConstant(constant.TypeCode));
    }

    string TypeText(EntityHandle handle) => handle.Kind switch
    {
        HandleKind.TypeDefinition => $"[{self}]{TypeName((TypeDefinitionHandle)handle)}",
        HandleKind.TypeReference => RefName((TypeReferenceHandle)handle),
        _ => reader.GetTypeSpecification((TypeSpecificationHandle)handle).DecodeSignature(this, null),
    };

    string TypeName(TypeDefinitionHandle handle)
    {
        var type = reader.GetTypeDefinition(handle);
        var outer = type.GetDeclaringType();
        if (!outer.IsNil)
            return $"{TypeName(outer)}+{S(type.Name)}";
        return type.Namespace.IsNil ? S(type.Name) : $"{S(type.Namespace)}.{S(type.Name)}";
    }

    string RefName(TypeReferenceHandle handle)
    {
        var type = reader.GetTypeReference(handle);
        if (type.ResolutionScope.Kind == HandleKind.TypeReference)
            return $"{RefName((TypeReferenceHandle)type.ResolutionScope)}+{S(type.Name)}";
        var assembly = type.ResolutionScope.Kind == HandleKind.AssemblyReference
            ? S(reader.GetAssemblyReference((AssemblyReferenceHandle)type.ResolutionScope).Name)
            : self;
        return $"[{assembly}]" + (type.Namespace.IsNil ? S(type.Name) : $"{S(type.Namespace)}.{S(type.Name)}");
    }

    string Member(EntityHandle handle)
    {
        switch (handle.Kind)
        {
            case HandleKind.MethodDefinition:
                var method = reader.GetMethodDefinition((MethodDefinitionHandle)handle);
                return $"{TypeText(method.GetDeclaringType())}::{S(method.Name)} {Signature(method.DecodeSignature(this, null))} <>";
            case HandleKind.MethodSpecification:
                var spec = reader.GetMethodSpecification((MethodSpecificationHandle)handle);
                return Member(spec.Method)[..^2] + $"<{List(spec.DecodeSignature(this, null))}>";
            default:
                var member = reader.GetMemberReference((MemberReferenceHandle)handle);
                var parent = member.Parent.Kind == HandleKind.MethodDefinition
                    ? reader.GetMethodDefinition((MethodDefinitionHandle)member.Parent).GetDeclaringType()
                    : member.Parent;
                var signature = member.GetKind() == MemberReferenceKind.Field
                    ? member.DecodeFieldSignature(this, null)
                    : Signature(member.DecodeMethodSignature(this, null));
                return $"{TypeText(parent)}::{S(member.Name)} {signature} <>";
        }
    }

    static string Signature(MethodSignature<string> signature)
    {
        var convention = signature.Header.CallingConvention switch
        {
            SignatureCallingConvention.Default => "Managed",
            SignatureCallingConvention.CDecl => "C",
            SignatureCallingConvention.VarArgs => "VarArg",
            var other => other.ToString(),
        };
        return $"{convention} {Bool(signature.Header.IsInstance)} {Bool(signature.Header.HasExplicitThis)} "
            + $"{signature.GenericParameterCount} {signature.ReturnType} ({List(signature.ParameterTypes)}) {signature.RequiredParameterCount}";
    }

    public string GetPrimitiveType(PrimitiveTypeCode code) => code switch
    {
        PrimitiveTypeCode.Boolean => "Bool",
        PrimitiveTypeCode.SByte => "I8",
        PrimitiveTypeCode.Byte => "U8",
        PrimitiveTypeCode.Int16 => "I16",
        PrimitiveTypeCode.UInt16 => "U16",
        PrimitiveTypeCode.Int32 => "I32",
        PrimitiveTypeCode.UInt32 => "U32",
        PrimitiveTypeCode.Int64 => "I64",
        PrimitiveTypeCode.UInt64 => "U64",
        PrimitiveTypeCode.Single => "F32",
        PrimitiveTypeCode.Double => "F64",
        _ => code.ToString(),
    };

    public string GetTypeFromDefinition(MetadataReader _, TypeDefinitionHandle handle, byte kind) => Kind(kind) + TypeText(handle);
    public string GetTypeFromReference(MetadataReader _, TypeReferenceHandle handle, byte kind) => Kind(kind) + TypeText(handle);
    public string GetTypeFromSpecification(MetadataReader _, object? context, TypeSpecificationHandle handle, byte kind) => Kind(kind) + TypeText(handle);
    // Kind 0 is a modifier, which is neither.
    static string Kind(byte kind) => kind switch { 0x11 => "value ", 0x12 => "class ", _ => "" };
    public string GetGenericInstantiation(string type, ImmutableArray<string> arguments) => $"{type}<{List(arguments)}>";
    public string GetSZArrayType(string element) => $"{element}[]";
    public string GetArrayType(string element, ArrayShape shape) => $"{element}[{shape.Rank}; {Array(shape.Sizes)}; {Array(shape.LowerBounds)}]";
    public string GetPointerType(string element) => $"{element}*";
    public string GetByReferenceType(string element) => $"{element}&";
    public string GetPinnedType(string element) => $"{element} pinned";
    public string GetGenericTypeParameter(object? context, int index) => $"!{index}";
    public string GetGenericMethodParameter(object? context, int index) => $"!!{index}";
    public string GetFunctionPointerType(MethodSignature<string> signature) => $"method {Signature(signature)}";
    public string GetModifiedType(string modifier, string type, bool required) => $"{type} {(required ? "modreq" : "modopt")}({modifier})";

    public string GetSystemType() => "class [System.Runtime]System.Type";
    public bool IsSystemType(string type) => type.EndsWith("]System.Type");
    public string GetTypeFromSerializedName(string name) => name;

    /// Enums of other assemblies count as int, except for one that is not and is used often.
    public PrimitiveTypeCode GetUnderlyingEnumType(string type)
    {
        // Either `[Assembly]Name` from a signature or `Name, Assembly, Version=...` from the arguments.
        var parts = type.StartsWith('[') ? type[1..].Split(']').Reverse().ToArray() : type.Split(',');
        var name = parts[0];
        if (name == "System.Diagnostics.Tracing.EventKeywords")
            return PrimitiveTypeCode.Int64;
        if ((parts.Length > 1 && parts[1].Trim() != self) || !types.TryGetValue(name, out var handle))
            return PrimitiveTypeCode.Int32;
        foreach (var entry in reader.GetTypeDefinition(handle).GetFields())
        {
            var field = reader.GetFieldDefinition(entry);
            if ((field.Attributes & FieldAttributes.Static) == 0)
                return (PrimitiveTypeCode)reader.GetBlobBytes(field.Signature)[1];
        }
        throw new UnknownEnum();
    }

    sealed class UnknownEnum : Exception;
}
