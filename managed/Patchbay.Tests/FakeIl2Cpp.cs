using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

internal enum Code
{
    Void = 0x01, Boolean = 0x02, Int32 = 0x08, Single = 0x0C, Double = 0x0D, String = 0x0E, Pointer = 0x0F,
    ValueType = 0x11, Class = 0x12, Array = 0x1D, Object = 0x1C, IntPtr = 0x18, Int64 = 0x0A,
}

/// <summary>An <c>Il2CppType</c>. The handle is unique, everything else is looked up.</summary>
internal sealed class FakeType(FakeClass type, Code code, bool byRef = false)
{
    public readonly FakeClass Class = type;
    public readonly Code Code = code;
    public readonly bool ByRef = byRef;
    public readonly nint Handle = FakeIl2Cpp.NewHandle();
}

internal sealed record FakeField(string Name, FakeType Type, int Offset, bool IsStatic)
{
    public readonly nint Handle = FakeIl2Cpp.NewHandle();
}

/// <summary>A <c>MethodInfo</c>. The parts the runtime reads directly are at their real offsets.</summary>
internal sealed unsafe class FakeMethod
{
    public required string Name;
    public required FakeType Result;
    public FakeType[] Parameters = [];
    public uint Flags;
    public nint Function;
    public FakeClass Class = null!;
    /// <summary>For generic definitions: builds the method for one set of type arguments.</summary>
    public Func<FakeClass[], FakeMethod>? Close;
    public readonly nint Handle = (nint)NativeMemory.AllocZeroed(0x58);

    public const uint Static = 0x10, Virtual = 0x40;

    public void Publish(FakeClass type)
    {
        Class = type;
        *(nint*)Handle = *(nint*)(Handle + 0x08) = Function == 0 ? 0 : Native.Function(Function);
        *(nint*)(Handle + 0x10) = (nint)(delegate* unmanaged[Cdecl]<nint, nint, nint, nint*, void*, void>)&FakeIl2Cpp.Invoker;
        *(ushort*)(Handle + 0x4C) = (ushort)Flags;
        *(byte*)(Handle + 0x52) = (byte)Parameters.Length;
        FakeIl2Cpp.Methods[Handle] = this;
    }
}

internal sealed class FakeClass
{
    public required string Space, Name;
    public FakeClass? Parent, Element;
    public bool IsValueType;
    /// <summary>Size of the value for structs, of the whole object for classes.</summary>
    public int Size = 0x10;
    public Code TypeCode = Code.Class;
    public readonly List<FakeField> Fields = [];
    public readonly List<FakeMethod> Methods = [];
    public readonly List<FakeClass> Interfaces = [];
    /// <summary>For generic definitions.</summary>
    public Func<FakeClass[], FakeClass>? Close;
    public Action? StaticConstructor;
    public readonly nint Handle = FakeIl2Cpp.NewHandle();
    public FakeType Type => field ??= FakeIl2Cpp.Add(new FakeType(this, TypeCode));
    public FakeType Ref => field ??= FakeIl2Cpp.Add(new FakeType(this, TypeCode, byRef: true));

    public FakeClass() => FakeIl2Cpp.Classes[Handle] = this;

    public int StorageSize => IsValueType ? Size : 8;

    public FakeClass Add(params FakeMethod[] methods)
    {
        foreach (var method in methods)
        {
            method.Publish(this);
            Methods.Add(method);
        }
        return this;
    }

    public bool IsA(FakeClass other) => this == other || Interfaces.Contains(other) || (Parent?.IsA(other) ?? false);
}

/// <summary>
/// Just enough of IL2CPP to run calls, fields, arrays, delegates, generics and hooks against real
/// memory and real registers. It has no collector: a test says which objects are gone.
/// </summary>
internal static unsafe class FakeIl2Cpp
{
    public static readonly Dictionary<nint, FakeClass> Classes = [];
    public static readonly Dictionary<nint, FakeType> Types = [];
    public static readonly Dictionary<nint, FakeMethod> Methods = [];
    static readonly Dictionary<nint, FakeField> Fields = [];
    static readonly Dictionary<string, nint> Exports = [];
    static readonly Dictionary<nint, List<FakeClass>> Images = [];
    static readonly List<(nint Assembly, nint Image, string Name)> Assemblies = [];
    static readonly Dictionary<nint, nint> Handles = [];
    static readonly Dictionary<FakeClass, FakeClass> Arrays = [];
    static readonly Dictionary<nint, nint> TypeObjects = [];
    static readonly Dictionary<nint, nint> Names = [];
    static readonly Dictionary<nint, nint> Statics = [];
    static readonly HashSet<nint> WeakHandles = [];
    static readonly HashSet<nint> Initialized = [];
    static nint nextHandle = 0x10;
    static HostApi* host;

    /// <summary>Exception on its way through native frames.</summary>
    [ThreadStatic] public static nint Pending;

    public static int StrongHandles { get { lock (Handles) return Handles.Count - WeakHandles.Count; } }
    public static int Barriers;
    public static readonly List<string> Log = [];

    public static nint NewHandle() => (nint)NativeMemory.AllocZeroed(16);

    public static FakeType Add(FakeType type)
    {
        Types[type.Handle] = type;
        return type;
    }

    public static nint AddImage(string name, params FakeClass[] classes)
    {
        nint image = NewHandle();
        Images[image] = [.. classes];
        Assemblies.Add((NewHandle(), image, name));
        return image;
    }

    public static FakeField AddField(FakeClass type, string name, FakeType fieldType, int offset, bool isStatic = false)
    {
        var field = new FakeField(name, fieldType, offset, isStatic);
        type.Fields.Add(field);
        Fields[field.Handle] = field;
        if (isStatic) Statics[field.Handle] = (nint)NativeMemory.AllocZeroed(16);
        return field;
    }

    public static HostApi* Host()
    {
        if (host != null) return host;
        foreach (var method in typeof(FakeIl2Cpp).GetMethods(BindingFlags.Static | BindingFlags.NonPublic | BindingFlags.Public))
            if (method.IsDefined(typeof(UnmanagedCallersOnlyAttribute))) Exports[method.Name] = method.MethodHandle.GetFunctionPointer();
        host = (HostApi*)NativeMemory.AllocZeroed((nuint)sizeof(HostApi));
        *host = new HostApi
        {
            Size = (uint)sizeof(HostApi),
            Abi = 1,
            Log = &WriteLog,
            Il2CppExport = &FindExport,
            Call = &GuardedCall,
            InstallHook = &InstallHook,
        };
        return host;
    }

    public static nint Export(string name) => Exports.GetValueOrDefault(name);

    public static nint NewObject(FakeClass type, int extra = 0)
    {
        nint result = (nint)NativeMemory.AllocZeroed((nuint)((type.IsValueType ? 0x10 + type.Size : type.Size) + extra));
        *(nint*)result = type.Handle;
        return result;
    }

    public static nint NewString(string text)
    {
        nint result = NewObject(FakeGame.String, 0x10 + text.Length * 2);
        *(int*)(result + 0x10) = text.Length;
        text.CopyTo(new Span<char>((char*)(result + 0x14), text.Length));
        return result;
    }

    public static string? ReadString(nint text) => text == 0 ? null : new string((char*)(text + 0x14), 0, *(int*)(text + 0x10));

    /// <summary>What a game function does to throw. It has to return right after it.</summary>
    public static void Throw(string message)
    {
        nint exception = NewObject(FakeGame.Exception);
        *(nint*)(exception + 0x10) = NewString(message);
        Pending = exception;
    }

    /// <summary>Pretends that the collector removed an object.</summary>
    public static void Collect(nint instance)
    {
        foreach (nint handle in WeakHandles)
            if (Handles[handle] == instance) Handles[handle] = 0;
    }

    static nint NameOf(nint key, string name)
    {
        if (!Names.TryGetValue(key, out nint text)) Names[key] = text = Marshal.StringToCoTaskMemUTF8(name);
        return text;
    }

    static string Text(byte* text) => Marshal.PtrToStringUTF8((nint)text)!;

    static nint TypeObject(FakeClass type)
    {
        if (TypeObjects.TryGetValue(type.Handle, out nint known)) return known;
        nint result = NewObject(FakeGame.Type, 0x10);
        *(nint*)(result + 0x10) = type.Handle;
        return TypeObjects[type.Handle] = result;
    }

    public static FakeClass[] TypesIn(nint array)
    {
        var types = new FakeClass[*(int*)(array + 0x18)];
        for (int i = 0; i < types.Length; i++) types[i] = Classes[*(nint*)(((nint*)(array + 0x20))[i] + 0x10)];
        return types;
    }

    /// <summary><c>System.Type.MakeGenericType</c></summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    public static nint MakeGenericType(nint self, nint types, nint method)
    {
        return TypeObject(Classes[*(nint*)(self + 0x10)].Close!(TypesIn(types)));
    }

    /// <summary><c>System.Reflection.MethodInfo.MakeGenericMethod</c></summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    public static nint MakeGenericMethod(nint self, nint types, nint method)
    {
        var definition = Methods[*(nint*)(self + 0x10)];
        var closed = definition.Close!(TypesIn(types));
        closed.Publish(definition.Class);
        nint result = NewObject(FakeGame.MethodInfo, 0x10);
        *(nint*)(result + 0x10) = closed.Handle;
        return result;
    }

    /// <summary>
    /// The invoker of every method. Works out the native signature on its own, so that a mistake
    /// in the runtime's layout code does not cancel itself out.
    /// </summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    public static void Invoker(nint code, nint info, nint self, nint* arguments, void* result)
    {
        var method = Methods[info];
        var returned = method.Result;
        bool isFloat = returned.Code is Code.Single or Code.Double;
        bool hidden = returned.Class.IsValueType && returned.Class.Size is not (1 or 2 or 4 or 8);
        ulong* slots = stackalloc ulong[40];
        int count = 0;
        if (hidden) slots[count++] = (ulong)result;
        if ((method.Flags & FakeMethod.Static) == 0) slots[count++] = (ulong)self;
        for (int i = 0; i < method.Parameters.Length; i++)
        {
            var type = method.Parameters[i];
            ulong slot = (ulong)arguments[i];
            if (!type.ByRef && type.Class.IsValueType && type.Code != Code.Pointer && type.Class.Size is 1 or 2 or 4 or 8)
            {
                // Garbage above a small value, as in a real register.
                ulong value = 0xCDCDCDCDCDCDCDCD;
                Buffer.MemoryCopy((void*)arguments[i], &value, 8, type.Class.Size);
                slot = value;
            }
            slots[count++] = slot;
        }
        slots[count++] = (ulong)info;
        CallResult outcome;
        Native.Call(code, slots, (nuint)count, &outcome);
        if (Pending != 0 || hidden || returned.Code == Code.Void) return;
        Buffer.MemoryCopy(isFloat ? &outcome.Float : &outcome.Int, result, 8, returned.Class.StorageSize);
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void WriteLog(uint level, Text source, Text text)
    {
        lock (Log) Log.Add($"{(ModLog.Level)level} [{source}] {text}");
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint FindExport(byte* name) => Export(Text(name));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void GuardedCall(nint code, ulong* slots, nuint count, CallResult* result)
    {
        Native.Call(code, slots, count, result);
        result->Exception = Pending;
        Pending = 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static uint InstallHook(nint function, nint context, delegate* unmanaged[Cdecl]<nint, CallFrame*, uint> dispatcher, HookInfo* info)
    {
        if (FakeGame.Unhookable == function)
        {
            ReadOnlySpan<byte> problem = "the function is only 3 bytes long, too short to hook"u8;
            problem.CopyTo(new Span<byte>(info->Problem, 256));
            info->ProblemLength = (uint)problem.Length;
            return 1;
        }
        info->Original = Native.Hook(function, context, dispatcher, (nint)(delegate* unmanaged[Cdecl]<nint, void>)&Raise);
        return 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void Raise(nint exception) => Pending = exception;

    // The exports. Their names are the ones of the real functions.
#pragma warning disable IDE1006
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_domain_get() => 1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_get_corlib() => Assemblies[0].Image;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint* il2cpp_domain_get_assemblies(nint domain, nuint* count)
    {
        *count = (nuint)Assemblies.Count;
        var list = (nint*)NativeMemory.Alloc((nuint)(Assemblies.Count * 8));
        for (int i = 0; i < Assemblies.Count; i++) list[i] = Assemblies[i].Assembly;
        return list;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_assembly_get_image(nint assembly) => Assemblies.Single(item => item.Assembly == assembly).Image;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_image_get_class(nint image, nuint index) => Images[image][(int)index].Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_image_get_name(nint image) => NameOf(image, Assemblies.Single(item => item.Image == image).Name);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_from_name(nint image, byte* space, byte* name)
    {
        var (wantedSpace, wantedName) = (Text(space), Text(name));
        return Images[image].Find(type => type.Space == wantedSpace && type.Name == wantedName)?.Handle ?? 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_field_from_name(nint type, byte* name)
    {
        string wanted = Text(name);
        return Classes[type].Fields.Find(field => field.Name == wanted)?.Handle ?? 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_name(nint type) => NameOf(type, Classes[type].Name);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_namespace(nint type) => NameOf(type + 1, Classes[type].Space);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_declaring_type(nint type) => 0;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_type(nint type) => Classes[type].Type.Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_from_type(nint type) => Types[type].Class.Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_from_system_type(nint type) => *(nint*)(type + 0x10);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_methods(nint type, nint* iterator)
    {
        var methods = Classes[type].Methods;
        return *iterator < methods.Count ? methods[(int)(*iterator)++].Handle : 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_class_get_fields(nint type, nint* iterator)
    {
        var fields = Classes[type].Fields;
        return *iterator < fields.Count ? fields[(int)(*iterator)++].Handle : 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte il2cpp_class_is_valuetype(nint type) => Classes[type].IsValueType ? (byte)1 : (byte)0;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int il2cpp_class_value_size(nint type, uint* alignment) => Classes[type].Size;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte il2cpp_class_is_assignable_from(nint wanted, nint actual) => Classes[actual].IsA(Classes[wanted]) ? (byte)1 : (byte)0;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_array_class_get(nint element, uint rank)
    {
        var type = Classes[element];
        if (!Arrays.TryGetValue(type, out var array))
        {
            Arrays[type] = array = new FakeClass { Space = type.Space, Name = type.Name + "[]", Element = type, Parent = FakeGame.Object, TypeCode = Code.Array };
        }
        return array.Handle;
    }

    public static FakeClass ArrayOf(FakeClass element) => Classes[((delegate* unmanaged[Cdecl]<nint, uint, nint>)&il2cpp_array_class_get)(element.Handle, 1)];

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_array_new(nint element, nuint length)
    {
        var type = Classes[element];
        nint array = NewObject(ArrayOf(type), 0x10 + (int)length * type.StorageSize);
        *(nuint*)(array + 0x18) = length;
        return array;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_object_new(nint type) => NewObject(Classes[type]);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_object_get_virtual_method(nint instance, nint method)
    {
        var wanted = Methods[method];
        for (var type = Classes[*(nint*)instance]; type is not null; type = type.Parent)
            if (type.Methods.Find(candidate => candidate.Name == wanted.Name && candidate.Parameters.Length == wanted.Parameters.Length) is { } found)
                return found.Handle;
        return method;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_value_box(nint type, void* value)
    {
        nint box = NewObject(Classes[type]);
        Buffer.MemoryCopy(value, (void*)(box + 0x10), Classes[type].Size, Classes[type].Size);
        return box;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_string_new_utf16(char* text, int length) => NewString(new string(text, 0, length));

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nuint il2cpp_field_get_offset(nint field) => (nuint)Fields[field].Offset;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_field_get_type(nint field) => Fields[field].Type.Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_field_static_get_value(nint field, void* value) =>
        Buffer.MemoryCopy((void*)Statics[field], value, 16, Fields[field].Type.Class.StorageSize);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_field_static_set_value(nint field, void* value)
    {
        var type = Fields[field].Type.Class;
        if (type.IsValueType) Buffer.MemoryCopy(value, (void*)Statics[field], 16, type.Size);
        else *(nint*)Statics[field] = (nint)value;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_name(nint method) => NameOf(method, Methods[method].Name);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static uint il2cpp_method_get_flags(nint method, uint* implementation) => Methods[method].Flags;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static uint il2cpp_method_get_param_count(nint method) => (uint)Methods[method].Parameters.Length;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_param(nint method, uint index) => Methods[method].Parameters[index].Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_return_type(nint method) => Methods[method].Result.Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_class(nint method) => Methods[method].Class.Handle;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_object(nint method, nint type)
    {
        nint result = NewObject(FakeGame.MethodInfo, 0x10);
        *(nint*)(result + 0x10) = method;
        return result;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_method_get_from_reflection(nint method) => *(nint*)(method + 0x10);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte il2cpp_method_is_generic(nint method) => Methods[method].Close is null ? (byte)0 : (byte)1;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte il2cpp_method_is_inflated(nint method) => Methods[method].Class.Name.Contains('<') ? (byte)1 : (byte)0;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_type_get_object(nint type) => TypeObject(Types[type].Class);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static int il2cpp_type_get_type(nint type) => (int)Types[type].Code;

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static byte il2cpp_type_is_byref(nint type) => Types[type].ByRef ? (byte)1 : (byte)0;

    static nint NewGcHandle(nint instance, bool weak)
    {
        lock (Handles)
        {
            nextHandle += 8;
            Handles[nextHandle] = instance;
            if (weak) WeakHandles.Add(nextHandle);
            return nextHandle;
        }
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_gchandle_new(nint instance, byte pinned) => NewGcHandle(instance, false);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_gchandle_new_weakref(nint instance, byte track) => NewGcHandle(instance, true);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static nint il2cpp_gchandle_get_target(nint handle)
    {
        lock (Handles) return Handles[handle];
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_gchandle_free(nint handle)
    {
        lock (Handles)
        {
            if (!Handles.Remove(handle)) Environment.FailFast("A handle was freed twice.");
            WeakHandles.Remove(handle);
        }
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_gc_wbarrier_set_field(nint instance, void* location, nint value)
    {
        *(nint*)location = value;
        Barriers++;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_format_exception(nint exception, byte* text, int size) =>
        Copy($"{Classes[*(nint*)exception].Name}: {ReadString(*(nint*)(exception + 0x10))}", text, size);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_format_stack_trace(nint exception, byte* text, int size) => Copy("at Game.Player.Parse", text, size);

    static void Copy(string from, byte* to, int size)
    {
        int count = Encoding.UTF8.GetBytes(from, new Span<byte>(to, size - 1));
        to[count] = 0;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void il2cpp_runtime_class_init(nint type)
    {
        if (Initialized.Add(type)) Classes[type].StaticConstructor?.Invoke();
    }
#pragma warning restore IDE1006
}
