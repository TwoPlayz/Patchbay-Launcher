using System.Runtime.InteropServices;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>What a guarded native call returned. Mirrors <c>CallResult</c> in crates/detour.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct CallResult
{
    public ulong Int;
    public ulong Float;
    public nint Exception;
}

/// <summary>
/// The functions <c>GameAssembly.dll</c> exports. Il2Cpp has no other stable interface; the few
/// structure offsets used here are in <see cref="Layout"/>.
/// </summary>
internal static unsafe class Il2Cpp
{
    /// <summary>Offsets inside IL2CPP's own structures, checked against the game's code.</summary>
    public static class Layout
    {
        /// <summary>Size of the object header; the fields of a boxed struct start here.</summary>
        public const int Header = 0x10;
        public const int StringLength = 0x10;
        public const int StringText = 0x14;
        public const int ArrayLength = 0x18;
        public const int ArrayData = 0x20;
        public const int MethodCode = 0x00;
        public const int MethodVirtualCode = 0x08;
        public const int MethodInvoker = 0x10;
        public const int MethodSize = 0x58;
    }

    /// <summary>Values of <c>Il2CppTypeEnum</c> that need special treatment.</summary>
    public static class TypeCode
    {
        public const int Void = 0x01, Single = 0x0C, Double = 0x0D, Pointer = 0x0F, FunctionPointer = 0x1B;
    }

    public static bool Ready { get; private set; }

    /// <summary>
    /// Calls a native function with 8-byte argument slots and hands back an IL2CPP exception as a
    /// value. Everything that can throw must go through it: a C++ exception that reaches a .NET
    /// frame ends the process.
    /// </summary>
    public static delegate* unmanaged[Cdecl]<nint, ulong*, nuint, CallResult*, void> Call;

    public static delegate* unmanaged[Cdecl]<nint> DomainGet, GetCorlib;
    public static delegate* unmanaged[Cdecl]<nint, nuint*, nint*> DomainGetAssemblies;
    public static delegate* unmanaged[Cdecl]<nint, nint> AssemblyGetImage;
    public static delegate* unmanaged[Cdecl]<nint, nuint, nint> ImageGetClass;
    public static delegate* unmanaged[Cdecl]<nint, byte*> ImageGetName;
    public static delegate* unmanaged[Cdecl]<nint, byte*, byte*, nint> ClassFromName;
    public static delegate* unmanaged[Cdecl]<nint, byte*, nint> ClassGetFieldFromName;
    public static delegate* unmanaged[Cdecl]<nint, byte*> ClassGetName, ClassGetNamespace, MethodGetName;
    public static delegate* unmanaged[Cdecl]<nint, nint> ClassGetDeclaringType, ClassGetType, ClassFromType,
        ClassFromSystemType, FieldGetType, MethodGetReturnType, MethodGetClass, MethodFromReflection, TypeGetObject, ObjectNew;
    public static delegate* unmanaged[Cdecl]<nint, nint*, nint> ClassGetMethods, ClassGetFields;
    public static delegate* unmanaged[Cdecl]<nint, byte> ClassIsValueType, MethodIsGeneric, MethodIsInflated, TypeIsByRef;
    public static delegate* unmanaged[Cdecl]<nint, uint*, int> ClassValueSize;
    public static delegate* unmanaged[Cdecl]<nint, nint, byte> ClassIsAssignableFrom;
    public static delegate* unmanaged[Cdecl]<nint, uint, nint> ArrayClassGet, MethodGetParam;
    public static delegate* unmanaged[Cdecl]<nint, nuint, nint> ArrayNew;
    public static delegate* unmanaged[Cdecl]<nint, nint, nint> ObjectGetVirtualMethod, MethodGetObject;
    public static delegate* unmanaged[Cdecl]<nint, void*, nint> ValueBox;
    public static delegate* unmanaged[Cdecl]<char*, int, nint> StringNew;
    public static delegate* unmanaged[Cdecl]<nint, nuint> FieldGetOffset;
    public static delegate* unmanaged[Cdecl]<nint, void*, void> FieldStaticGet, FieldStaticSet;
    public static delegate* unmanaged[Cdecl]<nint, uint*, uint> MethodGetFlags;
    public static delegate* unmanaged[Cdecl]<nint, uint> MethodGetParamCount;
    public static delegate* unmanaged[Cdecl]<nint, int> TypeGetType;
    public static delegate* unmanaged[Cdecl]<nint, byte, nint> HandleNew, HandleNewWeak;
    public static delegate* unmanaged[Cdecl]<nint, nint> HandleGetTarget;
    public static delegate* unmanaged[Cdecl]<nint, void> HandleFree;
    public static delegate* unmanaged[Cdecl]<nint, void*, nint, void> SetReference;
    public static delegate* unmanaged[Cdecl]<nint, byte*, int, void> FormatException, FormatStackTrace;

    static nint classInit;

    /// <summary>Resolves every export. Throws if the game lacks one, before anything has been changed.</summary>
    public static void Start(Func<string, nint> export, delegate* unmanaged[Cdecl]<nint, ulong*, nuint, CallResult*, void> call)
    {
        nint Find(string name) => export("il2cpp_" + name) is var address and not 0
            ? address
            : throw new EntryPointNotFoundException($"the game does not export il2cpp_{name}");

        Call = call;
        DomainGet = (delegate* unmanaged[Cdecl]<nint>)Find("domain_get");
        GetCorlib = (delegate* unmanaged[Cdecl]<nint>)Find("get_corlib");
        DomainGetAssemblies = (delegate* unmanaged[Cdecl]<nint, nuint*, nint*>)Find("domain_get_assemblies");
        AssemblyGetImage = (delegate* unmanaged[Cdecl]<nint, nint>)Find("assembly_get_image");
        ImageGetClass = (delegate* unmanaged[Cdecl]<nint, nuint, nint>)Find("image_get_class");
        ImageGetName = (delegate* unmanaged[Cdecl]<nint, byte*>)Find("image_get_name");
        ClassFromName = (delegate* unmanaged[Cdecl]<nint, byte*, byte*, nint>)Find("class_from_name");
        ClassGetFieldFromName = (delegate* unmanaged[Cdecl]<nint, byte*, nint>)Find("class_get_field_from_name");
        ClassGetName = (delegate* unmanaged[Cdecl]<nint, byte*>)Find("class_get_name");
        ClassGetNamespace = (delegate* unmanaged[Cdecl]<nint, byte*>)Find("class_get_namespace");
        ClassGetDeclaringType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("class_get_declaring_type");
        ClassGetType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("class_get_type");
        ClassFromType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("class_from_type");
        ClassFromSystemType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("class_from_system_type");
        ClassGetMethods = (delegate* unmanaged[Cdecl]<nint, nint*, nint>)Find("class_get_methods");
        ClassGetFields = (delegate* unmanaged[Cdecl]<nint, nint*, nint>)Find("class_get_fields");
        ClassIsValueType = (delegate* unmanaged[Cdecl]<nint, byte>)Find("class_is_valuetype");
        ClassValueSize = (delegate* unmanaged[Cdecl]<nint, uint*, int>)Find("class_value_size");
        ClassIsAssignableFrom = (delegate* unmanaged[Cdecl]<nint, nint, byte>)Find("class_is_assignable_from");
        ArrayClassGet = (delegate* unmanaged[Cdecl]<nint, uint, nint>)Find("array_class_get");
        ArrayNew = (delegate* unmanaged[Cdecl]<nint, nuint, nint>)Find("array_new");
        ObjectNew = (delegate* unmanaged[Cdecl]<nint, nint>)Find("object_new");
        ObjectGetVirtualMethod = (delegate* unmanaged[Cdecl]<nint, nint, nint>)Find("object_get_virtual_method");
        ValueBox = (delegate* unmanaged[Cdecl]<nint, void*, nint>)Find("value_box");
        StringNew = (delegate* unmanaged[Cdecl]<char*, int, nint>)Find("string_new_utf16");
        FieldGetOffset = (delegate* unmanaged[Cdecl]<nint, nuint>)Find("field_get_offset");
        FieldGetType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("field_get_type");
        FieldStaticGet = (delegate* unmanaged[Cdecl]<nint, void*, void>)Find("field_static_get_value");
        FieldStaticSet = (delegate* unmanaged[Cdecl]<nint, void*, void>)Find("field_static_set_value");
        MethodGetName = (delegate* unmanaged[Cdecl]<nint, byte*>)Find("method_get_name");
        MethodGetFlags = (delegate* unmanaged[Cdecl]<nint, uint*, uint>)Find("method_get_flags");
        MethodGetParamCount = (delegate* unmanaged[Cdecl]<nint, uint>)Find("method_get_param_count");
        MethodGetParam = (delegate* unmanaged[Cdecl]<nint, uint, nint>)Find("method_get_param");
        MethodGetReturnType = (delegate* unmanaged[Cdecl]<nint, nint>)Find("method_get_return_type");
        MethodGetClass = (delegate* unmanaged[Cdecl]<nint, nint>)Find("method_get_class");
        MethodGetObject = (delegate* unmanaged[Cdecl]<nint, nint, nint>)Find("method_get_object");
        MethodFromReflection = (delegate* unmanaged[Cdecl]<nint, nint>)Find("method_get_from_reflection");
        MethodIsGeneric = (delegate* unmanaged[Cdecl]<nint, byte>)Find("method_is_generic");
        MethodIsInflated = (delegate* unmanaged[Cdecl]<nint, byte>)Find("method_is_inflated");
        TypeGetObject = (delegate* unmanaged[Cdecl]<nint, nint>)Find("type_get_object");
        TypeGetType = (delegate* unmanaged[Cdecl]<nint, int>)Find("type_get_type");
        TypeIsByRef = (delegate* unmanaged[Cdecl]<nint, byte>)Find("type_is_byref");
        HandleNew = (delegate* unmanaged[Cdecl]<nint, byte, nint>)Find("gchandle_new");
        HandleNewWeak = (delegate* unmanaged[Cdecl]<nint, byte, nint>)Find("gchandle_new_weakref");
        HandleGetTarget = (delegate* unmanaged[Cdecl]<nint, nint>)Find("gchandle_get_target");
        HandleFree = (delegate* unmanaged[Cdecl]<nint, void>)Find("gchandle_free");
        SetReference = (delegate* unmanaged[Cdecl]<nint, void*, nint, void>)Find("gc_wbarrier_set_field");
        FormatException = (delegate* unmanaged[Cdecl]<nint, byte*, int, void>)Find("format_exception");
        FormatStackTrace = (delegate* unmanaged[Cdecl]<nint, byte*, int, void>)Find("format_stack_trace");
        classInit = Find("runtime_class_init");
        Ready = true;
    }

    /// <summary>Runs the static constructor of a class if it has not run yet. It is game code and may throw.</summary>
    public static void InitializeClass(nint type)
    {
        ulong* slots = stackalloc ulong[4];
        slots[0] = (ulong)type;
        CallResult result;
        Call(classInit, slots, 1, &result);
        if (result.Exception != 0) throw new Il2CppException(result.Exception);
    }

    public static nint ClassOfObject(nint instance) => *(nint*)instance;

    public static string Utf8(byte* text) => Marshal.PtrToStringUTF8((nint)text) ?? "";

    public static string ReadString(nint text) =>
        new((char*)(text + Layout.StringText), 0, *(int*)(text + Layout.StringLength));

    public static nint NewString(string text)
    {
        fixed (char* start = text) return StringNew(start, text.Length);
    }

    /// <summary>
    /// Copies a struct that holds references. The collector works in small steps and has to hear
    /// about every reference that is stored, so each one goes through its write barrier. Doing the
    /// same for the numbers in between is harmless.
    /// </summary>
    public static void CopyStruct(void* from, void* to, int size)
    {
        int offset = 0;
        for (; offset + sizeof(nint) <= size; offset += sizeof(nint))
            SetReference(0, (byte*)to + offset, *(nint*)((byte*)from + offset));
        for (; offset < size; offset++) ((byte*)to)[offset] = ((byte*)from)[offset];
    }

    /// <summary><c>Namespace.Outer+Inner</c></summary>
    public static string ClassName(nint type)
    {
        string name = Utf8(ClassGetName(type));
        if (ClassGetDeclaringType(type) is var outer and not 0) return $"{ClassName(outer)}+{name}";
        string space = Utf8(ClassGetNamespace(type));
        return space.Length == 0 ? name : $"{space}.{name}";
    }

    /// <summary>A class of the game's base library, or of another image. Zero if there is none.</summary>
    public static nint FindClass(nint image, string space, string name)
    {
        nint nativeSpace = Marshal.StringToCoTaskMemUTF8(space), nativeName = Marshal.StringToCoTaskMemUTF8(name);
        try
        {
            return ClassFromName(image, (byte*)nativeSpace, (byte*)nativeName);
        }
        finally
        {
            Marshal.FreeCoTaskMem(nativeSpace);
            Marshal.FreeCoTaskMem(nativeName);
        }
    }

    /// <summary>The images of all loaded assemblies, in the order the game index uses.</summary>
    public static nint[] Images()
    {
        nuint count;
        nint* assemblies = DomainGetAssemblies(DomainGet(), &count);
        var images = new nint[(int)count];
        for (int i = 0; i < images.Length; i++) images[i] = AssemblyGetImage(assemblies[i]);
        return images;
    }
}
